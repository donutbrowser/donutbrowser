//! Boosted trees, learned from counts in 64 steps of each number.

use crate::engine::Trees;
use crate::random::Random;

const STEPS: usize = 64;

#[derive(Clone, Debug, Default)]
struct Node {
  feature: u16,
  /// At most this border of it goes left.
  step: u32,
  left: u32,
  right: u32,
  value: f32,
}

pub struct Growth {
  pub trees: usize,
  pub depth: usize,
  pub rate: f32,
  /// How much worse a wrong yes is.
  pub caution: f32,
}

pub fn learn(
  inputs: &[Vec<f32>],
  answers: &[bool],
  unseen: (&[Vec<f32>], &[bool]),
  growth: &Growth,
  seed: u64,
) -> Trees {
  let mut random = Random::new(seed);
  let count = inputs.len();
  let width = inputs[0].len();
  // Borders between equal shares of what each number is.
  let borders: Vec<Vec<f32>> = (0..width)
    .map(|feature| {
      let mut some: Vec<f32> = (0..20_000.min(count))
        .map(|_| inputs[random.below(count)][feature])
        .collect();
      some.sort_by(f32::total_cmp);
      some.dedup();
      if some.len() <= STEPS {
        some.windows(2).map(|two| (two[0] + two[1]) / 2.0).collect()
      } else {
        (1..STEPS)
          .map(|step| some[step * some.len() / STEPS])
          .collect()
      }
    })
    .collect();
  let threads = if cfg!(target_os = "macos") { 8 } else { 16 };
  let share = count.div_ceil(threads);
  let steps: Vec<u8> = std::thread::scope(|scope| {
    let running: Vec<_> = inputs
      .chunks(share)
      .map(|some| {
        let borders = &borders;
        scope.spawn(move || {
          some
            .iter()
            .flat_map(|row| {
              row
                .iter()
                .zip(borders)
                .map(|(value, borders)| borders.partition_point(|border| border < value) as u8)
            })
            .collect::<Vec<u8>>()
        })
      })
      .collect();
    running
      .into_iter()
      .flat_map(|one| one.join().expect("steps"))
      .collect()
  });
  let yes = answers.iter().filter(|yes| **yes).count() as f32;
  let start = (yes / (growth.caution * (count as f32 - yes))).ln();
  let mut sums = vec![start; count];
  let mut out = Trees {
    start,
    borders: borders.clone(),
    trees: Vec::new(),
  };
  let mut tried = vec![start; unseen.0.len()];
  let mut best = (f32::INFINITY, 0);
  for _ in 0..growth.trees {
    let slopes: Vec<(f32, f32)> = sums
      .iter()
      .zip(answers)
      .map(|(sum, yes)| {
        let sure = 1.0 / (1.0 + (-sum).exp());
        let (goal, weight) = if *yes {
          (0.98, 1.0)
        } else {
          (0.01, growth.caution)
        };
        (
          (sure - goal) * weight,
          (sure * (1.0 - sure)).max(1e-4) * weight,
        )
      })
      .collect();
    let features: Vec<usize> = (0..width).filter(|_| random.chance(0.7)).collect();
    let rows: Vec<u32> = (0..count as u32).filter(|_| random.chance(0.6)).collect();
    let mut tree = Vec::new();
    grow(
      &mut tree,
      rows,
      &steps,
      width,
      &features,
      &borders,
      &slopes,
      growth.depth,
    );
    let mut short = Vec::new();
    pack(&tree, 0, growth.rate, &mut short);
    let tree = short;
    std::thread::scope(|scope| {
      for (some, rows) in sums.chunks_mut(share).zip(inputs.chunks(share)) {
        let (tree, out) = (&tree, &out);
        scope.spawn(move || {
          for (sum, row) in some.iter_mut().zip(rows) {
            *sum += out.walk(tree, row);
          }
        });
      }
    });
    for (sum, row) in tried.iter_mut().zip(unseen.0) {
      *sum += out.walk(&tree, row);
    }
    out.trees.push(tree);
    let loss = tried
      .iter()
      .zip(unseen.1)
      .map(|(sum, yes)| {
        let sure = (1.0 / (1.0 + (-sum).exp())).clamp(1e-6, 1.0 - 1e-6);
        if *yes {
          -sure.ln()
        } else {
          -(1.0 - sure).ln() * growth.caution
        }
      })
      .sum::<f32>();
    if loss < best.0 {
      best = (loss, out.trees.len());
    } else if out.trees.len() > best.1 + 40 {
      break;
    }
  }
  out.trees.truncate(best.1);
  out
}

/// The nodes from left to right, each left side behind its branch.
fn pack(tree: &[Node], at: usize, rate: f32, out: &mut Vec<[u8; 3]>) {
  let node = &tree[at];
  if node.left == 0 {
    out.push(Trees::leaf(node.value * rate));
    return;
  }
  let place = out.len();
  out.push([0; 3]);
  pack(tree, node.left as usize, rate, out);
  let right = out.len() - place;
  assert!(right < 256, "a tree this deep has another layout");
  out[place] = Trees::branch(usize::from(node.feature), node.step as usize, right);
  pack(tree, node.right as usize, rate, out);
}

const CALM: f32 = 2.0;

#[allow(clippy::too_many_arguments)]
fn grow(
  tree: &mut Vec<Node>,
  rows: Vec<u32>,
  steps: &[u8],
  width: usize,
  features: &[usize],
  borders: &[Vec<f32>],
  slopes: &[(f32, f32)],
  depth: usize,
) -> u32 {
  let place = tree.len();
  let (slope, bend) = rows.iter().fold((0.0f64, 0.0f64), |sum, at| {
    let own = slopes[*at as usize];
    (sum.0 + f64::from(own.0), sum.1 + f64::from(own.1))
  });
  let (slope, bend) = (slope as f32, bend as f32);
  tree.push(Node {
    value: -slope / (bend + CALM),
    ..Node::default()
  });
  if depth == 0 || rows.len() < 60 {
    return place as u32;
  }
  let gain = |slope: f32, bend: f32| slope * slope / (bend + CALM);
  let look = |features: &[usize]| {
    let mut best = (1.0f32, 0usize, 0usize);
    let mut counts = vec![[0.0f32; 2]; features.len() * STEPS];
    for at in &rows {
      let own = slopes[*at as usize];
      let row = &steps[*at as usize * width..(*at as usize + 1) * width];
      for (i, feature) in features.iter().enumerate() {
        let cell = &mut counts[i * STEPS + row[*feature] as usize];
        cell[0] += own.0;
        cell[1] += own.1;
      }
    }
    for (i, feature) in features.iter().enumerate() {
      let (mut left, mut heavy) = (0.0, 0.0);
      for step in 0..borders[*feature].len() {
        left += counts[i * STEPS + step][0];
        heavy += counts[i * STEPS + step][1];
        if heavy < 3.0 || bend - heavy < 3.0 {
          continue;
        }
        let better = gain(left, heavy) + gain(slope - left, bend - heavy) - gain(slope, bend);
        if better > best.0 {
          best = (better, *feature, step);
        }
      }
    }
    best
  };
  let (won, feature, step) = if rows.len() > 20_000 {
    std::thread::scope(|scope| {
      let running: Vec<_> = features
        .chunks(
          features
            .len()
            .div_ceil(if cfg!(target_os = "macos") { 8 } else { 16 }),
        )
        .map(|some| scope.spawn(|| look(some)))
        .collect();
      running
        .into_iter()
        .map(|one| one.join().expect("a look"))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap_or((0.0, 0, 0))
    })
  } else {
    look(features)
  };
  if won <= 1.0 {
    return place as u32;
  }
  let (left, right): (Vec<u32>, Vec<u32>) = rows
    .into_iter()
    .partition(|at| usize::from(steps[*at as usize * width + feature]) <= step);
  if left.is_empty() || right.is_empty() {
    return place as u32;
  }
  let left = grow(
    tree,
    left,
    steps,
    width,
    features,
    borders,
    slopes,
    depth - 1,
  );
  let right = grow(
    tree,
    right,
    steps,
    width,
    features,
    borders,
    slopes,
    depth - 1,
  );
  tree[place].feature = feature as u16;
  tree[place].step = step as u32;
  tree[place].left = left;
  tree[place].right = right;
  place as u32
}
