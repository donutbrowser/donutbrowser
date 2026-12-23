//! Many small files in one body: for each, `u32` big-endian header length,
//! the header as JSON, then `header.size` bytes. The whole body may be one
//! zstd stream.

use std::io::Write;

use bytes::Bytes;
use serde_json::{Map, Value};
use zstd::stream::raw::{DParameter, Decoder, InBuffer, Operation, OutBuffer};

pub const MEDIA_TYPE: &str = "application/x-donut-frames";
pub const MAX_HEADER: usize = 16 * 1024;
pub const MAX_ITEM: usize = 1024 * 1024;
pub const MAX_ITEMS: usize = 500;
/// Decoded bytes in one body, headers included.
pub const MAX_BODY: usize = 32 * 1024 * 1024;
const ZSTD_LEVEL: i32 = 3;
/// The largest window a stream may ask for (8 MiB): the decoder allocates
/// what the stream's header says.
const MAX_WINDOW_LOG: u32 = 23;
const DECODE_CHUNK: usize = 64 * 1024;

#[derive(Debug, PartialEq)]
pub enum FrameError {
  /// A limit was passed.
  TooLarge(&'static str),
  Invalid(&'static str),
}

#[derive(Debug, PartialEq)]
pub struct Frame {
  pub header: Map<String, Value>,
  pub bytes: Vec<u8>,
}

enum Part {
  Length,
  Header(usize),
  Body(Map<String, Value>, usize),
}

struct Zstd {
  decoder: Decoder<'static>,
  /// Between two zstd frames: the stream may end here.
  complete: bool,
  /// The last output filled its buffer, so there may be more.
  full: bool,
}

/// Reads frames from a body as it arrives, and refuses it at the first byte
/// over a limit.
pub struct FrameReader {
  zstd: Option<Zstd>,
  part: Part,
  buffer: Vec<u8>,
  /// Compressed bytes so far.
  received: usize,
  decoded: usize,
  frames: Vec<Frame>,
}

impl FrameReader {
  pub fn new(zstd: bool) -> std::io::Result<Self> {
    let zstd = match zstd {
      true => {
        let mut decoder = Decoder::new()?;
        decoder.set_parameter(DParameter::WindowLogMax(MAX_WINDOW_LOG))?;
        Some(Zstd {
          decoder,
          complete: true,
          full: false,
        })
      }
      false => None,
    };
    Ok(Self {
      zstd,
      part: Part::Length,
      buffer: Vec::new(),
      received: 0,
      decoded: 0,
      frames: Vec::new(),
    })
  }

  /// Decoded bytes so far.
  pub fn decoded(&self) -> usize {
    self.decoded
  }

  /// Takes some of `chunk`, decoding at most `DECODE_CHUNK` bytes, so the
  /// caller can make room as they come. Returns what is left to give it.
  pub fn push<'a>(&mut self, chunk: &'a [u8]) -> Result<&'a [u8], FrameError> {
    let Some(zstd) = &mut self.zstd else {
      let (now, rest) = chunk.split_at(chunk.len().min(DECODE_CHUNK));
      self.feed(now)?;
      return Ok(rest);
    };
    let mut out = vec![0u8; DECODE_CHUNK];
    let mut input = InBuffer::around(chunk);
    let mut output = OutBuffer::around(out.as_mut_slice());
    let hint = zstd
      .decoder
      .run(&mut input, &mut output)
      .map_err(|_| FrameError::Invalid("the body is not valid zstd"))?;
    let (used, written) = (input.pos(), output.pos());
    zstd.complete = hint == 0;
    zstd.full = written == DECODE_CHUNK && !zstd.complete;
    // Compressed bytes that decode to nothing count too.
    self.received += used;
    if self.received > MAX_BODY {
      return Err(FrameError::TooLarge("the body is too large"));
    }
    self.feed(&out[..written])?;
    Ok(&chunk[used..])
  }

  /// Whether the decoder holds bytes of what it was already given.
  pub fn holds_more(&self) -> bool {
    self.zstd.as_ref().is_some_and(|zstd| zstd.full)
  }

  fn feed(&mut self, mut data: &[u8]) -> Result<(), FrameError> {
    self.decoded += data.len();
    if self.decoded > MAX_BODY {
      return Err(FrameError::TooLarge("the decoded body is too large"));
    }
    while !data.is_empty() {
      let wanted = match self.part {
        Part::Length => 4,
        Part::Header(length) | Part::Body(_, length) => length,
      };
      let (taken, rest) = data.split_at((wanted - self.buffer.len()).min(data.len()));
      self.buffer.extend_from_slice(taken);
      data = rest;
      if self.buffer.len() == wanted {
        self.finish_part()?;
      }
    }
    Ok(())
  }

  fn finish_part(&mut self) -> Result<(), FrameError> {
    let bytes = std::mem::take(&mut self.buffer);
    self.part = match std::mem::replace(&mut self.part, Part::Length) {
      Part::Length => {
        let length = u32::from_be_bytes(bytes.try_into().expect("four bytes")) as usize;
        match length {
          0 => return Err(FrameError::Invalid("a frame has no header")),
          _ if length > MAX_HEADER => {
            return Err(FrameError::TooLarge("a frame header is too large"));
          }
          _ => Part::Header(length),
        }
      }
      Part::Header(_) => {
        if self.frames.len() == MAX_ITEMS {
          return Err(FrameError::TooLarge("the body has too many items"));
        }
        let header: Map<String, Value> = serde_json::from_slice(&bytes)
          .map_err(|_| FrameError::Invalid("a frame header is not a JSON object"))?;
        let size = header
          .get("size")
          .and_then(Value::as_u64)
          .ok_or(FrameError::Invalid("a frame header has no size"))?;
        match size {
          0 => {
            self.frames.push(Frame {
              header,
              bytes: Vec::new(),
            });
            Part::Length
          }
          _ if size > MAX_ITEM as u64 => return Err(FrameError::TooLarge("an item is too large")),
          _ => Part::Body(header, size as usize),
        }
      }
      Part::Body(header, _) => {
        self.frames.push(Frame { header, bytes });
        Part::Length
      }
    };
    Ok(())
  }

  /// The frames, once the body has ended.
  pub fn finish(self) -> Result<Vec<Frame>, FrameError> {
    let whole = self.zstd.is_none_or(|zstd| zstd.complete)
      && matches!(self.part, Part::Length)
      && self.buffer.is_empty();
    match whole {
      true => Ok(self.frames),
      false => Err(FrameError::Invalid("the body was cut off")),
    }
  }
}

/// Writes frames, each as bytes that can be sent at once.
pub enum FrameWriter {
  Plain,
  Zstd(zstd::stream::write::Encoder<'static, Vec<u8>>),
}

impl FrameWriter {
  pub fn new(zstd: bool) -> std::io::Result<Self> {
    Ok(match zstd {
      true => Self::Zstd(zstd::stream::write::Encoder::new(Vec::new(), ZSTD_LEVEL)?),
      false => Self::Plain,
    })
  }

  pub fn frame(&mut self, header: &Value, bytes: &[u8]) -> std::io::Result<Bytes> {
    let header = header.to_string();
    let mut start = Vec::with_capacity(4 + header.len() + bytes.len());
    start.extend_from_slice(&(header.len() as u32).to_be_bytes());
    start.extend_from_slice(header.as_bytes());
    match self {
      Self::Plain => {
        start.extend_from_slice(bytes);
        Ok(start.into())
      }
      Self::Zstd(encoder) => {
        encoder.write_all(&start)?;
        encoder.write_all(bytes)?;
        encoder.flush()?;
        Ok(std::mem::take(encoder.get_mut()).into())
      }
    }
  }

  /// What is left to send after the last frame.
  pub fn finish(self) -> std::io::Result<Bytes> {
    match self {
      Self::Plain => Ok(Bytes::new()),
      Self::Zstd(encoder) => encoder.finish().map(Bytes::from),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  fn encode(zstd: bool, items: &[(Value, Vec<u8>)]) -> Vec<u8> {
    let mut writer = FrameWriter::new(zstd).unwrap();
    let mut out = Vec::new();
    for (header, bytes) in items {
      out.extend_from_slice(&writer.frame(header, bytes).unwrap());
    }
    out.extend_from_slice(&writer.finish().unwrap());
    out
  }

  fn decode(zstd: bool, body: &[u8], chunk: usize) -> Result<Vec<Frame>, FrameError> {
    let mut reader = FrameReader::new(zstd).unwrap();
    for part in body.chunks(chunk) {
      push_all(&mut reader, part)?;
    }
    reader.finish()
  }

  fn push_all(reader: &mut FrameReader, mut chunk: &[u8]) -> Result<(), FrameError> {
    while !chunk.is_empty() || reader.holds_more() {
      chunk = reader.push(chunk)?;
    }
    Ok(())
  }

  fn items() -> Vec<(Value, Vec<u8>)> {
    vec![
      (json!({ "key": "a", "size": 5 }), b"hello".to_vec()),
      (json!({ "key": "empty", "size": 0 }), Vec::new()),
      (
        json!({ "key": "big", "size": 300_000 }),
        (0..300_000u32).map(|i| ((i * 7919) >> 3) as u8).collect(),
      ),
    ]
  }

  #[test]
  fn frames_round_trip_whole_and_in_pieces() {
    for zstd in [false, true] {
      let body = encode(zstd, &items());
      for chunk in [1, 7, 4096, body.len()] {
        let frames = decode(zstd, &body, chunk).unwrap();
        let read: Vec<(Value, Vec<u8>)> = frames
          .into_iter()
          .map(|f| (Value::Object(f.header), f.bytes))
          .collect();
        assert_eq!(read, items(), "zstd={zstd} chunk={chunk}");
      }
      assert_eq!(decode(zstd, &encode(zstd, &[]), 9).unwrap(), Vec::new());
    }
  }

  #[test]
  fn a_cut_body_is_refused() {
    for zstd in [false, true] {
      let body = encode(zstd, &items());
      for keep in [1, 3, 10, body.len() / 2, body.len() - 1] {
        assert_eq!(
          decode(zstd, &body[..keep], 1000),
          Err(FrameError::Invalid("the body was cut off")),
          "zstd={zstd} keep={keep}"
        );
      }
    }
  }

  #[test]
  fn each_limit_is_enforced_while_reading() {
    let too_large = |body: &[u8]| {
      let mut reader = FrameReader::new(false).unwrap();
      matches!(push_all(&mut reader, body), Err(FrameError::TooLarge(_)))
    };
    assert!(too_large(&(MAX_HEADER as u32 + 1).to_be_bytes()));
    assert!(!too_large(&(MAX_HEADER as u32).to_be_bytes()));
    // The header alone is enough to refuse the item.
    let header = |size: usize| {
      let text = json!({ "size": size }).to_string();
      [&(text.len() as u32).to_be_bytes(), text.as_bytes()].concat()
    };
    assert!(too_large(&header(MAX_ITEM + 1)));
    assert!(!too_large(&header(MAX_ITEM)));
    assert!(!too_large(&header(0).repeat(MAX_ITEMS)));
    assert!(too_large(&header(0).repeat(MAX_ITEMS + 1)));
    let item = [header(MAX_ITEM), vec![0; MAX_ITEM]].concat();
    assert!(!too_large(&item.repeat(31)));
    assert!(too_large(&item.repeat(32)));
  }

  #[test]
  fn a_decompression_bomb_stops_at_the_limit() {
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap();
    let text = json!({ "size": MAX_ITEM }).to_string();
    let zeros = vec![0; MAX_ITEM];
    for _ in 0..400 {
      encoder
        .write_all(&(text.len() as u32).to_be_bytes())
        .unwrap();
      encoder.write_all(text.as_bytes()).unwrap();
      encoder.write_all(&zeros).unwrap();
    }
    let bomb = encoder.finish().unwrap();
    assert!(bomb.len() < 100_000);
    let mut reader = FrameReader::new(true).unwrap();
    assert_eq!(
      push_all(&mut reader, &bomb),
      Err(FrameError::TooLarge("the decoded body is too large"))
    );
    assert!(reader.decoded() <= MAX_BODY + DECODE_CHUNK);

    // A stream whose header asks for a 128 MiB window is refused unread.
    let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), 3).unwrap();
    encoder.window_log(27).unwrap();
    encoder.write_all(b"x").unwrap();
    encoder.flush().unwrap();
    assert!(matches!(
      FrameReader::new(true)
        .unwrap()
        .push(&encoder.finish().unwrap()),
      Err(FrameError::Invalid(_))
    ));
  }

  #[test]
  fn what_is_not_a_frame_is_refused() {
    assert!(matches!(
      decode(false, &[0, 0, 0, 0], 4),
      Err(FrameError::Invalid(_))
    ));
    assert!(matches!(
      decode(false, b"\0\0\0\x02[]", 4),
      Err(FrameError::Invalid(_))
    ));
    assert!(matches!(
      decode(false, b"\0\0\0\x02{}", 4),
      Err(FrameError::Invalid(_))
    ));
    assert!(matches!(
      decode(true, b"plain text, not zstd", 4),
      Err(FrameError::Invalid(_))
    ));
  }
}
