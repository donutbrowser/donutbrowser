//! CPace, a password-authenticated key exchange: draft-irtf-cfrg-cpace-21,
//! suite CPACE-RISTR255-SHA512, with an initiator and a responder and the key
//! confirmation of its section 10.4. Two sides that know the same few digits
//! prove it to each other. Whoever listens, or carries the messages, learns
//! nothing to search the digits with, and whoever guesses has one guess.
//!
//! The group and the hash come from their libraries. What is here is the
//! framing of the draft, and `cpace-vector.json` has its test vectors. The
//! website has the same in `lib/chat-sync/cpace.ts`.

use curve25519_dalek::ristretto::{CompressedRistretto, RistrettoPoint};
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::IsIdentity;
use rand::RngExt;
use ring::{hkdf, hmac};
use sha2::{Digest, Sha512};
use zeroize::Zeroizing;

const DSI: &[u8] = b"CPaceRistretto255";
const DSI_ISK: &[u8] = b"CPaceRistretto255_ISK";
/// The input block of SHA-512.
const BLOCK: usize = 128;
/// The bits of a scalar in its last byte: 252 in all.
const TOP_BITS: u8 = 0x0f;

pub type Bytes32 = [u8; 32];

/// `prepend_len`: the length in LEB128, then the bytes.
fn put(out: &mut Vec<u8>, part: &[u8]) {
  let mut left = part.len();
  while left > 0x7f {
    out.push((left & 0x7f) as u8 | 0x80);
    left >>= 7;
  }
  out.push(left as u8);
  out.extend_from_slice(part);
}

pub fn lv_cat(parts: &[&[u8]]) -> Vec<u8> {
  let mut out = Vec::new();
  for part in parts {
    put(&mut out, part);
  }
  out
}

/// What both sides know before the first message.
pub struct Setup<'a> {
  pub password: &'a [u8],
  /// Who the two sides are.
  pub channel: &'a [u8],
  /// Never used before.
  pub session: &'a [u8],
}

fn generator(setup: &Setup) -> RistrettoPoint {
  let used = lv_cat(&[setup.password]).len() + lv_cat(&[DSI]).len() + 1;
  let zeros = vec![0u8; BLOCK.saturating_sub(used)];
  let parts = [DSI, setup.password, &zeros, setup.channel, setup.session];
  let text = Zeroizing::new(lv_cat(&parts));
  let hash: Zeroizing<[u8; 64]> = Zeroizing::new(Sha512::digest(&*text).into());
  RistrettoPoint::from_uniform_bytes(&hash)
}

/// One side's part of a run. It is good for one answer and then gone.
pub struct Share {
  secret: Zeroizing<Scalar>,
  pub public: Bytes32,
}

impl Share {
  pub fn new(setup: &Setup) -> Self {
    let mut bytes: Zeroizing<Bytes32> = Zeroizing::new(rand::rng().random());
    bytes[31] &= TOP_BITS;
    Self::with(setup, &bytes)
  }

  pub(super) fn with(setup: &Setup, secret: &Bytes32) -> Self {
    let secret = Zeroizing::new(Scalar::from_bytes_mod_order(*secret));
    let public = (generator(setup) * *secret).compress().to_bytes();
    Self { secret, public }
  }
}

/// `scalar_mult_vfy`, with None for the neutral element: the run then stops.
fn secret_point(secret: &Scalar, theirs: &Bytes32) -> Option<Zeroizing<Bytes32>> {
  let theirs = CompressedRistretto(*theirs).decompress()?;
  let point = Zeroizing::new(theirs * secret);
  (!point.is_identity()).then(|| Zeroizing::new(point.compress().to_bytes()))
}

/// What a side sends beside its share, authenticated by the run.
#[derive(Clone, Copy)]
pub struct Message<'a> {
  pub share: &'a Bytes32,
  pub data: &'a [u8],
}

impl Message<'_> {
  fn text(&self) -> Vec<u8> {
    lv_cat(&[self.share, self.data])
  }
}

fn session_key(
  session: &[u8],
  secret: &Bytes32,
  initiator: Message,
  responder: Message,
) -> Zeroizing<[u8; 64]> {
  // One allocation, so that no part of it stays behind in a smaller one.
  let sides = [initiator.text(), responder.text()].concat();
  let start = Zeroizing::new(lv_cat(&[DSI_ISK, session, secret]));
  let mut hash = Sha512::new();
  hash.update(&*start);
  hash.update(sides);
  Zeroizing::new(hash.finalize().into())
}

/// The key that both sides reach when they knew the same digits. It makes and
/// checks the words that prove so, and other keys come from it.
pub struct Confirm {
  isk: Zeroizing<[u8; 64]>,
  key: hmac::Key,
  initiator: Vec<u8>,
  responder: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
  Initiator,
  Responder,
}

impl Confirm {
  /// None when the other share cannot be from anybody honest.
  pub fn new(
    session: &[u8],
    ours: Role,
    share: Share,
    initiator: Message,
    responder: Message,
  ) -> Option<Self> {
    let theirs = match ours {
      Role::Initiator => responder.share,
      Role::Responder => initiator.share,
    };
    let secret = secret_point(&share.secret, theirs)?;
    let isk = session_key(session, &secret, initiator, responder);
    let mut mac = Sha512::new();
    mac.update(b"CPaceMac");
    mac.update(session);
    mac.update(*isk);
    let mac: Zeroizing<[u8; 64]> = Zeroizing::new(mac.finalize().into());
    Some(Self {
      isk,
      key: hmac::Key::new(hmac::HMAC_SHA512, &*mac),
      initiator: initiator.text(),
      responder: responder.text(),
    })
  }

  fn text(&self, role: Role) -> &[u8] {
    match role {
      Role::Initiator => &self.initiator,
      Role::Responder => &self.responder,
    }
  }

  /// A key of this run for one purpose: HKDF-SHA256 over the ISK.
  pub fn derive(&self, purpose: &[u8]) -> Option<Zeroizing<Bytes32>> {
    struct Len32;
    impl hkdf::KeyType for Len32 {
      fn len(&self) -> usize {
        32
      }
    }
    let mut key = Zeroizing::new([0u8; 32]);
    let run = hkdf::Salt::new(hkdf::HKDF_SHA256, &[]).extract(&*self.isk);
    run
      .expand(&[purpose], Len32)
      .and_then(|okm| okm.fill(&mut *key))
      .ok()?;
    Some(key)
  }

  /// The word of `role` that it knew the digits.
  pub fn tag(&self, role: Role) -> Vec<u8> {
    hmac::sign(&self.key, self.text(role)).as_ref().to_vec()
  }

  pub fn proves(&self, role: Role, tag: &[u8]) -> bool {
    hmac::verify(&self.key, self.text(role), tag).is_ok()
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::Value;

  fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
      .step_by(2)
      .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
      .collect()
  }

  fn vector(path: &str) -> Vec<u8> {
    let all: Value = serde_json::from_str(include_str!("cpace-vector.json")).unwrap();
    unhex(all.pointer(path).and_then(Value::as_str).expect(path))
  }

  fn vector32(path: &str) -> Bytes32 {
    vector(path).try_into().unwrap()
  }

  #[test]
  fn the_vectors_of_the_draft_come_out() {
    let (password, channel, session) = (vector("/password"), vector("/ci"), vector("/sid"));
    let setup = Setup {
      password: &password,
      channel: &channel,
      session: &session,
    };
    assert_eq!(
      generator(&setup).compress().to_bytes(),
      vector32("/generator")
    );
    let a = Share::with(&setup, &vector32("/ya"));
    let b = Share::with(&setup, &vector32("/yb"));
    assert_eq!(a.public, vector32("/shareA"));
    assert_eq!(b.public, vector32("/shareB"));
    let secret = secret_point(&a.secret, &b.public).unwrap();
    assert_eq!(*secret, vector32("/secret"));
    assert_eq!(secret_point(&b.secret, &a.public).as_ref(), Some(&secret));
    let (ad_a, ad_b) = (vector("/adA"), vector("/adB"));
    let key = session_key(
      &session,
      &secret,
      Message {
        share: &a.public,
        data: &ad_a,
      },
      Message {
        share: &b.public,
        data: &ad_b,
      },
    );
    assert_eq!(key.to_vec(), vector("/isk"));
  }

  #[test]
  fn a_share_that_is_no_point_or_the_neutral_one_ends_the_run() {
    let secret = Scalar::from_bytes_mod_order(vector32("/valid/s"));
    assert_eq!(
      secret_point(&secret, &vector32("/valid/x")),
      Some(Zeroizing::new(vector32("/valid/result")))
    );
    for bad in ["/invalid/0", "/invalid/1"] {
      assert_eq!(secret_point(&secret, &vector32(bad)), None, "{bad}");
    }
  }

  #[test]
  fn a_long_part_has_its_length_in_leb128() {
    let long = vec![7u8; 300];
    let framed = lv_cat(&[b"a", &long]);
    assert_eq!(&framed[..4], &[1, b'a', 0xac, 0x02]);
    assert_eq!(framed.len(), 2 + 2 + 300);
  }
}
