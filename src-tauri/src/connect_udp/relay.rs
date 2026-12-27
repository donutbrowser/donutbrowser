//! The browser's side: the HTTP requests on the worker's SOCKS5 port, and the
//! capsule translation between a browser socket and its upstream session.

use super::capsule::{
  self, format_public_addresses, is_true, parse_assign, parse_context, parse_target, split_context,
  Assign, Capsule, CapsuleReader, CapsuleTooLong, Dialect, FromProxy, UpstreamContexts, DATAGRAM,
  MAX_UDP_PAYLOAD, UNCOMPRESSED_CONTEXT,
};
use super::target::{self, TargetService};
use super::upstream::{BindClient, BindSession, BindUpstream, HttpVersion};
use super::{Head, BIND_PATH};
use crate::bypass_rules::BypassMatcher;
use crate::profile_dns::ProfileResolver;
use crate::proxy_server::{read_http_head, BlocklistMatcher};
use crate::socks5_local::{is_local_network, UdpRelayContext};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;

const REQUEST_HEAD_LIMIT: usize = 16 * 1024;
const REQUEST_HEAD_TIMEOUT: Duration = Duration::from_secs(10);
/// The browser gives up on its capability probe at 3 s.
const PROBE_WAIT: Duration = Duration::from_millis(2500);
const SESSION_OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// The browser leg always speaks draft-16.
const BROWSER: Dialect = Dialect::Draft16;
const BROWSER_ASSIGN: u64 = BROWSER.assign();
const BROWSER_CLOSE: u64 = BROWSER.close();
const BROWSER_ACK: u64 = match BROWSER.ack() {
  Some(ack) => ack,
  None => unreachable!(),
};

pub(super) const BAD_REQUEST: &str =
  "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
pub(super) const NOT_IMPLEMENTED: &str =
  "HTTP/1.1 501 Not Implemented\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
pub(super) const BAD_GATEWAY: &str =
  "HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";

static BIND_FAILURES: crate::log_streak::Streak =
  crate::log_streak::Streak::new(module_path!(), "CONNECT-UDP bind to the upstream");

/// What the upstream probe proved at worker start, and the client that
/// opens the sessions.
#[derive(Clone)]
struct Capability {
  client: Arc<BindClient>,
  dialect: Dialect,
  http: HttpVersion,
  /// The probe session's public addresses, of the families a STUN answer
  /// came back from.
  public_addresses: Vec<SocketAddr>,
}

impl Capability {
  fn from_probe(client: Arc<BindClient>, probe: &crate::proxy_udp::BindProbe) -> Option<Self> {
    let Some(crate::proxy_udp::UdpMethod::ConnectUdpBind { http, dialect }) = probe.udp.method
    else {
      return None;
    };
    (!probe.public_addresses.is_empty()).then(|| Self {
      client,
      dialect,
      http,
      public_addresses: probe.public_addresses.clone(),
    })
  }

  fn proves(&self, address: &SocketAddr) -> bool {
    self
      .public_addresses
      .iter()
      .any(|proved| proved.is_ipv4() == address.is_ipv4())
  }

  fn families(&self) -> &'static str {
    match (
      self.public_addresses.iter().any(SocketAddr::is_ipv4),
      self.public_addresses.iter().any(SocketAddr::is_ipv6),
    ) {
      (true, true) => "v4,v6",
      (true, false) => "v4",
      _ => "v6",
    }
  }
}

#[derive(Clone)]
enum ProbeState {
  Running,
  Done(Option<Capability>),
}

/// One per worker: what the upstream probe found, and with it the client
/// for the upstream's bound sessions; and the sessions with one destination.
pub struct BindService {
  target: Arc<TargetService>,
  probe: watch::Receiver<ProbeState>,
}

impl BindService {
  /// Starts the upstream probe for an HTTP proxy upstream. Every other
  /// upstream (none, SOCKS, Shadowsocks, a VLESS or VPN worker behind SOCKS5)
  /// answers "not implemented" at once.
  pub fn start(upstream_url: Option<&str>) -> Arc<Self> {
    let target = TargetService::new(upstream_url);
    match upstream_url.and_then(BindUpstream::from_url) {
      Some(upstream) => Self::probing(
        target,
        BindClient::new(upstream),
        crate::proxy_udp::stun_targets(),
      ),
      None => Self::with_target(target),
    }
  }

  /// No bound sessions.
  pub(super) fn with_target(target: Arc<TargetService>) -> Arc<Self> {
    Arc::new(Self {
      target,
      probe: watch::channel(ProbeState::Done(None)).1,
    })
  }

  fn probing(
    target: Arc<TargetService>,
    client: BindClient,
    stun_targets: impl Future<Output = [SocketAddr; 2]> + Send + 'static,
  ) -> Arc<Self> {
    let client = Arc::new(client);
    let (done, probe) = watch::channel(ProbeState::Running);
    tokio::spawn(async move {
      let started = Instant::now();
      let found = crate::proxy_udp::probe_connect_udp_bind(&client, stun_targets.await).await;
      let capability = Capability::from_probe(client, &found);
      match &capability {
        Some(capability) => log::info!(
          "CONNECT-UDP bind ready http={} dialect={} families={} elapsed_ms={}",
          capability.http.label(),
          capability.dialect.label(),
          capability.families(),
          started.elapsed().as_millis()
        ),
        None => log::info!(
          "CONNECT-UDP bind unavailable udp={} elapsed_ms={}",
          format!("{:?}", found.udp.support).to_lowercase(),
          started.elapsed().as_millis()
        ),
      }
      let _ = done.send(ProbeState::Done(capability));
    });
    Arc::new(Self { target, probe })
  }

  /// The probe's answer, or `None` when it is negative or still running
  /// after `PROBE_WAIT`.
  async fn capability(&self) -> Option<Capability> {
    let mut probe = self.probe.clone();
    let done = async {
      match &*probe
        .wait_for(|state| matches!(state, ProbeState::Done(_)))
        .await
        .ok()?
      {
        ProbeState::Done(capability) => capability.clone(),
        ProbeState::Running => None,
      }
    };
    tokio::time::timeout(PROBE_WAIT, done).await.ok().flatten()
  }
}

enum Request {
  Options,
  Bind,
  Target { host: String, port: u16 },
}

impl Request {
  fn classify(head: &Head) -> Option<Self> {
    let mut parts = head.start.split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    let bind = head.header("connect-udp-bind").is_some_and(|v| is_true(&v));
    let upgrade = head
      .header("upgrade")
      .is_some_and(|v| v.eq_ignore_ascii_case("connect-udp"));
    if version != "HTTP/1.1" {
      return None;
    }
    if !bind && upgrade && method == "GET" {
      let (host, port) = target::parse_path(target)?;
      return Some(Request::Target { host, port });
    }
    if target != BIND_PATH || !bind {
      return None;
    }
    match method {
      "OPTIONS" => Some(Request::Options),
      "GET" if upgrade => Some(Request::Bind),
      _ => None,
    }
  }
}

/// One HTTP request on the SOCKS5 port: the capability probe, a bound
/// session, or a session with one destination. Anything else is a 400; plain
/// HTTP is never proxied here.
pub async fn serve_http(
  mut browser: TcpStream,
  service: Arc<BindService>,
  blocklist: BlocklistMatcher,
  bypass: BypassMatcher,
  resolver: Option<ProfileResolver>,
) {
  let read = tokio::time::timeout(
    REQUEST_HEAD_TIMEOUT,
    read_http_head(&mut browser, REQUEST_HEAD_LIMIT),
  )
  .await
  .map(|read| read.map_err(|e| e.to_string()));
  let (head, early) = match read {
    Ok(Ok(read)) => read,
    Ok(Err(e)) => {
      log::debug!("CONNECT-UDP request unreadable err=\"{e}\"");
      respond(&mut browser, BAD_REQUEST).await;
      return;
    }
    Err(_) => return,
  };
  match Head::parse(&head).and_then(|head| Request::classify(&head)) {
    Some(Request::Options) => match service.capability().await {
      Some(capability) => {
        let ok = format!(
          "HTTP/1.1 200 OK\r\nConnect-UDP-Bind: ?1\r\nCapsule-Protocol: ?1\r\nProxy-Public-Address: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
          format_public_addresses(&capability.public_addresses)
        );
        respond(&mut browser, &ok).await;
      }
      None => respond(&mut browser, NOT_IMPLEMENTED).await,
    },
    Some(Request::Bind) => serve_session(browser, early, &service, blocklist).await,
    Some(Request::Target { host, port }) => {
      let request = target::TargetRequest {
        host,
        port,
        blocklist,
        bypass,
        resolver,
      };
      service.target.serve(browser, early, request).await;
    }
    None => respond(&mut browser, BAD_REQUEST).await,
  }
}

pub(super) async fn respond(browser: &mut TcpStream, response: &str) {
  let _ = browser.write_all(response.as_bytes()).await;
  let _ = browser.shutdown().await;
}

/// Opens the upstream session first; the browser gets its 101 only with a
/// session behind it, and a 502 otherwise. There is no other way out for its
/// UDP: never direct, never SOCKS5.
async fn serve_session(
  mut browser: TcpStream,
  early: Vec<u8>,
  service: &BindService,
  blocklist: BlocklistMatcher,
) {
  let deadline = tokio::time::Instant::now() + SESSION_OPEN_TIMEOUT;
  let Some(capability) = service.capability().await else {
    respond(&mut browser, NOT_IMPLEMENTED).await;
    return;
  };
  let session = match tokio::time::timeout_at(deadline, capability.client.open()).await {
    Ok(Ok(session)) => {
      BIND_FAILURES.succeeded();
      session
    }
    Ok(Err(e)) => {
      BIND_FAILURES.failed(e);
      respond(&mut browser, BAD_GATEWAY).await;
      return;
    }
    Err(_) => {
      BIND_FAILURES.failed("timed out");
      respond(&mut browser, BAD_GATEWAY).await;
      return;
    }
  };
  let public: Vec<SocketAddr> = session
    .public_addresses
    .iter()
    .filter(|address| capability.proves(address))
    .copied()
    .collect();
  if public.is_empty() {
    BIND_FAILURES.failed("no public address of a proved family");
    session.close().await;
    respond(&mut browser, BAD_GATEWAY).await;
    return;
  }
  let switching = format!(
    "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: connect-udp\r\nCapsule-Protocol: ?1\r\nConnect-UDP-Bind: ?1\r\nProxy-Public-Address: {}\r\n\r\n",
    format_public_addresses(&public)
  );
  if browser.write_all(switching.as_bytes()).await.is_err() {
    session.close().await;
    return;
  }
  log::debug!(
    "CONNECT-UDP session opened http={} dialect={}",
    session.http.label(),
    capability.dialect.label()
  );
  relay(
    browser,
    early,
    session,
    Translator::new(capability.dialect, UdpRelayContext::new(blocklist)),
  )
  .await;
}

/// Moves capsules both ways until either side ends; then ends the other.
async fn relay(
  browser: TcpStream,
  early: Vec<u8>,
  mut upstream: BindSession,
  mut translator: Translator,
) {
  let started = Instant::now();
  let (mut browser_read, mut browser_write) = browser.into_split();
  let mut from_browser = CapsuleReader::default();
  let mut from_upstream = CapsuleReader::default();
  let mut buffer = vec![0u8; 64 * 1024];
  let mut out = Output::default();
  from_browser.push(&early);
  if drain(&mut from_browser, |c| {
    translator.browser_capsule(c, &mut out)
  })
  .is_err()
  {
    out.close = true;
  }
  loop {
    if !out.to_browser.is_empty() && browser_write.write_all(&out.to_browser).await.is_err() {
      break;
    }
    if !out.to_upstream.is_empty() && upstream.send(&out.to_upstream).await.is_err() {
      break;
    }
    if out.close {
      break;
    }
    out = Output::default();
    tokio::select! {
      read = browser_read.read(&mut buffer) => match read {
        Ok(0) | Err(_) => break,
        Ok(n) => {
          from_browser.push(&buffer[..n]);
          if drain(&mut from_browser, |c| translator.browser_capsule(c, &mut out)).is_err() {
            log::debug!("CONNECT-UDP capsule from the browser over the size limit");
            out.close = true;
          }
        }
      },
      chunk = upstream.recv() => match chunk {
        Ok(Some(bytes)) => {
          from_upstream.push(&bytes);
          if drain(&mut from_upstream, |c| translator.upstream_capsule(c, &mut out)).is_err() {
            log::debug!("CONNECT-UDP capsule from the upstream over the size limit");
            out.close = true;
          }
        }
        Ok(None) | Err(_) => break,
      },
    }
  }
  translator.ctx.flush();
  upstream.close().await;
  log::debug!(
    "CONNECT-UDP session closed elapsed_ms={}",
    started.elapsed().as_millis()
  );
}

fn drain(
  reader: &mut CapsuleReader,
  mut handle: impl FnMut(Capsule),
) -> Result<(), CapsuleTooLong> {
  while let Some(capsule) = reader.next()? {
    handle(capsule);
  }
  Ok(())
}

/// Bytes to write after one read, and whether the session ends.
#[derive(Default)]
struct Output {
  to_browser: Vec<u8>,
  to_upstream: Vec<u8>,
  close: bool,
}

/// The browser's one uncompressed context on one side; the upstream's
/// dialect, and any compressed contexts it assigns, on the other.
struct Translator {
  registered: bool,
  upstream: UpstreamContexts,
  ctx: UdpRelayContext,
}

impl Translator {
  fn new(dialect: Dialect, ctx: UdpRelayContext) -> Self {
    Self {
      registered: false,
      upstream: UpstreamContexts::new(dialect),
      ctx,
    }
  }

  fn browser_capsule(&mut self, capsule: Capsule, out: &mut Output) {
    match capsule.kind {
      BROWSER_ASSIGN => match parse_assign(&capsule.body) {
        None => out.close = true,
        Some(Assign::Uncompressed {
          context: UNCOMPRESSED_CONTEXT,
        }) if !self.registered => {
          self.registered = true;
          out
            .to_browser
            .extend(capsule::context_capsule(BROWSER_ACK, UNCOMPRESSED_CONTEXT));
          out.to_upstream.extend(capsule::assign_uncompressed(
            self.upstream.dialect(),
            UNCOMPRESSED_CONTEXT,
          ));
        }
        Some(Assign::Uncompressed { context } | Assign::Compressed { context, .. }) => {
          out
            .to_browser
            .extend(capsule::context_capsule(BROWSER_CLOSE, context));
        }
      },
      BROWSER_CLOSE => {
        if self.registered && parse_context(&capsule.body) == Some(UNCOMPRESSED_CONTEXT) {
          out.close = true;
        }
      }
      DATAGRAM => self.forward_browser_datagram(&capsule.body, out),
      _ => {}
    }
  }

  fn forward_browser_datagram(&mut self, body: &[u8], out: &mut Output) {
    if !self.registered {
      return;
    }
    let Some((UNCOMPRESSED_CONTEXT, rest)) = split_context(body) else {
      return;
    };
    let Some((target, payload)) = parse_target(rest) else {
      return;
    };
    if payload.len() > MAX_UDP_PAYLOAD {
      return;
    }
    let host = target.ip().to_string();
    if self.ctx.is_blocked(&host) {
      log::debug!("Blocklist blocked CONNECT-UDP datagram host={host}");
      return;
    }
    if is_local_network(target.ip()) {
      log::debug!("CONNECT-UDP datagram to a non-public address dropped host={host}");
      return;
    }
    self
      .ctx
      .record_sent(&host, target.to_string(), payload.len() as u64);
    out.to_upstream.extend(capsule::encode(DATAGRAM, body));
  }

  /// To the browser, every datagram goes on its uncompressed context with
  /// the source address.
  fn upstream_capsule(&mut self, capsule: Capsule, out: &mut Output) {
    match self.upstream.read(&capsule, &mut out.to_upstream) {
      FromProxy::Closed => out.close = true,
      FromProxy::Datagram { source, payload } if self.registered => {
        self.ctx.record_received(
          &source.to_string(),
          &source.ip().to_string(),
          payload.len() as u64,
        );
        out
          .to_browser
          .extend(capsule::datagram(UNCOMPRESSED_CONTEXT, source, payload));
      }
      FromProxy::Datagram { .. } | FromProxy::Nothing => {}
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::bypass_rules::BypassMatcher;
  use crate::connect_udp::test_proxy::{
    self, browser_datagram, BindProxy, BrowserSession, Codepoints, Options,
  };
  use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
  use tokio::net::TcpListener;

  const STUN_TARGETS: [SocketAddr; 2] = [
    SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)), 3478),
    SocketAddr::new(
      IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x3478)),
      3478,
    ),
  ];

  /// The worker's SOCKS5 port, in process: every connection goes through
  /// the same dispatch as in the worker.
  async fn worker_port(service: Arc<BindService>, blocklist: BlocklistMatcher) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(crate::socks5_local::handle_socks5_connection(
          stream,
          None,
          BypassMatcher::new(&[]),
          blocklist.clone(),
          None,
          service.clone(),
        ));
      }
    });
    port
  }

  fn client(proxy: &BindProxy, http: HttpVersion) -> BindClient {
    let port = match http {
      HttpVersion::Http1 => proxy.h1_port,
      HttpVersion::Http2 => proxy.h2_port,
    };
    BindClient::new(BindUpstream::cleartext(port, http))
  }

  async fn relay_to(proxy: &BindProxy, http: HttpVersion, blocklist: BlocklistMatcher) -> u16 {
    let service = BindService::probing(
      TargetService::new(None),
      client(proxy, http),
      std::future::ready(STUN_TARGETS),
    );
    worker_port(service, blocklist).await
  }

  fn codepoints(codepoints: Codepoints) -> Options {
    Options {
      codepoints,
      ..Options::default()
    }
  }

  #[tokio::test]
  async fn the_capability_probe_lists_the_public_addresses_stun_proved() {
    let proxy = BindProxy::start(Options::default()).await;
    let port = relay_to(&proxy, HttpVersion::Http1, BlocklistMatcher::new()).await;
    let response = test_proxy::ask(port, &test_proxy::options_request(port)).await;
    assert_eq!(
      response,
      "HTTP/1.1 200 OK\r\nConnect-UDP-Bind: ?1\r\nCapsule-Protocol: ?1\r\nProxy-Public-Address: \"203.0.113.7:41000\", \"[2001:db8::7]:41000\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
  }

  #[tokio::test]
  async fn a_proxy_with_one_family_lists_only_that_family() {
    let proxy = BindProxy::start(Options {
      public_ips: vec!["2001:db8::7".parse().unwrap()],
      ..Options::default()
    })
    .await;
    let port = relay_to(&proxy, HttpVersion::Http2, BlocklistMatcher::new()).await;
    let response = test_proxy::ask(port, &test_proxy::options_request(port)).await;
    assert!(
      response.contains("\r\nProxy-Public-Address: \"[2001:db8::7]:41000\"\r\n"),
      "{response}"
    );
  }

  #[tokio::test]
  async fn upstreams_that_cannot_bind_answer_not_implemented_at_once() {
    for upstream in [
      None,
      Some("DIRECT"),
      Some("socks5://127.0.0.1:1080"),
      Some("socks4://127.0.0.1:1080"),
      Some("ss://aes-256-gcm:pw@127.0.0.1:8388"),
    ] {
      let port = worker_port(BindService::start(upstream), BlocklistMatcher::new()).await;
      let started = Instant::now();
      for request in [
        test_proxy::options_request(port),
        test_proxy::bind_request(port),
      ] {
        assert_eq!(
          test_proxy::ask(port, &request).await,
          NOT_IMPLEMENTED,
          "{upstream:?}"
        );
      }
      assert!(started.elapsed() < Duration::from_secs(1));
    }
  }

  #[tokio::test]
  async fn a_refusing_proxy_answers_not_implemented() {
    let proxy = BindProxy::start(Options {
      binds: false,
      ..Options::default()
    })
    .await;
    let port = relay_to(&proxy, HttpVersion::Http2, BlocklistMatcher::new()).await;
    let response = test_proxy::ask(port, &test_proxy::options_request(port)).await;
    assert_eq!(response, NOT_IMPLEMENTED);
  }

  #[tokio::test]
  async fn a_probe_still_running_after_its_time_answers_not_implemented() {
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream = BindUpstream::cleartext(silent.local_addr().unwrap().port(), HttpVersion::Http1);
    let service = BindService::probing(
      TargetService::new(None),
      BindClient::new(upstream),
      std::future::ready(STUN_TARGETS),
    );
    let port = worker_port(service, BlocklistMatcher::new()).await;
    let started = Instant::now();
    let response = test_proxy::ask(port, &test_proxy::options_request(port)).await;
    assert_eq!(response, NOT_IMPLEMENTED);
    let waited = started.elapsed();
    assert!(
      waited >= PROBE_WAIT && waited < Duration::from_secs(3),
      "{waited:?}"
    );
    drop(silent);
  }

  #[tokio::test]
  async fn other_requests_are_bad_requests_and_never_proxied() {
    let proxy = BindProxy::start(Options::default()).await;
    let port = relay_to(&proxy, HttpVersion::Http1, BlocklistMatcher::new()).await;
    for request in [
      "GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\n\r\n".to_string(),
      "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n".to_string(),
      test_proxy::options_request(port).replace("Connect-UDP-Bind: ?1\r\n", ""),
      test_proxy::bind_request(port).replace("Upgrade: connect-udp", "Upgrade: websocket"),
      format!(
        "OPTIONS / HTTP/1.1\r\nConnect-UDP-Bind: ?1\r\n{}\r\n\r\n",
        "x".repeat(20_000)
      ),
    ] {
      assert_eq!(test_proxy::ask(port, &request).await, BAD_REQUEST);
    }
  }

  async fn stun_round_trip(http: HttpVersion, dialect: Codepoints) {
    let proxy = BindProxy::start(codepoints(dialect)).await;
    let port = relay_to(&proxy, http, BlocklistMatcher::new()).await;
    let mut session = BrowserSession::open(port).await.unwrap();
    let public = session.public_addresses.clone();
    let v4 = session.stun("192.0.2.1:3478".parse().unwrap()).await;
    let v6 = session.stun("[2001:db8::1]:19302".parse().unwrap()).await;
    assert_eq!(public.len(), 2);
    assert_eq!(v4, Some(public[0]), "{http:?} {dialect:?}");
    assert_eq!(v6, Some(public[1]), "{http:?} {dialect:?}");
    let stats = proxy.stats();
    match http {
      HttpVersion::Http1 => assert!(stats.h1_binds >= 2),
      HttpVersion::Http2 => {
        assert!(stats.h2_binds >= 2);
        assert_eq!(
          stats.h2_connections, 1,
          "every session shares one h2 connection"
        );
      }
    }
  }

  #[tokio::test]
  async fn stun_goes_through_an_h1_session_in_draft16() {
    stun_round_trip(HttpVersion::Http1, Codepoints::Draft16).await;
  }

  #[tokio::test]
  async fn stun_goes_through_an_h1_session_in_draft04() {
    stun_round_trip(HttpVersion::Http1, Codepoints::Draft04).await;
  }

  #[tokio::test]
  async fn stun_goes_through_an_h2_session_in_draft16() {
    stun_round_trip(HttpVersion::Http2, Codepoints::Draft16).await;
  }

  #[tokio::test]
  async fn stun_goes_through_an_h2_session_in_draft04() {
    stun_round_trip(HttpVersion::Http2, Codepoints::Draft04).await;
  }

  #[tokio::test]
  async fn two_sessions_reach_each_other_through_the_public_addresses() {
    let proxy = BindProxy::start(Options::default()).await;
    let port = relay_to(&proxy, HttpVersion::Http2, BlocklistMatcher::new()).await;
    let mut a = BrowserSession::open(port).await.unwrap();
    let mut b = BrowserSession::open(port).await.unwrap();
    a.send(&browser_datagram(b.public_addresses[0], b"to b"))
      .await;
    assert_eq!(
      b.next_datagram().await,
      Some((a.public_addresses[0], b"to b".to_vec()))
    );
    b.send(&browser_datagram(a.public_addresses[1], b"to a"))
      .await;
    assert_eq!(
      a.next_datagram().await,
      Some((b.public_addresses[1], b"to a".to_vec()))
    );
    assert_eq!(proxy.stats().hairpins, 2);
  }

  #[tokio::test]
  async fn compressed_contexts_reach_the_browser_uncompressed() {
    for dialect in [Codepoints::Draft16, Codepoints::Draft04] {
      let proxy = BindProxy::start(Options {
        compress: true,
        ..codepoints(dialect)
      })
      .await;
      let port = relay_to(&proxy, HttpVersion::Http1, BlocklistMatcher::new()).await;
      let mut session = BrowserSession::open(port).await.unwrap();
      let stun = "198.51.100.20:3478".parse().unwrap();
      assert_eq!(session.stun(stun).await, Some(session.public_addresses[0]));
      let stats = proxy.stats();
      assert!(
        stats.compressed_replies >= 2,
        "probe and session: {stats:?}"
      );
      match dialect {
        Codepoints::Draft16 => assert!(stats.acks >= 2, "{stats:?}"),
        Codepoints::Draft04 => assert_eq!(stats.acks, 0),
      }
    }
  }

  #[tokio::test]
  async fn a_refused_bind_is_a_bad_gateway_with_no_other_way_out() {
    let proxy = BindProxy::start(Options::default()).await;
    let port = relay_to(&proxy, HttpVersion::Http1, BlocklistMatcher::new()).await;
    let options = test_proxy::ask(port, &test_proxy::options_request(port)).await;
    assert!(options.starts_with("HTTP/1.1 200 OK"));
    proxy.set_binds(false);
    let refused = BrowserSession::open(port).await.err();
    assert_eq!(refused.as_deref(), Some(BAD_GATEWAY));
    assert_eq!(proxy.stats().open_sessions, 0);
  }

  #[tokio::test]
  async fn blocked_and_local_destinations_never_reach_the_proxy() {
    let dir = tempfile::tempdir().unwrap();
    let list = dir.path().join("block.txt");
    std::fs::write(&list, "198.51.100.66\n2001:db8::66\n").unwrap();
    let blocklist = BlocklistMatcher::from_file(list.to_str().unwrap()).unwrap();
    let proxy = BindProxy::start(Options::default()).await;
    let port = relay_to(&proxy, HttpVersion::Http1, blocklist).await;
    let mut session = BrowserSession::open(port).await.unwrap();
    let dropped: Vec<SocketAddr> = [
      "198.51.100.66:3478",
      "[2001:db8::66]:3478",
      "127.0.0.1:3478",
      "10.1.2.3:3478",
      "172.16.0.1:3478",
      "192.168.1.1:3478",
      "169.254.1.1:3478",
      "100.64.0.1:3478",
      "224.0.0.1:3478",
      "0.0.0.0:3478",
      "[::1]:3478",
      "[fd00::1]:3478",
      "[fe80::1]:3478",
      "[ff02::1]:3478",
      "[::ffff:192.168.1.1]:3478",
    ]
    .iter()
    .map(|address| address.parse().unwrap())
    .collect();
    for target in &dropped {
      session
        .send(&browser_datagram(
          *target,
          &test_proxy::stun_request([1; 12]),
        ))
        .await;
    }
    let allowed: SocketAddr = "198.51.100.67:3478".parse().unwrap();
    assert_eq!(
      session.stun(allowed).await,
      Some(session.public_addresses[0])
    );
    let targets = proxy.stats().targets;
    for target in &dropped {
      assert!(!targets.contains(target), "{target} reached the proxy");
    }
    assert!(targets.contains(&allowed));
  }

  #[tokio::test]
  async fn the_browser_closing_its_socket_ends_the_upstream_session() {
    let proxy = BindProxy::start(Options::default()).await;
    let port = relay_to(&proxy, HttpVersion::Http2, BlocklistMatcher::new()).await;
    let session = BrowserSession::open(port).await.unwrap();
    assert_eq!(proxy.stats().open_sessions, 1);
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(3);
    while proxy.stats().open_sessions > 0 && Instant::now() < deadline {
      tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(proxy.stats().open_sessions, 0);
  }

  #[tokio::test]
  async fn a_new_h2_connection_replaces_one_the_proxy_closed() {
    let proxy = BindProxy::start(Options::default()).await;
    let port = relay_to(&proxy, HttpVersion::Http2, BlocklistMatcher::new()).await;
    let mut first = BrowserSession::open(port).await.unwrap();
    proxy.close_h2_connections();
    assert_eq!(
      first.next_capsule().await,
      None,
      "the session ends with its connection"
    );
    let mut second = BrowserSession::open(port).await.unwrap();
    let stun = "192.0.2.1:3478".parse().unwrap();
    assert_eq!(second.stun(stun).await, Some(second.public_addresses[0]));
    assert_eq!(proxy.stats().h2_connections, 2);
  }

  #[tokio::test]
  async fn socks5_is_still_served_on_the_same_port() {
    let proxy = BindProxy::start(Options::default()).await;
    let port = relay_to(&proxy, HttpVersion::Http1, BlocklistMatcher::new()).await;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(&[0x05, 0x01, 0x00]).await.unwrap();
    let mut selected = [0u8; 2];
    stream.read_exact(&mut selected).await.unwrap();
    assert_eq!(selected, [0x05, 0x00]);
  }

  fn translator() -> Translator {
    Translator::new(
      Dialect::Draft04,
      UdpRelayContext::new(BlocklistMatcher::new()),
    )
  }

  fn feed_browser(translator: &mut Translator, bytes: &[u8]) -> Output {
    let mut reader = CapsuleReader::default();
    reader.push(bytes);
    let mut out = Output::default();
    drain(&mut reader, |c| translator.browser_capsule(c, &mut out)).unwrap();
    out
  }

  #[test]
  fn the_browser_context_is_acked_at_once_and_registered_in_the_upstream_dialect() {
    let mut translator = translator();
    let out = feed_browser(&mut translator, &[0x11, 0x02, 0x02, 0x00]);
    assert_eq!(out.to_browser, vec![0x12, 0x01, 0x02]);
    assert_eq!(
      out.to_upstream,
      vec![0x9c, 0x0f, 0xe3, 0x23, 0x02, 0x02, 0x00]
    );
    assert!(!out.close);
  }

  #[test]
  fn any_other_browser_assign_is_closed() {
    let mut translator = translator();
    let out = feed_browser(&mut translator, &[0x11, 0x02, 0x04, 0x00]);
    assert_eq!(out.to_browser, vec![0x13, 0x01, 0x04]);
    assert!(out.to_upstream.is_empty());
    let compressed = [0x11, 0x08, 0x06, 0x04, 192, 0, 2, 1, 0x0d, 0x96];
    assert_eq!(
      feed_browser(&mut translator, &compressed).to_browser,
      vec![0x13, 0x01, 0x06]
    );
    feed_browser(&mut translator, &[0x11, 0x02, 0x02, 0x00]);
    assert_eq!(
      feed_browser(&mut translator, &[0x11, 0x02, 0x02, 0x00]).to_browser,
      vec![0x13, 0x01, 0x02],
      "context 2 registers once"
    );
    assert!(feed_browser(&mut translator, &[0x11, 0x01, 0x02]).close);
  }

  #[test]
  fn datagrams_go_upstream_unchanged_once_registered_and_within_size() {
    let mut translator = translator();
    let datagram = [
      0x00, 10, 0x02, 0x04, 0xc0, 0x00, 0x02, 0x01, 0x0d, 0x96, b'h', b'i',
    ];
    assert!(
      feed_browser(&mut translator, &datagram)
        .to_upstream
        .is_empty(),
      "nothing goes before context 2 is registered"
    );
    feed_browser(&mut translator, &[0x11, 0x02, 0x02, 0x00]);
    assert_eq!(
      feed_browser(&mut translator, &datagram).to_upstream,
      datagram
    );
    let target: SocketAddr = "192.0.2.1:3478".parse().unwrap();
    let largest = capsule::datagram(2, target, &[0; MAX_UDP_PAYLOAD]);
    assert_eq!(feed_browser(&mut translator, &largest).to_upstream, largest);
    let too_large = capsule::datagram(2, target, &[0; MAX_UDP_PAYLOAD + 1]);
    assert!(feed_browser(&mut translator, &too_large)
      .to_upstream
      .is_empty());
  }

  #[test]
  fn the_upstream_closing_context_2_closes_the_browser() {
    let mut translator = translator();
    feed_browser(&mut translator, &[0x11, 0x02, 0x02, 0x00]);
    let mut out = Output::default();
    translator.upstream_capsule(
      Capsule {
        kind: Dialect::Draft04.close(),
        body: vec![0x02],
      },
      &mut out,
    );
    assert!(out.close);
  }
}
