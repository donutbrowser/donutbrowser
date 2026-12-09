//! RFC 9297 capsules and the bodies bound CONNECT-UDP puts in them.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

pub const DATAGRAM: u64 = 0x00;
/// The context the browser and the probe register: uncompressed, any target.
pub const UNCOMPRESSED_CONTEXT: u64 = 2;
pub const MAX_UDP_PAYLOAD: usize = 65_527;
/// A longer capsule is a protocol error.
const MAX_CAPSULE: u64 = 1 << 20;
/// IP version 0 in an ASSIGN: the context carries the target in every datagram.
const IP_VERSION_ANY: u8 = 0;
/// Compressed contexts a proxy may hold open on one session.
const MAX_COMPRESSED_CONTEXTS: usize = 1024;

/// Codepoints of the context capsules. The browser always speaks draft-16;
/// deployed proxies speak draft-16 or draft-04, which has no ACK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
  Draft16,
  Draft04,
}

impl Dialect {
  pub const fn assign(self) -> u64 {
    match self {
      Dialect::Draft16 => 0x11,
      Dialect::Draft04 => 0x1C0F_E323,
    }
  }

  pub const fn ack(self) -> Option<u64> {
    match self {
      Dialect::Draft16 => Some(0x12),
      Dialect::Draft04 => None,
    }
  }

  pub const fn close(self) -> u64 {
    match self {
      Dialect::Draft16 => 0x13,
      Dialect::Draft04 => 0x1C0F_E324,
    }
  }

  pub const fn label(self) -> &'static str {
    match self {
      Dialect::Draft16 => "draft16",
      Dialect::Draft04 => "draft04",
    }
  }
}

/// QUIC variable-length integer (RFC 9000 §16).
pub fn put_varint(out: &mut Vec<u8>, value: u64) {
  if value < 1 << 6 {
    out.push(value as u8);
  } else if value < 1 << 14 {
    out.extend_from_slice(&(value as u16 | 0x4000).to_be_bytes());
  } else if value < 1 << 30 {
    out.extend_from_slice(&(value as u32 | 0x8000_0000).to_be_bytes());
  } else {
    out.extend_from_slice(&(value | 0xC000_0000_0000_0000).to_be_bytes());
  }
}

/// The varint at the start of `bytes` and its length.
pub fn varint(bytes: &[u8]) -> Option<(u64, usize)> {
  let first = *bytes.first()?;
  let len = 1usize << (first >> 6);
  let encoded = bytes.get(..len)?;
  let value = encoded[1..]
    .iter()
    .fold(u64::from(first & 0x3F), |value, byte| {
      (value << 8) | u64::from(*byte)
    });
  Some((value, len))
}

pub fn encode(kind: u64, body: &[u8]) -> Vec<u8> {
  let mut out = Vec::with_capacity(body.len() + 10);
  put_varint(&mut out, kind);
  put_varint(&mut out, body.len() as u64);
  out.extend_from_slice(body);
  out
}

pub struct Capsule {
  pub kind: u64,
  pub body: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct CapsuleTooLong;

/// Splits a capsule stream into capsules, across reads.
#[derive(Default)]
pub struct CapsuleReader {
  buffer: Vec<u8>,
  start: usize,
}

impl CapsuleReader {
  pub fn push(&mut self, bytes: &[u8]) {
    if self.start == self.buffer.len() {
      self.buffer.clear();
      self.start = 0;
    } else if self.start > 64 * 1024 {
      self.buffer.drain(..self.start);
      self.start = 0;
    }
    self.buffer.extend_from_slice(bytes);
  }

  pub fn next(&mut self) -> Result<Option<Capsule>, CapsuleTooLong> {
    let rest = &self.buffer[self.start..];
    let Some((kind, kind_len)) = varint(rest) else {
      return Ok(None);
    };
    let Some((len, len_len)) = varint(&rest[kind_len..]) else {
      return Ok(None);
    };
    if len > MAX_CAPSULE {
      return Err(CapsuleTooLong);
    }
    let body_start = kind_len + len_len;
    let Some(body) = rest.get(body_start..body_start + len as usize) else {
      return Ok(None);
    };
    let capsule = Capsule {
      kind,
      body: body.to_vec(),
    };
    self.start += body_start + len as usize;
    Ok(Some(capsule))
  }
}

/// What an ASSIGN registers.
#[derive(Debug, PartialEq, Eq)]
pub enum Assign {
  Uncompressed { context: u64 },
  Compressed { context: u64, target: SocketAddr },
}

pub fn parse_assign(body: &[u8]) -> Option<Assign> {
  let (context, at) = varint(body)?;
  let (&version, rest) = body[at..].split_first()?;
  if version == IP_VERSION_ANY {
    return Some(Assign::Uncompressed { context });
  }
  let (target, _) = parse_target_after_version(version, rest)?;
  Some(Assign::Compressed { context, target })
}

pub fn assign_uncompressed(dialect: Dialect, context: u64) -> Vec<u8> {
  let mut body = Vec::with_capacity(9);
  put_varint(&mut body, context);
  body.push(IP_VERSION_ANY);
  encode(dialect.assign(), &body)
}

/// ACK and CLOSE carry only the context id.
pub fn context_capsule(kind: u64, context: u64) -> Vec<u8> {
  let mut body = Vec::with_capacity(8);
  put_varint(&mut body, context);
  encode(kind, &body)
}

pub fn parse_context(body: &[u8]) -> Option<u64> {
  varint(body).map(|(context, _)| context)
}

/// A DATAGRAM body: the context id, then what that context carries.
pub fn split_context(body: &[u8]) -> Option<(u64, &[u8])> {
  let (context, at) = varint(body)?;
  Some((context, &body[at..]))
}

/// IP version, address, port (big-endian), then the UDP payload.
pub fn parse_target(rest: &[u8]) -> Option<(SocketAddr, &[u8])> {
  let (&version, rest) = rest.split_first()?;
  parse_target_after_version(version, rest)
}

fn parse_target_after_version(version: u8, rest: &[u8]) -> Option<(SocketAddr, &[u8])> {
  let (ip, rest) = match version {
    4 => {
      let octets: [u8; 4] = rest.get(..4)?.try_into().ok()?;
      (IpAddr::V4(Ipv4Addr::from(octets)), &rest[4..])
    }
    6 => {
      let octets: [u8; 16] = rest.get(..16)?.try_into().ok()?;
      (IpAddr::V6(Ipv6Addr::from(octets)), &rest[16..])
    }
    _ => return None,
  };
  let port = u16::from_be_bytes(rest.get(..2)?.try_into().ok()?);
  Some((SocketAddr::new(ip, port), &rest[2..]))
}

/// A DATAGRAM capsule on an uncompressed context.
pub fn datagram(context: u64, target: SocketAddr, payload: &[u8]) -> Vec<u8> {
  let mut body = Vec::with_capacity(payload.len() + 27);
  put_varint(&mut body, context);
  match target.ip() {
    IpAddr::V4(ip) => {
      body.push(4);
      body.extend_from_slice(&ip.octets());
    }
    IpAddr::V6(ip) => {
      body.push(6);
      body.extend_from_slice(&ip.octets());
    }
  }
  body.extend_from_slice(&target.port().to_be_bytes());
  body.extend_from_slice(payload);
  encode(DATAGRAM, &body)
}

/// What one capsule from the proxy means.
#[derive(Debug, PartialEq, Eq)]
pub enum FromProxy<'a> {
  Datagram {
    source: SocketAddr,
    payload: &'a [u8],
  },
  /// The proxy closed the uncompressed context: the session is over.
  Closed,
  Nothing,
}

/// The proxy's side of one session: its dialect, and the compressed contexts
/// it assigned, each standing for one source.
pub struct UpstreamContexts {
  dialect: Dialect,
  compressed: HashMap<u64, SocketAddr>,
}

impl UpstreamContexts {
  pub fn new(dialect: Dialect) -> Self {
    Self {
      dialect,
      compressed: HashMap::new(),
    }
  }

  pub fn dialect(&self) -> Dialect {
    self.dialect
  }

  /// Reads one capsule from the proxy. What the proxy is owed in return, the
  /// ACK (draft-16) or CLOSE of a context it assigned, goes to `reply`.
  pub fn read<'a>(&mut self, capsule: &'a Capsule, reply: &mut Vec<u8>) -> FromProxy<'a> {
    let kind = capsule.kind;
    if kind == DATAGRAM {
      let Some((context, rest)) = split_context(&capsule.body) else {
        return FromProxy::Nothing;
      };
      let routed = if context == UNCOMPRESSED_CONTEXT {
        parse_target(rest)
      } else {
        self.compressed.get(&context).map(|source| (*source, rest))
      };
      return match routed {
        Some((source, payload)) if payload.len() <= MAX_UDP_PAYLOAD => {
          FromProxy::Datagram { source, payload }
        }
        _ => FromProxy::Nothing,
      };
    }
    if kind == self.dialect.assign() {
      if let Some(Assign::Compressed { context, target }) = parse_assign(&capsule.body) {
        self.assigned(context, target, reply);
      }
    } else if kind == self.dialect.close() {
      match parse_context(&capsule.body) {
        Some(UNCOMPRESSED_CONTEXT) => return FromProxy::Closed,
        Some(context) => {
          self.compressed.remove(&context);
        }
        None => {}
      }
    }
    FromProxy::Nothing
  }

  fn assigned(&mut self, context: u64, source: SocketAddr, reply: &mut Vec<u8>) {
    if context == UNCOMPRESSED_CONTEXT {
      return;
    }
    if self.compressed.len() >= MAX_COMPRESSED_CONTEXTS && !self.compressed.contains_key(&context) {
      reply.extend(context_capsule(self.dialect.close(), context));
      return;
    }
    self.compressed.insert(context, source);
    if let Some(ack) = self.dialect.ack() {
      reply.extend(context_capsule(ack, context));
    }
  }
}

/// `Proxy-Public-Address`: a list of quoted `ip:port` strings, IPv6 in
/// brackets.
pub fn format_public_addresses(addresses: &[SocketAddr]) -> String {
  addresses
    .iter()
    .map(|address| format!("\"{address}\""))
    .collect::<Vec<_>>()
    .join(", ")
}

/// Quoted items, and bare `ip:port` items as some servers send them.
/// Parameters after `;` are ignored.
pub fn parse_public_addresses(value: &str) -> Vec<SocketAddr> {
  value
    .split(',')
    .filter_map(|item| {
      let item = item.trim();
      let text = match item.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => item.split(';').next()?.trim(),
      };
      text.parse().ok()
    })
    .collect()
}

/// A structured-field boolean header that is true: `?1`, with or without
/// parameters.
pub fn is_true(value: &str) -> bool {
  value.split(';').next().map(str::trim) == Some("?1")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn varints_round_trip_at_every_length() {
    for value in [
      0,
      63,
      64,
      16_383,
      16_384,
      (1 << 30) - 1,
      1 << 30,
      0x1C0F_E323,
    ] {
      let mut out = Vec::new();
      put_varint(&mut out, value);
      assert_eq!(varint(&out), Some((value, out.len())), "{value}");
    }
    assert_eq!(varint(&[0x9c, 0x0f, 0xe3, 0x23]), Some((0x1C0F_E323, 4)));
    assert_eq!(varint(&[0x40]), None, "a truncated varint is not a value");
  }

  #[test]
  fn the_draft04_assign_codepoint_has_the_published_bytes() {
    assert_eq!(
      &assign_uncompressed(Dialect::Draft04, 2)[..4],
      &[0x9c, 0x0f, 0xe3, 0x23]
    );
    assert_eq!(
      assign_uncompressed(Dialect::Draft16, 2),
      vec![0x11, 0x02, 0x02, 0x00]
    );
    assert_eq!(
      context_capsule(Dialect::Draft16.ack().unwrap(), 2),
      vec![0x12, 0x01, 0x02]
    );
  }

  #[test]
  fn a_datagram_has_the_bytes_the_browser_sends() {
    let target: SocketAddr = "192.0.2.1:3478".parse().unwrap();
    let capsule = datagram(UNCOMPRESSED_CONTEXT, target, b"hi");
    assert_eq!(
      capsule,
      vec![0x00, 10, 0x02, 0x04, 0xc0, 0x00, 0x02, 0x01, 0x0d, 0x96, b'h', b'i']
    );
    let (context, rest) = split_context(&capsule[2..]).unwrap();
    assert_eq!(context, UNCOMPRESSED_CONTEXT);
    assert_eq!(parse_target(rest), Some((target, &b"hi"[..])));
  }

  #[test]
  fn the_reader_splits_capsules_across_reads() {
    let mut stream = assign_uncompressed(Dialect::Draft16, 2);
    stream.extend(datagram(
      2,
      "[2001:db8::7]:41000".parse().unwrap(),
      &[7; 300],
    ));
    let mut reader = CapsuleReader::default();
    let mut kinds = Vec::new();
    for byte in &stream {
      reader.push(std::slice::from_ref(byte));
      while let Some(capsule) = reader.next().unwrap() {
        kinds.push((capsule.kind, capsule.body.len()));
      }
    }
    assert_eq!(kinds, vec![(0x11, 2), (0x00, 1 + 1 + 16 + 2 + 300)]);
  }

  #[test]
  fn a_capsule_over_one_mebibyte_is_an_error() {
    let mut header = Vec::new();
    put_varint(&mut header, DATAGRAM);
    put_varint(&mut header, MAX_CAPSULE + 1);
    let mut reader = CapsuleReader::default();
    reader.push(&header);
    assert_eq!(reader.next().err(), Some(CapsuleTooLong));
  }

  #[test]
  fn assigns_parse_both_forms() {
    assert_eq!(
      parse_assign(&[0x02, 0x00]),
      Some(Assign::Uncompressed { context: 2 })
    );
    assert_eq!(
      parse_assign(&[0x03, 0x04, 192, 0, 2, 9, 0x0d, 0x96]),
      Some(Assign::Compressed {
        context: 3,
        target: "192.0.2.9:3478".parse().unwrap()
      })
    );
    assert_eq!(parse_assign(&[0x03, 0x04, 192, 0]), None);
    assert_eq!(parse_assign(&[0x02]), None);
  }

  #[test]
  fn public_addresses_parse_quoted_bare_and_bracketed() {
    let parsed =
      parse_public_addresses("\"203.0.113.7:41000\", \"[2001:db8::7]:41000\";x=1, 198.51.100.1:9");
    assert_eq!(
      parsed,
      vec![
        "203.0.113.7:41000".parse().unwrap(),
        "[2001:db8::7]:41000".parse().unwrap(),
        "198.51.100.1:9".parse().unwrap(),
      ]
    );
    assert!(parse_public_addresses("nonsense, \"also\"").is_empty());
    assert_eq!(
      format_public_addresses(&parsed[..2]),
      "\"203.0.113.7:41000\", \"[2001:db8::7]:41000\""
    );
  }

  fn read_all(contexts: &mut UpstreamContexts, stream: &[u8]) -> (Vec<String>, Vec<u8>) {
    let mut reader = CapsuleReader::default();
    reader.push(stream);
    let (mut seen, mut reply) = (Vec::new(), Vec::new());
    while let Some(capsule) = reader.next().unwrap() {
      seen.push(format!("{:?}", contexts.read(&capsule, &mut reply)));
    }
    (seen, reply)
  }

  #[test]
  fn a_compressed_context_is_acked_in_draft16_and_names_its_source() {
    let source: SocketAddr = "198.51.100.9:3478".parse().unwrap();
    let mut assign = vec![0x03, 0x04, 198, 51, 100, 9, 0x0d, 0x96];
    let mut stream = encode(Dialect::Draft16.assign(), &assign);
    stream.extend(encode(DATAGRAM, &[0x03, b'h', b'i']));
    stream.extend(encode(DATAGRAM, &[0x05, b'?']));
    let mut contexts = UpstreamContexts::new(Dialect::Draft16);
    let (seen, reply) = read_all(&mut contexts, &stream);
    assert_eq!(
      seen,
      vec![
        "Nothing".to_string(),
        format!(
          "{:?}",
          FromProxy::Datagram {
            source,
            payload: b"hi"
          }
        ),
        "Nothing".to_string(),
      ]
    );
    assert_eq!(reply, vec![0x12, 0x01, 0x03]);

    assign[0] = 0x07;
    let mut contexts = UpstreamContexts::new(Dialect::Draft04);
    let (_, reply) = read_all(&mut contexts, &encode(Dialect::Draft04.assign(), &assign));
    assert!(reply.is_empty(), "draft-04 has no ACK");
    assert_eq!(contexts.compressed.get(&7), Some(&source));
  }

  #[test]
  fn closing_the_uncompressed_context_ends_the_session() {
    let mut contexts = UpstreamContexts::new(Dialect::Draft04);
    let mut stream = encode(
      Dialect::Draft04.assign(),
      &[0x03, 0x04, 198, 51, 100, 9, 0x0d, 0x96],
    );
    stream.extend(context_capsule(Dialect::Draft04.close(), 3));
    stream.extend(context_capsule(Dialect::Draft04.close(), 2));
    let (seen, _) = read_all(&mut contexts, &stream);
    assert_eq!(seen.last().map(String::as_str), Some("Closed"));
    assert!(contexts.compressed.is_empty());
  }

  #[test]
  fn only_a_true_structured_boolean_is_true() {
    assert!(is_true("?1"));
    assert!(is_true(" ?1;foo"));
    assert!(!is_true("?0"));
    assert!(!is_true("1"));
  }
}
