//! A bound CONNECT-UDP proxy on loopback, for tests: HTTP/1.1 Upgrade on one
//! port, cleartext HTTP/2 extended CONNECT on another.
//!
//! It stands in for the internet behind a real proxy, so no datagram leaves
//! the machine. Each session gets a public port on the proxy's public
//! addresses. A datagram to one of those (address, port) pairs goes to that
//! session (hairpin). A STUN Binding Request to any address on port 3478 or
//! 19302 is answered with the sender's public address and port. Everything
//! else is dropped. With `targets` on, it also grants sessions with one
//! destination: STUN is answered, every other datagram comes back as an echo.
//! Its capsule code is its own, so a bug in the relay's
//! codec cannot hide behind the same bug here.

#![allow(dead_code)]

use hyper::body::Bytes;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub const BIND_PATH: &str = "/.well-known/masque/udp/%2A/%2A/";
pub const STUN_PORTS: [u16; 2] = [3478, 19302];
const DATAGRAM: u64 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codepoints {
  Draft16,
  Draft04,
}

impl Codepoints {
  pub fn assign(self) -> u64 {
    match self {
      Codepoints::Draft16 => 0x11,
      Codepoints::Draft04 => 0x1C0F_E323,
    }
  }

  pub fn ack(self) -> Option<u64> {
    match self {
      Codepoints::Draft16 => Some(0x12),
      Codepoints::Draft04 => None,
    }
  }

  pub fn close(self) -> u64 {
    match self {
      Codepoints::Draft16 => 0x13,
      Codepoints::Draft04 => 0x1C0F_E324,
    }
  }
}

#[derive(Debug, Clone)]
pub struct Options {
  pub codepoints: Codepoints,
  pub public_ips: Vec<IpAddr>,
  /// Grant bound sessions; off answers 400, as a proxy without the bind
  /// extension does.
  pub binds: bool,
  /// Grant sessions with one destination.
  pub targets: bool,
  /// Deliver replies on compressed contexts the proxy assigns: after the
  /// client's ACK in draft-16, at once in draft-04.
  pub compress: bool,
  /// `Proxy-Authorization` the proxy demands; anything else is a 407.
  pub authorization: Option<String>,
}

impl Default for Options {
  fn default() -> Self {
    Self {
      codepoints: Codepoints::Draft16,
      public_ips: vec![
        "203.0.113.7".parse().unwrap(),
        "2001:db8::7".parse().unwrap(),
      ],
      binds: true,
      targets: false,
      compress: false,
      authorization: None,
    }
  }
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
  pub h1_binds: usize,
  pub h2_binds: usize,
  pub h2_connections: usize,
  pub refused_binds: usize,
  /// Every target a client sent a datagram to.
  pub targets: Vec<SocketAddr>,
  pub stun_answers: usize,
  pub hairpins: usize,
  pub acks: usize,
  pub compressed_replies: usize,
  pub open_sessions: usize,
  /// The `host/port` of each session with one destination, as asked.
  pub named: Vec<String>,
}

struct Session {
  send: mpsc::UnboundedSender<Vec<u8>>,
  uncompressed: Option<u64>,
  client_contexts: HashMap<u64, SocketAddr>,
  proxy_contexts: HashMap<SocketAddr, (u64, bool)>,
  waiting: HashMap<u64, Vec<Vec<u8>>>,
  next_context: u64,
}

struct Shared {
  options: Options,
  stats: Stats,
  sessions: HashMap<u16, Session>,
  next_port: u16,
  h2_connections: Vec<tokio::task::AbortHandle>,
}

pub struct BindProxy {
  pub h1_port: u16,
  pub h2_port: u16,
  shared: Arc<Mutex<Shared>>,
  binds: Arc<AtomicBool>,
  acceptors: Vec<JoinHandle<()>>,
}

impl BindProxy {
  pub async fn start(options: Options) -> Self {
    let binds = Arc::new(AtomicBool::new(options.binds));
    let shared = Arc::new(Mutex::new(Shared {
      options,
      stats: Stats::default(),
      sessions: HashMap::new(),
      next_port: 41000,
      h2_connections: Vec::new(),
    }));
    let h1 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let h2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let h1_port = h1.local_addr().unwrap().port();
    let h2_port = h2.local_addr().unwrap().port();
    let acceptors = vec![
      tokio::spawn(accept(h1, shared.clone(), binds.clone(), false)),
      tokio::spawn(accept(h2, shared.clone(), binds.clone(), true)),
    ];
    Self {
      h1_port,
      h2_port,
      shared,
      binds,
      acceptors,
    }
  }

  pub fn stats(&self) -> Stats {
    self.shared.lock().unwrap().stats.clone()
  }

  pub fn set_binds(&self, binds: bool) {
    self.binds.store(binds, Ordering::SeqCst);
  }

  /// Drops every HTTP/2 connection, as a proxy that restarts does.
  pub fn close_h2_connections(&self) {
    for connection in self.shared.lock().unwrap().h2_connections.drain(..) {
      connection.abort();
    }
  }

  pub fn public_ips(&self) -> Vec<IpAddr> {
    self.shared.lock().unwrap().options.public_ips.clone()
  }
}

impl Drop for BindProxy {
  fn drop(&mut self) {
    for acceptor in &self.acceptors {
      acceptor.abort();
    }
  }
}

async fn accept(
  listener: TcpListener,
  shared: Arc<Mutex<Shared>>,
  binds: Arc<AtomicBool>,
  h2: bool,
) {
  while let Ok((stream, _)) = listener.accept().await {
    let _ = stream.set_nodelay(true);
    let (shared, binds) = (shared.clone(), binds.clone());
    if h2 {
      let connection = tokio::spawn(serve_h2(stream, shared.clone(), binds));
      shared
        .lock()
        .unwrap()
        .h2_connections
        .push(connection.abort_handle());
    } else {
      tokio::spawn(serve_h1(stream, shared, binds));
    }
  }
}

fn bind_header_true(value: Option<&str>) -> bool {
  value.is_some_and(|v| v.split(';').next().map(str::trim) == Some("?1"))
}

/// The status to refuse with, or `None` to grant the session.
fn refusal(
  shared: &Mutex<Shared>,
  binds: &AtomicBool,
  valid: bool,
  auth: Option<&str>,
) -> Option<u16> {
  let mut shared = shared.lock().unwrap();
  let refused = if shared
    .options
    .authorization
    .as_deref()
    .is_some_and(|wanted| auth != Some(wanted))
  {
    Some(407)
  } else if !valid || !binds.load(Ordering::SeqCst) {
    Some(400)
  } else {
    None
  };
  if refused.is_some() {
    shared.stats.refused_binds += 1;
  }
  refused
}

async fn serve_h1(mut stream: TcpStream, shared: Arc<Mutex<Shared>>, binds: Arc<AtomicBool>) {
  let mut buffer = Vec::new();
  let mut chunk = [0u8; 4096];
  let head_end = loop {
    if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
      break at;
    }
    match stream.read(&mut chunk).await {
      Ok(0) | Err(_) => return,
      Ok(n) => buffer.extend_from_slice(&chunk[..n]),
    }
  };
  let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
  let rest = buffer[head_end + 4..].to_vec();
  let mut lines = head.split("\r\n");
  let start = lines.next().unwrap_or_default().to_string();
  let headers: HashMap<String, String> = lines
    .filter_map(|line| {
      let (name, value) = line.split_once(':')?;
      Some((name.trim().to_ascii_lowercase(), value.trim().to_string()))
    })
    .collect();
  let valid = start == format!("GET {BIND_PATH} HTTP/1.1")
    && headers
      .get("upgrade")
      .is_some_and(|v| v.eq_ignore_ascii_case("connect-udp"))
    && bind_header_true(headers.get("connect-udp-bind").map(String::as_str));
  let auth = headers.get("proxy-authorization").map(String::as_str);
  let named = start
    .strip_prefix("GET ")
    .and_then(|rest| rest.strip_suffix(" HTTP/1.1"))
    .and_then(|path| named_target(&shared, path, headers.contains_key("connect-udp-bind")));
  if let Some(named) = named {
    shared.lock().unwrap().stats.named.push(named);
    let switching = "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: connect-udp\r\nCapsule-Protocol: ?1\r\n\r\n";
    if stream.write_all(switching.as_bytes()).await.is_err() {
      return;
    }
    let mut capsules = Capsules::default();
    capsules.push(&rest);
    loop {
      while let Some((kind, body)) = capsules.next() {
        if let Some(answer) = target_answer(&shared, kind, &body) {
          if stream.write_all(&answer).await.is_err() {
            return;
          }
        }
      }
      match stream.read(&mut chunk).await {
        Ok(0) | Err(_) => return,
        Ok(n) => capsules.push(&chunk[..n]),
      }
    }
  }
  if let Some(status) = refusal(&shared, &binds, valid, auth) {
    let _ = stream
      .write_all(
        format!("HTTP/1.1 {status} Refused\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
          .as_bytes(),
      )
      .await;
    return;
  }
  let (send, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
  let (port, public) = open_session(&shared, send, false);
  let (mut reader, mut writer) = stream.into_split();
  let switching = format!(
    "HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: connect-udp\r\nCapsule-Protocol: ?1\r\nConnect-UDP-Bind: ?1\r\nProxy-Public-Address: {public}\r\n\r\n"
  );
  if writer.write_all(switching.as_bytes()).await.is_err() {
    close_session(&shared, port);
    return;
  }
  let writing = tokio::spawn(async move {
    while let Some(bytes) = outgoing.recv().await {
      if writer.write_all(&bytes).await.is_err() {
        return;
      }
    }
  });
  let mut capsules = Capsules::default();
  capsules.push(&rest);
  on_capsules(&shared, port, &mut capsules);
  loop {
    match reader.read(&mut chunk).await {
      Ok(0) | Err(_) => break,
      Ok(n) => {
        capsules.push(&chunk[..n]);
        on_capsules(&shared, port, &mut capsules);
      }
    }
  }
  close_session(&shared, port);
  writing.abort();
}

async fn serve_h2(stream: TcpStream, shared: Arc<Mutex<Shared>>, binds: Arc<AtomicBool>) {
  let Ok(mut connection) = h2::server::Builder::new()
    .enable_connect_protocol()
    .handshake::<_, Bytes>(stream)
    .await
  else {
    return;
  };
  shared.lock().unwrap().stats.h2_connections += 1;
  while let Some(Ok((request, mut respond))) = connection.accept().await {
    let (shared, binds) = (shared.clone(), binds.clone());
    tokio::spawn(async move {
      let header = |name: &str| {
        request
          .headers()
          .get(name)
          .and_then(|value| value.to_str().ok())
          .map(str::to_string)
      };
      let valid = request.method() == hyper::http::Method::CONNECT
        && request
          .extensions()
          .get::<h2::ext::Protocol>()
          .is_some_and(|protocol| protocol.as_str() == "connect-udp")
        && request.uri().path() == BIND_PATH
        && bind_header_true(header("connect-udp-bind").as_deref());
      let named = named_target(
        &shared,
        request.uri().path(),
        header("connect-udp-bind").is_some(),
      );
      if let Some(named) = named {
        shared.lock().unwrap().stats.named.push(named);
        let response = hyper::http::Response::builder()
          .status(200)
          .header("capsule-protocol", "?1")
          .body(())
          .unwrap();
        let Ok(mut stream) = respond.send_response(response, false) else {
          return;
        };
        let mut body = request.into_body();
        let mut capsules = Capsules::default();
        while let Some(Ok(data)) = body.data().await {
          let _ = body.flow_control().release_capacity(data.len());
          capsules.push(&data);
          while let Some((kind, body)) = capsules.next() {
            if let Some(answer) = target_answer(&shared, kind, &body) {
              let _ = stream.send_data(Bytes::from(answer), false);
            }
          }
        }
        return;
      }
      if let Some(status) = refusal(
        &shared,
        &binds,
        valid,
        header("proxy-authorization").as_deref(),
      ) {
        let response = hyper::http::Response::builder()
          .status(status)
          .body(())
          .unwrap();
        let _ = respond.send_response(response, true);
        return;
      }
      let (send, mut outgoing) = mpsc::unbounded_channel::<Vec<u8>>();
      let (port, public) = open_session(&shared, send, true);
      let response = hyper::http::Response::builder()
        .status(200)
        .header("capsule-protocol", "?1")
        .header("connect-udp-bind", "?1")
        .header("proxy-public-address", public)
        .body(())
        .unwrap();
      let Ok(mut stream) = respond.send_response(response, false) else {
        close_session(&shared, port);
        return;
      };
      let writing = tokio::spawn(async move {
        while let Some(bytes) = outgoing.recv().await {
          if stream.send_data(Bytes::from(bytes), false).is_err() {
            return;
          }
        }
      });
      let mut body = request.into_body();
      let mut capsules = Capsules::default();
      while let Some(Ok(data)) = body.data().await {
        let _ = body.flow_control().release_capacity(data.len());
        capsules.push(&data);
        on_capsules(&shared, port, &mut capsules);
      }
      close_session(&shared, port);
      writing.abort();
    });
  }
}

/// The `host/port` a request path names, when the proxy grants such sessions.
fn named_target(shared: &Mutex<Shared>, path: &str, bind: bool) -> Option<String> {
  if bind || !shared.lock().unwrap().options.targets {
    return None;
  }
  let named = path
    .strip_prefix("/.well-known/masque/udp/")?
    .strip_suffix('/')?;
  Some(named.to_string())
}

/// What the one destination answers to a datagram.
fn target_answer(shared: &Mutex<Shared>, kind: u64, body: &[u8]) -> Option<Vec<u8>> {
  let (&0, payload) = body.split_first()? else {
    return None;
  };
  if kind != DATAGRAM {
    return None;
  }
  let exit = SocketAddr::new(shared.lock().unwrap().options.public_ips[0], 41000);
  Some(target_datagram(&answer_to(payload, exit)))
}

/// STUN is answered with `exit`; everything else comes back.
pub fn answer_to(payload: &[u8], exit: SocketAddr) -> Vec<u8> {
  if is_stun_request(payload) {
    stun_success(payload, exit)
  } else {
    payload.to_vec()
  }
}

/// A DATAGRAM capsule of a session with one destination.
pub fn target_datagram(payload: &[u8]) -> Vec<u8> {
  let mut body = vec![0];
  body.extend_from_slice(payload);
  capsule(DATAGRAM, &body)
}

fn open_session(
  shared: &Mutex<Shared>,
  send: mpsc::UnboundedSender<Vec<u8>>,
  h2: bool,
) -> (u16, String) {
  let mut shared = shared.lock().unwrap();
  let port = shared.next_port;
  shared.next_port += 1;
  shared.sessions.insert(
    port,
    Session {
      send,
      uncompressed: None,
      client_contexts: HashMap::new(),
      proxy_contexts: HashMap::new(),
      waiting: HashMap::new(),
      next_context: 3,
    },
  );
  if h2 {
    shared.stats.h2_binds += 1;
  } else {
    shared.stats.h1_binds += 1;
  }
  shared.stats.open_sessions += 1;
  let public = shared
    .options
    .public_ips
    .iter()
    .map(|ip| format!("\"{}\"", SocketAddr::new(*ip, port)))
    .collect::<Vec<_>>()
    .join(", ");
  (port, public)
}

fn close_session(shared: &Mutex<Shared>, port: u16) {
  let mut shared = shared.lock().unwrap();
  if shared.sessions.remove(&port).is_some() {
    shared.stats.open_sessions -= 1;
  }
}

fn on_capsules(shared: &Mutex<Shared>, port: u16, capsules: &mut Capsules) {
  while let Some((kind, body)) = capsules.next() {
    on_capsule(&mut shared.lock().unwrap(), port, kind, &body);
  }
}

fn on_capsule(shared: &mut Shared, port: u16, kind: u64, body: &[u8]) {
  let codepoints = shared.options.codepoints;
  let Some(session) = shared.sessions.get_mut(&port) else {
    return;
  };
  if kind == codepoints.assign() {
    let Some((context, at)) = get_varint(body) else {
      return;
    };
    match body.get(at) {
      Some(0) => session.uncompressed = Some(context),
      Some(&version) => {
        if let Some((target, _)) = read_target(version, &body[at + 1..]) {
          session.client_contexts.insert(context, target);
        }
      }
      None => return,
    }
    if let Some(ack) = codepoints.ack() {
      let _ = session.send.send(capsule(ack, &varint_bytes(context)));
    }
  } else if Some(kind) == codepoints.ack() {
    let Some((context, _)) = get_varint(body) else {
      return;
    };
    shared.stats.acks += 1;
    let Some(session) = shared.sessions.get_mut(&port) else {
      return;
    };
    for entry in session.proxy_contexts.values_mut() {
      if entry.0 == context {
        entry.1 = true;
      }
    }
    for payload in session.waiting.remove(&context).unwrap_or_default() {
      let mut body = varint_bytes(context);
      body.extend(payload);
      let _ = session.send.send(capsule(DATAGRAM, &body));
      shared.stats.compressed_replies += 1;
    }
  } else if kind == codepoints.close() {
    let Some((context, _)) = get_varint(body) else {
      return;
    };
    if session.uncompressed == Some(context) {
      session.uncompressed = None;
    }
    session.client_contexts.remove(&context);
  } else if kind == DATAGRAM {
    let Some((context, at)) = get_varint(body) else {
      return;
    };
    let rest = &body[at..];
    let routed = if session.uncompressed == Some(context) {
      rest
        .split_first()
        .and_then(|(&version, rest)| read_target(version, rest))
    } else {
      session
        .client_contexts
        .get(&context)
        .map(|target| (*target, rest))
    };
    if let Some((target, payload)) = routed {
      let payload = payload.to_vec();
      route(shared, port, target, &payload);
    }
  }
}

fn route(shared: &mut Shared, from_port: u16, target: SocketAddr, payload: &[u8]) {
  shared.stats.targets.push(target);
  let Some(own) = shared
    .options
    .public_ips
    .iter()
    .copied()
    .find(|ip| ip.is_ipv4() == target.is_ipv4())
  else {
    return;
  };
  if shared.options.public_ips.contains(&target.ip()) {
    shared.stats.hairpins += 1;
    deliver(
      shared,
      target.port(),
      SocketAddr::new(own, from_port),
      payload,
    );
    return;
  }
  if STUN_PORTS.contains(&target.port()) && is_stun_request(payload) {
    shared.stats.stun_answers += 1;
    let answer = stun_success(payload, SocketAddr::new(own, from_port));
    deliver(shared, from_port, target, &answer);
  }
}

fn deliver(shared: &mut Shared, port: u16, source: SocketAddr, payload: &[u8]) {
  let codepoints = shared.options.codepoints;
  let compress = shared.options.compress;
  let Some(session) = shared.sessions.get_mut(&port) else {
    return;
  };
  let Some(uncompressed) = session.uncompressed else {
    return;
  };
  if !compress {
    let mut body = varint_bytes(uncompressed);
    body.extend(target_bytes(source));
    body.extend_from_slice(payload);
    let _ = session.send.send(capsule(DATAGRAM, &body));
    return;
  }
  let (context, usable) = match session.proxy_contexts.get(&source) {
    Some(entry) => *entry,
    None => {
      let context = session.next_context;
      session.next_context += 2;
      let usable = codepoints.ack().is_none();
      session.proxy_contexts.insert(source, (context, usable));
      let mut body = varint_bytes(context);
      body.extend(target_bytes(source));
      let _ = session.send.send(capsule(codepoints.assign(), &body));
      (context, usable)
    }
  };
  if usable {
    let mut body = varint_bytes(context);
    body.extend_from_slice(payload);
    let _ = session.send.send(capsule(DATAGRAM, &body));
    shared.stats.compressed_replies += 1;
  } else {
    session
      .waiting
      .entry(context)
      .or_default()
      .push(payload.to_vec());
  }
}

// --- encoding -----------------------------------------------------------------

pub fn varint_bytes(value: u64) -> Vec<u8> {
  match value {
    0..=0x3F => vec![value as u8],
    0x40..=0x3FFF => ((value as u16) | 0x4000).to_be_bytes().to_vec(),
    0x4000..=0x3FFF_FFFF => ((value as u32) | 0x8000_0000).to_be_bytes().to_vec(),
    _ => (value | 0xC000_0000_0000_0000).to_be_bytes().to_vec(),
  }
}

pub fn get_varint(bytes: &[u8]) -> Option<(u64, usize)> {
  let first = *bytes.first()?;
  let len = 1usize << (first >> 6);
  let mut value = u64::from(first & 0x3F);
  for byte in bytes.get(1..len)? {
    value = (value << 8) | u64::from(*byte);
  }
  Some((value, len))
}

pub fn capsule(kind: u64, body: &[u8]) -> Vec<u8> {
  let mut out = varint_bytes(kind);
  out.extend(varint_bytes(body.len() as u64));
  out.extend_from_slice(body);
  out
}

/// IP version, address and port.
pub fn target_bytes(target: SocketAddr) -> Vec<u8> {
  let mut out = Vec::new();
  match target.ip() {
    IpAddr::V4(ip) => {
      out.push(4);
      out.extend_from_slice(&ip.octets());
    }
    IpAddr::V6(ip) => {
      out.push(6);
      out.extend_from_slice(&ip.octets());
    }
  }
  out.extend_from_slice(&target.port().to_be_bytes());
  out
}

pub fn read_target(version: u8, rest: &[u8]) -> Option<(SocketAddr, &[u8])> {
  let size = match version {
    4 => 4,
    6 => 16,
    _ => return None,
  };
  let address = rest.get(..size)?;
  let ip = if size == 4 {
    IpAddr::from(<[u8; 4]>::try_from(address).ok()?)
  } else {
    IpAddr::from(<[u8; 16]>::try_from(address).ok()?)
  };
  let port = u16::from_be_bytes(rest.get(size..size + 2)?.try_into().ok()?);
  Some((SocketAddr::new(ip, port), &rest[size + 2..]))
}

/// What the browser sends: a DATAGRAM on context 2 with its target.
pub fn browser_datagram(target: SocketAddr, payload: &[u8]) -> Vec<u8> {
  let mut body = vec![2];
  body.extend(target_bytes(target));
  body.extend_from_slice(payload);
  capsule(DATAGRAM, &body)
}

/// A DATAGRAM on context 2: its source and payload.
pub fn parse_browser_datagram(kind: u64, body: &[u8]) -> Option<(SocketAddr, Vec<u8>)> {
  if kind != DATAGRAM || body.first() != Some(&2) {
    return None;
  }
  let (source, payload) = read_target(*body.get(1)?, &body[2..])?;
  Some((source, payload.to_vec()))
}

#[derive(Default)]
pub struct Capsules {
  buffer: Vec<u8>,
}

impl Capsules {
  pub fn push(&mut self, bytes: &[u8]) {
    self.buffer.extend_from_slice(bytes);
  }

  pub fn next(&mut self) -> Option<(u64, Vec<u8>)> {
    let (kind, a) = get_varint(&self.buffer)?;
    let (len, b) = get_varint(&self.buffer[a..])?;
    let end = a + b + len as usize;
    let body = self.buffer.get(a + b..end)?.to_vec();
    self.buffer.drain(..end);
    Some((kind, body))
  }
}

// --- STUN ---------------------------------------------------------------------

const MAGIC: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];

pub fn stun_request(id: [u8; 12]) -> Vec<u8> {
  let mut out = vec![0x00, 0x01, 0x00, 0x00];
  out.extend_from_slice(&MAGIC);
  out.extend_from_slice(&id);
  out
}

fn is_stun_request(payload: &[u8]) -> bool {
  payload.len() >= 20 && payload[..2] == [0x00, 0x01] && payload[4..8] == MAGIC
}

/// A Binding Success with an XOR-MAPPED-ADDRESS of `mapped`.
pub fn stun_success(request: &[u8], mapped: SocketAddr) -> Vec<u8> {
  let id = &request[8..20];
  let mut mask = MAGIC.to_vec();
  mask.extend_from_slice(id);
  let (family, octets) = match mapped.ip() {
    IpAddr::V4(ip) => (1u8, ip.octets().to_vec()),
    IpAddr::V6(ip) => (2u8, ip.octets().to_vec()),
  };
  let mut value = vec![0, family];
  value.extend_from_slice(&(mapped.port() ^ 0x2112).to_be_bytes());
  value.extend(octets.iter().zip(&mask).map(|(byte, key)| byte ^ key));
  let mut out = vec![0x01, 0x01];
  out.extend_from_slice(&((4 + value.len()) as u16).to_be_bytes());
  out.extend_from_slice(&MAGIC);
  out.extend_from_slice(id);
  out.extend_from_slice(&[0x00, 0x20]);
  out.extend_from_slice(&(value.len() as u16).to_be_bytes());
  out.extend(value);
  out
}

/// The transaction id and XOR-MAPPED-ADDRESS of a Binding Success.
pub fn stun_mapped(answer: &[u8]) -> Option<([u8; 12], SocketAddr)> {
  if answer.len() < 32 || answer[..2] != [0x01, 0x01] {
    return None;
  }
  let id: [u8; 12] = answer[8..20].try_into().ok()?;
  let value = &answer[24..];
  let port = u16::from_be_bytes([value[2], value[3]]) ^ 0x2112;
  let mut mask = MAGIC.to_vec();
  mask.extend_from_slice(&id);
  let unmask = |bytes: &[u8]| {
    bytes
      .iter()
      .zip(&mask)
      .map(|(b, k)| b ^ k)
      .collect::<Vec<_>>()
  };
  let ip = match value[1] {
    1 => IpAddr::from(<[u8; 4]>::try_from(unmask(value.get(4..8)?)).ok()?),
    2 => IpAddr::from(<[u8; 16]>::try_from(unmask(value.get(4..20)?)).ok()?),
    _ => return None,
  };
  Some((id, SocketAddr::new(ip, port)))
}

// --- the browser's side ----------------------------------------------------------

/// What the browser sends to ask whether the relay binds.
pub fn options_request(port: u16) -> String {
  format!(
    "OPTIONS {BIND_PATH} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nCapsule-Protocol: ?1\r\nConnect-UDP-Bind: ?1\r\n\r\n"
  )
}

/// What the browser sends to open a bound session for one socket.
pub fn bind_request(port: u16) -> String {
  format!(
    "GET {BIND_PATH} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: Upgrade\r\nUpgrade: connect-udp\r\nCapsule-Protocol: ?1\r\nConnect-UDP-Bind: ?1\r\n\r\n"
  )
}

/// Everything until the peer closes, or what came in 5 s.
pub async fn ask(port: u16, request: &str) -> String {
  let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
  stream.write_all(request.as_bytes()).await.unwrap();
  let mut response = Vec::new();
  let _ = tokio::time::timeout(
    std::time::Duration::from_secs(5),
    stream.read_to_end(&mut response),
  )
  .await;
  String::from_utf8_lossy(&response).to_string()
}

/// A browser socket bound through the relay at `port`.
pub struct BrowserSession {
  pub stream: TcpStream,
  pub head: String,
  pub public_addresses: Vec<SocketAddr>,
  capsules: Capsules,
}

impl BrowserSession {
  /// Opens the session and registers context 2. `Err` holds the relay's
  /// answer when it is not a 101.
  pub async fn open(port: u16) -> Result<Self, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream
      .write_all(bind_request(port).as_bytes())
      .await
      .unwrap();
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
      if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
        break at + 4;
      }
      match tokio::time::timeout(std::time::Duration::from_secs(15), stream.read(&mut chunk)).await
      {
        Ok(Ok(n)) if n > 0 => buffer.extend_from_slice(&chunk[..n]),
        _ => return Err(String::from_utf8_lossy(&buffer).to_string()),
      }
    };
    let head = String::from_utf8_lossy(&buffer[..end]).to_string();
    if !head.starts_with("HTTP/1.1 101") {
      return Err(head);
    }
    let public_addresses = head
      .lines()
      .find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("proxy-public-address").then(|| {
          value
            .split(',')
            .filter_map(|item| item.trim().trim_matches('"').parse().ok())
            .collect()
        })
      })
      .unwrap_or_default();
    let mut capsules = Capsules::default();
    capsules.push(&buffer[end..]);
    let mut session = Self {
      stream,
      head,
      public_addresses,
      capsules,
    };
    session.send(&[0x11, 0x02, 0x02, 0x00]).await;
    let ack = session.next_capsule().await;
    assert_eq!(
      ack,
      Some((0x12, vec![0x02])),
      "the relay ACKs context 2 at once"
    );
    Ok(session)
  }

  pub async fn send(&mut self, bytes: &[u8]) {
    self.stream.write_all(bytes).await.unwrap();
  }

  /// The next capsule, or `None` when the relay closed or 3 s passed.
  pub async fn next_capsule(&mut self) -> Option<(u64, Vec<u8>)> {
    let mut chunk = [0u8; 4096];
    loop {
      if let Some(capsule) = self.capsules.next() {
        return Some(capsule);
      }
      match tokio::time::timeout(
        std::time::Duration::from_secs(3),
        self.stream.read(&mut chunk),
      )
      .await
      {
        Ok(Ok(n)) if n > 0 => self.capsules.push(&chunk[..n]),
        _ => return None,
      }
    }
  }

  /// The next DATAGRAM the relay delivers: source and payload.
  pub async fn next_datagram(&mut self) -> Option<(SocketAddr, Vec<u8>)> {
    loop {
      let (kind, body) = self.next_capsule().await?;
      if let Some(datagram) = parse_browser_datagram(kind, &body) {
        return Some(datagram);
      }
    }
  }

  /// A STUN Binding Request to `target`, sent until an answer comes back.
  /// The mapped address, or `None` after 3 s.
  pub async fn stun(&mut self, target: SocketAddr) -> Option<SocketAddr> {
    let id: [u8; 12] = std::array::from_fn(|i| i as u8 ^ target.port() as u8);
    for _ in 0..3 {
      self
        .send(&browser_datagram(target, &stun_request(id)))
        .await;
      if let Some((source, payload)) = self.next_datagram().await {
        assert_eq!(
          source, target,
          "the answer names the STUN server as its source"
        );
        let (answer_id, mapped) = stun_mapped(&payload)?;
        assert_eq!(answer_id, id);
        return Some(mapped);
      }
    }
    None
  }
}

/// A browser session with one destination through the relay at `port`.
pub struct TargetSession {
  stream: TcpStream,
  capsules: Capsules,
}

impl TargetSession {
  /// `Err` holds the relay's answer when it is not a 101.
  pub async fn open(port: u16, host: &str, target_port: u16) -> Result<Self, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = format!(
      "GET /.well-known/masque/udp/{host}/{target_port}/ HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: Upgrade\r\nUpgrade: connect-udp\r\nCapsule-Protocol: ?1\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
      match stream.read(&mut byte).await {
        Ok(1) => head.push(byte[0]),
        _ => break,
      }
    }
    let head = String::from_utf8_lossy(&head).to_string();
    if !head.starts_with("HTTP/1.1 101 ") {
      return Err(head);
    }
    Ok(Self {
      stream,
      capsules: Capsules::default(),
    })
  }

  pub async fn send(&mut self, payload: &[u8]) {
    let _ = self.stream.write_all(&target_datagram(payload)).await;
  }

  /// The next payload; `None` when nothing came in 2 s or the relay closed.
  pub async fn recv(&mut self) -> Option<Vec<u8>> {
    let mut chunk = [0u8; 4096];
    loop {
      if let Some((kind, body)) = self.capsules.next() {
        assert_eq!((kind, body[0]), (DATAGRAM, 0));
        return Some(body[1..].to_vec());
      }
      let read = self.stream.read(&mut chunk);
      match tokio::time::timeout(std::time::Duration::from_secs(2), read).await {
        Ok(Ok(n)) if n > 0 => self.capsules.push(&chunk[..n]),
        _ => return None,
      }
    }
  }

  /// Whether the relay ends the session within 2 s.
  pub async fn closes(mut self) -> bool {
    let mut chunk = [0u8; 4096];
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
      while matches!(self.stream.read(&mut chunk).await, Ok(n) if n > 0) {}
    })
    .await
    .is_ok()
  }
}
