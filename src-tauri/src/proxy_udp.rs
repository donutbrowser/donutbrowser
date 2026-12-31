//! Whether a proxy can carry UDP, asked the way the browser would ask.
//!
//! This decides more than it looks like it does: WebRTC and HTTP/3 are UDP,
//! so a profile on a proxy without a working UDP relay either leaks them
//! around the proxy or loses them. The answer therefore has to be a fact, not
//! a guess. An accepted `UDP ASSOCIATE` or bound CONNECT-UDP session is not
//! one: many proxies accept it and then drop every datagram. So the probe
//! sends a STUN request through the relay, to an IPv4 and an IPv6 STUN
//! server, and only an answer counts. The STUN server sees the proxy's exit,
//! never this computer's address, and its answer is the address UDP leaves
//! the proxy from.
//!
//! A SOCKS5 proxy is asked with `UDP ASSOCIATE`, an HTTP proxy with a bound
//! CONNECT-UDP session. The worker runs the same CONNECT-UDP probe at start
//! and serves the browser from its answer.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::OnceLock;
use std::time::Duration;

use async_socks5::AddrKind;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;

use crate::browser::ProxySettings;
use crate::connect_udp::{
  assign_uncompressed, datagram, BindClient, BindError, BindSession, BindUpstream, CapsuleReader,
  Dialect, FromProxy, HttpVersion, UpstreamContexts, UNCOMPRESSED_CONTEXT,
};

/// How long the whole probe gets: the handshake, then the STUN round trips.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the relay gets to bring a STUN answer back.
pub(crate) const STUN_WAIT: Duration = Duration::from_secs(3);
/// The same for one bound CONNECT-UDP session, in one dialect.
const BIND_STUN_WAIT: Duration = Duration::from_millis(1500);
/// After one family answers through a bound session, how long the other
/// gets. Most proxies have one family, and the probe should not wait out
/// the full time for the one they lack.
const BIND_OTHER_FAMILY_WAIT: Duration = Duration::from_millis(300);
/// UDP loses packets: the requests go out again this often until an answer.
pub(crate) const STUN_RESEND: Duration = Duration::from_millis(700);
pub(crate) const STUN_NAME: &str = "stun.l.google.com";
pub(crate) const STUN_PORT: u16 = 19302;
/// Used when the resolver gives no address of that family, as one does for
/// AAAA on a computer without IPv6.
const STUN_V4_FALLBACK: SocketAddr =
  SocketAddr::new(IpAddr::V4(Ipv4Addr::new(74, 125, 250, 129)), 19302);
const STUN_V6_FALLBACK: SocketAddr = SocketAddr::new(
  IpAddr::V6(Ipv6Addr::new(0x2001, 0x4860, 0x4864, 5, 0x8000, 0, 0, 1)),
  19302,
);
const STUN_MAGIC: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
const STUN_BINDING_SUCCESS: [u8; 2] = [0x01, 0x01];
const STUN_MAPPED_ADDRESS: u16 = 0x0001;
const STUN_XOR_MAPPED_ADDRESS: u16 = 0x0020;

const SOCKS5: u8 = 0x05;
const AUTH_NONE: u8 = 0x00;
const AUTH_USERPASS: u8 = 0x02;
const AUTH_UNACCEPTABLE: u8 = 0xFF;
const CMD_UDP_ASSOCIATE: u8 = 0x03;
const ATYP_IPV4: u8 = 0x01;
const ATYP_DOMAIN: u8 = 0x03;
const ATYP_IPV6: u8 = 0x04;
const REP_SUCCEEDED: u8 = 0x00;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UdpSupport {
  /// A STUN server answered through the relay over IPv4.
  Yes,
  /// The relay carries UDP to IPv6 addresses only: HTTP/3 works on sites
  /// with IPv6, WebRTC mostly does not.
  Ipv6,
  /// The proxy cannot carry UDP: it refused the command, its protocol has no
  /// way to carry a datagram, or it accepted the association and no datagram
  /// came back.
  No,
  /// Not established. Never reported as `Yes`, and never as `No` either: an
  /// unreachable proxy has not proved anything.
  #[default]
  Unknown,
}

/// How the datagrams crossed the proxy when the STUN answer came back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UdpMethod {
  UdpAssociate,
  ConnectUdpBind { http: HttpVersion, dialect: Dialect },
}

/// What the probe found: the verdict, the address UDP leaves the proxy from
/// when a STUN server answered, and how the answer came.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UdpProbe {
  pub support: UdpSupport,
  pub exit_ip: Option<IpAddr>,
  pub method: Option<UdpMethod>,
}

impl UdpProbe {
  const fn without_exit(support: UdpSupport) -> Self {
    Self {
      support,
      exit_ip: None,
      method: None,
    }
  }
}

/// The verdict that follows from the protocol alone, before anything is
/// dialled. `None` means the protocol can carry UDP in principle and the
/// proxy itself has to be asked: SOCKS5 with `UDP ASSOCIATE`, HTTP with
/// bound CONNECT-UDP.
pub fn udp_verdict_for_type(proxy_type: &str) -> Option<UdpSupport> {
  match proxy_type.trim().to_ascii_lowercase().as_str() {
    "socks5" | "socks5h" | "http" | "https" | "httpstls" => None,
    // SOCKS4 and SOCKS4a define CONNECT and BIND only.
    "socks4" | "socks4a" => Some(UdpSupport::No),
    // Shadowsocks and VLESS can carry UDP, but whether this endpoint does is
    // not something a SOCKS handshake can answer.
    _ => Some(UdpSupport::Unknown),
  }
}

/// Map a SOCKS5 reply code onto a verdict.
///
/// Only an accepted association counts as `Yes`. Every other reply is a
/// refusal the proxy stated in answer to the exact request, which is a real
/// `No`. That deliberately includes codes RFC 1928 never defined: a residential
/// gateway tested here answers `UDP ASSOCIATE` with `0xFF`, and calling that
/// "unknown" would leave the column blank for the proxies it matters most for.
///
/// `Unknown` belongs to the cases where the proxy was never actually asked —
/// unreachable, timed out, refused the authentication, or answered something
/// that is not a SOCKS5 reply — and those are decided by the caller before a
/// reply code ever gets here.
pub fn udp_verdict_from_socks_reply(reply: u8) -> UdpSupport {
  if reply == REP_SUCCEEDED {
    UdpSupport::Yes
  } else {
    UdpSupport::No
  }
}

/// Ask a proxy whether it carries UDP.
///
/// The probe dials the proxy exactly as a launch would: the same host, the
/// same port, the same credentials. It asks for an association, then sends
/// STUN requests through it while the control connection stays open.
pub async fn probe_udp_support(settings: &ProxySettings) -> UdpProbe {
  if let Some(verdict) = udp_verdict_for_type(&settings.proxy_type) {
    return UdpProbe::without_exit(verdict);
  }
  if let Some(upstream) = BindUpstream::from_settings(settings) {
    let client = BindClient::new(upstream);
    return probe_connect_udp_bind(&client, stun_targets().await)
      .await
      .udp;
  }

  match tokio::time::timeout(PROBE_TIMEOUT, socks5_udp_associate(settings)).await {
    Ok(Ok(probe)) => probe,
    Ok(Err(e)) => {
      log::debug!(
        "UDP probe inconclusive host={} port={} err=\"{e}\"",
        settings.host,
        settings.port
      );
      UdpProbe::without_exit(UdpSupport::Unknown)
    }
    Err(_) => {
      log::debug!(
        "UDP probe timed out host={} port={}",
        settings.host,
        settings.port
      );
      UdpProbe::without_exit(UdpSupport::Unknown)
    }
  }
}

async fn socks5_udp_associate(settings: &ProxySettings) -> std::io::Result<UdpProbe> {
  let host = crate::proxy_storage::bare_host(&settings.host);
  let stream = tokio::net::TcpStream::connect((host, settings.port)).await?;
  let credentials = settings
    .username
    .as_deref()
    .filter(|user| !user.is_empty())
    .map(|user| (user, settings.password.as_deref().unwrap_or_default()));

  match associate(stream, credentials).await? {
    Association::Granted { control, relay } => {
      // The association lives as long as this connection: `control` stays
      // open until the STUN answers are in.
      let probe = relay_stun(relay).await;
      drop(control);
      Ok(probe)
    }
    Association::Refused => Ok(UdpProbe::without_exit(UdpSupport::No)),
    Association::Unknown => Ok(UdpProbe::without_exit(UdpSupport::Unknown)),
  }
}

/// How a SOCKS5 proxy answered `UDP ASSOCIATE`.
pub(crate) enum Association {
  /// Datagrams go to `relay` for as long as `control` stays open.
  Granted {
    control: tokio::net::TcpStream,
    relay: SocketAddr,
  },
  Refused,
  /// The proxy never got as far as the command: it wants other credentials,
  /// or it does not speak SOCKS5.
  Unknown,
}

/// Asks the SOCKS5 proxy at the other end of `stream` for an association.
pub(crate) async fn associate(
  mut stream: tokio::net::TcpStream,
  credentials: Option<(&str, &str)>,
) -> std::io::Result<Association> {
  let unknown = Ok(Association::Unknown);
  let greeting: Vec<u8> = match credentials {
    Some(_) => vec![SOCKS5, 2, AUTH_NONE, AUTH_USERPASS],
    None => vec![SOCKS5, 1, AUTH_NONE],
  };
  stream.write_all(&greeting).await?;

  let mut selection = [0u8; 2];
  stream.read_exact(&mut selection).await?;
  if selection[0] != SOCKS5 {
    return unknown;
  }
  match selection[1] {
    AUTH_NONE => {}
    AUTH_USERPASS => {
      let Some((user, password)) = credentials else {
        return unknown;
      };
      if !authenticate(&mut stream, user, password).await? {
        return unknown;
      }
    }
    AUTH_UNACCEPTABLE => return unknown,
    _ => return unknown,
  }

  // An all-zero address is what a client sends when it does not yet know the
  // address it will send datagrams from.
  stream
    .write_all(&[SOCKS5, CMD_UDP_ASSOCIATE, 0x00, ATYP_IPV4, 0, 0, 0, 0, 0, 0])
    .await?;

  // Only the version and the reply code are read up front. RFC 1928 says a
  // reply carries a bound address as well, but a refusing server does not
  // always send one: the residential gateway this was tested against answers
  // `05 FF` and closes. Demanding the full four-byte header there turns a
  // stated refusal into a read error, and the verdict into "unknown".
  let mut head = [0u8; 2];
  stream.read_exact(&mut head).await?;
  if head[0] != SOCKS5 {
    return unknown;
  }
  if udp_verdict_from_socks_reply(head[1]) == UdpSupport::No {
    return Ok(Association::Refused);
  }

  let mut tail = [0u8; 2];
  stream.read_exact(&mut tail).await?;
  let Some(mut relay) = read_bound_address(&mut stream, tail[1]).await? else {
    return unknown;
  };
  // An unspecified address means "the address you reached me at".
  if relay.ip().is_unspecified() {
    relay.set_ip(stream.peer_addr()?.ip());
  }
  Ok(Association::Granted {
    control: stream,
    relay,
  })
}

/// Sends a STUN binding request through the relay to an IPv4 and an IPv6
/// STUN server, again every `STUN_RESEND`, and waits up to `STUN_WAIT` for
/// the IPv4 answer.
async fn relay_stun(relay: SocketAddr) -> UdpProbe {
  let [v4_target, v6_target] = stun_targets().await;
  let local: SocketAddr = if relay.is_ipv4() {
    (Ipv4Addr::UNSPECIFIED, 0).into()
  } else {
    (Ipv6Addr::UNSPECIFIED, 0).into()
  };
  let socket = match tokio::net::UdpSocket::bind(local).await {
    Ok(socket) => socket,
    Err(e) => {
      log::debug!("UDP probe has no local socket err=\"{e}\"");
      return UdpProbe::without_exit(UdpSupport::Unknown);
    }
  };
  // Connected, so datagrams from anywhere but the relay never arrive here.
  if let Err(e) = socket.connect(relay).await {
    log::debug!("UDP probe cannot reach relay={relay} err=\"{e}\"");
    return UdpProbe::without_exit(UdpSupport::Unknown);
  }

  let v4_id = transaction_id();
  let v6_id = transaction_id();
  let requests = [
    socks_udp_datagram(&AddrKind::Ip(v4_target), &stun_binding_request(&v4_id)),
    socks_udp_datagram(&AddrKind::Ip(v6_target), &stun_binding_request(&v6_id)),
  ];
  let deadline = Instant::now() + STUN_WAIT;
  let mut next_send = Instant::now();
  let mut v6_exit = None;
  let mut buffer = [0u8; 1500];
  while Instant::now() < deadline {
    if Instant::now() >= next_send {
      for request in &requests {
        let _ = socket.send(request).await;
      }
      next_send += STUN_RESEND;
    }
    let wake = next_send.min(deadline);
    match tokio::time::timeout_at(wake, socket.recv(&mut buffer)).await {
      Ok(Ok(len)) => {
        let answer = relayed_payload(&buffer[..len]).and_then(stun_mapped_address);
        match answer {
          Some((id, ip)) if id == v4_id => {
            return UdpProbe {
              support: UdpSupport::Yes,
              exit_ip: Some(ip),
              method: Some(UdpMethod::UdpAssociate),
            };
          }
          Some((id, ip)) if id == v6_id => v6_exit = Some(ip),
          _ => {}
        }
      }
      // A connected socket reports an ICMP "unreachable" from the relay as
      // an error at once: wait rather than spin.
      Ok(Err(_)) => tokio::time::sleep_until(wake).await,
      Err(_) => {}
    }
  }
  match v6_exit {
    Some(ip) => UdpProbe {
      support: UdpSupport::Ipv6,
      exit_ip: Some(ip),
      method: Some(UdpMethod::UdpAssociate),
    },
    None => UdpProbe::without_exit(UdpSupport::No),
  }
}

/// What the bound CONNECT-UDP probe found.
pub(crate) struct BindProbe {
  pub(crate) udp: UdpProbe,
  /// The probe session's public addresses, of the families a STUN answer
  /// came back from.
  pub(crate) public_addresses: Vec<SocketAddr>,
}

impl BindProbe {
  fn without_exit(support: UdpSupport) -> Self {
    Self {
      udp: UdpProbe::without_exit(support),
      public_addresses: Vec::new(),
    }
  }
}

/// Ask an HTTP proxy for a bound CONNECT-UDP session and send STUN through
/// it: draft-16 codepoints first, then draft-04 on a new session. A proxy
/// that refuses the bind is `No`; one that cannot be reached, or wants other
/// credentials, is `Unknown`.
pub(crate) async fn probe_connect_udp_bind(
  client: &BindClient,
  targets: [SocketAddr; 2],
) -> BindProbe {
  match tokio::time::timeout(PROBE_TIMEOUT, bind_in_each_dialect(client, targets)).await {
    Ok(probe) => probe,
    Err(_) => {
      log::debug!("CONNECT-UDP probe timed out");
      BindProbe::without_exit(UdpSupport::Unknown)
    }
  }
}

async fn bind_in_each_dialect(client: &BindClient, targets: [SocketAddr; 2]) -> BindProbe {
  for dialect in [Dialect::Draft16, Dialect::Draft04] {
    let mut session = match client.open().await {
      Ok(session) => session,
      Err(e) => {
        log::debug!(
          "CONNECT-UDP probe bind failed dialect={} err=\"{e}\"",
          dialect.label()
        );
        return BindProbe::without_exit(match e {
          BindError::Refused(_) => UdpSupport::No,
          BindError::AuthRequired | BindError::Unreachable(_) => UdpSupport::Unknown,
        });
      }
    };
    let answers = stun_through_bind(&mut session, dialect, targets).await;
    let http = session.http;
    let public_addresses = std::mem::take(&mut session.public_addresses);
    session.close().await;
    let method = Some(UdpMethod::ConnectUdpBind { http, dialect });
    let udp = match answers {
      StunAnswers { v4: Some(ip), .. } => UdpProbe {
        support: UdpSupport::Yes,
        exit_ip: Some(ip),
        method,
      },
      StunAnswers { v6: Some(ip), .. } => UdpProbe {
        support: UdpSupport::Ipv6,
        exit_ip: Some(ip),
        method,
      },
      _ => continue,
    };
    return BindProbe {
      udp,
      public_addresses: public_addresses
        .into_iter()
        .filter(|address| answers.proves(address))
        .collect(),
    };
  }
  BindProbe::without_exit(UdpSupport::No)
}

/// The mapped addresses STUN answered with, per family.
#[derive(Debug, Default, Clone, Copy)]
struct StunAnswers {
  v4: Option<IpAddr>,
  v6: Option<IpAddr>,
}

impl StunAnswers {
  fn proves(&self, address: &SocketAddr) -> bool {
    if address.is_ipv4() {
      self.v4.is_some()
    } else {
      self.v6.is_some()
    }
  }
}

/// Registers the uncompressed context, then sends a STUN request to each
/// server again every `STUN_RESEND` until both answer or the time is up.
async fn stun_through_bind(
  session: &mut BindSession,
  dialect: Dialect,
  [v4_target, v6_target]: [SocketAddr; 2],
) -> StunAnswers {
  let mut answers = StunAnswers::default();
  if session
    .send(&assign_uncompressed(dialect, UNCOMPRESSED_CONTEXT))
    .await
    .is_err()
  {
    return answers;
  }
  let v4_id = transaction_id();
  let v6_id = transaction_id();
  let mut requests = datagram(
    UNCOMPRESSED_CONTEXT,
    v4_target,
    &stun_binding_request(&v4_id),
  );
  requests.extend(datagram(
    UNCOMPRESSED_CONTEXT,
    v6_target,
    &stun_binding_request(&v6_id),
  ));
  let mut reader = CapsuleReader::default();
  let mut contexts = UpstreamContexts::new(dialect);
  let mut owed = Vec::new();
  let mut deadline = Instant::now() + BIND_STUN_WAIT;
  let mut next_send = Instant::now();
  while Instant::now() < deadline && (answers.v4.is_none() || answers.v6.is_none()) {
    if Instant::now() >= next_send {
      if session.send(&requests).await.is_err() {
        break;
      }
      next_send += STUN_RESEND;
    }
    match tokio::time::timeout_at(next_send.min(deadline), session.recv()).await {
      Ok(Ok(Some(bytes))) => reader.push(&bytes),
      Ok(Ok(None) | Err(_)) => break,
      Err(_) => continue,
    }
    let answered_before = answers.v4.is_some() || answers.v6.is_some();
    while let Ok(Some(capsule)) = reader.next() {
      let FromProxy::Datagram { payload, .. } = contexts.read(&capsule, &mut owed) else {
        continue;
      };
      match stun_mapped_address(payload) {
        Some((id, ip)) if id == v4_id => answers.v4 = Some(ip),
        Some((id, ip)) if id == v6_id => answers.v6 = Some(ip),
        _ => {}
      }
    }
    if !owed.is_empty() && session.send(&std::mem::take(&mut owed)).await.is_err() {
      break;
    }
    if !answered_before && (answers.v4.is_some() || answers.v6.is_some()) {
      deadline = deadline.min(Instant::now() + BIND_OTHER_FAMILY_WAIT);
    }
  }
  answers
}

/// One IPv4 and one IPv6 STUN server. Resolved once: a check of a hundred
/// proxies asks the resolver once.
pub(crate) async fn stun_targets() -> [SocketAddr; 2] {
  static RESOLVED: OnceLock<[SocketAddr; 2]> = OnceLock::new();
  if let Some(targets) = RESOLVED.get() {
    return *targets;
  }
  let found: Vec<SocketAddr> = tokio::time::timeout(
    Duration::from_secs(2),
    tokio::net::lookup_host((STUN_NAME, STUN_PORT)),
  )
  .await
  .ok()
  .and_then(Result::ok)
  .map(Iterator::collect)
  .unwrap_or_default();
  let v4 = found.iter().find(|a| a.is_ipv4()).copied();
  let v6 = found
    .iter()
    .find(|a| matches!(a.ip(), IpAddr::V6(ip) if ip.to_ipv4_mapped().is_none()))
    .copied();
  let targets = [
    v4.unwrap_or(STUN_V4_FALLBACK),
    v6.unwrap_or(STUN_V6_FALLBACK),
  ];
  if v4.is_some() {
    let _ = RESOLVED.set(targets);
  }
  targets
}

pub(crate) fn transaction_id() -> [u8; 12] {
  let mut id = [0u8; 12];
  id.copy_from_slice(&uuid::Uuid::new_v4().as_bytes()[..12]);
  id
}

pub(crate) fn stun_binding_request(id: &[u8; 12]) -> [u8; 20] {
  let mut request = [0u8; 20];
  request[1] = 0x01;
  request[4..8].copy_from_slice(&STUN_MAGIC);
  request[8..].copy_from_slice(id);
  request
}

/// A datagram for the relay: the RFC 1928 UDP header, then the payload.
pub(crate) fn socks_udp_datagram(target: &AddrKind, payload: &[u8]) -> Vec<u8> {
  let mut datagram = vec![0, 0, 0];
  let port = match target {
    AddrKind::Ip(address) => {
      match address.ip() {
        IpAddr::V4(ip) => {
          datagram.push(ATYP_IPV4);
          datagram.extend_from_slice(&ip.octets());
        }
        IpAddr::V6(ip) => {
          datagram.push(ATYP_IPV6);
          datagram.extend_from_slice(&ip.octets());
        }
      }
      address.port()
    }
    // A name longer than its one length byte allows is no DNS name.
    AddrKind::Domain(name, port) => {
      let name = &name.as_bytes()[..name.len().min(255)];
      datagram.push(ATYP_DOMAIN);
      datagram.push(name.len() as u8);
      datagram.extend_from_slice(name);
      *port
    }
  };
  datagram.extend_from_slice(&port.to_be_bytes());
  datagram.extend_from_slice(payload);
  datagram
}

/// The payload of a datagram the relay sent back. Fragments are dropped, as
/// RFC 1928 allows.
pub(crate) fn relayed_payload(datagram: &[u8]) -> Option<&[u8]> {
  if datagram.len() < 4 || datagram[2] != 0 {
    return None;
  }
  let address_len = match datagram[3] {
    ATYP_IPV4 => 4,
    ATYP_IPV6 => 16,
    ATYP_DOMAIN => 1 + *datagram.get(4)? as usize,
    _ => return None,
  };
  datagram.get(4 + address_len + 2..)
}

/// The transaction id and mapped address of a STUN binding success.
pub(crate) fn stun_mapped_address(message: &[u8]) -> Option<([u8; 12], IpAddr)> {
  if message.len() < 20 || message[..2] != STUN_BINDING_SUCCESS || message[4..8] != STUN_MAGIC {
    return None;
  }
  let id: [u8; 12] = message[8..20].try_into().ok()?;
  let length = u16::from_be_bytes([message[2], message[3]]) as usize;
  let attributes = message.get(20..20 + length)?;
  let mut plain = None;
  let mut at = 0;
  while at + 4 <= attributes.len() {
    let kind = u16::from_be_bytes([attributes[at], attributes[at + 1]]);
    let len = u16::from_be_bytes([attributes[at + 2], attributes[at + 3]]) as usize;
    let value = attributes.get(at + 4..at + 4 + len)?;
    match kind {
      STUN_XOR_MAPPED_ADDRESS => return stun_address(value, Some(&id)).map(|ip| (id, ip)),
      STUN_MAPPED_ADDRESS => plain = stun_address(value, None),
      _ => {}
    }
    at += 4 + len.div_ceil(4) * 4;
  }
  plain.map(|ip| (id, ip))
}

/// A (XOR-)MAPPED-ADDRESS value: reserved byte, family, port, address. The
/// XOR form masks the address with the magic cookie and the transaction id.
fn stun_address(value: &[u8], xor_id: Option<&[u8; 12]>) -> Option<IpAddr> {
  let mut mask = [0u8; 16];
  if let Some(id) = xor_id {
    mask[..4].copy_from_slice(&STUN_MAGIC);
    mask[4..].copy_from_slice(id);
  }
  let unmask = |bytes: &[u8]| -> Vec<u8> {
    bytes
      .iter()
      .zip(mask.iter())
      .map(|(byte, key)| byte ^ key)
      .collect()
  };
  match *value.get(1)? {
    0x01 => {
      let octets: [u8; 4] = unmask(value.get(4..8)?).try_into().ok()?;
      Some(IpAddr::V4(Ipv4Addr::from(octets)))
    }
    0x02 => {
      let octets: [u8; 16] = unmask(value.get(4..20)?).try_into().ok()?;
      Some(IpAddr::V6(Ipv6Addr::from(octets)))
    }
    _ => None,
  }
}

async fn authenticate(
  stream: &mut tokio::net::TcpStream,
  user: &str,
  password: &str,
) -> std::io::Result<bool> {
  if user.len() > 255 || password.len() > 255 {
    return Ok(false);
  }
  let mut request = Vec::with_capacity(3 + user.len() + password.len());
  request.push(0x01);
  request.push(user.len() as u8);
  request.extend_from_slice(user.as_bytes());
  request.push(password.len() as u8);
  request.extend_from_slice(password.as_bytes());
  stream.write_all(&request).await?;

  let mut reply = [0u8; 2];
  stream.read_exact(&mut reply).await?;
  Ok(reply[1] == 0x00)
}

/// The relay address an accepted association names.
async fn read_bound_address(
  stream: &mut tokio::net::TcpStream,
  address_type: u8,
) -> std::io::Result<Option<SocketAddr>> {
  let ip = match address_type {
    ATYP_IPV4 => {
      let mut octets = [0u8; 4];
      stream.read_exact(&mut octets).await?;
      IpAddr::V4(Ipv4Addr::from(octets))
    }
    ATYP_IPV6 => {
      let mut octets = [0u8; 16];
      stream.read_exact(&mut octets).await?;
      IpAddr::V6(Ipv6Addr::from(octets))
    }
    ATYP_DOMAIN => {
      let mut len = [0u8; 1];
      stream.read_exact(&mut len).await?;
      let mut name = vec![0u8; len[0] as usize];
      stream.read_exact(&mut name).await?;
      let mut port = [0u8; 2];
      stream.read_exact(&mut port).await?;
      let name = String::from_utf8_lossy(&name).to_string();
      return Ok(
        tokio::net::lookup_host((name.as_str(), u16::from_be_bytes(port)))
          .await?
          .next(),
      );
    }
    _ => return Ok(None),
  };
  let mut port = [0u8; 2];
  stream.read_exact(&mut port).await?;
  Ok(Some(SocketAddr::new(ip, u16::from_be_bytes(port))))
}

#[cfg(test)]
mod tests {
  use super::*;

  /// RFC 1928's "command not supported". Production no longer needs to name
  /// it — every non-zero reply is a refusal — but a test server has to send
  /// something a real proxy would send.
  const REP_CMD_NOT_SUPPORTED: u8 = 0x07;

  #[test]
  fn a_socks4_proxy_is_answered_without_ever_being_dialled() {
    for proxy_type in ["socks4", "SOCKS4", "socks4a"] {
      assert_eq!(
        udp_verdict_for_type(proxy_type),
        Some(UdpSupport::No),
        "{proxy_type}"
      );
    }
  }

  #[test]
  fn socks5_and_http_proxies_get_probed() {
    for proxy_type in [
      "socks5", "SOCKS5", "socks5h", "http", "HTTP", "https", "httpstls",
    ] {
      assert_eq!(udp_verdict_for_type(proxy_type), None, "{proxy_type}");
    }
  }

  #[test]
  fn a_protocol_no_socks_handshake_can_answer_stays_unknown() {
    for proxy_type in ["ss", "vless", "", "something-new"] {
      assert_eq!(
        udp_verdict_for_type(proxy_type),
        Some(UdpSupport::Unknown),
        "{proxy_type}"
      );
    }
  }

  #[test]
  fn only_an_accepted_association_counts_as_yes() {
    assert_eq!(udp_verdict_from_socks_reply(0x00), UdpSupport::Yes);
    // Every stated refusal is a refusal, including 0xFF, which is not in
    // RFC 1928 but is what a real residential gateway answers.
    for refused in [0x01u8, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0xFF] {
      assert_eq!(
        udp_verdict_from_socks_reply(refused),
        UdpSupport::No,
        "reply {refused:#04x}"
      );
    }
  }

  #[test]
  fn the_default_verdict_is_unknown_so_an_old_receipt_never_claims_support() {
    assert_eq!(UdpSupport::default(), UdpSupport::Unknown);
    assert_eq!(serde_json::to_string(&UdpSupport::Yes).unwrap(), "\"yes\"");
    assert_eq!(
      serde_json::to_string(&UdpSupport::Ipv6).unwrap(),
      "\"ipv6\""
    );
    assert_eq!(
      serde_json::from_str::<UdpSupport>("\"unknown\"").unwrap(),
      UdpSupport::Unknown
    );
  }

  #[tokio::test]
  async fn a_proxy_that_cannot_be_reached_reports_unknown_not_no() {
    let settings = ProxySettings {
      proxy_type: "socks5".to_string(),
      // Discard port on loopback: nothing is listening, so the dial fails.
      host: "127.0.0.1".to_string(),
      port: 9,
      username: None,
      password: None,
      vless_uri: None,
      via: None,
    };
    assert_eq!(
      probe_udp_support(&settings).await.support,
      UdpSupport::Unknown
    );
  }

  /// How a mock relay treats the STUN requests it gets.
  #[derive(Clone, Copy, PartialEq)]
  enum Relay {
    Both,
    Ipv6Only,
    Silent,
  }

  const EXIT_V4: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 7);
  const EXIT_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 7);

  /// A STUN binding success that maps to `exit`, port 5000.
  fn stun_success(id: &[u8; 12], exit: IpAddr) -> Vec<u8> {
    let mut mask = STUN_MAGIC.to_vec();
    mask.extend_from_slice(id);
    let (family, octets) = match exit {
      IpAddr::V4(ip) => (0x01, ip.octets().to_vec()),
      IpAddr::V6(ip) => (0x02, ip.octets().to_vec()),
    };
    let mut value = vec![0, family];
    value.extend_from_slice(&(5000u16 ^ 0x2112).to_be_bytes());
    value.extend(octets.iter().zip(&mask).map(|(byte, key)| byte ^ key));
    let mut message = STUN_BINDING_SUCCESS.to_vec();
    message.extend_from_slice(&((4 + value.len()) as u16).to_be_bytes());
    message.extend_from_slice(&STUN_MAGIC);
    message.extend_from_slice(id);
    message.extend_from_slice(&STUN_XOR_MAPPED_ADDRESS.to_be_bytes());
    message.extend_from_slice(&(value.len() as u16).to_be_bytes());
    message.extend(value);
    message
  }

  /// A SOCKS5 server on loopback that accepts the association and names an
  /// unspecified relay address, as many do. Its relay answers STUN as
  /// `relay` says, from the exits above.
  async fn socks5_with_relay(relay: Relay) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let [high, low] = udp.local_addr().unwrap().port().to_be_bytes();
    tokio::spawn(async move {
      let (mut stream, _) = listener.accept().await.unwrap();
      let mut greeting = [0u8; 3];
      stream.read_exact(&mut greeting).await.unwrap();
      stream.write_all(&[SOCKS5, AUTH_NONE]).await.unwrap();
      let mut request = [0u8; 10];
      stream.read_exact(&mut request).await.unwrap();
      assert_eq!(request[1], CMD_UDP_ASSOCIATE);
      stream
        .write_all(&[SOCKS5, REP_SUCCEEDED, 0, ATYP_IPV4, 0, 0, 0, 0, high, low])
        .await
        .unwrap();
      let (mut control, mut datagram) = ([0u8; 64], [0u8; 1500]);
      loop {
        tokio::select! {
          read = stream.read(&mut control) => {
            if matches!(read, Ok(0) | Err(_)) {
              return;
            }
          }
          got = udp.recv_from(&mut datagram) => {
            let (len, from) = got.unwrap();
            let v6 = datagram[3] == ATYP_IPV6;
            let answers = match relay {
              Relay::Both => true,
              Relay::Ipv6Only => v6,
              Relay::Silent => false,
            };
            if !answers {
              continue;
            }
            let header = 4 + if v6 { 16 } else { 4 } + 2;
            assert!(len >= header + 20, "a STUN request follows the header");
            let id: [u8; 12] = datagram[header + 8..header + 20].try_into().unwrap();
            let exit = if v6 { IpAddr::V6(EXIT_V6) } else { IpAddr::V4(EXIT_V4) };
            let mut reply = datagram[..header].to_vec();
            reply.extend(stun_success(&id, exit));
            udp.send_to(&reply, from).await.unwrap();
          }
        }
      }
    });
    port
  }

  fn loopback_socks5(port: u16) -> ProxySettings {
    ProxySettings {
      proxy_type: "socks5".to_string(),
      host: "127.0.0.1".to_string(),
      port,
      username: None,
      password: None,
      vless_uri: None,
      via: None,
    }
  }

  #[tokio::test]
  async fn a_relay_that_brings_a_stun_answer_back_reports_yes_and_the_udp_exit() {
    let port = socks5_with_relay(Relay::Both).await;
    let probe = probe_udp_support(&loopback_socks5(port)).await;
    assert_eq!(probe.support, UdpSupport::Yes);
    assert_eq!(probe.exit_ip, Some(IpAddr::V4(EXIT_V4)));
  }

  #[tokio::test]
  async fn a_relay_that_reaches_only_ipv6_reports_ipv6() {
    let port = socks5_with_relay(Relay::Ipv6Only).await;
    let probe = probe_udp_support(&loopback_socks5(port)).await;
    assert_eq!(probe.support, UdpSupport::Ipv6);
    assert_eq!(probe.exit_ip, Some(IpAddr::V6(EXIT_V6)));
  }

  /// The case an accepted association alone called "yes": the proxy says it
  /// relays UDP and drops every datagram.
  #[tokio::test]
  async fn an_association_whose_relay_drops_every_datagram_reports_no() {
    let port = socks5_with_relay(Relay::Silent).await;
    let probe = probe_udp_support(&loopback_socks5(port)).await;
    assert_eq!(probe.support, UdpSupport::No);
    assert_eq!(probe.exit_ip, None);
  }

  #[test]
  fn a_stun_answer_gives_its_mapped_address_and_nothing_else_does() {
    let id = [7u8; 12];
    let answer = stun_success(&id, IpAddr::V6(EXIT_V6));
    assert_eq!(
      stun_mapped_address(&answer),
      Some((id, IpAddr::V6(EXIT_V6)))
    );
    let mut request = answer.clone();
    request[..2].copy_from_slice(&[0x00, 0x01]);
    assert_eq!(stun_mapped_address(&request), None);
    let datagram = socks_udp_datagram(&AddrKind::Ip(STUN_V4_FALLBACK), &answer);
    assert_eq!(relayed_payload(&datagram), Some(answer.as_slice()));
  }

  /// A refusal that arrives as two bytes and a closed socket, which is what a
  /// real residential gateway sends. Reading a full reply header here would
  /// hit end-of-file and report "unknown" for a proxy that plainly said no.
  #[tokio::test]
  async fn a_truncated_refusal_is_still_a_refusal() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
      let (mut stream, _) = listener.accept().await.unwrap();
      let mut greeting = [0u8; 3];
      stream.read_exact(&mut greeting).await.unwrap();
      stream.write_all(&[SOCKS5, AUTH_NONE]).await.unwrap();
      let mut request = [0u8; 10];
      stream.read_exact(&mut request).await.unwrap();
      stream.write_all(&[SOCKS5, 0xFF]).await.unwrap();
    });

    let settings = ProxySettings {
      proxy_type: "socks5".to_string(),
      host: "127.0.0.1".to_string(),
      port,
      username: None,
      password: None,
      vless_uri: None,
      via: None,
    };
    assert_eq!(probe_udp_support(&settings).await.support, UdpSupport::No);
  }

  /// A server that will not accept the offered authentication never got asked
  /// about UDP, so the answer is "unknown", not "no".
  #[tokio::test]
  async fn a_refused_handshake_reports_unknown() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
      let (mut stream, _) = listener.accept().await.unwrap();
      let mut greeting = [0u8; 3];
      stream.read_exact(&mut greeting).await.unwrap();
      stream
        .write_all(&[SOCKS5, AUTH_UNACCEPTABLE])
        .await
        .unwrap();
    });

    let settings = ProxySettings {
      proxy_type: "socks5".to_string(),
      host: "127.0.0.1".to_string(),
      port,
      username: None,
      password: None,
      vless_uri: None,
      via: None,
    };
    assert_eq!(
      probe_udp_support(&settings).await.support,
      UdpSupport::Unknown
    );
  }

  mod connect_udp_bind {
    use super::*;
    use crate::connect_udp::test_proxy::{BindProxy, Codepoints, Options};

    const STUN_TARGETS: [SocketAddr; 2] = [
      SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)), 3478),
      SocketAddr::new(
        IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0x3478)),
        3478,
      ),
    ];

    fn client(proxy: &BindProxy, http: HttpVersion) -> BindClient {
      let port = match http {
        HttpVersion::Http1 => proxy.h1_port,
        HttpVersion::Http2 => proxy.h2_port,
      };
      BindClient::new(BindUpstream::cleartext(port, http))
    }

    #[tokio::test]
    async fn a_bind_that_brings_stun_back_reports_how_in_both_dialects_and_versions() {
      for http in [HttpVersion::Http1, HttpVersion::Http2] {
        for (codepoints, dialect) in [
          (Codepoints::Draft16, Dialect::Draft16),
          (Codepoints::Draft04, Dialect::Draft04),
        ] {
          let proxy = BindProxy::start(Options {
            codepoints,
            ..Options::default()
          })
          .await;
          let probe = probe_connect_udp_bind(&client(&proxy, http), STUN_TARGETS).await;
          assert_eq!(
            probe.udp,
            UdpProbe {
              support: UdpSupport::Yes,
              exit_ip: Some("203.0.113.7".parse().unwrap()),
              method: Some(UdpMethod::ConnectUdpBind { http, dialect }),
            },
            "{http:?} {dialect:?}"
          );
          assert_eq!(probe.public_addresses.len(), 2);
        }
      }
    }

    #[tokio::test]
    async fn a_bind_that_reaches_only_ipv6_reports_ipv6_and_its_address_only() {
      let proxy = BindProxy::start(Options {
        public_ips: vec!["2001:db8::7".parse().unwrap()],
        ..Options::default()
      })
      .await;
      let probe = probe_connect_udp_bind(&client(&proxy, HttpVersion::Http2), STUN_TARGETS).await;
      assert_eq!(probe.udp.support, UdpSupport::Ipv6);
      assert_eq!(probe.udp.exit_ip, Some("2001:db8::7".parse().unwrap()));
      assert_eq!(
        probe.public_addresses,
        vec!["[2001:db8::7]:41000".parse::<SocketAddr>().unwrap()]
      );
    }

    #[tokio::test]
    async fn a_refused_bind_reports_no() {
      let proxy = BindProxy::start(Options {
        binds: false,
        ..Options::default()
      })
      .await;
      for http in [HttpVersion::Http1, HttpVersion::Http2] {
        let probe = probe_connect_udp_bind(&client(&proxy, http), STUN_TARGETS).await;
        assert_eq!(
          probe.udp,
          UdpProbe::without_exit(UdpSupport::No),
          "{http:?}"
        );
      }
    }

    #[tokio::test]
    async fn a_proxy_that_hangs_up_on_the_bind_reports_no() {
      let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
      let port = listener.local_addr().unwrap().port();
      tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = [0u8; 512];
        let _ = stream.read(&mut request).await;
      });
      let upstream = BindUpstream::from_url(&format!("http://127.0.0.1:{port}")).unwrap();
      let probe = probe_connect_udp_bind(&BindClient::new(upstream), STUN_TARGETS).await;
      assert_eq!(probe.udp, UdpProbe::without_exit(UdpSupport::No));
    }

    #[tokio::test]
    async fn an_accepted_bind_that_never_answers_reports_no_after_both_dialects() {
      let proxy = BindProxy::start(Options::default()).await;
      let silent = [
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)), 9),
        SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 9),
      ];
      let probe = probe_connect_udp_bind(&client(&proxy, HttpVersion::Http1), silent).await;
      assert_eq!(probe.udp, UdpProbe::without_exit(UdpSupport::No));
      assert_eq!(proxy.stats().h1_binds, 2, "one session per dialect");
    }

    #[tokio::test]
    async fn a_proxy_that_wants_credentials_reports_unknown_until_it_gets_them() {
      let proxy = BindProxy::start(Options {
        authorization: Some("Basic dXNlcjpwYXNz".to_string()),
        ..Options::default()
      })
      .await;
      for http in [HttpVersion::Http1, HttpVersion::Http2] {
        let probe = probe_connect_udp_bind(&client(&proxy, http), STUN_TARGETS).await;
        assert_eq!(probe.udp.support, UdpSupport::Unknown, "{http:?}");
      }
      let port = proxy.h1_port;
      let with_credentials = BindUpstream::from_url(&format!("http://user:pass@127.0.0.1:{port}"));
      let probe =
        probe_connect_udp_bind(&BindClient::new(with_credentials.unwrap()), STUN_TARGETS).await;
      assert_eq!(probe.udp.support, UdpSupport::Yes);
      let authorized = BindUpstream::cleartext(proxy.h2_port, HttpVersion::Http2)
        .with_authorization("Basic dXNlcjpwYXNz");
      let probe = probe_connect_udp_bind(&BindClient::new(authorized), STUN_TARGETS).await;
      assert_eq!(probe.udp.support, UdpSupport::Yes);
    }

    #[tokio::test]
    async fn an_unreachable_proxy_or_a_failed_tls_hop_reports_unknown() {
      let unreachable = BindUpstream::from_url("http://127.0.0.1:9").unwrap();
      let probe = probe_connect_udp_bind(&BindClient::new(unreachable), STUN_TARGETS).await;
      assert_eq!(probe.udp.support, UdpSupport::Unknown);

      let plaintext = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
      let port = plaintext.local_addr().unwrap().port();
      tokio::spawn(async move {
        let (mut stream, _) = plaintext.accept().await.unwrap();
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
      });
      let tls = BindUpstream::from_url(&format!("httpstls://127.0.0.1:{port}")).unwrap();
      let started = std::time::Instant::now();
      let probe = probe_connect_udp_bind(&BindClient::new(tls), STUN_TARGETS).await;
      assert_eq!(probe.udp.support, UdpSupport::Unknown);
      assert!(
        started.elapsed() < PROBE_TIMEOUT,
        "a failed handshake is not a timeout"
      );
    }

    #[test]
    fn only_http_proxies_are_bound() {
      for proxy_type in ["http", "https", "httpstls"] {
        let settings = ProxySettings {
          proxy_type: proxy_type.to_string(),
          host: "proxy.example.com".to_string(),
          port: 8080,
          username: Some("user@x".to_string()),
          password: Some("p:w".to_string()),
          vless_uri: None,
          via: None,
        };
        assert!(
          BindUpstream::from_settings(&settings).is_some(),
          "{proxy_type}"
        );
      }
      for url in [
        "socks5://127.0.0.1:1080",
        "ss://a:b@127.0.0.1:1",
        "DIRECT",
        "vless://x",
      ] {
        assert!(BindUpstream::from_url(url).is_none(), "{url}");
      }
    }
  }

  #[tokio::test]
  async fn a_socks5_server_that_refuses_the_command_reports_no() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
      let (mut stream, _) = listener.accept().await.unwrap();
      let mut greeting = [0u8; 4];
      stream.read_exact(&mut greeting).await.unwrap();
      stream.write_all(&[SOCKS5, AUTH_USERPASS]).await.unwrap();
      let mut header = [0u8; 2];
      stream.read_exact(&mut header).await.unwrap();
      let mut user = vec![0u8; header[1] as usize];
      stream.read_exact(&mut user).await.unwrap();
      let mut password_len = [0u8; 1];
      stream.read_exact(&mut password_len).await.unwrap();
      let mut password = vec![0u8; password_len[0] as usize];
      stream.read_exact(&mut password).await.unwrap();
      assert_eq!(user, b"probe-user");
      stream.write_all(&[0x01, 0x00]).await.unwrap();
      let mut request = [0u8; 10];
      stream.read_exact(&mut request).await.unwrap();
      stream
        .write_all(&[
          SOCKS5,
          REP_CMD_NOT_SUPPORTED,
          0x00,
          ATYP_IPV4,
          0,
          0,
          0,
          0,
          0,
          0,
        ])
        .await
        .unwrap();
    });

    let settings = ProxySettings {
      proxy_type: "socks5".to_string(),
      host: "127.0.0.1".to_string(),
      port,
      username: Some("probe-user".to_string()),
      password: Some("probe-pass".to_string()),
      vless_uri: None,
      via: None,
    };
    assert_eq!(probe_udp_support(&settings).await.support, UdpSupport::No);
  }
}
