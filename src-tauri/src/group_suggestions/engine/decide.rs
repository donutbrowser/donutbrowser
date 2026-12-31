//! From the facts of all profiles to the moves that are worth a suggestion.

use std::collections::HashMap;

use super::people::{is_address_part, is_first_name};
use super::sets::{
  same_name, About, Workspace, FAMILY, FIRST, NAME, NOTE, PROXY, SIGNED, SITE, START, STRONG, TAG,
  TIE,
};
use super::table::Table;
use super::themes::{brand_name, brand_of_word, theme_of_brand, theme_of_word, THEMES};
use super::words::{pieces, words, Kind};
use super::Facts;

/// A new group has at least this many profiles.
const FEWEST: usize = 3;
/// A new group leaves at least this many profiles outside, or this share of all.
/// One with nearly everything sorts nothing.
const OUTSIDE: usize = 3;
const OUTSIDE_SHARE: f32 = 0.04;
/// A family goes together when this share of it goes.
const WHOLE: f32 = 0.8;
/// A first part that all share is the strongest sign there is, so a family
/// needs to be no surer than this.
const FOR_FAMILY: f32 = 0.6;
/// And a part of it goes alone when at most this share of the rest is like it.
const APART: f32 = 0.1;
/// How much better a group must fit than every other one.
const CLEARLY: f32 = 0.25;
/// Signs are tried from the most common one on.
const TRIED: usize = 500;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
  /// Place in the list of groups.
  Existing(usize),
  Named(String),
  /// A new group called after a country, by its two letters.
  Country(String),
  /// A new group called after a topic, by its key.
  Topic(&'static str),
}

/// What decided it. True for every profile of the suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
  NamesStart(String),
  NamesContain(String),
  Tagged(String),
  SignedIn(String),
  StartPage(String),
  Uses(String),
  NotesMention(String),
  /// By the proxy.
  Country(String),
  /// By the name, which says the country in some way.
  NamesCountry(String),
  /// The names are about a topic.
  NamesTopic(&'static str),
  /// Sites of one topic, the most common ones by name.
  Sites(Vec<String>),
  /// The same word, in the name of one and on the sites of another.
  NameOrSite(String),
  Extensions,
  /// The names are mail addresses, or have one.
  MailAddresses,
}

#[derive(Debug, Clone)]
pub struct Suggestion {
  pub target: Target,
  pub reason: Reason,
  /// Places in the list of profiles.
  pub profiles: Vec<usize>,
}

/// Says how sure it is, from 0 to 1.
pub trait Judge {
  /// That a free profile belongs to each of the groups.
  fn fits(&self, workspace: &Workspace, profile: usize) -> Vec<f32>;
  /// That some free profiles are a group of their own.
  fn is_group(&self, workspace: &Workspace, candidate: &Candidate, free: &[usize]) -> f32;
  /// From here on a yes is a yes: for `fits`, and for `is_group`.
  fn thresholds(&self) -> [f32; 2];
}

/// What a set of profiles that all show a sign is put forward with.
#[derive(Debug, Clone)]
pub struct Candidate {
  pub sign: u32,
  /// Where all of them show it.
  pub places: u16,
  pub members: Vec<usize>,
}

/// Every sign that some of the free profiles share. The name and the sites are
/// asked apart: "all are for Etsy" can be true by either.
pub fn candidates(workspace: &Workspace, free: &[usize]) -> Vec<Candidate> {
  let mut holders: HashMap<(u32, u16), Vec<usize>> = HashMap::new();
  for at in free {
    let row = &workspace.rows[*at];
    for (sign, seen) in &row.signs {
      let (seen, asked): (u16, &[u16]) = match workspace.signs[*sign as usize].about {
        About::Word => (*seen, &[NAME, TAG, STRONG, NAME | TAG | STRONG]),
        // Where a proxy is says little, unless the person sorts by country.
        About::Country if workspace.sorts_by_country() => (*seen, &[PROXY, NAME | TAG]),
        About::Country => (*seen, &[NAME | TAG]),
        // A first word that others have too is stronger than a topic.
        About::Theme if row.family.is_none() => (row.theme_from, &[NAME, SITE]),
        About::Mail if row.family.is_none() => (*seen, &[NAME]),
        About::Extensions => (*seen, &[SITE]),
        About::Theme | About::Mail => continue,
      };
      for places in asked.iter().filter(|places| seen & **places != 0) {
        holders.entry((*sign, *places)).or_default().push(*at);
      }
    }
  }
  let mut all: Vec<Candidate> = holders
    .into_iter()
    .filter(|(_, members)| members.len() >= FEWEST)
    .map(|((sign, places), members)| Candidate {
      sign,
      places,
      members,
    })
    .collect();
  all.sort_by(|a, b| {
    b.members
      .len()
      .cmp(&a.members.len())
      .then(a.sign.cmp(&b.sign))
      .then(a.places.cmp(&b.places))
  });
  // The same profiles by the same sign, asked in two ways.
  all.dedup_by(|a, b| a.sign == b.sign && a.members == b.members);
  all.truncate(TRIED);
  all
}

/// How a set lies to the families: it cuts none, it is a part of one, or it
/// cuts through them.
#[derive(PartialEq, Eq)]
enum Cut {
  None,
  Within(u32),
  Through,
}

fn cut(workspace: &Workspace, members: &[usize], free: &[usize]) -> Cut {
  let mut sizes: HashMap<u32, [usize; 2]> = HashMap::new();
  for (list, place) in [(members, 0), (free, 1)] {
    for family in list.iter().filter_map(|at| workspace.rows[*at].family) {
      sizes.entry(family).or_default()[place] += 1;
    }
  }
  let mut cuts = sizes.iter().filter(|(_, [inside, all])| {
    *inside > 0 && *all >= FAMILY && (*inside as f32) < WHOLE * *all as f32
  });
  match (cuts.next(), cuts.next()) {
    (None, _) => Cut::None,
    (Some((family, [inside, _])), None) if *inside == members.len() => Cut::Within(*family),
    _ => Cut::Through,
  }
}

/// Whether the rules let a set through at all. A part of a family is tried only
/// when the family itself is no group.
#[allow(dead_code)]
pub fn may_be_tried(workspace: &Workspace, candidate: &Candidate, free: &[usize]) -> bool {
  cut(workspace, &candidate.members, free) != Cut::Through
}

/// Whether somebody could type this as the name of a group.
fn is_good_name(name: &str) -> bool {
  let said = words(name);
  name.chars().count() >= 2
    && name.chars().count() <= 40
    && said.iter().any(|word| word.kind == Kind::Word)
    && !said
      .iter()
      .all(|word| is_address_part(&word.key) || is_first_name(&word.key))
}

/// Of two sets that are as good, the one a person sees the reason of first.
/// Between parts of one Chinese word it is the name of a company, or the
/// longest part.
fn plain(workspace: &Workspace, candidate: &Candidate) -> f32 {
  let all = |bit: u16| {
    candidate
      .members
      .iter()
      .all(|at| workspace.rows[*at].has(candidate.sign) & bit != 0)
  };
  let sign = &workspace.signs[candidate.sign as usize];
  let whole = if brand_of_word(&sign.key).is_some() {
    0.05
  } else if sign.key.is_ascii() {
    0.0
  } else {
    0.01 * sign.key.chars().count().min(4) as f32
  };
  whole
    + match sign.about {
      About::Word if all(FIRST) => 0.3,
      About::Word if all(NAME) => 0.27,
      About::Word if all(TAG) => 0.25,
      About::Word if all(SIGNED) || all(START) => 0.2,
      About::Word => 0.05,
      About::Country => 0.05,
      About::Theme | About::Extensions | About::Mail => 0.0,
    }
}

/// The best group of each free profile, when one is sure enough. Profiles that
/// begin alike go together or not at all.
fn into_groups(workspace: &Workspace, judge: &impl Judge, free: &[usize]) -> Vec<(usize, usize)> {
  if workspace.groups() == 0 {
    return Vec::new();
  }
  let mut moves: Vec<(usize, usize)> = free
    .iter()
    .filter_map(|at| {
      let mut best = (0.0, 0);
      let mut next = 0.0;
      for (group, sure) in judge.fits(workspace, *at).into_iter().enumerate() {
        let sure = if workspace.is_called(*at, group) {
          1.0
        } else {
          sure
        };
        if sure > best.0 {
          next = best.0;
          best = (sure, group);
        } else if sure > next {
          next = sure;
        }
      }
      (best.0 >= judge.thresholds()[0] && best.0 - next >= CLEARLY && workspace.tied(*at, best.1))
        .then_some((*at, best.1))
    })
    .collect();

  let mut families: HashMap<u32, Vec<usize>> = HashMap::new();
  for at in free {
    if let Some(family) = workspace.rows[*at].family {
      families.entry(family).or_default().push(*at);
    }
  }
  for family in families.values().filter(|family| family.len() > 1) {
    let mut to: HashMap<usize, Vec<usize>> = HashMap::new();
    for (at, group) in moves.iter().filter(|(at, _)| family.contains(at)) {
      to.entry(*group).or_default().push(*at);
    }
    for (group, going) in to {
      let staying: Vec<usize> = family
        .iter()
        .copied()
        .filter(|at| !going.contains(at))
        .collect();
      if going.len() as f32 >= WHOLE * family.len() as f32 {
        moves.extend(
          staying
            .into_iter()
            .filter(|at| workspace.tied(*at, group))
            .map(|at| (at, group)),
        );
      } else if !sets_part_apart(workspace, group, &going, &staying) {
        moves.retain(|(at, _)| !going.contains(at));
      }
    }
  }
  moves
}

/// Whether a part of a family has a sign of the group that the rest has not.
fn sets_part_apart(
  workspace: &Workspace,
  group: usize,
  going: &[usize],
  staying: &[usize],
) -> bool {
  let has = |at: usize, sign: u32| {
    workspace.rows[at].has(sign) & (NAME | TAG | STRONG | START | PROXY) != 0
  };
  workspace.rows[going[0]].signs.iter().any(|(sign, _)| {
    workspace.signs[*sign as usize].about != About::Theme
      && workspace.sets_apart(group, *sign) >= TIE
      && going.iter().all(|at| has(*at, *sign))
      && staying.iter().filter(|at| has(**at, *sign)).count() as f32 <= APART * staying.len() as f32
  })
}

pub fn suggest(
  profiles: &[Facts],
  groups: &[String],
  table: Option<&Table>,
  judge: &impl Judge,
) -> Vec<Suggestion> {
  let workspace = Workspace::new(profiles, groups, table);
  let mut free = workspace.ungrouped();
  let mut out: Vec<Suggestion> = Vec::new();

  let moves = into_groups(&workspace, judge, &free);
  for group in 0..groups.len() {
    let members: Vec<usize> = moves
      .iter()
      .filter(|(_, to)| *to == group)
      .map(|(at, _)| *at)
      .collect();
    if let Some((reason, profiles)) = reason_of_group(&workspace, profiles, group, &members) {
      out.push(Suggestion {
        target: Target::Existing(group),
        reason,
        profiles,
      });
    }
  }
  // Also those that fit a group for no reason that can be told: they are not
  // free for a new one.
  free.retain(|at| !moves.iter().any(|(moved, _)| moved == at));

  let outside = OUTSIDE.max((OUTSIDE_SHARE * profiles.len() as f32) as usize);
  // As the person writes the names of groups.
  let small = groups.iter().filter(|name| capital(name) != **name).count() * 2 > groups.len();
  let mut tried = candidates(&workspace, &free);
  let mut scores: Vec<Option<f32>> = vec![None; tried.len()];
  // Whole families first. Only then the parts of one that is no group itself.
  let mut whole = true;
  loop {
    let mut best: Option<(f32, usize)> = None;
    for (i, candidate) in tried.iter().enumerate() {
      let score = *scores[i].get_or_insert_with(|| {
        if candidate.members.len() < FEWEST || candidate.members.len() + outside > profiles.len() {
          return 0.0;
        }
        judge.is_group(&workspace, candidate, &free)
      });
      // A whole family, by what it begins with, is what anybody sees first.
      let family = candidate
        .members
        .iter()
        .all(|at| workspace.rows[*at].begins_with(candidate.sign));
      let least = judge.thresholds()[1];
      if score < if family { least.min(FOR_FAMILY) } else { least } {
        continue;
      }
      let own = &workspace.signs[candidate.sign as usize];
      match cut(&workspace, &candidate.members, &free) {
        Cut::None => {}
        Cut::Within(family) if !whole && own.about != About::Theme && candidate.sign != family => {}
        _ => continue,
      }
      let rank = score
        + plain(&workspace, candidate)
        + 0.1 * (candidate.members.len() as f32).ln()
        + if family { 0.5 } else { 0.0 };
      if best.is_none_or(|(top, _)| rank > top) {
        best = Some((rank, i));
      }
    }
    let Some((_, i)) = best else {
      if whole {
        whole = false;
        continue;
      }
      break;
    };
    let members = std::mem::take(&mut tried[i].members);
    scores[i] = Some(0.0);
    // Nothing short and true to tell about it: no suggestion.
    let Some((target, reason)) = describe(
      &workspace,
      profiles,
      tried[i].sign,
      tried[i].places,
      &members,
    ) else {
      continue;
    };
    let target = match target {
      Target::Named(name) if !small => Target::Named(capital(&name)),
      other => other,
    };
    let taken = match &target {
      Target::Named(name) => {
        !is_good_name(name)
          || groups.iter().any(|group| same_name(group, name))
          || out
            .iter()
            .any(|one| matches!(&one.target, Target::Named(other) if same_name(other, name)))
      }
      Target::Topic(topic) => {
        let is_topic = |text: &str| {
          words(text)
            .iter()
            .any(|word| theme_of_word(&word.key).is_some_and(|theme| THEMES[theme] == *topic))
        };
        groups.iter().any(|group| is_topic(group))
          || out.iter().any(|one| match &one.target {
            Target::Named(name) => is_topic(name),
            other => *other == target,
          })
      }
      other => out.iter().any(|one| one.target == *other),
    };
    // A group of this name exists, and the profiles did not fit it.
    if taken {
      continue;
    }
    for (candidate, score) in tried.iter_mut().zip(&mut scores) {
      let before = candidate.members.len();
      candidate.members.retain(|at| !members.contains(at));
      if candidate.members.len() != before {
        *score = None;
      }
    }
    whole = true;
    free.retain(|at| !members.contains(at));
    out.push(Suggestion {
      target,
      reason,
      profiles: members,
    });
  }
  // The groups that exist, then the new ones, the largest first.
  out.sort_by_key(|one| {
    (
      !matches!(one.target, Target::Existing(_)),
      std::cmp::Reverse(one.profiles.len()),
    )
  });
  out
}

/// The name and the reason of a new group.
fn describe(
  workspace: &Workspace,
  profiles: &[Facts],
  sign: u32,
  places: u16,
  members: &[usize],
) -> Option<(Target, Reason)> {
  let own = &workspace.signs[sign as usize];
  Some(match own.about {
    About::Country => (
      Target::Country(own.key.clone()),
      reason_of_country(workspace, sign, members)?,
    ),
    About::Theme => {
      let theme = THEMES.iter().position(|theme| *theme == own.key)?;
      (
        Target::Topic(THEMES[theme]),
        reason_of_theme(workspace, theme, places, members)?,
      )
    }
    About::Extensions => (Target::Named(own.key.clone()), Reason::Extensions),
    About::Mail => (Target::Topic("mail"), Reason::MailAddresses),
    About::Word => {
      let reason = reason_of_word(workspace, profiles, sign, members);
      // Mailboxes, by the provider that they are signed in to.
      if is_address_part(&own.key) {
        return Some((Target::Topic("mail"), reason));
      }
      let name = match &reason {
        Reason::NamesStart(text)
        | Reason::NamesContain(text)
        | Reason::Tagged(text)
        | Reason::SignedIn(text)
        | Reason::Uses(text)
        | Reason::NotesMention(text) => text.clone(),
        _ => display(&own.key),
      };
      (Target::Named(name), reason)
    }
  })
}

fn reason_of_country(workspace: &Workspace, sign: u32, members: &[usize]) -> Option<Reason> {
  let all = |bit: u16| {
    members
      .iter()
      .all(|at| workspace.rows[*at].has(sign) & bit != 0)
  };
  let code = workspace.signs[sign as usize].key.clone();
  if all(PROXY) {
    Some(Reason::Country(code))
  } else {
    all(NAME).then_some(Reason::NamesCountry(code))
  }
}

/// Sites that are told by name.
const TOLD: usize = 3;

fn reason_of_theme(
  workspace: &Workspace,
  theme: usize,
  places: u16,
  members: &[usize],
) -> Option<Reason> {
  let rows = || members.iter().map(|at| &workspace.rows[*at]);
  let all = |bit: u16| rows().all(|row| row.theme == Some(theme) && row.theme_from & bit != 0);
  if places & NAME != 0 && all(NAME) {
    return Some(Reason::NamesTopic(THEMES[theme]));
  }
  if !all(SITE) {
    return None;
  }
  let mut used: HashMap<&str, usize> = HashMap::new();
  for (sign, seen) in rows().flat_map(|row| &row.signs) {
    let own = &workspace.signs[*sign as usize];
    if seen & (SITE | START) != 0
      && own.about == About::Word
      && theme_of_brand(&own.key) == Some(theme)
    {
      *used.entry(&own.key).or_default() += 1;
    }
  }
  let mut used: Vec<(&str, usize)> = used.into_iter().collect();
  used.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
  Some(Reason::Sites(
    used
      .into_iter()
      .take(TOLD)
      .map(|(brand, _)| display(brand))
      .collect(),
  ))
}

/// The strongest thing that is true for all of `members` about a word.
fn reason_of_word(
  workspace: &Workspace,
  profiles: &[Facts],
  sign: u32,
  members: &[usize],
) -> Reason {
  let key = &workspace.signs[sign as usize].key;
  let all = |bit: u16| {
    members
      .iter()
      .all(|at| workspace.rows[*at].has(sign) & bit != 0)
  };
  let names = || members.iter().map(|at| profiles[*at].name.as_str());
  if all(NAME) {
    let (text, start) = shared_text(names(), key);
    return if start {
      Reason::NamesStart(text)
    } else {
      Reason::NamesContain(text)
    };
  }
  if all(TAG) {
    let tags = members.iter().filter_map(|at| {
      profiles[*at]
        .tags
        .iter()
        .find(|tag| words(tag).iter().any(|word| word.key == *key))
    });
    return Reason::Tagged(shared_text(tags.map(String::as_str), key).0);
  }
  if all(SIGNED) {
    return Reason::SignedIn(display(key));
  }
  if all(START) {
    return Reason::StartPage(display(key));
  }
  if all(SITE | START) {
    return Reason::Uses(display(key));
  }
  if all(NOTE) {
    return Reason::NotesMention(display(key));
  }
  Reason::NameOrSite(display(key))
}

/// Why profiles go into a group that exists: the sign of the group that most of
/// them show, and those that show it. The others have no reason in common with
/// them and wait for another time.
fn reason_of_group(
  workspace: &Workspace,
  profiles: &[Facts],
  group: usize,
  members: &[usize],
) -> Option<(Reason, Vec<usize>)> {
  let mut best: Option<(f32, u32, u16)> = None;
  let mut tried: Vec<(u32, u16)> = Vec::new();
  for (sign, _) in members.iter().flat_map(|at| &workspace.rows[*at].signs) {
    // Each place a sign shows in is a reason of its own.
    for places in [NAME, TAG, SIGNED, START, SITE | START, PROXY] {
      if !tried.contains(&(*sign, places)) {
        tried.push((*sign, places));
      }
    }
  }
  let shows = |at: usize, sign: u32, places: u16| {
    let row = &workspace.rows[at];
    let seen = match workspace.signs[sign as usize].about {
      // A first word that others have too is stronger than a topic.
      About::Theme if row.family.is_some() => 0,
      About::Theme => row.has(sign).min(1) * row.theme_from,
      About::Extensions if places != SITE | START => 0,
      _ => row.has(sign),
    };
    seen & places != 0
  };
  for (sign, places) in tried {
    let of_group = workspace.sets_apart(group, sign);
    if of_group < TIE {
      continue;
    }
    let own = &workspace.signs[sign as usize];
    let count = members
      .iter()
      .filter(|at| shows(**at, sign, places))
      .count();
    if count == 0 {
      continue;
    }
    let rank = count as f32
      + 0.4 * of_group
      + if brand_of_word(&own.key).is_some() {
        0.03
      } else {
        0.0
      }
      + match own.about {
        About::Word if places & (NAME | TAG) != 0 => 0.3,
        About::Word => 0.2,
        About::Country => 0.1,
        About::Theme | About::Extensions | About::Mail => 0.0,
      };
    if best.is_none_or(|(top, ..)| rank > top) {
      best = Some((rank, sign, places));
    }
  }
  let (_, sign, places) = best?;
  let covered: Vec<usize> = members
    .iter()
    .copied()
    .filter(|at| shows(*at, sign, places))
    .collect();
  let reason = match describe(workspace, profiles, sign, places, &covered)?.1 {
    // One name does not "start with" itself.
    Reason::NamesStart(text) if covered.len() == 1 => Reason::NamesContain(text),
    reason => reason,
  };
  Some((reason, covered))
}

/// The keys of the words of a text, the place of the one that is looked for, the
/// text, and where each word is in it.
type Form<'a> = (Vec<String>, usize, &'a str, Vec<(usize, usize)>);

/// The words around `key` that all these texts have in common, as most of them
/// write it, and whether all begin with it.
fn shared_text<'a>(texts: impl Iterator<Item = &'a str>, key: &str) -> (String, bool) {
  let mut forms: Vec<Form> = Vec::new();
  let mut whole = true;
  let all: Vec<&str> = texts.collect();
  let first = all.first().copied();
  for text in all.iter().copied() {
    let list: Vec<_> = words(text)
      .into_iter()
      .skip_while(|word| word.kind == Kind::Number)
      .collect();
    match list.iter().position(|word| word.key == key) {
      Some(at) => forms.push((
        list
          .iter()
          .map(|word| match word.kind {
            // A number or a country is no part of a name.
            Kind::Number | Kind::Country(_) | Kind::Empty | Kind::Login => String::new(),
            Kind::Word | Kind::Person => word.key.clone(),
          })
          .collect(),
        at,
        text,
        list.iter().map(|word| (word.start, word.end)).collect(),
      )),
      None => whole = false,
    }
  }
  if !whole || forms.is_empty() {
    // A piece of a longer word of Chinese signs.
    let piece = first.and_then(|text| {
      words(text)
        .iter()
        .flat_map(pieces)
        .find(|piece| piece == key || brand_of_word(piece) == Some(key))
    });
    let text = piece.unwrap_or_else(|| display(key));
    let start = all.iter().all(|one| one.starts_with(&text));
    return (text, start);
  }
  let same = |step: isize| {
    let word = |form: &Form| {
      form
        .1
        .checked_add_signed(step)
        .and_then(|at| form.0.get(at).cloned())
        .filter(|word| !word.is_empty())
    };
    let first = word(&forms[0]);
    first.is_some() && forms.iter().all(|form| word(form) == first)
  };
  let mut from = 0;
  while forms.len() > 1 && same(from - 1) {
    from -= 1;
  }
  let mut to = 0;
  while forms.len() > 1 && same(to + 1) {
    to += 1;
  }
  let mut written: HashMap<&str, usize> = HashMap::new();
  for (_, at, text, places) in &forms {
    let start = places[at.saturating_add_signed(from)].0;
    let end = places[at.saturating_add_signed(to)].1;
    *written.entry(&text[start..end]).or_default() += 1;
  }
  let text = written
    .into_iter()
    .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0)))
    .map_or_else(|| key.to_string(), |(text, _)| text.to_string());
  let start = forms.iter().all(|form| {
    form.1.checked_add_signed(from) == Some(0)
      && form.2.starts_with(|sign: char| sign.is_alphanumeric())
  });
  (text, start)
}

/// How a word that nobody typed is written.
fn display(key: &str) -> String {
  brand_name(key).map_or_else(|| capital(key), str::to_string)
}

fn capital(text: &str) -> String {
  if text.chars().any(char::is_uppercase) {
    return text.to_string();
  }
  let mut signs = text.chars();
  signs.next().map_or_else(String::new, |first| {
    first.to_uppercase().chain(signs).collect()
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::group_suggestions::engine::Site;

  fn facts(name: &str, sites: &[&str]) -> Facts {
    Facts {
      name: name.to_string(),
      sites: sites
        .iter()
        .map(|domain| Site {
          domain: domain.to_string(),
          visits: 9,
          ..Site::default()
        })
        .collect(),
      ..Facts::default()
    }
  }

  #[test]
  fn a_topic_is_told_by_what_shows_it() {
    let all = [
      facts("Tidewear", &["etsy.com"]),
      facts("Paper Fox", &["etsy.com", "ebay.com"]),
      facts("Shop Olive", &[]),
      facts("Seller Row", &["ebay.com"]),
    ];
    let workspace = Workspace::new(&all, &[], None);
    let shops = THEMES.iter().position(|theme| *theme == "shops").unwrap();
    let reason = |members: &[usize]| {
      reason_of_theme(
        &workspace,
        shops,
        if members == [2, 3] { NAME } else { SITE },
        members,
      )
    };
    assert_eq!(
      reason(&[0, 1, 3]),
      Some(Reason::Sites(vec!["eBay".to_string(), "Etsy".to_string()]))
    );
    assert_eq!(reason(&[2, 3]), Some(Reason::NamesTopic("shops")));
    // One by its site and one by its name: nothing is true for both.
    assert_eq!(reason(&[0, 2]), None);
  }

  #[test]
  fn a_country_is_told_by_the_proxy_or_the_name() {
    let mut all = [facts("DE 1", &[]), facts("DE 2", &[]), facts("Olga", &[])];
    for one in &mut all[1..] {
      one.country = Some("DE".to_string());
    }
    let workspace = Workspace::new(&all, &[], None);
    let sign = workspace.rows[0].country.unwrap();
    let reason = |members: &[usize]| reason_of_country(&workspace, sign, members);
    assert_eq!(reason(&[1, 2]), Some(Reason::Country("DE".to_string())));
    assert_eq!(
      reason(&[0, 1]),
      Some(Reason::NamesCountry("DE".to_string()))
    );
    assert_eq!(reason(&[0, 2]), None);
  }
}
