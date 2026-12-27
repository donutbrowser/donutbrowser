//! Sessions with one destination, for QUIC: plain CONNECT-UDP (RFC 9298).
//!
//! The browser names the destination in the request, so whoever carries the
//! datagrams resolves it: the SOCKS5 or HTTP proxy, or the profile's DNS
//! server. This computer's resolver sees the name only when the profile has
//! no proxy.
//!
//! A session is granted only on a route that a STUN answer has proved, by name
//! and over the same code that carries the session. The proof is made when
//! the browser first asks. Every refusal is an answer the browser follows with
//! TCP through the same port, and a session never changes its route: when the
//! route fails, the session ends. With a proxy set, no socket here sends to
//! anything but the proxy.

use super::capsule::{self, split_context, CapsuleReader, DATAGRAM, MAX_UDP_PAYLOAD};
use super::relay::{respond, BAD_GATEWAY, NOT_IMPLEMENTED};
use super::upstream::{BindClient, BindSession, BindUpstream};
use super::TARGET_PREFIX;
use crate::bypass_rules::BypassMatcher;
use crate::profile_dns::ProfileResolver;
use crate::proxy_server::{
  upstream_endpoint, upstream_userpass, BlocklistMatcher, UPSTREAM_DIAL_TIMEOUT,
};
use crate::proxy_udp::{self, Association};
use crate::socks5_local::{is_public_ip, resolve_addr, UdpRelayContext};
use async_socks5::AddrKind;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::watch;
use url::Url;

/// The browser waits 3 s for the answer to its request.
const ANSWER_WITHIN: Duration = Duration::from_millis(2800);
/// How long the route gets to come up for the proof.
const PROOF_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// A route without UDP is asked again after this long. The browser asks again
/// after 5 minutes.
const ASK_AGAIN_AFTER: Duration = Duration::from_secs(4 * 60);
/// A UDP socket that fails is read again after this long. One failure is
/// usually an ICMP answer to one datagram.
const AFTER_FAILED_READ: Duration = Duration::from_millis(20);
const UDP_BUFFER: usize = 65_536;

/// RFC 9298: context 0 carries the UDP payload as it is.
const UDP_PAYLOAD_CONTEXT: u64 = 0;

const SWITCHING: &str =
  "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: connect-udp\r\nCapsule-Protocol: ?1\r\n\r\n";
const FORBIDDEN: &str = "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

static OPEN_FAILURES: crate::log_streak::Streak =
  crate::log_streak::Streak::new(module_path!(), "CONNECT-UDP session to a destination");

/// The destination in a request path: a host name or IP literal, and a port.
pub(super) fn parse_path(path: &str) -> Option<(String, u16)> {
  let (host, port) = path
    .strip_prefix(TARGET_PREFIX)?
    .strip_suffix('/')?
    .split_once('/')?;
  let host = urlencoding::decode(host).ok()?.into_owned();
  let port = port.parse().ok().filter(|port| *port != 0)?;
  let is_name = !host.is_empty()
    && host.len() <= 253
    && host
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'));
  (is_name || host.parse::<IpAddr>().is_ok()).then_some((host, port))
}

pub(super) struct TargetRequest {
  pub host: String,
  pub port: u16,
  pub blocklist: BlocklistMatcher,
  pub bypass: BypassMatcher,
  pub resolver: Option<ProfileResolver>,
}

/// The only way out for the datagrams of a worker.
enum Route {
  /// No proxy is set, so this computer's address is the profile's address.
  Direct,
  Socks5 {
    host: String,
    port: u16,
    credentials: Option<(String, String)>,
  },
  Http(BindClient),
  /// A proxy that has no way to carry UDP, or that this code does not know.
  NoUdp,
}

impl Route {
  fn of(upstream_url: Option<&str>) -> Self {
    let Some(upstream_url) = upstream_url.filter(|url| *url != "DIRECT") else {
      return Route::Direct;
    };
    if let Some(upstream) = BindUpstream::from_url(upstream_url) {
      return Route::Http(BindClient::new(upstream));
    }
    match Url::parse(upstream_url) {
      Ok(url) if url.scheme() == "socks5" => {
        let (host, port) = upstream_endpoint(&url, 1080);
        let (username, password) = upstream_userpass(&url);
        Route::Socks5 {
          host: host.to_string(),
          port,
          credentials: (!username.is_empty()).then_some((username, password)),
        }
      }
      _ => Route::NoUdp,
    }
  }

  /// Opens the way to one destination.
  async fn open(
    &self,
    host: &str,
    port: u16,
    resolver: Option<&ProfileResolver>,
  ) -> Result<Egress, String> {
    if matches!(self, Route::NoUdp) {
      return Err("the proxy carries no UDP".to_string());
    }
    let named = match host.parse::<IpAddr>() {
      Ok(ip) => AddrKind::Ip(SocketAddr::new(ip, port)),
      Err(_) => AddrKind::Domain(host.to_string(), port),
    };
    // With a profile DNS server the proxy gets the address, as on TCP.
    let target = match &named {
      AddrKind::Domain(..) if resolver.is_some() || matches!(self, Route::Direct) => AddrKind::Ip(
        resolve_addr(&named, resolver)
          .await
          .ok_or("the name did not resolve")?,
      ),
      _ => named,
    };
    if matches!(&target, AddrKind::Ip(address) if !is_public_ip(address.ip())) {
      return Err("the destination is not public".to_string());
    }
    match self {
      Route::Direct => match target {
        AddrKind::Ip(address) => Egress::direct(address).await.map_err(|e| e.to_string()),
        AddrKind::Domain(..) => Err("the name did not resolve".to_string()),
      },
      Route::Socks5 {
        host,
        port,
        credentials,
      } => {
        let credentials = credentials
          .as_ref()
          .map(|(user, password)| (user.as_str(), password.as_str()));
        Egress::socks5(host, *port, credentials, target).await
      }
      Route::Http(client) => {
        let (host, port) = match &target {
          AddrKind::Ip(address) => (address.ip().to_string(), address.port()),
          AddrKind::Domain(name, port) => (name.clone(), *port),
        };
        let session = client
          .open_target(&host, port)
          .await
          .map_err(|e| e.to_string())?;
        Ok(Egress::Http {
          session,
          capsules: CapsuleReader::default(),
        })
      }
      Route::NoUdp => Err("the proxy carries no UDP".to_string()),
    }
  }

  /// Whether a STUN server, addressed by name, answers over this route.
  async fn answers_stun(&self, name: &str, port: u16, resolver: Option<&ProfileResolver>) -> bool {
    let opened = tokio::time::timeout(PROOF_OPEN_TIMEOUT, self.open(name, port, resolver)).await;
    let mut egress = match opened {
      Ok(Ok(egress)) => egress,
      Ok(Err(e)) => {
        log::debug!("CONNECT-UDP route test could not start err=\"{e}\"");
        return false;
      }
      Err(_) => return false,
    };
    let id = proxy_udp::transaction_id();
    let request = proxy_udp::stun_binding_request(&id);
    let mut resend = tokio::time::interval(proxy_udp::STUN_RESEND);
    let answered = tokio::time::timeout(proxy_udp::STUN_WAIT, async {
      loop {
        tokio::select! {
          _ = resend.tick() => {
            if egress.send(&request).await.is_err() {
              return false;
            }
          }
          payload = egress.recv() => match payload {
            None => return false,
            Some(payload) => {
              if proxy_udp::stun_mapped_address(&payload).is_some_and(|(got, _)| got == id) {
                return true;
              }
            }
          },
        }
      }
    })
    .await
    .unwrap_or(false);
    egress.close().await;
    answered
  }
}

/// The open way to one destination.
enum Egress {
  Direct {
    socket: UdpSocket,
    buffer: Vec<u8>,
  },
  Socks5 {
    /// The association ends with this connection, from either side.
    control: TcpStream,
    /// Connected to the proxy's relay, so it neither sends to nor hears from
    /// any other address.
    socket: UdpSocket,
    target: AddrKind,
    buffer: Vec<u8>,
  },
  Http {
    session: BindSession,
    capsules: CapsuleReader,
  },
}

async fn connected_socket(peer: SocketAddr) -> io::Result<UdpSocket> {
  let any: IpAddr = if peer.is_ipv4() {
    Ipv4Addr::UNSPECIFIED.into()
  } else {
    Ipv6Addr::UNSPECIFIED.into()
  };
  let socket = UdpSocket::bind((any, 0)).await?;
  socket.connect(peer).await?;
  Ok(socket)
}

impl Egress {
  async fn direct(address: SocketAddr) -> io::Result<Self> {
    Ok(Egress::Direct {
      socket: connected_socket(address).await?,
      buffer: vec![0; UDP_BUFFER],
    })
  }

  async fn socks5(
    host: &str,
    port: u16,
    credentials: Option<(&str, &str)>,
    target: AddrKind,
  ) -> Result<Self, String> {
    let stream = crate::dialer::connect_host("upstream SOCKS5", host, port, UPSTREAM_DIAL_TIMEOUT)
      .await
      .map_err(|e| e.to_string())?;
    match proxy_udp::associate(stream, credentials)
      .await
      .map_err(|e| e.to_string())?
    {
      Association::Granted { control, relay } => Ok(Egress::Socks5 {
        control,
        socket: connected_socket(relay).await.map_err(|e| e.to_string())?,
        target,
        buffer: vec![0; UDP_BUFFER],
      }),
      Association::Refused => Err("the proxy refused UDP ASSOCIATE".to_string()),
      Association::Unknown => Err("the SOCKS5 handshake failed".to_string()),
    }
  }

  /// An error means the way is gone. A datagram the network did not take is
  /// lost, as UDP loses datagrams.
  async fn send(&mut self, payload: &[u8]) -> io::Result<()> {
    match self {
      Egress::Direct { socket, .. } => {
        let _ = socket.send(payload).await;
        Ok(())
      }
      Egress::Socks5 { socket, target, .. } => {
        let _ = socket
          .send(&proxy_udp::socks_udp_datagram(target, payload))
          .await;
        Ok(())
      }
      Egress::Http { session, .. } => {
        session
          .send(&capsule::encode(DATAGRAM, &udp_payload_body(payload)))
          .await
      }
    }
  }

  /// The next payload from the destination; `None` once the way is gone. Safe
  /// to drop while it waits.
  async fn recv(&mut self) -> Option<Vec<u8>> {
    match self {
      Egress::Direct { socket, buffer } => loop {
        match socket.recv(buffer).await {
          Ok(n) => return Some(buffer[..n].to_vec()),
          Err(_) => tokio::time::sleep(AFTER_FAILED_READ).await,
        }
      },
      Egress::Socks5 {
        control,
        socket,
        buffer,
        ..
      } => {
        let mut ignored = [0u8; 64];
        loop {
          tokio::select! {
            read = control.read(&mut ignored) => {
              if matches!(read, Ok(0) | Err(_)) {
                return None;
              }
            }
            got = socket.recv(buffer) => match got {
              Ok(n) => {
                if let Some(payload) = proxy_udp::relayed_payload(&buffer[..n]) {
                  return Some(payload.to_vec());
                }
              }
              Err(_) => tokio::time::sleep(AFTER_FAILED_READ).await,
            },
          }
        }
      }
      Egress::Http { session, capsules } => loop {
        while let Some(capsule) = capsules.next().ok()? {
          if let Some(payload) = udp_payload(&capsule) {
            return Some(payload.to_vec());
          }
        }
        capsules.push(&session.recv().await.ok()??);
      },
    }
  }

  async fn close(self) {
    if let Egress::Http { session, .. } = self {
      session.close().await;
    }
  }
}

fn udp_payload_body(payload: &[u8]) -> Vec<u8> {
  let mut body = Vec::with_capacity(payload.len() + 1);
  capsule::put_varint(&mut body, UDP_PAYLOAD_CONTEXT);
  body.extend_from_slice(payload);
  body
}

fn udp_payload(capsule: &capsule::Capsule) -> Option<&[u8]> {
  if capsule.kind != DATAGRAM {
    return None;
  }
  match split_context(&capsule.body)? {
    (UDP_PAYLOAD_CONTEXT, payload) if payload.len() <= MAX_UDP_PAYLOAD => Some(payload),
    _ => None,
  }
}

/// One proof of the route, running or done.
struct Proof {
  started: Instant,
  carries: watch::Receiver<Option<bool>>,
}

/// One per worker.
pub(super) struct TargetService {
  route: Route,
  stun: (String, u16),
  proof: Mutex<Option<Proof>>,
}

impl TargetService {
  pub(super) fn new(upstream_url: Option<&str>) -> Arc<Self> {
    Self::proved_by(
      upstream_url,
      (proxy_udp::STUN_NAME.to_string(), proxy_udp::STUN_PORT),
    )
  }

  fn proved_by(upstream_url: Option<&str>, stun: (String, u16)) -> Arc<Self> {
    Arc::new(Self {
      route: Route::of(upstream_url),
      stun,
      proof: Mutex::new(None),
    })
  }

  /// Whether the route is proved to carry UDP. The first request starts the
  /// proof, and later ones share it.
  async fn carries_udp(self: &Arc<Self>, resolver: Option<&ProfileResolver>) -> bool {
    if matches!(self.route, Route::NoUdp) {
      return false;
    }
    let mut carries = {
      let mut proof = self.proof.lock().unwrap_or_else(PoisonError::into_inner);
      let current = proof
        .as_ref()
        .filter(|proof| {
          *proof.carries.borrow() != Some(false) || proof.started.elapsed() < ASK_AGAIN_AFTER
        })
        .map(|proof| proof.carries.clone());
      match current {
        Some(carries) => carries,
        None => {
          let carries = self.prove(resolver.cloned());
          *proof = Some(Proof {
            started: Instant::now(),
            carries: carries.clone(),
          });
          carries
        }
      }
    };
    let answer = carries
      .wait_for(Option::is_some)
      .await
      .is_ok_and(|carries| *carries == Some(true));
    answer
  }

  fn prove(self: &Arc<Self>, resolver: Option<ProfileResolver>) -> watch::Receiver<Option<bool>> {
    let (done, carries) = watch::channel(None);
    let service = self.clone();
    tokio::spawn(async move {
      let started = Instant::now();
      let (name, port) = &service.stun;
      let answered = service
        .route
        .answers_stun(name, *port, resolver.as_ref())
        .await;
      log::info!(
        "CONNECT-UDP route tested carries_udp={answered} elapsed_ms={}",
        started.elapsed().as_millis()
      );
      let _ = done.send(Some(answered));
    });
    carries
  }

  pub(super) async fn serve(
    self: &Arc<Self>,
    mut browser: TcpStream,
    early: Vec<u8>,
    request: TargetRequest,
  ) {
    let TargetRequest {
      host,
      port,
      blocklist,
      bypass,
      resolver,
    } = request;
    if blocklist.is_blocked(&host) {
      log::debug!("Blocklist blocked CONNECT-UDP host={host}");
      respond(&mut browser, FORBIDDEN).await;
      return;
    }
    // A bypassed host leaves from this computer's address over TCP, because
    // the person asked for that. Its UDP goes nowhere: neither from this
    // address nor through a proxy the person excluded.
    if bypass.should_bypass(&host) {
      respond(&mut browser, BAD_GATEWAY).await;
      return;
    }
    let deadline = tokio::time::Instant::now() + ANSWER_WITHIN;
    let proved = tokio::time::timeout_at(deadline, self.carries_udp(resolver.as_ref())).await;
    if proved != Ok(true) {
      respond(&mut browser, NOT_IMPLEMENTED).await;
      return;
    }
    let opened =
      tokio::time::timeout_at(deadline, self.route.open(&host, port, resolver.as_ref())).await;
    let egress = match opened.unwrap_or_else(|_| Err("timed out".to_string())) {
      Ok(egress) => egress,
      Err(e) => {
        OPEN_FAILURES.failed(e);
        respond(&mut browser, BAD_GATEWAY).await;
        return;
      }
    };
    OPEN_FAILURES.succeeded();
    if browser.write_all(SWITCHING.as_bytes()).await.is_err() {
      egress.close().await;
      return;
    }
    relay(
      browser,
      early,
      egress,
      Peer { host, port },
      UdpRelayContext::new(blocklist),
    )
    .await;
  }
}

struct Peer {
  host: String,
  port: u16,
}

/// Moves datagrams both ways until either side ends; then ends the other.
async fn relay(
  mut browser: TcpStream,
  early: Vec<u8>,
  mut egress: Egress,
  peer: Peer,
  mut traffic: UdpRelayContext,
) {
  let peer_key = format!("{}:{}", peer.host, peer.port);
  let mut capsules = CapsuleReader::default();
  let mut buffer = vec![0u8; UDP_BUFFER];
  capsules.push(&early);
  'session: loop {
    loop {
      match capsules.next() {
        Ok(Some(capsule)) => {
          let Some(payload) = udp_payload(&capsule) else {
            continue;
          };
          if egress.send(payload).await.is_err() {
            break 'session;
          }
          traffic.record_sent(&peer.host, peer_key.clone(), payload.len() as u64);
        }
        Ok(None) => break,
        Err(_) => break 'session,
      }
    }
    tokio::select! {
      read = browser.read(&mut buffer) => match read {
        Ok(0) | Err(_) => break,
        Ok(n) => capsules.push(&buffer[..n]),
      },
      payload = egress.recv() => {
        let Some(payload) = payload else { break };
        traffic.record_received(&peer_key, &peer.host, payload.len() as u64);
        let datagram = capsule::encode(DATAGRAM, &udp_payload_body(&payload));
        if browser.write_all(&datagram).await.is_err() {
          break;
        }
      }
    }
  }
  traffic.flush();
  let _ = browser.shutdown().await;
  egress.close().await;
}

#[cfg(test)]
mod tests {
  use super::super::relay::BAD_REQUEST;
  use super::super::test_proxy::{BindProxy, Options, TargetSession};
  use super::super::test_socks5::{Mode, Socks5UdpProxy};
  use super::super::upstream::HttpVersion;
  use super::*;
  use tokio::net::TcpListener;

  const ORIGIN: &str = "origin.example";

  struct Worker {
    port: u16,
    service: Arc<TargetService>,
  }

  async fn worker(route: Route, blocked: &[&str], bypassed: &[&str]) -> Worker {
    let service = Arc::new(TargetService {
      route,
      stun: ("stun.example".to_string(), 3478),
      proof: Mutex::new(None),
    });
    let blocklist = if blocked.is_empty() {
      BlocklistMatcher::new()
    } else {
      let file = tempfile::NamedTempFile::new().unwrap();
      std::fs::write(file.path(), blocked.join("\n")).unwrap();
      BlocklistMatcher::from_file(file.path().to_str().unwrap()).unwrap()
    };
    let rules: Vec<String> = bypassed.iter().map(|rule| rule.to_string()).collect();
    let bypass = BypassMatcher::new(&rules);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let bind = super::super::BindService::with_target(service.clone());
    tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(crate::socks5_local::handle_socks5_connection(
          stream,
          None,
          bypass.clone(),
          blocklist.clone(),
          None,
          bind.clone(),
        ));
      }
    });
    Worker { port, service }
  }

  fn socks5(proxy: &Socks5UdpProxy) -> Route {
    Route::of(Some(&format!("socks5://127.0.0.1:{}", proxy.port)))
  }

  async fn echoes(session: &mut TargetSession) {
    for payload in [&b"\xC0initial"[..], &[7u8; 1350][..]] {
      session.send(payload).await;
      assert_eq!(session.recv().await.as_deref(), Some(payload));
    }
  }

  #[test]
  fn a_path_names_a_host_and_a_port_or_nothing() {
    let host = |path: &str| parse_path(path);
    assert_eq!(
      host("/.well-known/masque/udp/origin.example/443/"),
      Some(("origin.example".to_string(), 443))
    );
    assert_eq!(
      host("/.well-known/masque/udp/2001%3Adb8%3A%3A1/443/"),
      Some(("2001:db8::1".to_string(), 443))
    );
    assert_eq!(
      parse_path(&super::super::target_path("2001:db8::1", 8443)),
      Some(("2001:db8::1".to_string(), 8443))
    );
    for path in [
      "/.well-known/masque/udp/%2A/%2A/",
      "/.well-known/masque/udp/origin.example/0/",
      "/.well-known/masque/udp/origin.example/65536/",
      "/.well-known/masque/udp/origin.example/443",
      "/.well-known/masque/udp//443/",
      "/.well-known/masque/udp/a%0D%0Ab/443/",
      "/.well-known/masque/udp/a%2Fb/443/",
      "/origin.example/443/",
    ] {
      assert_eq!(host(path), None, "{path}");
    }
  }

  #[test]
  fn only_a_missing_proxy_leaves_from_this_computer() {
    assert!(matches!(Route::of(None), Route::Direct));
    assert!(matches!(Route::of(Some("DIRECT")), Route::Direct));
    for url in ["http://p:1", "https://p:1", "httpstls://p:1"] {
      assert!(matches!(Route::of(Some(url)), Route::Http(_)), "{url}");
    }
    assert!(matches!(
      Route::of(Some("socks5://user:p%40ss@p:1")),
      Route::Socks5 { credentials: Some((user, password)), .. } if user == "user" && password == "p@ss"
    ));
    for url in ["socks4://p:1", "ss://a:b@p:1", "", "not a url", "direct"] {
      assert!(matches!(Route::of(Some(url)), Route::NoUdp), "{url}");
    }
  }

  #[tokio::test]
  async fn a_socks5_proxy_gets_the_name_and_carries_the_session() {
    let proxy = Socks5UdpProxy::start(Mode::Carries).await;
    let worker = worker(socks5(&proxy), &[], &[]).await;
    assert!(
      proxy.targets().is_empty(),
      "nothing before the browser asks"
    );
    let mut session = TargetSession::open(worker.port, ORIGIN, 443).await.unwrap();
    echoes(&mut session).await;
    assert_eq!(proxy.targets(), ["stun.example", ORIGIN]);
    assert_eq!(proxy.relay_ports().len(), 2);
    TargetSession::open(worker.port, ORIGIN, 443).await.unwrap();
    assert_eq!(proxy.relay_ports().len(), 3, "one proof serves the worker");
  }

  #[tokio::test]
  async fn an_http_proxy_gets_the_name_and_carries_the_session() {
    let proxy = BindProxy::start(Options {
      targets: true,
      ..Options::default()
    })
    .await;
    for (port, http) in [
      (proxy.h1_port, HttpVersion::Http1),
      (proxy.h2_port, HttpVersion::Http2),
    ] {
      let client = BindClient::new(BindUpstream::cleartext(port, http));
      let worker = worker(Route::Http(client), &[], &[]).await;
      let mut session = TargetSession::open(worker.port, ORIGIN, 443).await.unwrap();
      echoes(&mut session).await;
    }
    assert_eq!(
      proxy.stats().named,
      [
        "stun.example/3478",
        "origin.example/443",
        "stun.example/3478",
        "origin.example/443"
      ]
    );
  }

  #[tokio::test]
  async fn a_route_without_a_stun_answer_is_not_implemented() {
    let http = BindProxy::start(Options::default()).await;
    let http_route = Route::of(Some(&format!("http://127.0.0.1:{}", http.h1_port)));
    let silent = Socks5UdpProxy::start(Mode::Silent).await;
    let refusing = Socks5UdpProxy::start(Mode::Refuses).await;
    for (what, route) in [
      ("silent", socks5(&silent)),
      ("refusing", socks5(&refusing)),
      ("unreachable", Route::of(Some("socks5://127.0.0.1:9"))),
      ("http", http_route),
      ("socks4", Route::of(Some("socks4://127.0.0.1:9"))),
    ] {
      let worker = worker(route, &[], &[]).await;
      let started = Instant::now();
      let refused = TargetSession::open(worker.port, ORIGIN, 443).await.err();
      assert_eq!(refused.as_deref(), Some(NOT_IMPLEMENTED), "{what}");
      assert!(started.elapsed() < Duration::from_secs(3), "{what}");
    }
    for proxy in [&silent, &refusing] {
      assert!(!proxy.targets().contains(&ORIGIN.to_string()));
    }
  }

  #[tokio::test]
  async fn a_route_that_failed_is_tested_again_only_later() {
    let proxy = Socks5UdpProxy::start(Mode::Refuses).await;
    let worker = worker(socks5(&proxy), &[], &[]).await;
    assert!(TargetSession::open(worker.port, ORIGIN, 443).await.is_err());
    proxy.set_mode(Mode::Carries);
    assert!(TargetSession::open(worker.port, ORIGIN, 443).await.is_err());
    if let Some(proof) = worker.service.proof.lock().unwrap().as_mut() {
      proof.started = Instant::now().checked_sub(ASK_AGAIN_AFTER).unwrap();
    }
    assert!(TargetSession::open(worker.port, ORIGIN, 443).await.is_ok());
  }

  #[tokio::test]
  async fn a_proxy_that_stops_ends_the_session_and_refuses_the_next() {
    let proxy = Socks5UdpProxy::start(Mode::Carries).await;
    let worker = worker(socks5(&proxy), &[], &[]).await;
    let mut session = TargetSession::open(worker.port, ORIGIN, 443).await.unwrap();
    echoes(&mut session).await;
    proxy.set_mode(Mode::Refuses);
    proxy.cut();
    assert!(session.closes().await);
    let refused = TargetSession::open(worker.port, ORIGIN, 443).await.err();
    assert_eq!(refused.as_deref(), Some(BAD_GATEWAY));
  }

  #[tokio::test]
  async fn blocked_bypassed_and_local_destinations_never_reach_the_proxy() {
    let proxy = Socks5UdpProxy::start(Mode::Carries).await;
    let worker = worker(socks5(&proxy), &["ads.example"], &["intranet.example"]).await;
    for (host, answer) in [
      ("cdn.ads.example", FORBIDDEN),
      ("intranet.example", BAD_GATEWAY),
      ("192.168.1.1", BAD_GATEWAY),
      ("%3A%3A1", BAD_GATEWAY),
      ("%2A", BAD_REQUEST),
    ] {
      let refused = TargetSession::open(worker.port, host, 443).await.err();
      assert_eq!(refused.as_deref(), Some(answer), "{host}");
    }
    assert_eq!(proxy.targets(), ["stun.example"]);
  }

  #[tokio::test]
  async fn without_a_proxy_the_datagrams_go_straight_to_the_destination() {
    let origin = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut egress = Egress::direct(origin.local_addr().unwrap()).await.unwrap();
    egress.send(b"ping").await.unwrap();
    let mut buffer = [0u8; 16];
    let (n, from) = origin.recv_from(&mut buffer).await.unwrap();
    assert_eq!(&buffer[..n], b"ping");
    origin.send_to(b"pong", from).await.unwrap();
    assert_eq!(egress.recv().await.as_deref(), Some(&b"pong"[..]));
  }
}
