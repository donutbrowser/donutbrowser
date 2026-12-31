//! What a profile shows about itself, what a set of profiles has in common,
//! and the numbers the two networks read.

use std::collections::HashMap;

use super::people::address;
use super::table::{dot, Table, Vector, SIZE};
use super::themes::{
  brand_of_domain, brand_of_word, country_of_word, is_everybodys, is_state, theme_of_brand,
  theme_of_word, THEMES,
};
use super::words::{fold, pieces, words, Kind};
use super::Facts;

/// Where a sign was seen.
pub const NAME: u16 = 1;
pub const FIRST: u16 = 2;
pub const TAG: u16 = 4;
pub const SITE: u16 = 8;
pub const SIGNED: u16 = 16;
pub const START: u16 = 32;
pub const NOTE: u16 = 64;
pub const PROXY: u16 = 128;
/// A part of a longer word of Chinese signs.
pub const PIECE: u16 = 256;
/// The profile is there for this site, more than it was there once.
pub const STRONG: u16 = 512;
/// Seen, but too little to say anything: a bookmark, one visit.
pub const WEAK: u16 = 1024;
const ANY_SITE: u16 = SITE | START;
/// Opened this often, a site is used.
const USED: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum About {
  Word,
  Country,
  Theme,
  Extensions,
  /// The name is a mail address, or has one.
  Mail,
}

/// One thing that profiles can share.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Sign {
  pub about: About,
  pub key: String,
}

pub struct Row {
  pub signs: Vec<(u32, u16)>,
  pub theme: Option<usize>,
  /// NAME and SITE: where the topic shows.
  pub theme_from: u16,
  pub country: Option<u32>,
  /// The site or company in its name.
  brand: Option<u32>,
  vector: Option<Box<Vector>>,
  /// "W #" for "Shop 12": how the name is built.
  shape: u64,
  os: u64,
  status: u64,
  time_zone: u64,
  language: u64,
  route: u64,
  city: u64,
  provider: u64,
  created: Option<u64>,
  launched: Option<u64>,
  launches: u32,
  /// Made in one go with some others: which time that was.
  batch: Option<u32>,
  /// The first part of the name, when it says something.
  first: Option<u32>,
  /// The same, when at least some others have it too. These belong together.
  pub family: Option<u32>,
  mail: bool,
  /// One word, as a login or an address alone.
  bare: bool,
  login: bool,
  pub group: Option<usize>,
}

impl Row {
  /// Somebody put this first part there, and divided it from the rest.
  pub fn begins_with(&self, sign: u32) -> bool {
    self.family == Some(sign) && !(self.bare && self.login)
  }

  pub fn has(&self, sign: u32) -> u16 {
    self
      .signs
      .iter()
      .find(|(own, _)| *own == sign)
      .map_or(0, |(_, seen)| *seen)
  }
}

struct Group {
  members: Vec<usize>,
  /// How many members show a sign: in the name, as a tag, by a site, at all.
  counts: HashMap<u32, [u32; 4]>,
  centroid: Option<Box<Vector>>,
  /// What its own name says.
  named: Vec<u32>,
  name_theme: Option<usize>,
  name_vector: Option<Box<Vector>>,
  themes: [u32; THEMES.len()],
  /// The word that sets it apart most, and by how much.
  main_word: Option<(u32, f32)>,
  /// The site or company it is named after.
  brand: Option<u32>,
}

pub struct Workspace {
  pub signs: Vec<Sign>,
  pub rows: Vec<Row>,
  groups: Vec<Group>,
  /// Of all profiles, and of those with a group.
  held: Vec<[u32; 2]>,
  grouped: usize,
  /// How far the groups that exist follow words, countries and topics.
  habits: [f32; 3],
  base: Base,
}

/// The same measures over all profiles without a group.
#[derive(Default)]
struct Base {
  shape: f32,
  os: f32,
  status: f32,
  country: f32,
  theme: f32,
  meaning: f32,
  first: f32,
  batch: f32,
  time_zone: f32,
  language: f32,
  route: f32,
  city: f32,
  provider: f32,
  mail: f32,
  login: f32,
  launched: f32,
  /// Whose first word others have too.
  family: f32,
}

pub const FIT_FEATURES: usize = 48;
pub const SET_FEATURES: usize = 66;

fn hash(text: &str) -> u64 {
  text.bytes().fold(0xcbf2_9ce4_8422_2325, |value, byte| {
    (value ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
  })
}

/// How likely two of these are the same.
fn sameness(values: impl Iterator<Item = u64>) -> f32 {
  let mut counts: HashMap<u64, u32> = HashMap::new();
  let mut total = 0u32;
  for value in values {
    *counts.entry(value).or_default() += 1;
    total += 1;
  }
  if total < 2 {
    return 0.0;
  }
  let pairs: f32 = counts
    .values()
    .map(|count| *count as f32 * (*count as f32 - 1.0))
    .sum();
  pairs / (total as f32 * (total as f32 - 1.0))
}

fn unit(sum: Vector) -> Option<Box<Vector>> {
  let length = dot(&sum, &sum).sqrt();
  (length > 0.0).then(|| Box::new(sum.map(|value| value / length)))
}

struct Reader<'a> {
  table: Option<&'a Table<'a>>,
  ids: HashMap<Sign, u32>,
  signs: Vec<Sign>,
}

impl Reader<'_> {
  fn id(&mut self, about: About, key: &str) -> u32 {
    let sign = Sign {
      about,
      key: key.to_string(),
    };
    if let Some(id) = self.ids.get(&sign) {
      return *id;
    }
    let id = self.signs.len() as u32;
    self.signs.push(sign.clone());
    self.ids.insert(sign, id);
    id
  }

  /// The topic of a word, and how sure it is.
  fn theme(&mut self, key: &str) -> Option<(usize, f32)> {
    if let Some(theme) = theme_of_word(key) {
      return Some((
        theme,
        if theme_of_brand(key).is_some() {
          1.6
        } else {
          3.0
        },
      ));
    }
    None
  }

  fn row(&mut self, facts: &Facts) -> Row {
    let mut signs: Vec<(u32, u16)> = Vec::new();
    let mut add = |id: u32, seen: u16| match signs.iter_mut().find(|(own, _)| *own == id) {
      Some((_, all)) => *all |= seen,
      None => signs.push((id, seen)),
    };
    let mut votes = [0.0f32; THEMES.len()];
    let mut named = [false; THEMES.len()];
    let mut used = [false; THEMES.len()];
    let mut country = None;
    let mut brand = None;
    let mut shape = String::new();
    let mut said: Vec<String> = Vec::new();
    let mut first = true;
    let mut front = None;
    let mut login = false;
    for word in words(&facts.name) {
      shape.push(match word.kind {
        Kind::Word => 'w',
        Kind::Number => '#',
        Kind::Country(_) => 'c',
        Kind::Empty => 'e',
        Kind::Person => 'p',
        Kind::Login => 'l',
      });
      match word.kind {
        Kind::Word => {
          let seen = if first { NAME | FIRST } else { NAME };
          let id = self.id(About::Word, &word.key);
          if first {
            front = Some(id);
          }
          first = false;
          add(id, seen);
          if theme_of_brand(&word.key).is_some() {
            brand = brand.or(Some(id));
          }
          for piece in pieces(&word) {
            if let Some(code) = country_of_word(&piece) {
              let id = self.id(About::Country, code);
              add(id, NAME);
              country = Some(id);
              continue;
            }
            let start = if seen & FIRST != 0 && word.key.starts_with(&piece) {
              FIRST
            } else {
              0
            };
            let known = brand_of_word(&piece).unwrap_or(&piece);
            add(self.id(About::Word, known), NAME | PIECE | start);
            if let Some(theme) = theme_of_word(&piece) {
              votes[theme] += 3.0;
              named[theme] = true;
            }
          }
          if let Some((theme, sure)) = self.theme(&word.key) {
            votes[theme] += sure;
            named[theme] = true;
          }
          said.push(word.key);
        }
        Kind::Country(code) => {
          let id = self.id(About::Country, code);
          // "US-01" and "US-02" begin alike as "shop-01" and "shop-02" do.
          if first {
            front = Some(id);
          }
          add(id, if first { NAME | FIRST } else { NAME });
          first = false;
          country = Some(id);
        }
        // The name of a person can stand first, and starts no group.
        Kind::Person => {
          first = false;
          said.push(word.key);
        }
        Kind::Login => {
          first = false;
          login = true;
        }
        Kind::Number | Kind::Empty => {}
      }
    }
    for tag in &facts.tags {
      let list = words(tag);
      if list.iter().all(|word| is_state(&word.key)) {
        continue;
      }
      if let [only] = list.as_slice() {
        if let Kind::Country(code) = only.kind {
          let id = self.id(About::Country, code);
          add(id, TAG);
          country = country.or(Some(id));
          continue;
        }
      }
      // A tag of some words is one sign, and its words are signs of it too.
      for word in list.iter().filter(|word| word.kind == Kind::Word) {
        add(self.id(About::Word, &word.key), TAG);
        if let Some((theme, sure)) = self.theme(&word.key) {
          votes[theme] += sure * 0.7;
        }
      }
    }
    if let Some(note) = &facts.note {
      for word in words(note).iter().take(40) {
        if word.kind == Kind::Word && (word.key.chars().count() > 3 || !word.key.is_ascii()) {
          add(self.id(About::Word, &word.key), NOTE);
          if let Some((theme, sure)) = self.theme(&word.key) {
            votes[theme] += sure * 0.2;
          }
        }
      }
    }
    let total: u32 = facts.sites.iter().map(|site| site.visits).sum();
    let mut place = 0;
    for site in &facts.sites {
      let brand = brand_of_domain(&site.domain);
      if is_everybodys(&brand) || (brand == "youtube" && place > 0 && !site.signed_in) {
        continue;
      }
      let surely = site.signed_in || site.start_page || (site.session && site.visits > 0);
      if !surely && site.visits < USED && !((site.storage || site.bookmark) && site.visits > 0) {
        add(self.id(About::Word, &brand), WEAK);
        continue;
      }
      let mut seen = if site.start_page { START } else { SITE };
      if site.signed_in {
        seen |= SIGNED;
      }
      if surely || (place < 3 && site.visits * 6 >= total) {
        seen |= STRONG;
      }
      add(self.id(About::Word, &brand), seen);
      if let Some(theme) = theme_of_brand(&brand) {
        used[theme] |= seen & STRONG != 0;
        votes[theme] += (if surely { 1.0 } else { 0.6 }) / (1.0 + place as f32 * 0.3);
      }
      place += 1;
    }
    if let Some(code) = &facts.country {
      let id = self.id(About::Country, code);
      add(id, PROXY);
      country = country.or(Some(id));
    }
    if let Some(name) = &facts.extension_group {
      add(self.id(About::Extensions, name), SITE);
    }
    let mail = address(&facts.name).is_some();
    if mail {
      add(self.id(About::Mail, "mail"), NAME);
    }
    let total: f32 = votes.iter().sum();
    let theme = votes
      .iter()
      .enumerate()
      .max_by(|a, b| a.1.total_cmp(b.1))
      .filter(|(_, best)| **best >= 0.6 && **best >= total * 0.5)
      .map(|(theme, _)| theme);
    if let Some(theme) = theme {
      add(self.id(About::Theme, THEMES[theme]), NAME);
    }
    // "ads" and "ad" of the same name are one shape, and so are "12" and "3".
    Row {
      signs,
      theme,
      theme_from: theme.map_or(0, |theme| {
        (if named[theme] { NAME } else { 0 }) | (if used[theme] { SITE } else { 0 })
      }),
      country,
      brand,
      vector: self
        .table
        .and_then(|table| table.of(said.iter().map(String::as_str)))
        .map(Box::new),
      shape: hash(&shape),
      os: facts.os.as_deref().map_or(0, hash),
      status: facts.status.as_deref().map_or(0, hash),
      time_zone: facts.time_zone.as_deref().map_or(0, hash),
      language: facts.language.as_deref().map_or(0, hash),
      route: facts.route.as_deref().map_or(0, hash),
      city: facts.city.as_deref().map_or(0, hash),
      provider: facts.provider.as_deref().map_or(0, hash),
      created: facts.created,
      launched: facts.launched,
      launches: facts.launches,
      batch: None,
      first: front,
      family: None,
      mail,
      bare: address(&facts.name).is_some_and(|(start, ..)| start == 0)
        || !facts
          .name
          .trim()
          .split('@')
          .next()
          .unwrap_or_default()
          .contains([' ', '-', '_', ':', '/', '|', '#']),
      login,
      group: facts.group,
    }
  }
}

const HELD_NAME: usize = 0;
const HELD_TAG: usize = 1;
const HELD_SITE: usize = 2;
const HELD: usize = 3;

/// From here on a sign sets a group apart.
pub const TIE: f32 = 0.3;

/// The scores of one profile and one group that are also compared with the
/// best other group.
const RIVAL: usize = 11;

/// Profiles that were made within this many seconds of the one before are one
/// import.
const GAP: u64 = 120;
/// Fewer than this are a coincidence.
const TOGETHER: usize = 5;

fn find_batches(rows: &mut [Row]) {
  let mut order: Vec<(u64, usize)> = rows
    .iter()
    .enumerate()
    .filter_map(|(at, row)| Some((row.created?, at)))
    .collect();
  order.sort_unstable();
  for (number, some) in order
    .chunk_by(|a, b| b.0 - a.0 <= GAP)
    .filter(|some| some.len() >= TOGETHER)
    .enumerate()
  {
    for (_, at) in some {
      rows[*at].batch = Some(number as u32);
    }
  }
}

/// As few as this begin with the same word by chance no more.
pub const FAMILY: usize = 3;
/// Logins begin alike more often, as two people called Miller.
const LOGINS: usize = 8;

fn find_families(rows: &mut [Row]) {
  let mut counts: HashMap<u32, usize> = HashMap::new();
  for first in rows.iter().filter_map(|row| row.first) {
    *counts.entry(first).or_default() += 1;
  }
  for row in rows {
    let least = if row.bare { LOGINS } else { FAMILY };
    row.family = row.first.filter(|first| counts[first] >= least);
  }
}

impl Workspace {
  pub fn new(profiles: &[Facts], groups: &[String], table: Option<&Table>) -> Self {
    let mut reader = Reader {
      table,
      ids: HashMap::new(),
      signs: Vec::new(),
    };
    let mut rows: Vec<Row> = profiles.iter().map(|facts| reader.row(facts)).collect();
    find_batches(&mut rows);
    find_families(&mut rows);
    let groups: Vec<Group> = groups
      .iter()
      .enumerate()
      .map(|(at, name)| {
        let row = reader.row(&Facts {
          name: name.clone(),
          ..Facts::default()
        });
        Group::new(at, &rows, &row)
      })
      .collect();
    let mut held = vec![[0; 2]; reader.signs.len()];
    for row in &rows {
      for (sign, _) in row.signs.iter().filter(|(_, seen)| *seen != WEAK) {
        held[*sign as usize][0] += 1;
        held[*sign as usize][1] += u32::from(row.group.is_some());
      }
    }
    let mut workspace = Self {
      signs: reader.signs,
      grouped: rows.iter().filter(|row| row.group.is_some()).count(),
      rows,
      groups,
      held,
      habits: [0.0; 3],
      base: Base::default(),
    };
    workspace.habits =
      [About::Word, About::Country, About::Theme].map(|about| workspace.habit(about));
    workspace.base = workspace.base();
    for at in 0..workspace.groups.len() {
      workspace.groups[at].main_word = workspace.groups[at]
        .counts
        .keys()
        .filter(|sign| workspace.signs[**sign as usize].about == About::Word)
        .map(|sign| (*sign, workspace.lift(at, *sign, HELD)))
        .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
    }
    workspace
  }

  pub fn ungrouped(&self) -> Vec<usize> {
    (0..self.rows.len())
      .filter(|at| self.rows[*at].group.is_none())
      .collect()
  }

  pub fn groups(&self) -> usize {
    self.groups.len()
  }

  /// The groups that exist follow countries.
  pub fn sorts_by_country(&self) -> bool {
    self.habits[1] >= 0.5
  }

  /// How much of a group shows one sign that the others do not, on average.
  fn habit(&self, about: About) -> f32 {
    let mut sum = 0.0;
    let mut weight = 0.0;
    for (at, group) in self.groups.iter().enumerate() {
      let size = group.members.len() as f32;
      if size < 2.0 {
        continue;
      }
      let best = group
        .counts
        .keys()
        .filter(|sign| self.signs[**sign as usize].about == about)
        .map(|sign| self.lift(at, *sign, HELD))
        .fold(0.0, f32::max);
      sum += best * size.min(8.0);
      weight += size.min(8.0);
    }
    if weight == 0.0 {
      0.0
    } else {
      sum / weight
    }
  }

  fn base(&self) -> Base {
    let all: Vec<&Row> = self.rows.iter().filter(|row| row.group.is_none()).collect();
    let mut firsts: HashMap<u32, u32> = HashMap::new();
    for row in &all {
      for (sign, seen) in &row.signs {
        if seen & FIRST != 0 && seen & PIECE == 0 {
          *firsts.entry(*sign).or_default() += 1;
        }
      }
    }
    let known =
      |of: fn(&Row) -> u64| sameness(all.iter().map(|row| of(row)).filter(|value| *value != 0));
    let share = |has: &dyn Fn(&Row) -> bool| {
      all.iter().filter(|row| has(row)).count() as f32 / all.len().max(1) as f32
    };
    let shared: u32 = firsts.values().filter(|count| **count >= 3).sum();
    Base {
      shape: sameness(all.iter().map(|row| row.shape)),
      os: sameness(all.iter().map(|row| row.os)),
      status: sameness(all.iter().map(|row| row.status)),
      country: sameness(all.iter().filter_map(|row| row.country.map(u64::from))),
      theme: sameness(
        all
          .iter()
          .filter_map(|row| row.theme.map(|theme| theme as u64)),
      ),
      meaning: meaning(&all),
      first: shared as f32 / (all.len().max(1)) as f32,
      batch: sameness(all.iter().filter_map(|row| row.batch.map(u64::from))),
      time_zone: known(|row| row.time_zone),
      language: known(|row| row.language),
      route: known(|row| row.route),
      city: known(|row| row.city),
      provider: known(|row| row.provider),
      mail: share(&|row| row.mail),
      login: share(&|row| row.login),
      launched: share(&|row| row.launched.is_some()),
      family: share(&|row| row.family.is_some()),
    }
  }

  /// The share of a group that shows a sign, less what the others show of it.
  fn lift(&self, group: usize, sign: u32, how: usize) -> f32 {
    let own = &self.groups[group];
    let size = own.members.len() as f32;
    let Some(counts) = own.counts.get(&sign) else {
      return 0.0;
    };
    let share = counts[how] as f32 / (size + 0.35);
    let [all, grouped] = self.held[sign as usize].map(|count| count as f32);
    let others = (grouped - counts[HELD] as f32).max(0.0) + 0.3 * (all - grouped);
    let places =
      (self.grouped as f32 - size).max(0.0) + 0.3 * (self.rows.len() - self.grouped) as f32 + 1.0;
    share * (1.0 - (others / places).min(1.0))
  }

  /// How far a sign sets the members of a group apart, or 1 when it is named so.
  pub fn sets_apart(&self, group: usize, sign: u32) -> f32 {
    // "Etsy" is for Etsy, not for every shop.
    if self.signs[sign as usize].about == About::Theme && self.groups[group].brand.is_some() {
      return 0.0;
    }
    let lift = self.lift(group, sign, HELD);
    if !self.groups[group].named.contains(&sign) {
      return lift;
    }
    match self.signs[sign as usize].about {
      About::Country => lift.max(self.rare(sign)),
      _ => 1.0,
    }
  }

  /// "Shops DE" says little where everybody is in Germany.
  fn rare(&self, sign: u32) -> f32 {
    1.0 - self.held[sign as usize][0] as f32 / (self.rows.len() as f32 + 1.0)
  }

  /// A topic is weaker than a first word that others have too.
  fn ties(&self, profile: usize, sign: u32, seen: u16) -> bool {
    seen & !(NOTE | WEAK) != 0
      && (self.signs[sign as usize].about != About::Theme || self.rows[profile].family.is_none())
  }

  /// Whether anything a person could name ties a profile to a group.
  pub fn tied(&self, profile: usize, group: usize) -> bool {
    self.rows[profile]
      .signs
      .iter()
      .any(|(sign, seen)| self.ties(profile, *sign, *seen) && self.sets_apart(group, *sign) >= TIE)
  }

  /// "Shop 7" and the group "Shops".
  pub fn is_called(&self, profile: usize, group: usize) -> bool {
    let word = |sign: &&u32| {
      let about = self.signs[**sign as usize].about;
      about != About::Theme && about != About::Mail
    };
    let mut named = self.groups[group].named.iter().filter(word);
    match (named.next(), named.next()) {
      (Some(only), None) => self.rows[profile].first == Some(*only),
      _ => false,
    }
  }

  /// The numbers of one profile without a group for each group.
  pub fn fits(&self, profile: usize) -> Vec<[f32; FIT_FEATURES]> {
    let row = &self.rows[profile];
    let scores: Vec<[f32; RIVAL]> = (0..self.groups.len())
      .map(|group| self.compare(row, group))
      .collect();
    let mut best = [[0.0f32; 2]; RIVAL];
    for score in &scores {
      for (top, value) in best.iter_mut().zip(score) {
        if *value > top[0] {
          *top = [*value, top[0]];
        } else if *value > top[1] {
          top[1] = *value;
        }
      }
    }
    // A word of the name that some other profiles without a group have too.
    let own_word = row
      .signs
      .iter()
      .filter(|(sign, seen)| {
        seen & NAME != 0 && seen & PIECE == 0 && self.signs[*sign as usize].about == About::Word
      })
      .map(|(sign, _)| {
        let [all, grouped] = self.held[*sign as usize];
        let free = (all - grouped) as f32 - 1.0;
        if grouped == 0 {
          (free / 4.0).clamp(0.0, 1.0)
        } else {
          0.0
        }
      })
      .fold(0.0, f32::max);
    scores
      .iter()
      .enumerate()
      .map(|(at, score)| {
        let group = &self.groups[at];
        let size = group.members.len() as f32;
        let mut out = [0.0; FIT_FEATURES];
        for i in 0..RIVAL {
          out[i] = score[i];
          let rival = if score[i] >= best[i][0] {
            best[i][1]
          } else {
            best[i][0]
          };
          out[RIVAL + i] = score[i] - rival;
        }
        let rest = &mut out[2 * RIVAL..];
        rest[0] = (1.0 + size).ln();
        rest[1] = group
          .counts
          .keys()
          .map(|sign| self.lift(at, *sign, HELD))
          .fold(0.0, f32::max);
        rest[2] = match (row.theme, group.main_theme()) {
          (Some(own), Some((theme, share))) if own != theme => share,
          _ => 0.0,
        };
        rest[3] = f32::from(u8::from(row.theme.is_some()));
        rest[4] = own_word;
        rest[5..8].copy_from_slice(&self.habits);
        rest[8] = f32::from(u8::from(
          row
            .signs
            .iter()
            .any(|(_, seen)| seen & (ANY_SITE | TAG) != 0),
        ));
        rest[9] = (self.groups.len() as f32).ln_1p();
        rest[10] = f32::from(u8::from(size == 0.0));
        rest[11] = match (row.theme, group.name_theme) {
          (Some(own), Some(theme)) if own != theme => 1.0,
          _ => 0.0,
        };
        // What the group is about, and that this profile is about another
        // thing of the same kind.
        rest[12] = group.main_word.map_or(0.0, |(_, lift)| lift);
        rest[13] = group
          .main_word
          .filter(|(sign, _)| row.has(*sign) == 0)
          .map_or(0.0, |(_, lift)| lift);
        rest[14] = f32::from(u8::from(
          group.brand.is_some_and(|brand| row.has(brand) == 0),
        ));
        rest[15] =
          f32::from(u8::from(row.brand.is_some_and(|brand| {
            group.brand.is_some_and(|other| other != brand)
          })));
        let of_group = |has: &dyn Fn(&Row) -> bool| {
          group
            .members
            .iter()
            .filter(|at| has(&self.rows[**at]))
            .count() as f32
            / (size + 0.35)
        };
        rest[16] = row
          .family
          .map_or(0.0, |first| self.lift(at, first, HELD_NAME));
        rest[17] = f32::from(u8::from(row.family.is_some()));
        rest[18] = if row.mail {
          of_group(&|other| other.mail)
        } else {
          0.0
        };
        rest[19] = f32::from(u8::from(row.mail));
        rest[20] = row
          .batch
          .map_or(0.0, |batch| of_group(&|other| other.batch == Some(batch)));
        rest[21] = if row.time_zone != 0 {
          of_group(&|other| other.time_zone == row.time_zone)
        } else {
          0.0
        };
        rest[22] = row
          .signs
          .iter()
          .filter(|(_, seen)| seen & STRONG != 0)
          .map(|(sign, _)| self.lift(at, *sign, HELD_SITE))
          .fold(0.0, f32::max);
        rest[23] = f32::from(u8::from(row.login));
        // Another country, said by the names or by the proxies.
        for (place, bit) in [(24, NAME), (25, PROXY)] {
          if let Some(country) = row.country.filter(|own| row.has(*own) & bit != 0) {
            rest[place] = of_group(&|other| {
              other
                .country
                .is_some_and(|own| own != country && other.has(own) & bit != 0)
            });
          }
        }
        out
      })
      .collect()
  }

  fn compare(&self, row: &Row, at: usize) -> [f32; RIVAL] {
    let group = &self.groups[at];
    let size = group.members.len() as f32;
    let mut out = [0.0f32; RIVAL];
    for (sign, seen) in &row.signs {
      let about = self.signs[*sign as usize].about;
      let lift = |how| self.lift(at, *sign, how);
      match about {
        About::Word => {
          if seen & NAME != 0 {
            out[0] = out[0].max(lift(HELD_NAME));
            out[3] = out[3].max(lift(HELD_TAG).max(lift(HELD_SITE)));
          }
          if seen & TAG != 0 {
            out[1] = out[1].max(lift(HELD_TAG));
            out[3] = out[3].max(lift(HELD_NAME));
          }
          if seen & ANY_SITE != 0 {
            out[2] = out[2].max(lift(HELD_SITE));
            out[3] = out[3].max(lift(HELD_NAME));
          }
          if group.named.contains(sign) {
            let sure = if seen & (NAME | TAG) != 0 {
              1.0
            } else if seen & (SIGNED | START) != 0 {
              0.8
            } else if seen & SITE != 0 {
              0.5
            } else {
              0.2
            };
            let shared = 1.0 - self.held[*sign as usize][0] as f32 / (self.rows.len() as f32 + 1.0);
            out[4] = out[4].max(sure * shared.max(0.2));
          }
        }
        About::Country => {
          out[5] = out[5].max(lift(HELD));
          if group.named.contains(sign) {
            out[4] = out[4].max(self.rare(*sign));
          }
        }
        About::Theme => out[6] = out[6].max(lift(HELD)),
        About::Extensions => out[7] = out[7].max(lift(HELD)),
        About::Mail => {}
      }
    }
    if let (Some(own), Some(theme)) = (row.theme, group.name_theme) {
      out[6] = out[6].max(if own == theme { 0.75 } else { 0.0 });
    }
    if let Some(own) = &row.vector {
      let near =
        |other: &Option<Box<Vector>>| other.as_ref().map_or(0.0, |other| dot(own, other).max(0.0));
      out[8] = near(&group.centroid).max(0.8 * near(&group.name_vector));
    }
    let together = |of: fn(&Row) -> Option<u64>, within: u64| {
      let Some(own) = of(row) else { return 0.0 };
      let close = group
        .members
        .iter()
        .filter(|at| of(&self.rows[**at]).is_some_and(|other| other.abs_diff(own) <= within))
        .count();
      close as f32 / (size + 1.0)
    };
    out[9] =
      together(|row| row.created, 3600).max(0.0) * 0.5 + together(|row| row.launched, 1200) * 0.5;
    let same_shape = group
      .members
      .iter()
      .filter(|at| self.rows[**at].shape == row.shape)
      .count();
    out[10] = same_shape as f32 / (size + 1.0);
    out
  }

  /// The numbers of a set of profiles without a group that all show `sign`.
  pub fn set(&self, sign: u32, members: &[usize], free: &[usize]) -> [f32; SET_FEATURES] {
    let mut out = [0.0; SET_FEATURES];
    let size = members.len() as f32;
    let rows = || members.iter().map(|at| &self.rows[*at]);
    let own = &self.signs[sign as usize];
    let kind = own.about as usize;
    // A mail address in the name has its place at the end.
    out[if own.about == About::Mail { 65 } else { kind }] = 1.0;
    for row in rows() {
      let seen = row.has(sign);
      for (place, bit) in [NAME, FIRST, TAG, SITE, SIGNED, START, NOTE, PROXY]
        .into_iter()
        .enumerate()
      {
        if seen & bit != 0 {
          out[4 + place] += 1.0 / size;
        }
      }
    }
    if own.about == About::Theme {
      // By what the topic was seen: the name or the sites.
      let named = rows()
        .filter(|row| {
          row.signs.iter().any(|(one, seen)| {
            seen & (NAME | TAG) != 0
              && self.signs[*one as usize].about == About::Word
              && theme_of_word(&self.signs[*one as usize].key) == row.theme
          })
        })
        .count();
      out[4] = named as f32 / size;
    }
    let ungrouped = free.len() as f32;
    out[12] = size.ln();
    out[13] = size / ungrouped;
    out[14] = size / self.rows.len() as f32;
    out[15] = ungrouped.ln();
    let grouped = self.held[sign as usize][1] as f32;
    out[16] = grouped / (grouped + size);
    out[17] = self
      .groups
      .iter()
      .filter(|group| !group.members.is_empty())
      .map(|group| {
        group.counts.get(&sign).map_or(0, |counts| counts[HELD]) as f32 / group.members.len() as f32
      })
      .fold(0.0, f32::max);
    out[18] = match own.about {
      About::Word => self.habits[0],
      About::Country => self.habits[1],
      About::Theme => self.habits[2],
      About::Extensions | About::Mail => 0.0,
    };
    out[19] = self.habits.iter().copied().fold(0.0, f32::max);
    out[20] = f32::from(u8::from(self.groups.len() > 1));
    if own.about == About::Word {
      out[21] = f32::from(u8::from(theme_of_brand(&own.key).is_some()));
      out[22] = f32::from(u8::from(
        theme_of_word(&own.key).is_some() && theme_of_brand(&own.key).is_none(),
      ));
      out[23] = (own.key.chars().count() as f32).ln();
    }
    let sample: Vec<&Row> = rows().collect();
    out[24] = meaning(&sample) - self.base.meaning;
    out[25] = sameness(rows().map(|row| row.shape)) - self.base.shape;
    out[26] = sameness(rows().map(|row| row.os)) - self.base.os;
    out[27] = sameness(rows().map(|row| row.status)) - self.base.status;
    out[28] = sameness(rows().filter_map(|row| row.country.map(u64::from))) - self.base.country;
    out[29] =
      sameness(rows().filter_map(|row| row.theme.map(|theme| theme as u64))) - self.base.theme;
    out[30] = self.base.first;
    out[31] = self.together(members, free, |row| row.created, 6 * 3600);
    out[32] = self.together(members, free, |row| row.launched, 3600);
    // How other signs cut through the set, split it, or hold more than it.
    let mut inside: HashMap<u32, u32> = HashMap::new();
    for row in rows() {
      for (other, seen) in &row.signs {
        if *other != sign && seen & (NAME | TAG | SIGNED | START | PROXY) != 0 {
          *inside.entry(*other).or_default() += 1;
        }
      }
    }
    let mut free_with: HashMap<u32, u32> = HashMap::new();
    for at in free {
      for (other, _) in &self.rows[*at].signs {
        if inside.contains_key(other) {
          *free_with.entry(*other).or_default() += 1;
        }
      }
    }
    let mut split = 0.0;
    for (other, count) in &inside {
      let about = self.signs[*other as usize].about;
      let within = *count as f32;
      let all = free_with.get(other).copied().unwrap_or(0) as f32;
      let outside = all - within;
      if within >= 2.0 && outside >= 2.0 && within < size {
        let cut = within / size * all / (all + size);
        let place =
          33 + usize::from(about == About::Country) + 2 * usize::from(about == About::Theme);
        out[place] = f32::max(out[place], cut);
      }
      if within >= 3.0 && outside == 0.0 && within < size && about == About::Word {
        split += within / size;
      }
      if within == size && about == About::Word {
        // Everybody in the set shows this too.
        out[36] += 0.2;
        out[37] = f32::max(out[37], outside / all);
      }
    }
    out[36] = f32::min(out[36], 1.0);
    out[38] = f32::min(split, 1.5);
    out[39] = rows().filter(|row| row.has(sign) & PIECE != 0).count() as f32 / size;
    // How much of the set shows the sign in more than one way.
    out[40] = rows()
      .filter(|row| (row.has(sign) & (NAME | TAG | SITE | START)).count_ones() > 1)
      .count() as f32
      / size;
    let themed = rows().filter(|row| row.theme.is_some()).count() as f32;
    out[41] = themed / size;
    // Who of the set has a word that ties them to others outside of it:
    // "Miller Meta" is with "Miller Shop", not with "Baker Meta".
    for row in rows() {
      let mut tied = [0.0f32; 4];
      for (other, seen) in &row.signs {
        if *other == sign
          || self.signs[*other as usize].about != About::Word
          || seen & (NAME | TAG) == 0
          || seen & PIECE != 0
        {
          continue;
        }
        let within = inside.get(other).copied().unwrap_or(0) as f32;
        let outside = free_with.get(other).copied().unwrap_or(0) as f32 - within;
        if outside >= 1.0 && within < size {
          let place = usize::from(seen & FIRST == 0);
          tied[place] = tied[place].max(outside / (outside + within));
          if outside >= 2.0 {
            tied[2 + place] = 1.0;
          }
        }
      }
      for (place, value) in tied.into_iter().enumerate() {
        out[42 + place] += value / size;
      }
    }
    // Families that the set takes whole, and those that it cuts.
    let mut families: HashMap<u32, [u32; 2]> = HashMap::new();
    for (list, place) in [(members, 0), (free, 1)] {
      for family in list.iter().filter_map(|at| self.rows[*at].family) {
        families.entry(family).or_default()[place] += 1;
      }
    }
    for [inside, all] in families.into_values().filter(|[inside, _]| *inside > 0) {
      let place = if inside * 5 >= all * 4 { 46 } else { 47 };
      out[place] += inside as f32 / size;
    }
    let share = |has: &dyn Fn(&Row) -> bool| rows().filter(|row| has(row)).count() as f32 / size;
    out[48] = share(&|row| row.mail);
    out[49] = self.base.mail;
    out[50] = share(&|row| row.login) - self.base.login;
    out[51] = sameness(rows().filter_map(|row| row.batch.map(u64::from))) - self.base.batch;
    let known = |of: fn(&Row) -> u64| sameness(rows().map(of).filter(|value| *value != 0));
    out[52] = known(|row| row.time_zone) - self.base.time_zone;
    out[53] = known(|row| row.language) - self.base.language;
    out[54] = known(|row| row.route) - self.base.route;
    out[55] = known(|row| row.city) - self.base.city;
    out[56] = known(|row| row.provider) - self.base.provider;
    out[57] = share(&|row| row.has(sign) & STRONG != 0);
    out[58] = 1.0 - size / ungrouped;
    out[59] = share(&|row| row.launched.is_some()) - self.base.launched;
    out[60] = rows().map(|row| (row.launches as f32).ln_1p()).sum::<f32>() / size;
    // Nothing in the name says anything.
    out[61] = share(&|row| {
      !row
        .signs
        .iter()
        .any(|(sign, seen)| seen & NAME != 0 && self.signs[*sign as usize].about == About::Word)
    });
    out[62] = self.base.family;
    // Another site that they are there for as much.
    out[63] = share(&|row| {
      row.signs.iter().any(|(other, seen)| {
        *other != sign
          && seen & STRONG != 0
          && free_with.get(other).copied().unwrap_or(0) as f32 >= size
      })
    });
    out[64] = share(&|row| row.family == Some(sign));
    out
  }

  /// How much more often the set has one time than all the others do.
  fn together(
    &self,
    members: &[usize],
    free: &[usize],
    of: fn(&Row) -> Option<u64>,
    within: u64,
  ) -> f32 {
    let mut times: Vec<u64> = members
      .iter()
      .filter_map(|at| of(&self.rows[*at]))
      .collect();
    if times.len() < 2 {
      return 0.0;
    }
    times.sort_unstable();
    let middle = times[times.len() / 2];
    let share = |list: &[usize]| {
      list
        .iter()
        .filter(|at| of(&self.rows[**at]).is_some_and(|time| time.abs_diff(middle) <= within))
        .count() as f32
        / list.len() as f32
    };
    share(members) - share(free)
  }
}

/// How near the names are to each other, on average over all pairs.
fn meaning(rows: &[&Row]) -> f32 {
  let mut sum = [0.0; SIZE];
  let mut count = 0.0f32;
  for vector in rows.iter().filter_map(|row| row.vector.as_ref()) {
    for (sum, value) in sum.iter_mut().zip(vector.iter()) {
      *sum += value;
    }
    count += 1.0;
  }
  if count < 2.0 {
    return 0.0;
  }
  (dot(&sum, &sum) - count) / (count * (count - 1.0))
}

impl Group {
  fn new(at: usize, rows: &[Row], name: &Row) -> Self {
    let members: Vec<usize> = (0..rows.len())
      .filter(|row| rows[*row].group == Some(at))
      .collect();
    let mut counts: HashMap<u32, [u32; 4]> = HashMap::new();
    let mut sum = [0.0; SIZE];
    let mut themes = [0; THEMES.len()];
    for row in members.iter().map(|at| &rows[*at]) {
      for (sign, seen) in row.signs.iter().filter(|(_, seen)| *seen != WEAK) {
        let count = counts.entry(*sign).or_default();
        count[HELD_NAME] += u32::from(seen & NAME != 0);
        count[HELD_TAG] += u32::from(seen & TAG != 0);
        count[HELD_SITE] += u32::from(seen & ANY_SITE != 0);
        count[HELD] += 1;
      }
      if let Some(vector) = &row.vector {
        for (sum, value) in sum.iter_mut().zip(vector.iter()) {
          *sum += value;
        }
      }
      if let Some(theme) = row.theme {
        themes[theme] += 1;
      }
    }
    Self {
      members,
      counts,
      centroid: unit(sum),
      named: name.signs.iter().map(|(sign, _)| *sign).collect(),
      name_theme: name.theme,
      name_vector: name.vector.clone(),
      themes,
      main_word: None,
      brand: name.brand,
    }
  }

  fn main_theme(&self) -> Option<(usize, f32)> {
    let (theme, count) = self
      .themes
      .iter()
      .enumerate()
      .max_by_key(|(_, count)| **count)?;
    (*count > 0).then_some((theme, *count as f32 / self.members.len() as f32))
  }
}

/// Whether a group already has this name, however it is written.
pub fn same_name(a: &str, b: &str) -> bool {
  let bare = |text: &str| {
    fold(text)
      .chars()
      .filter(|sign| sign.is_alphanumeric())
      .collect::<String>()
  };
  bare(a) == bare(b)
}
