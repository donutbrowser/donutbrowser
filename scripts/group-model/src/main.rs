//! Trains and measures the model that sorts profiles into groups. See README.md.

#[path = "../../../src-tauri/src/group_suggestions/engine/mod.rs"]
mod engine;
mod generate;
mod judges;
mod measure;
mod messy;
mod nets;
mod random;
mod train;
mod trees;

use engine::{Judge, Model, Table, Trees, Workspace};
use generate::{case, Case};
use judges::Both;
use measure::{measure, read, Score};
use nets::Nets;
use random::Random;
use std::path::{Path, PathBuf};
use std::time::Instant;
use train::{learn, lessons, Lesson, FIT, SET};
use trees::Growth;

/// To find the thresholds, and to measure: other workspaces than the lessons.
const CHECKED: usize = 2_400;

fn root() -> PathBuf {
  Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn weights() -> PathBuf {
  root().join("src-tauri/src/group_suggestions/weights.bin")
}

fn texts() -> Vec<String> {
  let mut files: Vec<_> = std::fs::read_dir(root().join("scripts/group-model/test"))
    .expect("the test folder")
    .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
    .filter(|name| name.ends_with(".txt"))
    .filter(|name| !name.contains("closed") || std::env::var_os("CLOSED").is_some())
    .collect();
  files.sort();
  files
}

fn each<T: Send>(count: usize, seed: u64, of: impl Fn(&mut Random, usize) -> T + Sync) -> Vec<T> {
  let threads = std::thread::available_parallelism()
    .map_or(4, |count| count.get())
    .min(8);
  std::thread::scope(|scope| {
    let running: Vec<_> = (0..threads)
      .map(|thread| {
        let of = &of;
        scope.spawn(move || {
          (thread..count)
            .step_by(threads)
            .map(|at| {
              of(
                &mut Random::new(seed.wrapping_mul(1_000_003) + at as u64 * 7919),
                at,
              )
            })
            .collect::<Vec<_>>()
        })
      })
      .collect();
    running
      .into_iter()
      .flat_map(|one| one.join().expect("a thread that ends"))
      .collect()
  })
}

fn score(cases: &[Case], table: &Table, judge: &(impl Judge + Sync)) -> Score {
  let mut all = Score::default();
  for part in each(cases.len(), 0, |_, at| measure(&cases[at], table, judge).0) {
    all.add(part);
  }
  all
}

fn show(name: &str, score: Score) {
  println!(
    "{name}: {:.1} % right of {}, {:.1} % found of {}, junk {} of {} groups ({:.1} %), disorder {} of {}",
    100.0 * score.precision(),
    score.right + score.wrong,
    100.0 * score.recall(),
    score.possible,
    score.junk,
    score.groups,
    100.0 * score.junk as f32 / score.groups.max(1) as f32,
    score.disturbed,
    score.disorder,
  );
}

struct School {
  fit: [Lesson; 2],
  set: [Lesson; 2],
}

/// The questions to learn from, and some that are kept back to see when it
/// gets no better.
fn school(table: &Table, count: usize) -> School {
  let start = Instant::now();
  let empty = || [Lesson::new(), Lesson::new()];
  let mut school = School {
    fit: empty(),
    set: empty(),
  };
  for (at, (fit, set)) in each(count, 1, |random, _| {
    let case = case(random);
    let workspace = Workspace::new(&case.facts, &case.groups, Some(table));
    let (fit, set) = lessons(&case, &workspace, random);
    (fit, set)
  })
  .into_iter()
  .enumerate()
  {
    let part = usize::from(at % 10 == 0);
    school.fit[part].add(fit);
    school.set[part].add(set);
  }
  println!(
    "{count} workspaces: {} questions about groups, {} about sets, {:.0} s",
    school.fit[0].answers.len(),
    school.set[0].answers.len(),
    start.elapsed().as_secs_f32()
  );
  school
}

fn networks(school: &School) -> Nets {
  std::thread::scope(|scope| {
    let fit = scope.spawn(|| learn(&school.fit[0], &school.fit[1], &FIT, 11));
    let set = scope.spawn(|| learn(&school.set[0], &school.set[1], &SET, 12));
    Nets {
      fit: fit.join().expect("fit"),
      set: set.join().expect("set"),
    }
  })
}

fn trees_of(lesson: &[Lesson; 2], trees: usize, depth: usize) -> Trees {
  let growth = Growth {
    trees,
    depth,
    rate: 0.12,
    caution: 2.0,
  };
  let [own, unseen] = lesson;
  trees::learn(
    &own.inputs,
    &own.answers,
    (&unseen.inputs, &unseen.answers),
    &growth,
    5,
  )
}

/// What a wrong move costs, in right ones, and a group that is junk.
const WRONG: f32 = 15.0;
const JUNK: f32 = 60.0;

/// The thresholds that are worth most: first the one for groups that exist,
/// then the one for new ones.
fn thresholds<J: Judge + Sync>(
  judge: &mut J,
  set: fn(&mut J, [f32; 2]),
  cases: &[Case],
  table: &Table,
) {
  let steps = [0.4, 0.5, 0.6, 0.7, 0.8, 0.88, 0.94];
  let mut own = [2.0, 2.0];
  for place in 0..2 {
    let mut best = (f32::MIN, 2.0);
    for step in steps {
      own[place] = step;
      set(judge, own);
      let score = score(cases, table, judge);
      let worth = score.right as f32 - WRONG * score.wrong as f32 - JUNK * score.junk as f32;
      if worth > best.0 {
        best = (worth, step);
      }
    }
    own[place] = best.1;
  }
  set(judge, own);
  println!("  thresholds {own:?}");
}

/// Of the moves in the workspaces written by hand, and of the groups.
const LEAST: f32 = 0.97;
const MOST_JUNK: f32 = 0.02;

fn all_sets(
  name: &str,
  judge: &(impl Judge + Sync),
  cases: &[Case],
  table: &Table,
  each_file: bool,
) -> Score {
  show(&format!("{name}, invented"), score(cases, table, judge));
  let mut total = Score::default();
  for file in texts() {
    let score = by_hand(&file, table, judge, false);
    if each_file {
      show(&format!("  {file}"), score);
    }
    total.add(score);
  }
  show(&format!("{name}, by hand "), total);
  total
}

/// The trees that go into the app.
fn forest(school: &School) -> Model {
  std::thread::scope(|scope| {
    let fit = scope.spawn(|| trees_of(&school.fit, 160, 5));
    let set = trees_of(&school.set, 480, 6);
    Model {
      fit: fit.join().expect("fit"),
      set,
      thresholds: [0.5; 2],
    }
  })
}

fn compare(table: &Table, count: usize) {
  let school = school(table, count);
  let known = each(CHECKED / 2, 2, |random, _| case(random));
  let unseen = each(CHECKED, 3, |random, _| case(random));
  std::thread::scope(|scope| {
    let nets = scope.spawn(|| {
      let mut net = networks(&school);
      thresholds(
        &mut net,
        |judge, [fit, set]| {
          judge.fit.threshold = fit;
          judge.set.threshold = set;
        },
        &known,
        table,
      );
      all_sets("networks", &net, &unseen, table, false);
      net
    });
    let mut forest = forest(&school);
    println!(
      "trees: {} and {}, {} bytes",
      forest.fit.trees.len(),
      forest.set.trees.len(),
      forest.write().len()
    );
    thresholds(
      &mut forest,
      |judge, own| judge.thresholds = own,
      &known,
      table,
    );
    all_sets("trees", &forest, &unseen, table, true);
    let net = nets.join().expect("networks");
    let mut both = Both {
      net: &net,
      forest: &forest,
      thresholds: [0.5; 2],
    };
    thresholds(
      &mut both,
      |judge, own| judge.thresholds = own,
      &known,
      table,
    );
    all_sets("both", &both, &unseen, table, false);
  });
}

fn dump(title: &str, case: &Case, table: &Table, judge: &impl Judge) -> Score {
  let (score, suggestions) = measure(case, table, judge);
  println!(
    "\n{title}: {} right, {} wrong, {} possible, {} junk",
    score.right, score.wrong, score.possible, score.junk
  );
  for one in suggestions {
    let mut labels: Vec<(String, usize)> = Vec::new();
    for at in &one.profiles {
      let label = case.labels[*at].join("/");
      match labels.iter_mut().find(|(own, _)| *own == label) {
        Some((_, count)) => *count += 1,
        None => labels.push((label, 1)),
      }
    }
    let some: Vec<&str> = one
      .profiles
      .iter()
      .take(5)
      .map(|at| case.facts[*at].name.as_str())
      .collect();
    println!(
      "  {:?} {:?} {}: {labels:?} {some:?}",
      one.target,
      one.reason,
      one.profiles.len()
    );
  }
  score
}

fn by_hand(file: &str, table: &Table, judge: &impl Judge, all: bool) -> Score {
  let path = root().join("scripts/group-model/test").join(file);
  let text = std::fs::read_to_string(&path).expect("a file of the test folder");
  let mut total = Score::default();
  for (title, case) in &read(&text) {
    total.add(if all {
      dump(title, case, table, judge)
    } else {
      measure(case, table, judge).0
    });
  }
  total
}

fn main() {
  let file = std::fs::read(root().join("templates/search/table.bin")).expect("the word table");
  let table = Table::read(&file).expect("a table of word vectors");
  let mut words = std::env::args().skip(1);
  let task = words.next().unwrap_or_default();
  let mut next = || words.next().unwrap_or_default();
  if task == "compare" {
    compare(&table, next().parse().unwrap_or(8_000));
    return;
  }
  if task == "train" {
    let school = school(&table, next().parse().unwrap_or(20_000));
    let mut model = forest(&school);
    let known = each(CHECKED, 2, |random, _| case(random));
    thresholds(
      &mut model,
      |judge, own| judge.thresholds = own,
      &known,
      &table,
    );
    let file = model.write();
    println!(
      "{} and {} trees, {} bytes",
      model.fit.trees.len(),
      model.set.trees.len(),
      file.len()
    );
    std::fs::write(weights(), file).expect("the weights file");
  }
  if task == "thresholds" {
    let mut model = Model::read(&std::fs::read(weights()).expect("the weights"))
      .expect("weights of this version");
    let known = each(2 * CHECKED, 2, |random, _| case(random));
    thresholds(
      &mut model,
      |judge, own| judge.thresholds = own,
      &known,
      &table,
    );
    std::fs::write(weights(), model.write()).expect("the weights file");
  }
  let model =
    Model::read(&std::fs::read(weights()).expect("the weights")).expect("weights of this version");
  match task.as_str() {
    "why" => {
      let part = next();
      for file in texts() {
        let text = std::fs::read_to_string(root().join("scripts/group-model/test").join(file))
          .expect("a file");
        for (title, case) in read(&text)
          .iter()
          .filter(|(title, _)| title.contains(&part))
        {
          let workspace = Workspace::new(&case.facts, &case.groups, Some(&table));
          let free = workspace.ungrouped();
          println!("{title}: {} free", free.len());
          for candidate in engine::candidates(&workspace, &free).iter().take(14) {
            let input = workspace.set(candidate.sign, &candidate.members, &free);
            let facts: Vec<String> = input
              .iter()
              .enumerate()
              .filter(|(_, value)| value.abs() > 0.004)
              .map(|(i, value)| format!("{i}={value:.2}"))
              .collect();
            println!(
              "  {:.2} {:?} {}: {}",
              model.is_group(&workspace, candidate, &free),
              workspace.signs[candidate.sign as usize],
              candidate.members.len(),
              facts.join(" ")
            );
          }
        }
      }
    }
    "dump" => show("all", by_hand(&next(), &table, &model, true)),
    "errors" => {
      for case in each(500, 9, |random, _| case(random))
        .iter()
        .filter(|case| case.facts.len() < 200)
      {
        if measure(case, &table, &model).0.wrong > 0 {
          dump(
            &format!("{} profiles, groups {:?}", case.facts.len(), case.groups),
            case,
            &table,
            &model,
          );
        }
      }
    }
    _ => {
      let unseen = each(CHECKED, 3, |random, _| case(random));
      let total = all_sets("model", &model, &unseen, &table, true);
      if total.precision() < LEAST || total.junk as f32 > MOST_JUNK * total.groups as f32 {
        eprintln!("Too many wrong moves or junk groups. Do not ship these weights.");
        std::process::exit(1);
      }
    }
  }
}
