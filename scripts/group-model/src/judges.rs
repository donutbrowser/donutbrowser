//! The ways to judge that are compared with each other.

use crate::engine::{Candidate, Judge, Model, Workspace};
use crate::nets::Nets;

/// Both, and the mean of what they say.
pub struct Both<'a> {
  pub net: &'a Nets,
  pub forest: &'a Model,
  pub thresholds: [f32; 2],
}

impl Judge for Both<'_> {
  fn fits(&self, workspace: &Workspace, profile: usize) -> Vec<f32> {
    let forest = self.forest.fits(workspace, profile);
    self
      .net
      .fits(workspace, profile)
      .iter()
      .zip(forest)
      .map(|(a, b)| (a + b) / 2.0)
      .collect()
  }
  fn is_group(&self, workspace: &Workspace, candidate: &Candidate, free: &[usize]) -> f32 {
    (self.net.is_group(workspace, candidate, free)
      + self.forest.is_group(workspace, candidate, free))
      / 2.0
  }
  fn thresholds(&self) -> [f32; 2] {
    self.thresholds
  }
}
