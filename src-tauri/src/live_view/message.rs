//! The binary messages of the live pictures. `src/lib/live-picture-message.ts`
//! reads this layout, little endian: kind (1 byte), profile id (16), page width
//! (2), page height (2), age in milliseconds (4), live (1), length of the host
//! (2), the host, then the JPEG.

use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
  Picture = 1,
  /// The site or whether the picture is live changed, not the picture.
  State = 2,
  /// The browser closed: nothing to show any more.
  Gone = 3,
}

pub struct Message<'a> {
  pub kind: Kind,
  pub profile: Uuid,
  pub page: (u16, u16),
  pub age_ms: u32,
  pub live: bool,
  pub host: &'a str,
  pub jpeg: &'a [u8],
}

impl Message<'_> {
  pub fn bytes(&self) -> Vec<u8> {
    let host = self.host.as_bytes();
    // No host name is longer than 253 bytes.
    let host = &host[..host.len().min(253)];
    let mut out = Vec::with_capacity(28 + host.len() + self.jpeg.len());
    out.push(self.kind as u8);
    out.extend_from_slice(self.profile.as_bytes());
    out.extend_from_slice(&self.page.0.to_le_bytes());
    out.extend_from_slice(&self.page.1.to_le_bytes());
    out.extend_from_slice(&self.age_ms.to_le_bytes());
    out.push(u8::from(self.live));
    out.extend_from_slice(&(host.len() as u16).to_le_bytes());
    out.extend_from_slice(host);
    out.extend_from_slice(self.jpeg);
    out
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// The same bytes are read in `src/lib/live-pictures.test.mjs`.
  #[test]
  fn the_layout_is_the_one_the_page_reads() {
    let bytes = Message {
      kind: Kind::Picture,
      profile: Uuid::parse_str("00112233-4455-6677-8899-aabbccddeeff").unwrap(),
      page: (1280, 800),
      age_ms: 1500,
      live: true,
      host: "shop.test",
      jpeg: &[0xff, 0xd8],
    }
    .bytes();
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(
      hex,
      "0100112233445566778899aabbccddeeff00052003dc050000010900\
       73686f702e74657374ffd8"
    );
  }
}
