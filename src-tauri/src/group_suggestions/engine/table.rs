//! The table of static word vectors of the template search
//! (`templates/search/table.bin`), read as `src/lib/template-search.ts` reads it.

use std::collections::HashMap;

pub const SIZE: usize = 256;
pub type Vector = [f32; SIZE];

pub struct Table<'a> {
  pieces: HashMap<Vec<u8>, u32>,
  /// How likely each piece is.
  scores: Vec<f32>,
  codes: &'a [u8],
  book: &'a [u8],
  parts: usize,
  least: f32,
  /// Of the longest piece, in bytes.
  longest: usize,
}

impl<'a> Table<'a> {
  /// `None` when the file is not such a table.
  pub fn read(file: &'a [u8]) -> Option<Self> {
    let number = |at: usize| -> Option<[u8; 4]> { file.get(at..at + 4)?.try_into().ok() };
    if number(0)? != *b"TSV1" {
      return None;
    }
    let count = u32::from_le_bytes(number(4)?) as usize;
    let parts = u32::from_le_bytes(number(8)?) as usize;
    let letters = u32::from_le_bytes(number(12)?) as usize;
    let low = f32::from_le_bytes(number(16)?);
    let high = f32::from_le_bytes(number(20)?);
    let mut pieces = HashMap::with_capacity(count);
    let mut word: Vec<u8> = Vec::new();
    let mut longest = 0;
    let mut at = 28;
    for i in 0..count {
      let kept = usize::from(*file.get(at)?);
      let added = usize::from(*file.get(at + 1)?);
      word.truncate(kept);
      word.extend_from_slice(file.get(at + 2..at + 2 + added)?);
      at += 2 + added;
      longest = longest.max(word.len());
      pieces.insert(word.clone(), i as u32);
    }
    let at = 28 + letters;
    let scores = file
      .get(at..at + count)?
      .iter()
      .map(|score| low + f32::from(*score) / 255.0 * (high - low))
      .collect();
    let at = at + count;
    let book = file.get(at..at + SIZE * SIZE)?;
    let codes = file.get(at + SIZE * SIZE..at + SIZE * SIZE + count * parts)?;
    Some(Self {
      pieces,
      scores,
      codes,
      book,
      parts,
      least: low - 10.0,
      longest,
    })
  }

  fn add_word(&self, part: &str, sum: &mut Vector) {
    let word = format!("▁{part}");
    let bytes = word.as_bytes();
    let starts: Vec<usize> = word
      .char_indices()
      .map(|(at, _)| at)
      .chain([word.len()])
      .collect();
    let mut best = vec![(f32::NEG_INFINITY, 0usize, None); starts.len()];
    best[0].0 = 0.0;
    for i in 0..starts.len() - 1 {
      let before = best[i].0;
      if before == f32::NEG_INFINITY {
        continue;
      }
      for j in i + 1..starts.len() {
        if starts[j] - starts[i] > self.longest {
          break;
        }
        let piece = self.pieces.get(&bytes[starts[i]..starts[j]]).copied();
        // One unknown sign is passed over.
        let score = match piece {
          Some(piece) => self.scores[piece as usize],
          None if j > i + 1 => continue,
          None if i == 0 => -8.0,
          None => self.least,
        };
        if before + score > best[j].0 {
          best[j] = (before + score, i, piece);
        }
      }
    }
    let mut at = starts.len() - 1;
    while at > 0 {
      let (_, from, piece) = best[at];
      if let Some(piece) = piece {
        self.add_piece(piece as usize, sum);
      }
      at = from;
    }
  }

  fn add_piece(&self, piece: usize, sum: &mut Vector) {
    let size = SIZE / self.parts;
    for part in 0..self.parts {
      let code = usize::from(self.codes[piece * self.parts + part]);
      let at = (part * SIZE + code) * size;
      for i in 0..size {
        sum[part * size + i] += f32::from(self.book[at + i] as i8);
      }
    }
  }

  /// The direction of some words, or `None` when none has a known piece.
  pub fn of<'b>(&self, words: impl IntoIterator<Item = &'b str>) -> Option<Vector> {
    let mut sum = [0.0; SIZE];
    for word in words {
      self.add_word(word, &mut sum);
    }
    let square: f32 = sum.iter().map(|value| value * value).sum();
    if square == 0.0 {
      return None;
    }
    let length = square.sqrt();
    Some(sum.map(|value| value / length))
  }
}

pub fn dot(a: &Vector, b: &Vector) -> f32 {
  // Eight sums at a time, which the compiler turns into vector instructions.
  let mut sums = [0.0f32; 8];
  for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
    for i in 0..8 {
      sums[i] += a[i] * b[i];
    }
  }
  sums.iter().sum()
}
