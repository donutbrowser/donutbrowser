//! Counts right and wrong moves, and reads the workspaces written by hand.

use crate::engine::{suggest, Facts, Judge, Site, Suggestion, Table, Target};
use crate::generate::Case;
use crate::random::Random;
use crate::train::majority;

#[derive(Default, Clone, Copy, Debug)]
pub struct Score {
  pub right: usize,
  pub wrong: usize,
  /// Profiles that have a right group.
  pub possible: usize,
  /// Workspaces of disorder, and those that got a suggestion.
  pub disorder: usize,
  pub disturbed: usize,
  /// Groups that are put forward, and those with nothing right in them.
  pub groups: usize,
  pub junk: usize,
}

impl Score {
  pub fn add(&mut self, other: Self) {
    self.right += other.right;
    self.wrong += other.wrong;
    self.possible += other.possible;
    self.disorder += other.disorder;
    self.disturbed += other.disturbed;
    self.groups += other.groups;
    self.junk += other.junk;
  }
  pub fn precision(&self) -> f32 {
    self.right as f32 / (self.right + self.wrong).max(1) as f32
  }
  pub fn recall(&self) -> f32 {
    self.right as f32 / self.possible.max(1) as f32
  }
}

fn count(case: &Case, suggestions: &[Suggestion], way: usize) -> Score {
  let label = |at: usize| -> Option<&String> {
    let labels = &case.labels[at];
    labels.get(way).or_else(|| labels.first())
  };
  let open = |at: usize| label(at).is_some_and(|label| label == "?");
  let mut score = Score::default();
  let mut done: Vec<&String> = Vec::new();
  let mut sorted: Vec<&Suggestion> = suggestions.iter().collect();
  sorted.sort_by_key(|one| std::cmp::Reverse(one.profiles.len()));
  for one in sorted {
    let said = one.profiles.iter().filter(|at| !open(**at)).count();
    if said == 0 {
      continue;
    }
    let count = match &one.target {
      Target::Existing(group) => {
        let name = format!("={}", case.groups[*group]);
        one
          .profiles
          .iter()
          .filter(|at| label(**at) == Some(&name))
          .count()
      }
      _ => {
        let (same, total, own) = majority(one.profiles.iter().map(|at| label(*at)));
        match own {
          // A group in two halves: only the larger one is right.
          Some(own) if !own.starts_with('=') && !done.contains(&own) && 2 * same > total => {
            done.push(own);
            same
          }
          _ => 0,
        }
      }
    };
    score.groups += 1;
    score.junk += usize::from(count == 0);
    score.right += count;
    score.wrong += said - count.min(said);
  }
  let free = || (0..case.facts.len()).filter(|at| case.facts[*at].group.is_none());
  score.possible = free()
    .filter(|at| {
      !open(*at)
        && label(*at).is_some_and(|own| {
          own.starts_with('=') || free().filter(|other| label(*other) == Some(own)).count() >= 3
        })
    })
    .count();
  if case.labels.iter().all(Vec::is_empty) {
    score.disorder = 1;
    score.disturbed = usize::from(!suggestions.is_empty());
  }
  score
}

/// The score by the way to sort them that fits the suggestions best.
pub fn measure(case: &Case, table: &Table, model: &impl Judge) -> (Score, Vec<Suggestion>) {
  let suggestions = suggest(&case.facts, &case.groups, Some(table), model);
  (score_of(case, &suggestions), suggestions)
}

/// The score of some suggestions, by the way to sort that fits them best.
pub fn score_of(case: &Case, suggestions: &[Suggestion]) -> Score {
  let ways = case.labels.iter().map(Vec::len).max().unwrap_or(0).max(1);
  (0..ways)
    .map(|way| count(case, suggestions, way))
    .max_by_key(|score| score.right as isize - score.wrong as isize)
    .unwrap_or_default()
}

const DAY: u64 = 86_400;
const START: u64 = 1_780_000_000;

/// Reads the format that `test/README.md` tells about.
pub fn read(text: &str) -> Vec<(String, Case)> {
  let mut all: Vec<(String, Case)> = Vec::new();
  let mut lists: Vec<(&str, Vec<&str>)> = Vec::new();
  for (number, line) in text.lines().enumerate() {
    let line = line.trim();
    if line.is_empty() || line.starts_with("//") {
      continue;
    }
    if let Some((name, words)) = line
      .strip_prefix('%')
      .and_then(|line| line.split_once(" = "))
    {
      lists.push((name, words.split_whitespace().collect()));
      continue;
    }
    if line.starts_with(":: ") {
      continue;
    }
    if let Some(head) = line.strip_prefix("## ") {
      let (title, groups) = head.split_once('|').unwrap_or((head, ""));
      all.push((
        title.trim().to_string(),
        Case {
          groups: groups
            .split(',')
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect(),
          facts: Vec::new(),
          labels: Vec::new(),
        },
      ));
      continue;
    }
    let (_, case) = all.last_mut().expect("a line before the first title");
    let (line, times) = repeated(line);
    let mut random = Random::new(number as u64 * 31 + 5);
    let shift = case.facts.len() as u64;
    for at in 0..times {
      let line = filled(&line, &lists, at, &mut random);
      one(case, &line, number, shift, if times > 1 { 7 } else { 97 });
    }
  }
  all
}

/// "shop x20 | ..." is twenty lines.
fn repeated(line: &str) -> (String, usize) {
  let (head, rest) = line.split_once('|').unwrap_or((line, ""));
  let (label, times) = head.trim().rsplit_once(" x").unwrap_or((head, ""));
  match times.trim().parse() {
    Ok(times) => (format!("{label} |{rest}"), times),
    Err(_) => (line.to_string(), 1),
  }
}

/// Puts a word of a list, a number or a count for each `{...}`.
fn filled(line: &str, lists: &[(&str, Vec<&str>)], at: usize, random: &mut Random) -> String {
  let mut out = String::new();
  let mut rest = line;
  while let Some((before, behind)) = rest.split_once('{') {
    let (name, after) = behind.split_once('}').expect("a closed bracket");
    out += before;
    let digits = |from: &str| name[from.len()..].parse::<usize>().unwrap_or(1);
    if let Some((_, words)) = lists.iter().find(|(list, _)| *list == name) {
      let word = *random.pick(words);
      if name == "login" {
        // Two halves of two logins, or a long file repeats its short list.
        let other = *random.pick(words);
        out.extend(word.chars().take(word.chars().count() / 2));
        out.extend(other.chars().skip(other.chars().count() / 2));
      } else {
        out += word;
      }
    } else if name.starts_with("day") {
      out += &random.below(digits("day") * 10).to_string();
    } else if name.starts_with("hex") {
      for _ in 0..digits("hex") {
        out += &format!("{:x}", random.below(16));
      }
    } else if name.starts_with('n') {
      out += &format!("{:0width$}", at + 1, width = digits("n"));
    } else if name.starts_with('d') {
      for _ in 0..digits("d") {
        out += &random.below(10).to_string();
      }
    } else {
      panic!("no list {name}");
    }
    rest = after;
  }
  out += rest;
  // "etsy.com*?80" is there for 80 of 100, "US/DE" is one of them.
  let mut parts = out.splitn(3, '|');
  let (label, name) = (
    parts.next().unwrap_or_default(),
    parts.next().unwrap_or_default(),
  );
  let extras: Vec<String> = parts
    .next()
    .unwrap_or_default()
    .split_whitespace()
    .filter_map(|word| {
      let (word, share) = word.rsplit_once('?').unwrap_or((word, "100"));
      let share: f32 = share.parse().expect("a share");
      if !random.chance(share / 100.0) {
        return None;
      }
      let ways: Vec<&str> = word.split('/').collect();
      Some(random.pick(&ways).to_string())
    })
    .collect();
  format!("{label}|{name}|{}", extras.join(" "))
}

fn one(case: &mut Case, line: &str, number: usize, shift: u64, seconds: u64) {
  let mut parts = line.splitn(3, '|').map(str::trim);
  let label = parts.next().unwrap_or_default();
  let (label, inside) = match label.strip_suffix('<') {
    Some(label) => (label, true),
    None => (label, false),
  };
  let mut facts = Facts {
    name: parts
      .next()
      .unwrap_or_else(|| panic!("line {} has no name", number + 1))
      .to_string(),
    ..Facts::default()
  };
  let of_group = |label: &str| case.groups.iter().position(|group| group == label);
  if inside {
    facts.group =
      Some(of_group(label).unwrap_or_else(|| panic!("line {}: no group {label}", number + 1)));
  }
  let labels = if label == "-" {
    Vec::new()
  } else {
    label
      .split('/')
      .map(|label| {
        if of_group(label).is_some() {
          format!("={label}")
        } else {
          label.to_string()
        }
      })
      .collect()
  };
  for word in parts.next().unwrap_or_default().split_whitespace() {
    let spaced = |text: &str| text.replace('_', " ");
    if let Some(tag) = word.strip_prefix('#') {
      facts.tags.push(spaced(tag));
    } else if let Some(day) = word.strip_prefix('@') {
      let day: f64 = day.parse().expect("a day");
      facts.created =
        Some(START + (day * DAY as f64) as u64 + seconds * case.facts.len() as u64 + shift * 60);
    } else if let Some(day) = word.strip_prefix('~') {
      let day: f64 = day.parse().expect("a day");
      facts.launched = Some(START + (day * DAY as f64) as u64 + 31 * case.facts.len() as u64);
    } else if let Some(note) = word.strip_prefix("note:") {
      facts.note = Some(spaced(note));
    } else if let Some(name) = word.strip_prefix("ext:") {
      facts.extension_group = Some(spaced(name));
    } else if let Some(status) = word.strip_prefix("st:") {
      facts.status = Some(status.to_string());
    } else if ["win", "mac", "lin"].contains(&word) {
      facts.os = Some(word.to_string());
    } else if word.contains('.') {
      let domain = word.trim_end_matches(['*', '^']);
      facts.sites.push(Site {
        domain: domain.to_string(),
        visits: 20 / (1 + facts.sites.len() as u32),
        signed_in: word.ends_with('*'),
        start_page: word.ends_with('^'),
        ..Site::default()
      });
    } else if word.len() == 2 {
      facts.country = Some(word.to_string());
    } else {
      panic!("line {}: what is {word}?", number + 1);
    }
  }
  case.facts.push(facts);
  case.labels.push(labels);
}
