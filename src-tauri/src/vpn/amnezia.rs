//! AmneziaWG: WireGuard without the shapes DPI systems match.
//!
//! Plain WireGuard is easy to spot: a 148-byte first packet that starts with
//! `01 00 00 00`. Networks that block it (Russia's TSPU, Iran, China) let
//! AmneziaWG through. Before each handshake the client sends decoy packets
//! (I1-I5) and junk packets (Jc of Jmin..Jmax bytes). Every message gets
//! random leading bytes (S1-S4) and a message type from its own range
//! (H1-H4). AmneziaWG 3 can also encrypt the headers (HeaderProtectionKey).
//! Both ends must use the same values, so they come from the config the
//! server's operator hands out.
//!
//! boringtun speaks plain WireGuard. `Obfuscator` rewrites its datagrams on
//! the way out and back on the way in. MAC1 and MAC2 cover the message type,
//! so a rewritten handshake gets both MACs again, and the cookie that MAC2
//! needs is read here from the server's cookie reply.

use super::config::VpnError;
use blake2::digest::{consts::U16, FixedOutput, KeyInit, Update};
use blake2::{Blake2s256, Blake2sMac, Digest};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const INIT_SIZE: usize = 148;
const RESPONSE_SIZE: usize = 92;
const COOKIE_SIZE: usize = 64;
/// A transport message with no payload: header and tag.
const TRANSPORT_MIN_SIZE: usize = 32;
const TRANSPORT_HEADER_SIZE: usize = 16;
/// AmneziaWG 3 takes the header cipher's nonce from the first random bytes.
const HEADER_NONCE_SIZE: usize = 12;
/// WireGuard's limit on how long a cookie stays usable.
const COOKIE_LIFETIME: Duration = Duration::from_secs(120);
const LABEL_MAC1: &[u8] = b"mac1----";
const LABEL_COOKIE: &[u8] = b"cookie--";

/// Larger than any datagram a path carries, so a bad value fails at import.
const MAX_EXTRA_BYTES: u16 = 1280;
const MAX_JUNK_COUNT: u16 = 128;

/// The four WireGuard messages, in the order the receiver tests them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
  Init,
  Response,
  Cookie,
  Transport,
}

impl Kind {
  const ALL: [Kind; 4] = [Kind::Init, Kind::Response, Kind::Cookie, Kind::Transport];

  fn index(self) -> usize {
    self as usize
  }

  fn wire_type(self) -> u32 {
    self as u32 + 1
  }

  fn size(self) -> usize {
    match self {
      Kind::Init => INIT_SIZE,
      Kind::Response => RESPONSE_SIZE,
      Kind::Cookie => COOKIE_SIZE,
      Kind::Transport => TRANSPORT_MIN_SIZE,
    }
  }

  /// The kind of a plain WireGuard message, as boringtun writes it.
  fn of(packet: &[u8]) -> Option<Kind> {
    let kind = match packet.get(..4)? {
      [1, 0, 0, 0] => Kind::Init,
      [2, 0, 0, 0] => Kind::Response,
      [3, 0, 0, 0] => Kind::Cookie,
      [4, 0, 0, 0] => Kind::Transport,
      _ => return None,
    };
    let fits = match kind {
      Kind::Transport => packet.len() >= TRANSPORT_MIN_SIZE,
      _ => packet.len() == kind.size(),
    };
    fits.then_some(kind)
  }
}

/// The message types one of H1-H4 allows: one value, or `lo-hi`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderRange {
  pub lo: u32,
  pub hi: u32,
}

impl HeaderRange {
  fn single(value: u32) -> Self {
    Self {
      lo: value,
      hi: value,
    }
  }

  fn parse(key: &str, value: &str) -> Result<Self, VpnError> {
    let number = |text: &str| {
      text.trim().parse::<u32>().map_err(|_| {
        invalid(format!(
          "{key} must be a number or a range lo-hi, got {value:?}"
        ))
      })
    };
    let range = match value.split_once('-') {
      Some((lo, hi)) => Self {
        lo: number(lo)?,
        hi: number(hi)?,
      },
      None => Self::single(number(value)?),
    };
    if range.hi < range.lo {
      return Err(invalid(format!("{key} ends before it starts: {value:?}")));
    }
    Ok(range)
  }

  fn contains(self, value: u32) -> bool {
    self.lo <= value && value <= self.hi
  }

  fn overlaps(self, other: Self) -> bool {
    self.lo <= other.hi && other.lo <= self.hi
  }

  fn pick(self) -> u32 {
    rand::random_range(self.lo..=self.hi)
  }
}

/// One tag of a decoy packet (I1-I5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DecoyPart {
  /// `<b 0x...>`: these bytes.
  Bytes(Vec<u8>),
  /// `<t>`: the unix time, 4 bytes big-endian.
  Timestamp,
  /// `<r N>`: N random bytes.
  Random(usize),
  /// `<rc N>`: N random letters.
  RandomLetters(usize),
  /// `<rd N>`: N random digits.
  RandomDigits(usize),
  /// `<dz N>`: the length of the carried data, N bytes; a decoy carries
  /// none, so these are zeros. `<d>` and `<ds>` carry nothing at all.
  Zeros(usize),
}

impl DecoyPart {
  fn parse_packet(key: &str, spec: &str) -> Result<Vec<Self>, VpnError> {
    let mut parts = Vec::new();
    let mut rest = spec;
    while let Some(start) = rest.find('<') {
      let end = rest[start..]
        .find('>')
        .map(|end| start + end)
        .ok_or_else(|| invalid(format!("{key} has a tag without a closing >")))?;
      let tag = &rest[start + 1..end];
      rest = &rest[end + 1..];
      let mut fields = tag.split_whitespace();
      let name = fields
        .next()
        .ok_or_else(|| invalid(format!("{key} has an empty tag")))?;
      let argument = fields.next().unwrap_or("");
      let length = || {
        argument
          .parse::<usize>()
          .ok()
          .filter(|n| *n <= usize::from(MAX_EXTRA_BYTES))
          .ok_or_else(|| {
            invalid(format!(
              "{key}: <{tag}> needs a length up to {MAX_EXTRA_BYTES}"
            ))
          })
      };
      match name {
        "b" => {
          let hex = argument.strip_prefix("0x").unwrap_or(argument);
          let bytes =
            hex_bytes(hex).ok_or_else(|| invalid(format!("{key}: <{tag}> needs hex bytes")))?;
          parts.push(DecoyPart::Bytes(bytes));
        }
        "t" => parts.push(DecoyPart::Timestamp),
        "r" => parts.push(DecoyPart::Random(length()?)),
        "rc" => parts.push(DecoyPart::RandomLetters(length()?)),
        "rd" => parts.push(DecoyPart::RandomDigits(length()?)),
        "dz" => parts.push(DecoyPart::Zeros(length()?)),
        "d" | "ds" => {}
        _ => return Err(invalid(format!("{key} has an unknown tag <{name}>"))),
      }
    }
    Ok(parts)
  }

  fn write(&self, out: &mut Vec<u8>) {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const DIGITS: &[u8] = b"0123456789";
    let start = out.len();
    match self {
      DecoyPart::Bytes(bytes) => out.extend_from_slice(bytes),
      DecoyPart::Timestamp => {
        let now = std::time::SystemTime::now()
          .duration_since(std::time::UNIX_EPOCH)
          .unwrap_or_default()
          .as_secs() as u32;
        out.extend_from_slice(&now.to_be_bytes());
      }
      DecoyPart::Random(n) => {
        out.resize(start + n, 0);
        rand::fill(&mut out[start..]);
      }
      DecoyPart::RandomLetters(n) | DecoyPart::RandomDigits(n) => {
        let alphabet = if matches!(self, DecoyPart::RandomLetters(_)) {
          LETTERS
        } else {
          DIGITS
        };
        out.resize(start + n, 0);
        rand::fill(&mut out[start..]);
        for byte in &mut out[start..] {
          *byte = alphabet[usize::from(*byte) % alphabet.len()];
        }
      }
      DecoyPart::Zeros(n) => out.resize(start + n, 0),
    }
  }
}

/// The AmneziaWG settings of a config's `[Interface]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmneziaParams {
  pub junk_count: u16,
  pub junk_min: u16,
  pub junk_max: u16,
  /// S1-S4: random bytes before each init, response, cookie and transport.
  pub padding: [u16; 4],
  /// H1-H4: the types the same four messages carry.
  pub headers: [HeaderRange; 4],
  /// I1-I5 that are set, in order.
  pub decoys: Vec<Vec<DecoyPart>>,
  /// AmneziaWG 3: the key that encrypts each message's header.
  pub header_key: Option<[u8; 32]>,
  /// AmneziaWG 3.1: the peer may append random bytes to handshake messages.
  pub random_trailers: bool,
}

/// Keys of AmneziaWG 3 that shape only what a sender puts inside the
/// encryption, or its own timers. A peer that leaves them out still talks to
/// one that sets them.
const SENDER_ONLY_KEYS: [&str; 7] = [
  "ContentPaddingAddition",
  "RekeyAfterTime",
  "RekeyTimeout",
  "RejectAfterTime",
  "KeepaliveTimeout",
  "MaxHandshakeAttempts",
  "DisableCookies",
];

impl AmneziaParams {
  /// The settings in `[Interface]`; `None` when it has none, or only the
  /// values of plain WireGuard.
  pub fn from_interface(interface: &HashMap<String, String>) -> Result<Option<Self>, VpnError> {
    let number = |key: &str| -> Result<u16, VpnError> {
      interface.get(key).map_or(Ok(0), |value| {
        value
          .trim()
          .parse::<u16>()
          .map_err(|_| invalid(format!("{key} must be a whole number, got {value:?}")))
      })
    };
    let junk_count = number("Jc")?;
    let junk_min = number("Jmin")?;
    let junk_max = number("Jmax")?;
    if junk_count > MAX_JUNK_COUNT {
      return Err(invalid(format!("Jc must be at most {MAX_JUNK_COUNT}")));
    }
    if junk_min > junk_max {
      return Err(invalid(format!(
        "Jmin ({junk_min}) must not be greater than Jmax ({junk_max})"
      )));
    }
    if junk_max > MAX_EXTRA_BYTES {
      return Err(invalid(format!("Jmax must be at most {MAX_EXTRA_BYTES}")));
    }

    let mut padding = [0u16; 4];
    let mut headers = [0u32; 4].map(HeaderRange::single);
    for kind in Kind::ALL {
      let index = kind.index();
      let s = format!("S{}", index + 1);
      padding[index] = number(&s)?;
      if padding[index] > MAX_EXTRA_BYTES {
        return Err(invalid(format!("{s} must be at most {MAX_EXTRA_BYTES}")));
      }
      let h = format!("H{}", index + 1);
      headers[index] = match interface.get(&h) {
        Some(value) => HeaderRange::parse(&h, value)?,
        None => HeaderRange::single(kind.wire_type()),
      };
    }
    for (i, left) in headers.iter().enumerate() {
      for (j, right) in headers.iter().enumerate().skip(i + 1) {
        if left.overlaps(*right) {
          return Err(invalid(format!(
            "H{} and H{} must not overlap",
            i + 1,
            j + 1
          )));
        }
      }
    }

    let mut decoys = Vec::new();
    for i in 1..=5 {
      let key = format!("I{i}");
      if let Some(spec) = interface.get(&key).filter(|spec| !spec.trim().is_empty()) {
        let parts = DecoyPart::parse_packet(&key, spec)?;
        if !parts.is_empty() {
          decoys.push(parts);
        }
      }
    }

    let header_key = match interface.get("HeaderProtectionKey") {
      Some(value) => {
        let key = super::config::decode_key(value, "HeaderProtectionKey")?;
        if let Some(short) = padding
          .iter()
          .position(|s| usize::from(*s) < HEADER_NONCE_SIZE)
        {
          return Err(invalid(format!(
            "S{} must be at least {HEADER_NONCE_SIZE} with HeaderProtectionKey",
            short + 1
          )));
        }
        Some(key)
      }
      None => None,
    };
    let random_trailers = match interface.get("RandomTrailers") {
      Some(value) => parse_flag("RandomTrailers", value)?,
      None => false,
    };
    for key in SENDER_ONLY_KEYS {
      if interface.contains_key(key) {
        log::debug!("AmneziaWG setting left to the server key={key}");
      }
    }

    let params = Self {
      junk_count,
      junk_min,
      junk_max,
      padding,
      headers,
      decoys,
      header_key,
      random_trailers,
    };
    Ok((!params.is_plain()).then_some(params))
  }

  fn is_plain(&self) -> bool {
    self.junk_count == 0
      && self.padding == [0; 4]
      && Kind::ALL
        .iter()
        .all(|kind| self.headers[kind.index()] == HeaderRange::single(kind.wire_type()))
      && self.decoys.is_empty()
      && self.header_key.is_none()
      && !self.random_trailers
  }
}

/// Rewrites boringtun's datagrams to and from AmneziaWG.
pub struct Obfuscator {
  params: AmneziaParams,
  /// HASH("mac1----" || the server's public key): MAC1 of what we send.
  send_mac1_key: [u8; 32],
  /// HASH("mac1----" || our public key): MAC1 of what the server sends.
  recv_mac1_key: [u8; 32],
  /// HASH("cookie--" || the server's public key): opens its cookie replies.
  cookie_key: [u8; 32],
  /// MAC1 of the last handshake message sent, as sent: a cookie reply
  /// answers that one.
  last_mac1: Option<[u8; 16]>,
  cookie: Option<([u8; 16], Instant)>,
}

impl Obfuscator {
  pub fn new(params: AmneziaParams, own_public: &[u8; 32], peer_public: &[u8; 32]) -> Self {
    Self {
      params,
      send_mac1_key: hash(LABEL_MAC1, peer_public),
      recv_mac1_key: hash(LABEL_MAC1, own_public),
      cookie_key: hash(LABEL_COOKIE, peer_public),
      last_mac1: None,
      cookie: None,
    }
  }

  /// The datagrams to send for one message boringtun wrote: before a
  /// handshake initiation, the decoys and the junk first.
  pub fn wrap(&mut self, packet: &[u8]) -> Vec<Vec<u8>> {
    let Some(kind) = Kind::of(packet) else {
      return vec![packet.to_vec()];
    };
    let mut datagrams = Vec::new();
    if kind == Kind::Init {
      for decoy in &self.params.decoys {
        let mut datagram = Vec::new();
        for part in decoy {
          part.write(&mut datagram);
        }
        if !datagram.is_empty() {
          datagrams.push(datagram);
        }
      }
      for _ in 0..self.params.junk_count {
        let size = if self.params.junk_max > self.params.junk_min {
          rand::random_range(self.params.junk_min..self.params.junk_max)
        } else {
          self.params.junk_min
        };
        if size > 0 {
          let mut junk = vec![0u8; usize::from(size)];
          rand::fill(&mut junk[..]);
          datagrams.push(junk);
        }
      }
    }

    let pad = usize::from(self.params.padding[kind.index()]);
    let mut datagram = vec![0u8; pad + packet.len()];
    rand::fill(&mut datagram[..pad]);
    let (head, message) = datagram.split_at_mut(pad);
    message.copy_from_slice(packet);
    message[..4].copy_from_slice(&self.params.headers[kind.index()].pick().to_le_bytes());
    if matches!(kind, Kind::Init | Kind::Response) {
      self.seal_macs(message);
    }
    if let (Some(key), Some(nonce)) = (&self.params.header_key, head.first_chunk()) {
      let covered = if kind == Kind::Transport {
        TRANSPORT_HEADER_SIZE
      } else {
        message.len()
      };
      header_cipher(key, nonce, &mut message[..covered]);
    }
    datagrams.push(datagram);
    datagrams
  }

  /// The plain WireGuard message in a datagram from the server, or `None`
  /// for one that carries none: a cookie reply (kept here), or noise.
  pub fn unwrap(&mut self, datagram: &[u8]) -> Option<Vec<u8>> {
    for kind in Kind::ALL {
      let pad = usize::from(self.params.padding[kind.index()]);
      let expected = pad + kind.size();
      let fits = match kind {
        Kind::Transport => datagram.len() >= expected,
        _ => {
          datagram.len() == expected || (self.params.random_trailers && datagram.len() > expected)
        }
      };
      if !fits {
        continue;
      }
      let end = if kind == Kind::Transport {
        datagram.len()
      } else {
        expected
      };
      let mut message = datagram[pad..end].to_vec();
      if let (Some(key), Some(nonce)) = (&self.params.header_key, datagram.first_chunk()) {
        let covered = if kind == Kind::Transport {
          TRANSPORT_HEADER_SIZE
        } else {
          message.len()
        };
        header_cipher(key, nonce, &mut message[..covered]);
      }
      let wire_type = u32::from_le_bytes([message[0], message[1], message[2], message[3]]);
      if !self.params.headers[kind.index()].contains(wire_type) {
        continue;
      }
      return match kind {
        Kind::Cookie => {
          self.take_cookie(&message);
          None
        }
        Kind::Init | Kind::Response => {
          let mac1_at = message.len() - 32;
          if keyed_mac(&self.recv_mac1_key, &message[..mac1_at]) != message[mac1_at..mac1_at + 16] {
            return None;
          }
          message[..4].copy_from_slice(&kind.wire_type().to_le_bytes());
          // boringtun checks MAC1 over the plain type; MAC2 it reads only
          // under load, which one server cannot cause.
          let mac1 = keyed_mac(&self.recv_mac1_key, &message[..mac1_at]);
          message[mac1_at..mac1_at + 16].copy_from_slice(&mac1);
          message[mac1_at + 16..].fill(0);
          Some(message)
        }
        Kind::Transport => {
          message[..4].copy_from_slice(&kind.wire_type().to_le_bytes());
          Some(message)
        }
      };
    }
    None
  }

  /// MAC1 and MAC2 over the message as it goes out, rewritten type included.
  fn seal_macs(&mut self, message: &mut [u8]) {
    let mac1_at = message.len() - 32;
    let mac1 = keyed_mac(&self.send_mac1_key, &message[..mac1_at]);
    message[mac1_at..mac1_at + 16].copy_from_slice(&mac1);
    let mac2 = match self.cookie {
      Some((cookie, at)) if at.elapsed() < COOKIE_LIFETIME => {
        keyed_mac(&cookie, &message[..mac1_at + 16])
      }
      _ => [0u8; 16],
    };
    message[mac1_at + 16..].copy_from_slice(&mac2);
    self.last_mac1 = Some(mac1);
  }

  /// A cookie reply: XChaCha20-Poly1305 over the cookie, keyed with the
  /// server's cookie key, with the MAC1 it answers as associated data.
  fn take_cookie(&mut self, message: &[u8]) {
    use chacha20poly1305::aead::{Aead, Payload};
    use chacha20poly1305::{XChaCha20Poly1305, XNonce};
    let Some(mac1) = self.last_mac1 else {
      return;
    };
    let Ok(nonce) = <&XNonce>::try_from(&message[8..32]) else {
      return;
    };
    let Ok(cipher) =
      <XChaCha20Poly1305 as chacha20poly1305::KeyInit>::new_from_slice(&self.cookie_key)
    else {
      return;
    };
    let opened = cipher.decrypt(
      nonce,
      Payload {
        msg: &message[32..],
        aad: &mac1,
      },
    );
    if let Ok(Ok(cookie)) = opened.map(<[u8; 16]>::try_from) {
      self.cookie = Some((cookie, Instant::now()));
    }
  }
}

/// AmneziaWG 3 header protection: ChaCha20 keyed with HeaderProtectionKey,
/// its nonce the datagram's first random bytes, from the start of the message.
fn header_cipher(key: &[u8; 32], nonce: &[u8; HEADER_NONCE_SIZE], data: &mut [u8]) {
  use chacha20::cipher::{KeyIvInit, StreamCipher};
  let mut cipher = chacha20::ChaCha20::new(key.into(), nonce.into());
  cipher.apply_keystream(data);
}

fn hash(label: &[u8], key: &[u8; 32]) -> [u8; 32] {
  let mut hasher = Blake2s256::new();
  Digest::update(&mut hasher, label);
  Digest::update(&mut hasher, key);
  hasher.finalize().into()
}

fn keyed_mac(key: &[u8], data: &[u8]) -> [u8; 16] {
  let Ok(mut mac) = Blake2sMac::<U16>::new_from_slice(key) else {
    return [0; 16];
  };
  Update::update(&mut mac, data);
  mac.finalize_fixed().into()
}

fn hex_bytes(hex: &str) -> Option<Vec<u8>> {
  if hex.is_empty() || !hex.len().is_multiple_of(2) {
    return None;
  }
  (0..hex.len())
    .step_by(2)
    .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
    .collect()
}

/// `on`, `off`, or a number where 0 is off, as amneziawg-tools reads it;
/// `true` and `false` too.
fn parse_flag(key: &str, value: &str) -> Result<bool, VpnError> {
  let value = value.trim().to_ascii_lowercase();
  match value.as_str() {
    "on" | "true" => Ok(true),
    "off" | "false" => Ok(false),
    number => number
      .parse::<u32>()
      .map(|n| n != 0)
      .map_err(|_| invalid(format!("{key} must be on or off, got {value:?}"))),
  }
}

fn invalid(message: String) -> VpnError {
  VpnError::InvalidWireGuard(message)
}

#[cfg(test)]
mod tests {
  use super::*;
  use boringtun::noise::{Tunn, TunnResult};
  use boringtun::x25519::{PublicKey, StaticSecret};

  fn interface(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
      .iter()
      .map(|(k, v)| (k.to_string(), v.to_string()))
      .collect()
  }

  fn params(pairs: &[(&str, &str)]) -> AmneziaParams {
    AmneziaParams::from_interface(&interface(pairs))
      .unwrap()
      .unwrap()
  }

  const AWG2: &[(&str, &str)] = &[
    ("Jc", "4"),
    ("Jmin", "40"),
    ("Jmax", "70"),
    ("S1", "52"),
    ("S2", "73"),
    ("S3", "21"),
    ("S4", "9"),
    ("H1", "1102345566-1102345600"),
    ("H2", "1931114211-1931114300"),
    ("H3", "300000-300099"),
    ("H4", "771122000-771122999"),
    ("I1", "<b 0xc0ff>< r 4><t><rc 3><rd 2><dz 2><d>"),
  ];

  #[test]
  fn reads_amneziawg_settings_and_skips_plain_wireguard() {
    let p = params(AWG2);
    assert_eq!((p.junk_count, p.junk_min, p.junk_max), (4, 40, 70));
    assert_eq!(p.padding, [52, 73, 21, 9]);
    assert_eq!(
      p.headers[0],
      HeaderRange {
        lo: 1102345566,
        hi: 1102345600
      }
    );
    assert_eq!(
      p.decoys,
      vec![vec![
        DecoyPart::Bytes(vec![0xc0, 0xff]),
        DecoyPart::Random(4),
        DecoyPart::Timestamp,
        DecoyPart::RandomLetters(3),
        DecoyPart::RandomDigits(2),
        DecoyPart::Zeros(2),
      ]]
    );
    // AmneziaWG 1: single header values.
    let v1 = params(&[("H1", "5"), ("H2", "6"), ("H3", "7"), ("H4", "8")]);
    assert_eq!(v1.headers[3], HeaderRange::single(8));
    // No settings, or the values of plain WireGuard, mean plain WireGuard.
    for plain in [
      &[][..],
      &[
        ("Jc", "0"),
        ("S1", "0"),
        ("H1", "1"),
        ("H4", "4"),
        ("I1", ""),
      ][..],
    ] {
      assert_eq!(
        AmneziaParams::from_interface(&interface(plain)).unwrap(),
        None
      );
    }
  }

  #[test]
  fn refuses_settings_no_server_could_match() {
    for (pairs, says) in [
      (&[("Jmin", "80"), ("Jmax", "10"), ("Jc", "3")][..], "Jmin"),
      (&[("Jc", "500")][..], "Jc"),
      (&[("H1", "10-20"), ("H2", "15")][..], "overlap"),
      (&[("H1", "20-10")][..], "ends before"),
      (&[("H3", "x")][..], "H3"),
      (&[("S1", "99999")][..], "S1"),
      (&[("I2", "<zz 3>")][..], "unknown tag"),
      (&[("I1", "<b 0xabc>")][..], "hex"),
      (&[("I1", "<r 4")][..], "closing"),
      (&[("RandomTrailers", "maybe")][..], "RandomTrailers"),
      (
        &[
          ("S1", "20"),
          ("S2", "20"),
          ("S3", "20"),
          ("S4", "4"),
          (
            "HeaderProtectionKey",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
          ),
        ][..],
        "S4",
      ),
    ] {
      let error = AmneziaParams::from_interface(&interface(pairs))
        .unwrap_err()
        .to_string();
      assert!(error.contains(says), "{pairs:?}: {error}");
    }
  }

  struct Peer {
    tunn: Tunn,
    link: Obfuscator,
    public: PublicKey,
  }

  /// A client and a server, each boringtun behind an obfuscator, as an
  /// AmneziaWG server runs it.
  fn pair(p: &AmneziaParams) -> (Peer, Peer) {
    let client_secret = StaticSecret::from(rand::random::<[u8; 32]>());
    let server_secret = StaticSecret::from(rand::random::<[u8; 32]>());
    let client_public = PublicKey::from(&client_secret);
    let server_public = PublicKey::from(&server_secret);
    let client = Peer {
      tunn: Tunn::new(client_secret, server_public, None, None, 1, None),
      link: Obfuscator::new(
        p.clone(),
        client_public.as_bytes(),
        server_public.as_bytes(),
      ),
      public: client_public,
    };
    let server = Peer {
      tunn: Tunn::new(server_secret, client_public, None, None, 2, None),
      link: Obfuscator::new(
        p.clone(),
        server_public.as_bytes(),
        client_public.as_bytes(),
      ),
      public: server_public,
    };
    (client, server)
  }

  /// Delivers datagrams, answers each, and returns what the far side got as
  /// IP packets.
  fn deliver(datagrams: Vec<Vec<u8>>, to: &mut Peer, from: &mut Peer) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    let mut replies = Vec::new();
    for datagram in datagrams {
      let Some(message) = to.link.unwrap(&datagram) else {
        continue;
      };
      let mut dst = vec![0u8; 2048];
      match to.tunn.decapsulate(None, &message, &mut dst) {
        TunnResult::WriteToNetwork(reply) => replies.extend(to.link.wrap(reply)),
        TunnResult::WriteToTunnelV4(data, _) => packets.push(data.to_vec()),
        _ => {}
      }
    }
    if !replies.is_empty() {
      packets.extend(deliver(replies, from, to));
    }
    packets
  }

  fn ipv4_packet(payload: &[u8]) -> Vec<u8> {
    let total = 20 + payload.len();
    let mut packet = vec![
      0x45,
      0,
      (total >> 8) as u8,
      total as u8,
      0,
      0,
      0,
      0,
      64,
      17,
      0,
      0,
    ];
    packet.extend_from_slice(&[10, 0, 0, 2, 10, 0, 0, 1]);
    packet.extend_from_slice(payload);
    packet
  }

  fn handshake_and_send(p: &AmneziaParams) -> Vec<Vec<u8>> {
    let (mut client, mut server) = pair(p);
    let mut dst = vec![0u8; 2048];
    let TunnResult::WriteToNetwork(init) = client.tunn.format_handshake_initiation(&mut dst, true)
    else {
      panic!("no initiation");
    };
    let on_wire = client.link.wrap(init);
    let decoys = p.decoys.len();
    let junk = usize::from(p.junk_count);
    assert_eq!(on_wire.len(), decoys + junk + 1);
    for datagram in &on_wire[decoys..decoys + junk] {
      let size = datagram.len() as u16;
      assert!(p.junk_min <= size && size <= p.junk_max.max(p.junk_min));
    }
    // Nothing on the wire looks like a plain initiation.
    for datagram in &on_wire {
      assert!(!(datagram.len() == INIT_SIZE && datagram[..4] == [1, 0, 0, 0]));
    }
    assert_eq!(
      on_wire.last().unwrap().len(),
      usize::from(p.padding[0]) + INIT_SIZE
    );
    deliver(on_wire, &mut server, &mut client);
    assert!(client.tunn.time_since_last_handshake().is_some());

    let payload = ipv4_packet(b"through the tunnel");
    let mut dst = vec![0u8; 2048];
    let TunnResult::WriteToNetwork(data) = client.tunn.encapsulate(&payload, &mut dst) else {
      panic!("no transport message");
    };
    let datagrams = client.link.wrap(data);
    assert_eq!(datagrams.len(), 1);
    if p.headers[3] != HeaderRange::single(4) {
      assert_ne!(datagrams[0][usize::from(p.padding[3])..][..4], [4, 0, 0, 0]);
    }
    let received = deliver(datagrams, &mut server, &mut client);
    assert_eq!(received, vec![payload]);
    received
  }

  #[test]
  fn a_handshake_and_data_cross_the_obfuscation() {
    handshake_and_send(&params(AWG2));
    handshake_and_send(&params(&[
      ("Jc", "2"),
      ("Jmin", "10"),
      ("Jmax", "10"),
      ("H1", "1"),
      ("H2", "2"),
      ("H3", "3"),
      ("H4", "4"),
      ("S1", "15"),
      ("S2", "30"),
    ]));
  }

  #[test]
  fn header_protection_hides_every_header() {
    let mut pairs: Vec<_> = AWG2
      .iter()
      .filter(|(key, _)| *key != "S4")
      .copied()
      .collect();
    pairs.push(("S4", "16"));
    pairs.push((
      "HeaderProtectionKey",
      "Ix8iRq3kbBl4rS3ApV1rHNqbt5H9t2sK2nYKs3W0/yE=",
    ));
    let p = params(&pairs);
    assert!(p.header_key.is_some());
    handshake_and_send(&p);
  }

  #[test]
  fn handshake_messages_with_random_trailers_are_read() {
    let mut p = params(AWG2);
    p.random_trailers = true;
    let (mut client, mut server) = pair(&p);
    let mut dst = vec![0u8; 2048];
    let TunnResult::WriteToNetwork(init) = client.tunn.format_handshake_initiation(&mut dst, true)
    else {
      panic!("no initiation");
    };
    let mut on_wire = client.link.wrap(init);
    on_wire.last_mut().unwrap().extend_from_slice(&[0xab; 17]);
    deliver(on_wire, &mut server, &mut client);
    assert!(client.tunn.time_since_last_handshake().is_some());
  }

  #[test]
  fn a_tampered_handshake_is_dropped() {
    let p = params(AWG2);
    let (mut client, mut server) = pair(&p);
    let mut dst = vec![0u8; 2048];
    let TunnResult::WriteToNetwork(init) = client.tunn.format_handshake_initiation(&mut dst, true)
    else {
      panic!("no initiation");
    };
    let mut datagram = client.link.wrap(init).pop().unwrap();
    let at = usize::from(p.padding[0]) + 8;
    datagram[at] ^= 1;
    assert_eq!(server.link.unwrap(&datagram), None);
    // Noise of no known shape is dropped too.
    assert_eq!(server.link.unwrap(&[0u8; 10]), None);
  }

  #[test]
  fn a_cookie_reply_signs_the_next_initiation() {
    use chacha20poly1305::aead::{Aead, Payload};
    use chacha20poly1305::{KeyInit as _, XChaCha20Poly1305, XNonce};
    let p = params(AWG2);
    let (mut client, server) = pair(&p);
    let server_public = server.public;
    let mut dst = vec![0u8; 2048];
    let TunnResult::WriteToNetwork(init) = client.tunn.format_handshake_initiation(&mut dst, true)
    else {
      panic!("no initiation");
    };
    client.link.wrap(init);
    let mac1 = client.link.last_mac1.unwrap();

    // The server's reply: the cookie sealed with its cookie key over our MAC1.
    let cookie: [u8; 16] = rand::random();
    let nonce: [u8; 24] = rand::random();
    let sealed = XChaCha20Poly1305::new_from_slice(&hash(LABEL_COOKIE, server_public.as_bytes()))
      .unwrap()
      .encrypt(
        &XNonce::from(nonce),
        Payload {
          msg: &cookie,
          aad: &mac1,
        },
      )
      .unwrap();
    let pad = usize::from(p.padding[2]);
    let mut reply = vec![0u8; pad];
    reply.extend_from_slice(&p.headers[2].lo.to_le_bytes());
    reply.extend_from_slice(&1u32.to_le_bytes());
    reply.extend_from_slice(&nonce);
    reply.extend_from_slice(&sealed);
    assert_eq!(client.link.unwrap(&reply), None);

    let TunnResult::WriteToNetwork(init) = client.tunn.format_handshake_initiation(&mut dst, true)
    else {
      panic!("no initiation");
    };
    let datagram = client.link.wrap(init).pop().unwrap();
    let message = &datagram[usize::from(p.padding[0])..];
    assert_eq!(&message[132..], &keyed_mac(&cookie, &message[..132]));
  }
}
