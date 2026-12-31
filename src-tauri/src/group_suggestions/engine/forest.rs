//! Boosted trees over the numbers of `sets`, and their weights file.

use super::decide::{Candidate, Judge};
use super::sets::{Workspace, FIT_FEATURES, SET_FEATURES};

/// Of the weights file. Other features or another layout are a new one.
const VERSION: u8 = 3;
const MAGIC: &[u8; 4] = b"DGRF";
/// In place of a feature: here a tree ends.
const LEAF: u8 = u8::MAX;
/// A leaf counts in steps of this size.
const FINE: f32 = 1.0 / 4096.0;

/// Three bytes. A branch: the feature, which of its borders, and how far the
/// right side is. The left side follows at once. A leaf: its value in two.
type Node = [u8; 3];

#[derive(Debug, Clone, Default)]
pub struct Trees {
  /// What is said before any tree.
  pub start: f32,
  /// Each feature's borders, from low to high.
  pub borders: Vec<Vec<f32>>,
  pub trees: Vec<Vec<Node>>,
}

/// Only the trainer makes them.
#[allow(dead_code)]
impl Trees {
  pub fn branch(feature: usize, border: usize, right: usize) -> Node {
    [feature as u8, border as u8, right as u8]
  }

  pub fn leaf(value: f32) -> Node {
    let steps = (value / FINE).clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
    let [low, high] = steps.to_le_bytes();
    [LEAF, low, high]
  }
}

impl Trees {
  /// What one tree says.
  pub fn walk(&self, tree: &[Node], input: &[f32]) -> f32 {
    let mut at = 0;
    loop {
      let [feature, border, right] = tree[at];
      if feature == LEAF {
        return f32::from(i16::from_le_bytes([border, right])) * FINE;
      }
      let feature = usize::from(feature);
      at += if input[feature] <= self.borders[feature][usize::from(border)] {
        1
      } else {
        usize::from(right)
      };
    }
  }

  /// The probability that the answer is yes.
  pub fn ask(&self, input: &[f32]) -> f32 {
    let sum: f32 = self.trees.iter().map(|tree| self.walk(tree, input)).sum();
    1.0 / (1.0 + (-self.start - sum).exp())
  }

  fn read(file: &mut Reader, features: usize) -> Option<Self> {
    let start = file.float()?;
    let borders = (0..features)
      .map(|_| {
        let count = file.byte()?;
        (0..count).map(|_| file.float()).collect()
      })
      .collect::<Option<Vec<Vec<f32>>>>()?;
    let count = file.short()?;
    let trees = (0..count)
      .map(|_| {
        let nodes = file.short()?;
        let tree: Vec<Node> = (0..nodes)
          .map(|_| Some([file.byte()?, file.byte()?, file.byte()?]))
          .collect::<Option<_>>()?;
        // Every way through it stays inside and ends.
        let whole = tree
          .iter()
          .enumerate()
          .all(|(at, [feature, border, right])| {
            *feature == LEAF
              || borders
                .get(usize::from(*feature))
                .is_some_and(|borders| usize::from(*border) < borders.len())
                && *right > 0
                && at + usize::from(*right) < tree.len()
          });
        (whole && !tree.is_empty()).then_some(tree)
      })
      .collect::<Option<_>>()?;
    Some(Self {
      start,
      borders,
      trees,
    })
  }

  fn write(&self, file: &mut Vec<u8>) {
    file.extend(self.start.to_le_bytes());
    for borders in &self.borders {
      file.push(borders.len() as u8);
      file.extend(borders.iter().flat_map(|border| border.to_le_bytes()));
    }
    file.extend((self.trees.len() as u16).to_le_bytes());
    for tree in &self.trees {
      file.extend((tree.len() as u16).to_le_bytes());
      file.extend(tree.iter().flatten());
    }
  }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
  fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
    let (own, rest) = self.0.split_first_chunk::<N>()?;
    self.0 = rest;
    Some(*own)
  }
  fn byte(&mut self) -> Option<u8> {
    self.take::<1>().map(|[byte]| byte)
  }
  fn short(&mut self) -> Option<u16> {
    self.take().map(u16::from_le_bytes)
  }
  fn float(&mut self) -> Option<f32> {
    self.take().map(f32::from_le_bytes)
  }
}

#[derive(Debug, Clone)]
pub struct Model {
  /// Whether a profile belongs to an existing group.
  pub fit: Trees,
  /// Whether some profiles are a group of their own.
  pub set: Trees,
  /// From this probability on, a yes is a yes: of `fit`, and of `set`.
  pub thresholds: [f32; 2],
}

impl Model {
  /// `None` for a file of another version, or a broken one.
  pub fn read(file: &[u8]) -> Option<Self> {
    let mut file = Reader(file.strip_prefix(MAGIC)?);
    if file.byte()? != VERSION {
      return None;
    }
    let model = Self {
      thresholds: [file.float()?, file.float()?],
      fit: Trees::read(&mut file, FIT_FEATURES)?,
      set: Trees::read(&mut file, SET_FEATURES)?,
    };
    file.0.is_empty().then_some(model)
  }

  /// Only the trainer writes one.
  #[allow(dead_code)]
  pub fn write(&self) -> Vec<u8> {
    let mut file = MAGIC.to_vec();
    file.push(VERSION);
    file.extend(self.thresholds.iter().flat_map(|value| value.to_le_bytes()));
    self.fit.write(&mut file);
    self.set.write(&mut file);
    file
  }
}

impl Judge for Model {
  fn fits(&self, workspace: &Workspace, profile: usize) -> Vec<f32> {
    workspace
      .fits(profile)
      .iter()
      .map(|input| self.fit.ask(input))
      .collect()
  }

  fn is_group(&self, workspace: &Workspace, candidate: &Candidate, free: &[usize]) -> f32 {
    self
      .set
      .ask(&workspace.set(candidate.sign, &candidate.members, free))
  }

  fn thresholds(&self) -> [f32; 2] {
    self.thresholds
  }
}
