//! Two small networks with one hidden layer, to compare the trees with.

use crate::engine::{Candidate, Judge, Workspace};

#[derive(Debug, Clone)]
pub struct Net {
  pub inputs: usize,
  pub hidden: usize,
  pub mean: Vec<f32>,
  pub scale: Vec<f32>,
  /// `hidden` rows of `inputs` weights and a bias.
  pub first: Vec<f32>,
  /// `hidden` weights and a bias.
  pub second: Vec<f32>,
  /// From this probability on, a yes is a yes.
  pub threshold: f32,
}

impl Net {
  /// The probability that the answer is yes.
  pub fn ask(&self, input: &[f32]) -> f32 {
    let mut sum = self.second[self.hidden];
    for (row, out) in self
      .first
      .chunks_exact(self.inputs + 1)
      .zip(self.second.iter())
    {
      let mut value = row[self.inputs];
      for i in 0..self.inputs {
        value += row[i] * (input[i] - self.mean[i]) * self.scale[i];
      }
      sum += value.tanh() * out;
    }
    1.0 / (1.0 + (-sum).exp())
  }
}

#[derive(Debug, Clone)]
pub struct Nets {
  /// Whether a profile belongs to an existing group.
  pub fit: Net,
  /// Whether some profiles are a group of their own.
  pub set: Net,
}

impl Judge for Nets {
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
    [self.fit.threshold, self.set.threshold]
  }
}
