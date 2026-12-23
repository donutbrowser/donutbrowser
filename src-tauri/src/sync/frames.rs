//! Many small files in one request body: for each a header length (four
//! bytes, big-endian), a JSON header, then as many bytes as its `size` says.
//! The whole body may be one zstd stream.

use super::types::{SyncError, SyncResult};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::io::Read;

pub const MEDIA_TYPE: &str = "application/x-donut-frames";
/// The header a compressed answer carries: a plain `Content-Encoding` could
/// be undone on the way.
pub const ENCODING_HEADER: &str = "x-donut-encoding";
/// Low enough to keep up with a fast link.
const LEVEL: i32 = 3;
const MAX_HEADER: usize = 16 * 1024;
/// More than any answer holds: a body that grows past it is not one.
const MAX_BODY: u64 = 64 * 1024 * 1024;

fn invalid(what: impl std::fmt::Display) -> SyncError {
  // A cut or garbled answer is worth another try.
  SyncError::NetworkError(format!("The sync server gave an incomplete batch: {what}"))
}

/// Adds one file to `body`.
pub fn push(body: &mut Vec<u8>, header: &impl Serialize, data: &[u8]) -> SyncResult<()> {
  let header =
    serde_json::to_vec(header).map_err(|e| SyncError::SerializationError(e.to_string()))?;
  body.extend_from_slice(&(header.len() as u32).to_be_bytes());
  body.extend_from_slice(&header);
  body.extend_from_slice(data);
  Ok(())
}

pub fn compress(body: &[u8]) -> SyncResult<Vec<u8>> {
  zstd::bulk::compress(body, LEVEL).map_err(|e| SyncError::IoError(format!("zstd failed: {e}")))
}

/// The files of a whole body. `size_of` tells how many bytes follow a header.
pub fn read_all<H: DeserializeOwned>(
  body: &[u8],
  compressed: bool,
  size_of: impl Fn(&H) -> u64,
) -> SyncResult<Vec<(H, Vec<u8>)>> {
  let mut plain = Vec::new();
  let body = if compressed {
    zstd::Decoder::new(body)
      .and_then(|decoder| decoder.take(MAX_BODY).read_to_end(&mut plain))
      .map_err(invalid)?;
    plain.as_slice()
  } else {
    body
  };
  let mut rest = body;
  let mut files = Vec::new();
  while !rest.is_empty() {
    let (length, after) = rest.split_first_chunk().ok_or_else(|| invalid("cut"))?;
    let length = u32::from_be_bytes(*length) as usize;
    if length > MAX_HEADER {
      return Err(invalid("header too long"));
    }
    let (header, after) = after
      .split_at_checked(length)
      .ok_or_else(|| invalid("cut"))?;
    let header: H = serde_json::from_slice(header).map_err(invalid)?;
    let size = usize::try_from(size_of(&header)).map_err(invalid)?;
    let (data, after) = after.split_at_checked(size).ok_or_else(|| invalid("cut"))?;
    files.push((header, data.to_vec()));
    rest = after;
  }
  Ok(files)
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde::Deserialize;

  #[derive(Debug, PartialEq, Serialize, Deserialize)]
  struct Header {
    key: String,
    size: u64,
  }

  fn header(key: &str, size: u64) -> Header {
    Header {
      key: key.to_string(),
      size,
    }
  }

  fn body() -> Vec<u8> {
    let mut body = Vec::new();
    push(&mut body, &header("a", 3), b"abc").unwrap();
    push(&mut body, &header("empty", 0), b"").unwrap();
    push(&mut body, &header("b", 1), b"z").unwrap();
    body
  }

  fn read(body: &[u8], compressed: bool) -> SyncResult<Vec<(Header, Vec<u8>)>> {
    read_all(body, compressed, |h: &Header| h.size)
  }

  #[test]
  fn files_come_back_as_they_were_sent() {
    let expected = [
      (header("a", 3), b"abc".to_vec()),
      (header("empty", 0), Vec::new()),
      (header("b", 1), b"z".to_vec()),
    ];
    assert_eq!(read(&body(), false).unwrap(), expected);
    let compressed = compress(&body()).unwrap();
    assert_eq!(read(&compressed, true).unwrap(), expected);
  }

  #[test]
  fn a_cut_or_garbled_body_is_a_failure_worth_a_retry() {
    let body = body();
    for end in [2, 5, body.len() - 1] {
      let error = read(&body[..end], false).unwrap_err();
      assert!(!error.is_refusal(), "{error}");
    }
    assert!(read(&[0xff; 8], false).is_err());
    assert!(read(b"not zstd", true).is_err());
  }
}
