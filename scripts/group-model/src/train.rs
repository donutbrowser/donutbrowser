//! Teaches the two networks from invented workspaces.

use crate::engine::{candidates, may_be_tried, Workspace, FIT_FEATURES, SET_FEATURES};
use crate::generate::Case;
use crate::nets::Net;
use crate::random::Random;

pub struct Lesson {
  pub inputs: Vec<Vec<f32>>,
  pub answers: Vec<bool>,
}

impl Lesson {
  pub fn new() -> Self {
    Self {
      inputs: Vec::new(),
      answers: Vec::new(),
    }
  }
  pub fn add(&mut self, mut other: Self) {
    self.inputs.append(&mut other.inputs);
    self.answers.append(&mut other.answers);
  }
}

/// Which share of a set has the same right group, and that group.
pub fn majority<'a>(
  labels: impl Iterator<Item = Option<&'a String>>,
) -> (usize, usize, Option<&'a String>) {
  let mut counts: Vec<(Option<&String>, usize)> = Vec::new();
  let mut total = 0;
  for label in labels {
    total += 1;
    match counts.iter_mut().find(|(own, _)| *own == label) {
      Some((_, count)) => *count += 1,
      None => counts.push((label, 1)),
    }
  }
  let best = counts.iter().max_by_key(|(_, count)| *count);
  best.map_or((0, total, None), |(label, count)| (*count, total, *label))
}

/// The questions of one workspace with their right answers.
pub fn lessons(case: &Case, workspace: &Workspace, random: &mut Random) -> (Lesson, Lesson) {
  let mut fit = Lesson::new();
  let mut set = Lesson::new();
  let mut free = workspace.ungrouped();
  for at in &free {
    if case.labels[*at].first().is_some_and(|label| label == "?") {
      continue;
    }
    for (group, input) in workspace.fits(*at).into_iter().enumerate() {
      fit.inputs.push(input.to_vec());
      let name = format!("={}", case.groups[group]);
      fit.answers.push(case.labels[*at].contains(&name));
    }
  }
  // Most of those with a group of their own are gone when new ones are made.
  free.retain(|at| {
    !case.labels[*at].iter().any(|label| label.starts_with('=')) || random.chance(0.2)
  });
  for round in 0..2 {
    let tried = candidates(workspace, &free);
    let mut best: Option<Vec<usize>> = None;
    for candidate in &tried {
      // Not what the rules leave out anyway, nor what nobody can say.
      if !may_be_tried(workspace, candidate, &free) {
        continue;
      }
      let (same, total, label) =
        majority(candidate.members.iter().map(|at| case.labels[*at].first()));
      let all = label.map_or(usize::MAX, |label| {
        free
          .iter()
          .filter(|at| case.labels[**at].first() == Some(label))
          .count()
      });
      if label.is_some_and(|label| label == "?") {
        continue;
      }
      // Nobody can know that these belong to a group with nothing in it yet.
      let unknowable = label
        .and_then(|label| label.strip_prefix('='))
        .is_some_and(|name| {
          let inside = case
            .facts
            .iter()
            .filter(|facts| facts.group.is_some_and(|group| case.groups[group] == name))
            .count();
          inside < 3
        });
      if unknowable {
        continue;
      }
      let right = label.is_some_and(|label| !label.starts_with('='))
        && same as f32 >= total as f32 * 0.95
        && same * 2 >= all;
      set.inputs.push(
        workspace
          .set(candidate.sign, &candidate.members, &free)
          .to_vec(),
      );
      set.answers.push(right);
      if right && random.chance(0.4) {
        best = Some(candidate.members.clone());
      }
    }
    match best {
      Some(gone) if round == 0 => free.retain(|at| !gone.contains(at)),
      _ => break,
    }
  }
  (fit, set)
}

pub struct Plan {
  pub inputs: usize,
  pub hidden: usize,
  pub epochs: usize,
  /// How much worse a wrong yes is than a wrong no.
  pub caution: f32,
}

pub const FIT: Plan = Plan {
  inputs: FIT_FEATURES,
  hidden: 40,
  epochs: 12,
  caution: 2.0,
};
pub const SET: Plan = Plan {
  inputs: SET_FEATURES,
  hidden: 40,
  epochs: 20,
  caution: 2.0,
};

/// One hidden layer, learned with Adam in small batches.
pub fn learn(lesson: &Lesson, unseen: &Lesson, plan: &Plan, seed: u64) -> Net {
  let mut random = Random::new(seed);
  let inputs = plan.inputs;
  let hidden = plan.hidden;
  let count = lesson.inputs.len() as f64;
  let mut mean = vec![0.0f32; inputs];
  let mut scale = vec![0.0f32; inputs];
  for i in 0..inputs {
    let sum: f64 = lesson.inputs.iter().map(|row| f64::from(row[i])).sum();
    let middle = sum / count;
    let square: f64 = lesson
      .inputs
      .iter()
      .map(|row| (f64::from(row[i]) - middle).powi(2))
      .sum();
    let spread = (square / count).sqrt();
    mean[i] = middle as f32;
    scale[i] = if spread > 1e-4 {
      (1.0 / spread) as f32
    } else {
      0.0
    };
  }
  let rows: Vec<Vec<f32>> = lesson
    .inputs
    .iter()
    .map(|row| (0..inputs).map(|i| (row[i] - mean[i]) * scale[i]).collect())
    .collect();
  let size = hidden * (inputs + 1) + hidden + 1;
  let mut weights: Vec<f32> = (0..size)
    .map(|_| (random.unit() - 0.5) * 2.0 / (inputs as f32).sqrt())
    .collect();
  let (mut first, mut second) = (vec![0.0f32; size], vec![0.0f32; size]);
  let mut order: Vec<usize> = (0..rows.len()).collect();
  let batch = 128;
  let steps = plan.epochs * rows.len().div_ceil(batch);
  let mut step = 0;
  let mut best = (f32::INFINITY, weights.clone());
  for _ in 0..plan.epochs {
    random.shuffle(&mut order);
    for some in order.chunks(batch) {
      step += 1;
      let mut slope = vec![0.0f32; size];
      let out = hidden * (inputs + 1);
      let mut state = vec![0.0f32; hidden];
      for at in some {
        let row = &rows[*at];
        let mut sum = weights[size - 1];
        for h in 0..hidden {
          let own = &weights[h * (inputs + 1)..(h + 1) * (inputs + 1)];
          let mut value = own[inputs];
          for i in 0..inputs {
            value += own[i] * row[i];
          }
          state[h] = value.tanh();
          sum += state[h] * weights[out + h];
        }
        let sure = 1.0 / (1.0 + (-sum).exp());
        // Not quite 1 and 0: no single workspace is to be learned by heart.
        let (goal, weight) = if lesson.answers[*at] {
          (0.98, 1.0)
        } else {
          (0.01, plan.caution)
        };
        let error = (sure - goal) * weight / some.len() as f32;
        slope[size - 1] += error;
        for h in 0..hidden {
          slope[out + h] += error * state[h];
          let back = error * weights[out + h] * (1.0 - state[h] * state[h]);
          let own = &mut slope[h * (inputs + 1)..(h + 1) * (inputs + 1)];
          own[inputs] += back;
          for i in 0..inputs {
            own[i] += back * row[i];
          }
        }
      }
      let rate = 0.004 * (1.0 - step as f32 / (steps + 1) as f32).max(0.02);
      let grown = (1.0 - 0.9f32.powi(step), 1.0 - 0.999f32.powi(step));
      for i in 0..size {
        let slope = slope[i] + 1e-5 * weights[i];
        first[i] = 0.9 * first[i] + 0.1 * slope;
        second[i] = 0.999 * second[i] + 0.001 * slope * slope;
        weights[i] -= rate * (first[i] / grown.0) / ((second[i] / grown.1).sqrt() + 1e-8);
      }
    }
    let net = net_of(&weights, plan, &mean, &scale);
    let loss: f32 = unseen
      .inputs
      .iter()
      .zip(&unseen.answers)
      .map(|(row, yes)| {
        let sure = net.ask(row).clamp(1e-6, 1.0 - 1e-6);
        if *yes {
          -sure.ln()
        } else {
          -(1.0 - sure).ln() * plan.caution
        }
      })
      .sum();
    if loss < best.0 {
      best = (loss, weights.clone());
    }
  }
  net_of(&best.1, plan, &mean, &scale)
}

fn net_of(weights: &[f32], plan: &Plan, mean: &[f32], scale: &[f32]) -> Net {
  let split = plan.hidden * (plan.inputs + 1);
  Net {
    inputs: plan.inputs,
    hidden: plan.hidden,
    mean: mean.to_vec(),
    scale: scale.to_vec(),
    first: weights[..split].to_vec(),
    second: weights[split..].to_vec(),
    threshold: 0.5,
  }
}
