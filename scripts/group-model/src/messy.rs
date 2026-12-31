//! Invented workspaces the way they grow: one import after the other, names
//! from a table or a shop of accounts, a few profiles named by hand.

use crate::engine::{Facts, Site};
use crate::generate::{
  made_up, proper, split, Case, COUNTRY_CODES, FIRST_NAMES, NOISE_SITES, NOW, PLATFORMS, STATE_TAGS,
};
use crate::random::Random;

const PREFIXES: &str = "mail acc acct log login box game shop store fb ig tg wa ads bm farm client user prof seller buyer work main bot sim warm order lead team set batch drop node wallet \
  konto kunde lager bestellung аккаунт почта вк авито фарм клиент заказ инста cuenta tienda cliente correo compte boutique loja pedido 店舗 出品 顧客 店铺 客户 号 steam discord roblox tiktok amazon etsy ebay \
  gmail outlook hot new vip old usa eu";
const LOGIN_WORDS: &str = "wolf dark star shadow king queen lucky happy blue red sun moon fire ice cool crazy sweet little big real mister miss dragon tiger bear fox cat dog bird rider gamer player shop bank \
  travel music love life home work crypto job game family doc art photo film chef coach nurse pilot racer hunter ninja pixel sky rock storm rose lily angel baby boss captain doctor money dollar trade market";
const SURNAMES: &str = "smith jones taylor brown wilson miller davis garcia martinez lopez lee walker hall young allen wright scott hill green baker nelson carter mitchell perez roberts turner phillips campbell \
  parker evans edwards collins mueller schmidt schneider fischer weber meyer wagner becker hoffmann ivanov petrov sidorov popov volkov novak kovacs horvat rossi russo ferrari silva santos oliveira souza costa \
  dubois moreau laurent simon michel tanaka suzuki sato kim park choi nguyen tran wang li zhang chen";
const MAIL_ENDS: &str = "gmail.com gmail.com outlook.com hotmail.com yahoo.com icloud.com proton.me gmx.de web.de mail.ru yandex.ru rambler.ru inbox.ru aol.com live.com t-online.de libero.it orange.fr uol.com.br qq.com 163.com example.com";
const HAND: &str = "test tuesday|do not open|wife laptop|old phone|backup|recovery|tmp|asdf|new one|blue|spare|ask Tom|later|misc|for mum|printer|not this|copy of copy|check|holiday|invoices|taxes|bank|doctor|school|music|personal|private stuff|\
  не трогать|мама|разобраться|старое|потом|проверка|Oma|Steuer|egal|Drucker|nicht löschen|später|cosas|viejo|abuela|cuentas|trabajo|bidule|truc|impôts|vieux|仮|妹|あとで|請求書|備用|财务|看一下|coisas|velho|contadora";
const GENERIC: &str = "Personal Work Temp Private Misc Archive Clients Brands Other Privat Arbeit Kunden Sonstiges Личное Работа Архив Разное Trabajo Otros Perso Travail Divers Pessoal Trabalho 個人 仕事 その他 个人 工作 其他";
const TRACKERS: &str = "doubleclick.net adnxs.com criteo.com pubmatic.com rubiconproject.com openx.net demdex.net taboola.com outbrain.com linkedin.com bing.com";
const ZONES: [&str; 8] = [
  "America/New_York",
  "Europe/Berlin",
  "Europe/London",
  "America/Los_Angeles",
  "Asia/Tokyo",
  "Europe/Moscow",
  "America/Sao_Paulo",
  "Europe/Paris",
];
const PROVIDERS: [&str; 7] = [
  "Hetzner",
  "Comcast",
  "Vodafone",
  "OVH",
  "Telekom",
  "M247",
  "Rostelecom",
];

fn login(random: &mut Random) -> String {
  let first = random.pick(&split(FIRST_NAMES)).to_lowercase();
  let first = if first.is_ascii() {
    first
  } else {
    made_up(random).to_lowercase()
  };
  let surname = *random.pick(&split(SURNAMES));
  let word = *random.pick(&split(LOGIN_WORDS));
  let other = *random.pick(&split(LOGIN_WORDS));
  let initial = &first[..1];
  let mut login = match random.below(11) {
    0 => format!("{first}{surname}"),
    1 => format!("{first}.{surname}"),
    2 => format!("{initial}{surname}"),
    3 => format!("{first}_{word}"),
    4 => format!("{word}{other}"),
    5 => format!("{surname}.{first}"),
    6 => first,
    7 => letters(random, 6),
    8 => format!("{word}{surname}"),
    9 => format!("{surname}{initial}"),
    _ => made_up(random).to_lowercase(),
  };
  if random.chance(0.6) {
    let digits = 1 + random.below(4);
    login += &number(random, digits);
  }
  login
}

fn letters(random: &mut Random, count: usize) -> String {
  (0..count)
    .map(|_| char::from(b'a' + random.below(26) as u8))
    .collect()
}

fn number(random: &mut Random, digits: usize) -> String {
  (0..digits)
    .map(|_| char::from(b'0' + random.below(10) as u8))
    .collect()
}

fn hex(random: &mut Random, count: usize) -> String {
  (0..count)
    .map(|_| *random.pick(&b"0123456789abcdef".map(char::from)))
    .collect()
}

/// What stands behind the first part of a name.
#[derive(Clone, Copy)]
enum Tail {
  Mail,
  Login,
  Count,
  Number,
  Hex,
  Person,
  Word,
}

fn tail(random: &mut Random, kind: Tail, at: usize, end: &str) -> String {
  match kind {
    Tail::Mail => format!("{}@{end}", login(random)),
    Tail::Login => login(random),
    Tail::Count => match end.len() % 3 {
      0 => format!("{:03}", at + 1),
      1 => format!("{:02}", at + 1),
      _ => format!("{}", at + 1),
    },
    Tail::Number => number(random, 4 + end.len() % 5),
    Tail::Hex => hex(random, 6 + end.len() % 5),
    Tail::Person => random.pick(&split(FIRST_NAMES)).to_string(),
    Tail::Word => proper(random),
  }
}

/// Where a block of profiles comes from.
#[derive(Clone)]
struct Origin {
  country: Option<&'static str>,
  city: Option<String>,
  provider: Option<String>,
  route: Option<String>,
  zone: Option<String>,
  language: Option<String>,
  os: String,
  /// All in one go, or over a year.
  made: Option<u64>,
  launched: f32,
  launches: usize,
  read: f32,
  noise: usize,
}

fn origin(random: &mut Random) -> Origin {
  Origin {
    country: random.chance(0.6).then(|| *random.pick(&COUNTRY_CODES)),
    city: random.chance(0.3).then(|| proper(random)),
    provider: random
      .chance(0.4)
      .then(|| random.pick(&PROVIDERS).to_string()),
    route: random.chance(0.3).then(|| hex(random, 8)),
    zone: random.chance(0.5).then(|| random.pick(&ZONES).to_string()),
    language: random.chance(0.5).then(|| {
      random
        .pick(&["en-US", "de-DE", "ru-RU", "es-ES", "ja-JP", "fr-FR"])
        .to_string()
    }),
    os: random.pick(&["windows", "macos", "linux"]).to_string(),
    made: random
      .chance(0.6)
      .then(|| NOW - random.below(300 * 86_400) as u64),
    launched: *random.pick(&[0.05, 0.3, 0.7, 1.0]),
    launches: random.below(30),
    read: *random.pick(&[0.4, 0.8, 0.95, 1.0]),
    noise: random.below(7),
  }
}

fn put(facts: &mut Facts, domain: &str, visits: u32, signed_in: bool, session: bool) {
  if facts.sites.iter().all(|site| site.domain != domain) {
    facts.sites.push(Site {
      domain: domain.to_string(),
      visits,
      signed_in,
      session,
      storage: visits > 0,
      ..Site::default()
    });
  }
}

fn from(random: &mut Random, origin: &Origin, at: usize) -> Facts {
  let mut facts = Facts {
    country: origin.country.map(str::to_string),
    city: origin.city.clone(),
    provider: origin.provider.clone(),
    route: origin.route.clone(),
    time_zone: origin.zone.clone(),
    language: origin.language.clone(),
    os: Some(if random.chance(0.9) {
      origin.os.clone()
    } else {
      "windows".to_string()
    }),
    ..Facts::default()
  };
  let made = match origin.made {
    Some(start) => start + (at * (1 + random.below(8))) as u64,
    None => NOW - random.below(300 * 86_400) as u64,
  };
  facts.created = random.chance(0.97).then_some(made);
  if random.chance(origin.launched) {
    facts.launched = Some(NOW - random.below(60 * 86_400) as u64);
    facts.launches = 1 + random.below(origin.launches + 1) as u32;
  }
  if random.chance(origin.read) {
    let noise = split(NOISE_SITES);
    for _ in 0..random.below(origin.noise + 1) {
      let domain = *random.pick(&noise);
      let visits = random.below(9) as u32;
      let signed_in = random.chance(0.08);
      put(&mut facts, domain, visits, signed_in, random.chance(0.1));
    }
    let trackers = split(TRACKERS);
    for _ in 0..random.below(4) {
      put(
        &mut facts,
        random.pick(&trackers),
        0,
        false,
        random.chance(0.1),
      );
    }
  }
  facts
}

struct Block {
  facts: Vec<Facts>,
  label: Option<String>,
  /// Who the label is right for.
  holds: Vec<bool>,
  /// Names of a group for it.
  called: Vec<String>,
}

fn block(random: &mut Random, size: usize, shared: &Origin) -> Block {
  let origin = if random.chance(0.5) {
    shared.clone()
  } else {
    origin(random)
  };
  let ends = split(MAIL_ENDS);
  let end = *random.pick(&ends);
  let one_end = random.chance(0.6);
  let prefix = match random.below(5) {
    0 => {
      let short = 2 + random.below(3);
      letters(random, short).to_uppercase()
    }
    1 => made_up(random),
    _ => random.pick(&split(PREFIXES)).to_string(),
  };
  let prefix = match random.below(4) {
    0 => prefix.to_uppercase(),
    _ => prefix,
  };
  let between = *random.pick(&["-", "-", "_", "_", " ", " ", ".", ":", "/", " - ", "|"]);
  let kinds = [
    Tail::Mail,
    Tail::Mail,
    Tail::Login,
    Tail::Login,
    Tail::Count,
    Tail::Number,
    Tail::Hex,
    Tail::Person,
    Tail::Word,
  ];
  let tail_kind = *random.pick(&kinds);
  let platforms = split(PLATFORMS);
  let (platform, domain) = random.pick(&platforms).split_once(':').unwrap_or_default();
  // How sure the site of the block is, if it has one.
  let sure = *random.pick(&[0.0, 0.0, 0.5, 0.9, 1.0]);
  let knows_login = random.chance(0.6);
  let kind = random.below(20);
  let tag = proper(random);
  let mut facts = Vec::with_capacity(size);
  for at in 0..size {
    let mut own = from(random, &origin, at);
    let end = if one_end { end } else { *random.pick(&ends) };
    let uses = |own: &mut Facts, sure: f32, random: &mut Random| {
      if random.chance(sure) {
        let visits = 3 + random.below(40) as u32;
        own.sites.retain(|site| site.domain != domain);
        put(
          own,
          domain,
          visits,
          knows_login && random.chance(0.9),
          random.chance(0.6),
        );
        own.sites.sort_by_key(|site| std::cmp::Reverse(site.visits));
      }
    };
    match kind {
      // One first part, then something of its own.
      0..=8 => {
        own.name = format!("{prefix}{between}{}", tail(random, tail_kind, at, end));
        if random.chance(0.04) {
          own.name = format!("{} ({})", own.name, 1 + random.below(5));
        }
        uses(&mut own, sure, random);
      }
      9 | 10 => own.name = format!("{}{}", prefix, tail(random, Tail::Number, at, end)),
      11 => {
        own.name = tail(random, Tail::Mail, at, end);
        uses(&mut own, sure, random);
      }
      // Nothing in the name: a site says it, or nothing does.
      12..=14 => {
        own.name = match kind {
          12 => tail(random, Tail::Login, at, end),
          13 => tail(random, Tail::Number, at, end),
          _ => tail(random, Tail::Hex, at, end),
        };
        uses(&mut own, sure, random);
      }
      15 => {
        own.name = login(random);
        own.tags.push(tag.clone());
      }
      16 => {
        own.name = format!(
          "{} {}",
          random.pick(&[
            "Profile",
            "Profil",
            "Профиль",
            "プロファイル",
            "New profile",
            "Account",
            "Perfil"
          ]),
          at + 1
        )
      }
      // Loose names, each its own.
      17 => own.name = format!("{} {}", proper(random), proper(random)),
      18 => {
        own.name = login(random);
      }
      _ => {
        own.name = random
          .pick(&HAND.split('|').map(str::trim).collect::<Vec<_>>())
          .to_string()
      }
    }
    if random.chance(0.03) {
      let states = split(STATE_TAGS);
      own.tags.push(random.pick(&states).to_string());
    }
    facts.push(own);
  }
  let word = |text: &str| text.chars().filter(|sign| sign.is_alphabetic()).count() >= 2;
  let by_site = sure >= 0.9 && !["google.com"].contains(&domain);
  let says_nothing = [
    "gmail",
    "outlook",
    "hot",
    "new",
    "vip",
    "old",
    "usa",
    "eu",
    "user",
    "prof",
    "main",
    "acc",
    "acct",
    "аккаунт",
    "号",
    "compte",
    "cuenta",
    "konto",
    "warm",
    "main",
    "bot",
  ];
  let (label, called) = match kind {
    0..=10 if word(&prefix) && !says_nothing.contains(&prefix.to_lowercase().as_str()) => {
      (Some(prefix.clone()), vec![prefix.clone()])
    }
    // Somebody may sort by it or not: no answer is wrong.
    9 | 10 => (Some("?".to_string()), Vec::new()),
    0..=8 if !by_site => (Some("?".to_string()), Vec::new()),
    // Those that are for the site are a group, also when the others are not.
    12..=14 if sure > 0.0 => (Some(format!("@{domain}")), vec![platform.to_string()]),
    0..=8 | 11 if by_site => (Some(format!("@{domain}")), vec![platform.to_string()]),
    11 => (
      Some("mail".to_string()),
      vec!["Mail".to_string(), "Email".to_string()],
    ),
    15 => (Some(tag.clone()), vec![tag]),
    _ => (None, Vec::new()),
  };
  let by_one = matches!(kind, 12..=14);
  let holds = facts
    .iter()
    .map(|own| {
      !by_one
        || own
          .sites
          .iter()
          .any(|site| site.domain == domain && site.visits >= 3)
    })
    .collect();
  Block {
    facts,
    label,
    holds,
    called,
  }
}

/// One first part for all of them, and what is behind it tells them apart.
fn one_prefix(random: &mut Random, size: usize) -> Case {
  let prefix = random.pick(&split(PREFIXES)).to_string();
  let origin = origin(random);
  let platforms = split(PLATFORMS);
  let parts = 1 + random.below(4);
  let by = random.below(3);
  let ways: Vec<(&str, &str, &str, String)> = (0..parts)
    .map(|_| {
      let (name, domain) = random.pick(&platforms).split_once(':').unwrap_or_default();
      (name, domain, *random.pick(&COUNTRY_CODES), proper(random))
    })
    .collect();
  let mut case = Case {
    groups: Vec::new(),
    facts: Vec::new(),
    labels: Vec::new(),
  };
  for at in 0..size {
    let (_, domain, country, part) = random.pick(&ways);
    let mut own = from(random, &origin, at);
    let label = match by {
      0 => {
        own.name = format!("{prefix}-{}", login(random));
        own.sites.clear();
        put(
          &mut own,
          domain,
          5 + random.below(30) as u32,
          random.chance(0.8),
          true,
        );
        format!("@{domain}")
      }
      1 => {
        own.name = format!("{prefix}-{country}-{:03}", at + 1);
        own.country = Some(country.to_string());
        country.to_string()
      }
      _ => {
        own.name = format!("{prefix}_{part}_{}", number(random, 3));
        part.clone()
      }
    };
    case.facts.push(own);
    case
      .labels
      .push(if parts > 1 { vec![label] } else { Vec::new() });
  }
  case
}

pub fn messy(random: &mut Random) -> Case {
  let size = (18.0 * (1.0 + random.unit() * 2.4).powf(2.7)) as usize;
  if random.chance(0.08) {
    return one_prefix(random, size.min(160));
  }
  let shared = origin(random);
  let mut case = Case {
    groups: Vec::new(),
    facts: Vec::new(),
    labels: Vec::new(),
  };
  // Groups that hold what no name tells.
  let generic = split(GENERIC);
  for _ in 0..random.below(4) {
    let name = random.pick(&generic).to_string();
    if case.groups.contains(&name) {
      continue;
    }
    case.groups.push(name);
    let group = case.groups.len() - 1;
    let kind = random.below(3);
    for at in 0..random.below(26) {
      let mut own = from(random, &shared, at);
      own.name = match kind {
        0 => random.pick(&split(FIRST_NAMES)).to_string(),
        1 => format!("{} {}", proper(random), proper(random)),
        _ => random
          .pick(&HAND.split('|').map(str::trim).collect::<Vec<_>>())
          .to_string(),
      };
      own.group = Some(group);
      case.facts.push(own);
      case.labels.push(vec![format!("={}", case.groups[group])]);
    }
  }
  let count = 1 + random.below(6);
  let mut left = size;
  let sorted = *random.pick(&[0.0, 0.0, 0.3, 0.6]);
  for i in 0..count {
    let share = if i == 0 && random.chance(0.5) {
      0.4 + random.unit() * 0.45
    } else {
      random.unit() * 0.5
    };
    let own = ((left as f32 * share) as usize).max(1);
    left = left.saturating_sub(own);
    let block = block(random, own, &shared);
    let mut label = block.label;
    let mut inside = 0.0;
    let mut group = None;
    if let Some(known) = label
      .as_ref()
      .filter(|label| *label != "?" && random.chance(sorted))
    {
      inside = *random.pick(&[0.0, 0.1, 0.4, 0.8]);
      let odd = inside >= 0.4 && own >= 10 && random.chance(0.3);
      let name = if odd {
        proper(random)
      } else {
        random.pick(&block.called).clone()
      };
      if !case.groups.contains(&name)
        && !case
          .labels
          .iter()
          .any(|labels| labels.first() == Some(known))
      {
        label = Some(format!("={name}"));
        case.groups.push(name);
        group = Some(case.groups.len() - 1);
      }
    }
    for (mut own, holds) in block.facts.into_iter().zip(block.holds) {
      if holds && random.chance(inside) {
        own.group = group;
      }
      case.facts.push(own);
      case
        .labels
        .push(label.iter().filter(|_| holds).cloned().collect());
    }
  }
  // Some that somebody named by hand.
  let hand: Vec<&str> = HAND.split('|').map(str::trim).collect();
  for at in 0..random.below(2 + size / 8).min(40) {
    let mut own = from(random, &shared, at);
    own.name = match random.below(4) {
      0 => random.pick(&split(FIRST_NAMES)).to_string(),
      1 => proper(random),
      _ => random.pick(&hand).to_string(),
    };
    own.created = Some(NOW - random.below(300 * 86_400) as u64);
    case.facts.push(own);
    case.labels.push(Vec::new());
  }
  case
}
