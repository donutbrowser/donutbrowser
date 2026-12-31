//! Invented workspaces with the groups that a person would make of them.

use crate::engine::{Facts, Site};
use crate::random::Random;

pub struct Case {
  pub groups: Vec<String>,
  pub facts: Vec<Facts>,
  /// The group that is right for each profile, in each way to sort them that a
  /// person may choose. Empty: it belongs nowhere.
  pub labels: Vec<Vec<String>>,
}

pub const NOW: u64 = 1_790_000_000;

struct Topic {
  /// Names of the group, in the languages of `LANGUAGES`.
  words: [&'static str; 8],
  /// Other words of the topic for the names of profiles, any language.
  more: &'static str,
  sites: &'static str,
}

const LANGUAGES: usize = 8;

/// en de ru ja es fr pt zh
const TOPICS: [Topic; 12] = [
  Topic {
    words: ["Social|Social media|Socials|SMM", "Social Media|Soziales", "Соцсети|СММ|Соцсеть", "SNS|ソーシャル", "Redes|Redes sociales", "Réseaux|Réseaux sociaux", "Redes sociais|Redes", "社媒|社交媒体"],
    more: "Reels Stories Creator Influencer Community Memes Fanpage Канал Паблик Блогер フォロワー Posts Seguidores Audience",
    sites: "instagram.com facebook.com tiktok.com x.com linkedin.com pinterest.com reddit.com threads.net youtube.com vk.com",
  },
  Topic {
    words: ["Shops|Stores|Shop|Sellers", "Shops|Läden|Händler", "Магазины|Магазин|Маркетплейсы", "店舗|ショップ|出品", "Tiendas|Tienda", "Boutiques|Boutique", "Lojas|Loja", "店铺|网店"],
    more: "Seller Storefront Orders Listing Витрина Поставка Dropship Merch Outlet Handel Bestellungen Commandes Vendas",
    sites: "etsy.com ebay.com amazon.com shopify.com walmart.com aliexpress.com wildberries.ru ozon.ru rakuten.co.jp mercari.com allegro.pl zalando.de vinted.fr mercadolibre.com.mx shopee.com.br taobao.com",
  },
  Topic {
    words: ["Ads|Ad accounts|Campaigns", "Werbung|Anzeigen|Kampagnen", "Реклама|Кабинеты", "広告|運用", "Anuncios|Campañas", "Publicité|Campagnes", "Anúncios|Campanhas", "广告|投放"],
    more: "Adset BM Farm PPC Creatives Арбитраж Крео Залив Leads Retargeting Budget Tráfego Performance",
    sites: "facebook.com google.com taboola.com outbrain.com propellerads.com tiktok.com mgid.com keitaro.io",
  },
  Topic {
    words: ["Crypto|Wallets|Airdrops", "Krypto|Wallets", "Крипта|Кошельки|Дропы", "仮想通貨|エアドロ", "Cripto|Wallets", "Crypto|Wallets", "Cripto|Carteiras", "钱包|空投"],
    more: "Node Testnet Drop Staking Bridge Farm Swap Degen Ретро ウォレット 撸毛 Mint L2",
    sites: "binance.com coinbase.com bybit.com metamask.io opensea.io uniswap.org galxe.com debank.com layerzero.network zksync.io okx.com",
  },
  Topic {
    words: ["Private|Personal", "Privat|Persönlich", "Личное|Личные", "個人|プライベート", "Personal|Privado", "Personnel|Privé", "Pessoal", "个人|私人"],
    more: "Banking Travel Family Taxes Health Reisen Steuern Bank Банк Отпуск 銀行 旅行 Viajes Voyages Banque Viagem Urlaub Insurance",
    sites: "chase.com paypal.com booking.com airbnb.com netflix.com sparkasse.de sberbank.ru gosuslugi.ru revolut.com bnpparibas.fr bbva.es",
  },
  Topic {
    words: ["Testing|QA|Tests", "Tests|Testen", "Тесты|Тестирование", "テスト|検証", "Pruebas", "Tests|Recette", "Testes", "测试"],
    more: "Staging Checkout Regression Bug Sandbox Smoke Login-Test Стейдж 動作確認 Debug Signup",
    sites: "browserstack.com sentry.io vercel.app netlify.app atlassian.net github.com",
  },
  Topic {
    words: ["Games|Gaming", "Spiele|Gaming", "Игры", "ゲーム", "Juegos", "Jeux", "Jogos", "游戏"],
    more: "Guild Raid Boost Farm Main-Char Alt Гильдия リセマラ Ranked Skins Account-Trade",
    sites: "steampowered.com roblox.com epicgames.com blizzard.com riotgames.com funpay.com g2g.com",
  },
  Topic {
    words: ["Research|Monitoring|Prices", "Recherche|Preise", "Парсинг|Исследования|Цены", "調査|リサーチ", "Investigación|Precios", "Recherche|Veille", "Pesquisa|Preços", "调研|监控"],
    more: "Competitors Suppliers Reviews Scraper Market Konkurrenz Lieferanten Конкуренты Поставщики 競合 仕入先 Proveedores Concurrents Trends",
    sites: "similarweb.com semrush.com ahrefs.com keepa.com idealo.de trustpilot.com kakaku.com",
  },
  Topic {
    words: ["Betting|Bets", "Wetten", "Ставки|БК", "競馬|ブックメーカー", "Apuestas", "Paris sportifs", "Apostas", "博彩"],
    more: "Odds Bookie Matched Sure Вилки Casino Freebet Poker",
    sites: "bet365.com pinnacle.com betfair.com williamhill.com fonbet.ru winline.ru bwin.com winamax.fr betano.com",
  },
  Topic {
    words: ["Recruiting|Jobs|Hiring", "Recruiting|Bewerbungen", "Рекрутинг|Вакансии", "採用|求人", "Empleo|Reclutamiento", "Recrutement|Emploi", "Vagas|Recrutamento", "招聘"],
    more: "Sourcing Candidates HR Talent Резюме Кандидаты スカウト Interviews",
    sites: "linkedin.com indeed.com glassdoor.com stepstone.de hh.ru upwork.com doda.jp infojobs.net",
  },
  Topic {
    words: ["Dating", "Dating", "Знакомства", "マッチング|出会い", "Citas", "Rencontres", "Namoro", "交友"],
    more: "Singles Matches Chats Свидания 婚活",
    sites: "tinder.com bumble.com hinge.co badoo.com okcupid.com mamba.ru pairs.lv",
  },
  // Work without a topic of its own.
  Topic {
    words: ["Office|Team|Work", "Büro|Team|Arbeit", "Работа|Команда", "仕事|業務", "Trabajo|Equipo", "Bureau|Équipe", "Trabalho|Equipe", "工作|团队"],
    more: "Support Newsletter CRM Invoices Buchhaltung Отдел Helpdesk Intranet Meetings",
    sites: "slack.com notion.so hubspot.com zendesk.com trello.com mailchimp.com figma.com canva.com",
  },
];

pub const PLATFORMS: &str = "Facebook:facebook.com Instagram:instagram.com TikTok:tiktok.com Etsy:etsy.com eBay:ebay.com Amazon:amazon.com Shopify:shopify.com \
  Walmart:walmart.com LinkedIn:linkedin.com Reddit:reddit.com Pinterest:pinterest.com YouTube:youtube.com Twitter:x.com Discord:discord.com Telegram:telegram.org \
  Binance:binance.com Bybit:bybit.com OKX:okx.com Wildberries:wildberries.ru Ozon:ozon.ru Avito:avito.ru VK:vk.com Rakuten:rakuten.co.jp Mercari:mercari.com \
  メルカリ:mercari.com 楽天:rakuten.co.jp インスタ:instagram.com 淘宝:taobao.com 小红书:xiaohongshu.com 抖音:douyin.com ВБ:wildberries.ru Инста:instagram.com Авито:avito.ru \
  FB:facebook.com IG:instagram.com TT:tiktok.com Allegro:allegro.pl Vinted:vinted.com Upwork:upwork.com Fiverr:fiverr.com Steam:steampowered.com Roblox:roblox.com \
  Bet365:bet365.com Tinder:tinder.com Zalando:zalando.de Otto:otto.de Kleinanzeigen:kleinanzeigen.de Walmart:walmart.com Shopee:shopee.com Lazada:lazada.com";

pub const FIRST_NAMES: &str = "Anna Ben Clara David Emma Felix Greta Hugo Irina Jonas Karim Lena Marco Nina Oskar Paula Quentin Rosa Samuel Tina Umar Vera Walter Yuki Zoe \
  Олег Марина Сергей Дарья Павел Ирина Алексей 田中 佐藤 鈴木 高橋 花子 太郎 健一 李伟 王芳 张敏 刘洋 María José Lucía Carlos Chloé Louis João Beatriz Noah Olivia Liam Mia";

const COMMON_WORDS: &str = "river stone paper olive tide lamp cloud forest copper silver bright quiet garden harbor lemon winter summer north bridge falcon maple \
  кедр берег заря облако мост янтарь 桜 森 月 海 花 星 风 云 山 竹 sol luna casa campo flor bleu vent pierre haus wald licht berg stern casa verde rio";

const CITIES: &str = "Berlin Hamburg München Paris Lyon Madrid Sevilla London Leeds Boston Austin Miami Москва Казань Сочи 東京 大阪 福岡 上海 深圳 Lisboa Porto Rio Roma Milano Wien Praha Oslo";

pub const COUNTRY_CODES: [&str; 22] = [
  "US", "DE", "FR", "GB", "ES", "IT", "NL", "PL", "JP", "BR", "MX", "CA", "AU", "SE", "RU", "UA",
  "TR", "IN", "PT", "AT", "CH", "KR",
];
const COUNTRY_NAMES: &str = "US:USA US:США US:アメリカ US:美国 DE:Germany DE:Deutschland DE:Германия DE:ドイツ DE:德国 FR:France FR:Frankreich FR:Франция GB:UK GB:England \
  ES:Spain ES:España ES:Spanien IT:Italy IT:Italien IT:Italia JP:Japan JP:日本 BR:Brasil BR:Brazil PL:Polska PL:Polen CA:Canada TR:Türkei AU:Australia";

/// Tags that cut through every group: how far along something is.
pub const STATE_TAGS: &str = "new warm ready banned vip check active paused hot cold todo done old verified aged fresh новый прогрев бан готов активный 新規 停止中 確認 neu aktiv gesperrt nuevo activo nouveau actif 新 已封";

/// What an agency has for each of its clients, with the site.
const CHANNELS: &str = "Meta:facebook.com Facebook:facebook.com Insta:instagram.com Instagram:instagram.com Google:google.com TikTok:tiktok.com LinkedIn:linkedin.com Shop:shopify.com \
  Website:wordpress.com Web:wix.com Pinterest:pinterest.com YouTube:youtube.com Ads:google.com X:x.com Инста:instagram.com ВК:vk.com Телеграм:telegram.org Сайт:tilda.cc Тикток:tiktok.com \
  インスタ:instagram.com LINE:line.me ツイッター:x.com 抖音:douyin.com 微博:weibo.com 小红书:xiaohongshu.com Tienda:shopify.com Boutique:shopify.com Loja:shopee.com.br Mail:outlook.com Amazon:amazon.com Etsy:etsy.com";

pub const NOISE_SITES: &str = "google.com youtube.com wikipedia.org google.com google.com bing.com whoer.net reddit.com github.com amazon.com chatgpt.com weather.com nytimes.com spiegel.de lenta.ru \
  yahoo.co.jp canva.com notion.so facebook.com paypal.com stackoverflow.com medium.com imdb.com spotify.com netflix.com openai.com translate.com zoom.us cnn.com lemonde.fr elpais.com";

pub fn split(list: &'static str) -> Vec<&'static str> {
  list.split_whitespace().collect()
}

pub fn made_up(random: &mut Random) -> String {
  const PARTS: [&str; 34] = [
    "no", "va", "ri", "do", "lu", "mi", "ka", "te", "so", "len", "tor", "vex", "zan", "pil", "gra",
    "ber", "ol", "fin", "da", "ro", "mel", "qui", "sta", "ver", "hal", "wen", "bri", "co", "ty",
    "jun", "pra", "xi", "gel", "ur",
  ];
  let count = 2 + random.below(2);
  let mut word: String = (0..count).map(|_| *random.pick(&PARTS)).collect();
  word[..1].make_ascii_uppercase();
  word
}

/// A name of a client, a brand or a project.
pub fn proper(random: &mut Random) -> String {
  let word = |random: &mut Random| match random.below(4) {
    0 => {
      let word = random.pick(&split(COMMON_WORDS)).to_string();
      let mut signs = word.chars();
      signs
        .next()
        .map(|first| first.to_uppercase().chain(signs).collect())
        .unwrap_or_default()
    }
    1 => random.pick(&split(FIRST_NAMES)).to_string(),
    _ => made_up(random),
  };
  if random.chance(0.25) {
    format!("{} {}", word(random), word(random))
  } else {
    word(random)
  }
}

/// How the names of a group are built.
#[derive(Clone)]
struct Pattern {
  between: &'static str,
  number: u8,
  order: u8,
  country: f32,
  lower: bool,
}

fn pattern(random: &mut Random) -> Pattern {
  Pattern {
    between: random.pick(&[" ", " ", " ", "-", "_", " - ", " | ", ""]),
    number: random.below(4) as u8,
    order: random.below(5) as u8,
    country: *random.pick(&[0.0, 0.0, 0.0, 0.9, 0.5]),
    lower: random.chance(0.15),
  }
}

/// What the profiles of one group share.
struct Kind {
  label: String,
  /// Other names for it, in the names of the profiles.
  words: Vec<String>,
  /// How often a profile says one of `words` in its name.
  says: f32,
  tag: Option<String>,
  tags: f32,
  sites: Vec<&'static str>,
  /// How often a profile has one of `sites`.
  uses: f32,
  country: Option<&'static str>,
  created: Option<u64>,
  extensions: Option<String>,
  pattern: Pattern,
}

fn site(domain: &str, signed_in: bool, start_page: bool) -> Site {
  Site {
    domain: domain.to_string(),
    visits: 12,
    signed_in,
    start_page,
    ..Site::default()
  }
}

struct Habits {
  /// Sites are known at all: a new computer has none.
  sites: f32,
  countries: Vec<&'static str>,
  proxies: f32,
  states: f32,
  os: Vec<&'static str>,
  filler: u8,
  noise: usize,
  /// All were made on one day, or nobody knows when.
  one_day: Option<u64>,
  dates: f32,
  /// The same few people in each group.
  people: Vec<&'static str>,
  /// The same few channels for each client.
  channels: Vec<&'static str>,
}

fn habits(random: &mut Random) -> Habits {
  let countries = 1 + random.below(6);
  Habits {
    sites: *random.pick(&[0.0, 0.3, 0.7, 0.9, 1.0]),
    countries: (0..countries)
      .map(|_| *random.pick(&COUNTRY_CODES))
      .collect(),
    proxies: *random.pick(&[0.0, 0.4, 0.9, 1.0]),
    states: *random.pick(&[0.0, 0.0, 0.5, 0.9]),
    os: (0..1 + random.below(3))
      .map(|_| *random.pick(&["windows", "macos", "linux"]))
      .collect(),
    filler: random.below(6) as u8,
    noise: random.below(6),
    one_day: random
      .chance(0.2)
      .then(|| NOW - random.below(300 * 86_400) as u64),
    dates: *random.pick(&[0.0, 0.9, 1.0, 1.0]),
    people: if random.chance(0.2) {
      let mut people = split(FIRST_NAMES);
      random.shuffle(&mut people);
      people.truncate(3 + random.below(4));
      people
    } else {
      Vec::new()
    },
    channels: Vec::new(),
  }
}

/// The part of a name that is a profile's own.
fn own_part(random: &mut Random, habits: &Habits, number: usize, pattern: &Pattern) -> String {
  if !habits.people.is_empty() {
    return habits.people[number % habits.people.len()].to_string();
  }
  match habits.filler {
    0 | 1 => numbered(number, pattern.number),
    2 => random.pick(&split(FIRST_NAMES)).to_string(),
    3 => random.pick(&split(CITIES)).to_string(),
    4 => proper(random),
    _ => match random.below(4) {
      0 => numbered(number, pattern.number),
      1 => random.pick(&split(FIRST_NAMES)).to_string(),
      2 => proper(random),
      _ => random.pick(&split(CITIES)).to_string(),
    },
  }
}

fn numbered(number: usize, how: u8) -> String {
  match how {
    0 => format!("{}", number + 1),
    1 => format!("{:02}", number + 1),
    2 => format!("#{}", number + 1),
    _ => format!("{}", 100 + number * 7),
  }
}

fn one(random: &mut Random, kind: Option<&Kind>, habits: &Habits, number: usize) -> Facts {
  let mut facts = Facts::default();
  let plain = pattern(random);
  let pattern = kind.map_or(&plain, |kind| &kind.pattern);
  let channel = (!habits.channels.is_empty())
    .then(|| habits.channels[number % habits.channels.len()].split_once(':'))
    .flatten();
  let country = kind.and_then(|kind| kind.country).or_else(|| {
    random
      .chance(habits.proxies)
      .then(|| *random.pick(&habits.countries))
  });
  facts.country = country.map(str::to_string);
  let own = channel.map_or_else(
    || own_part(random, habits, number, pattern),
    |(name, _)| name.to_string(),
  );
  let said = kind
    .filter(|kind| random.chance(kind.says))
    .map(|kind| random.pick(&kind.words).clone());
  let mut parts = match (said, pattern.order) {
    (Some(word), 0..=3) => vec![word, own],
    (Some(word), _) => vec![own, word],
    (None, _) => vec![own],
  };
  if let Some(country) = country.filter(|_| random.chance(pattern.country)) {
    parts.push(country.to_string());
  }
  facts.name = parts.join(pattern.between);
  if pattern.lower {
    facts.name = facts.name.to_lowercase();
  }
  if let Some(kind) = kind {
    if let Some(tag) = kind.tag.as_ref().filter(|_| random.chance(kind.tags)) {
      facts.tags.push(tag.clone());
    }
    facts.extension_group = kind.extensions.clone();
  }
  if random.chance(habits.states) {
    let states = split(STATE_TAGS);
    facts
      .tags
      .push(states[random.below(states.len())].to_string());
  }
  if let Some((_, domain)) = channel.filter(|_| random.chance(habits.sites)) {
    facts.sites.push(site(domain, random.chance(0.8), false));
  } else if random.chance(habits.sites) {
    if let Some(kind) = kind.filter(|kind| !kind.sites.is_empty()) {
      if random.chance(kind.uses) {
        for _ in 0..1 + random.below(2) {
          let own = *random.pick(&kind.sites);
          if facts.sites.iter().all(|site| site.domain != own) {
            facts.sites.push(site(own, random.chance(0.7), false));
          }
        }
      }
    }
    let noise = split(NOISE_SITES);
    for _ in 0..random.below(habits.noise + 1) {
      let other = *random.pick(&noise);
      if facts.sites.iter().all(|site| site.domain != other) {
        let at = random.below(facts.sites.len() + 1);
        facts
          .sites
          .insert(at, site(other, random.chance(0.2), false));
      }
    }
  }
  if random.chance(0.12) {
    if let Some(kind) = kind.filter(|kind| !kind.sites.is_empty()) {
      facts.sites.insert(0, site(kind.sites[0], false, true));
    }
  }
  facts.os = Some(random.pick(&habits.os).to_string());
  facts.status = random
    .chance(0.3)
    .then(|| random.pick(&["a", "b", "c"]).to_string());
  let created = kind
    .and_then(|kind| kind.created)
    .or(habits.one_day)
    .map(|at| at + random.below(1800) as u64)
    .unwrap_or_else(|| NOW - random.below(300 * 86_400) as u64);
  facts.created = random.chance(habits.dates).then_some(created);
  facts.launched = random
    .chance(0.8)
    .then(|| NOW - random.below(30 * 86_400) as u64);
  facts
}

fn words_of(topic: &Topic, language: usize) -> Vec<String> {
  topic.words[language]
    .split('|')
    .map(str::to_string)
    .collect()
}

fn blank(random: &mut Random, label: String) -> Kind {
  Kind {
    words: vec![label.clone()],
    label,
    says: 1.0,
    tag: None,
    tags: 0.0,
    sites: Vec::new(),
    uses: 0.0,
    country: None,
    created: random
      .chance(0.2)
      .then(|| NOW - random.below(300 * 86_400) as u64),
    extensions: None,
    pattern: pattern(random),
  }
}

/// The groups of one workspace, by one idea or two.
fn kinds(random: &mut Random, language: usize) -> (Vec<Kind>, bool) {
  let count = 2 + random.below(5);
  let idea = random.below(11).min(9);
  let idea = if idea == 9 && random.chance(0.5) {
    5
  } else {
    idea
  };
  let shared = pattern(random);
  let mut kinds: Vec<Kind> = Vec::new();
  let mut topics: Vec<usize> = (0..TOPICS.len()).collect();
  random.shuffle(&mut topics);
  let mut platforms = split(PLATFORMS);
  random.shuffle(&mut platforms);
  let mut countries = COUNTRY_CODES.to_vec();
  random.shuffle(&mut countries);
  for i in 0..count {
    let idea = if idea == 9 { random.below(5) } else { idea };
    let mut kind = match idea {
      // By topic, with a word of it in the name.
      0..=2 => {
        let topic = &TOPICS[topics[i]];
        let names = words_of(topic, language);
        let mut kind = blank(random, names[0].clone());
        if random.chance(0.5) {
          kind.words = vec![random.pick(&names).clone()];
        } else {
          kind.words = names;
          kind
            .words
            .extend(split(topic.more).into_iter().map(str::to_string));
        }
        kind.says = *random.pick(&[1.0, 1.0, 0.8, 0.4]);
        kind.sites = split(topic.sites);
        kind.uses = *random.pick(&[0.9, 0.7, 0.3]);
        kind
      }
      // By platform.
      3 | 4 => {
        let (name, domain) = platforms[i].split_once(':').unwrap_or((platforms[i], ""));
        if kinds
          .iter()
          .any(|kind: &Kind| kind.sites.first() == Some(&domain))
        {
          continue;
        }
        let mut kind = blank(random, name.to_string());
        kind.says = *random.pick(&[1.0, 0.9, 0.5, 0.0]);
        kind.sites = vec![domain];
        kind.uses = *random.pick(&[1.0, 1.0, 0.7]);
        kind
      }
      // By client or project.
      5 | 6 => {
        let name = proper(random);
        let mut kind = blank(random, name);
        kind.sites = if random.chance(0.5) {
          split(TOPICS[random.below(TOPICS.len())].sites)
        } else {
          Vec::new()
        };
        kind.uses = 0.6;
        kind.says = *random.pick(&[1.0, 1.0, 0.8]);
        kind
      }
      // By country.
      7 => {
        let code = countries[i];
        let names: Vec<&str> = split(COUNTRY_NAMES)
          .into_iter()
          .filter_map(|entry| entry.split_once(':'))
          .filter(|(own, _)| *own == code)
          .map(|(_, name)| name)
          .collect();
        let name = if names.is_empty() || random.chance(0.4) {
          code
        } else {
          *random.pick(&names)
        };
        let mut kind = blank(random, name.to_string());
        kind.country = Some(code);
        kind.says = *random.pick(&[1.0, 0.7, 0.3]);
        kind
      }
      // By tag, with names that say nothing.
      _ => {
        let name = if random.chance(0.5) {
          proper(random)
        } else {
          words_of(&TOPICS[topics[i]], language)[0].clone()
        };
        let mut kind = blank(random, name.clone());
        kind.says = 0.0;
        kind.tag = Some(name);
        kind.tags = 1.0;
        kind
      }
    };
    if kind.tag.is_none() && random.chance(0.15) {
      kind.tag = Some(random.pick(&kind.words).clone());
      kind.tags = *random.pick(&[1.0, 0.7]);
    }
    if random.chance(0.05) {
      kind.extensions = Some(proper(random));
    }
    if random.chance(0.6) {
      kind.pattern = shared.clone();
    }
    if kinds.iter().any(|other| other.label == kind.label) {
      continue;
    }
    kinds.push(kind);
  }
  (kinds, matches!(idea, 5 | 6))
}

/// Profiles that nobody would sort, each kind of them in its own way.
fn disorder(random: &mut Random, count: usize) -> Vec<Facts> {
  let mut habits = habits(random);
  let how = random.below(7);
  let base = proper(random);
  let platforms = split(PLATFORMS);
  let used = random
    .pick(&platforms)
    .split_once(':')
    .map_or("", |(_, domain)| domain);
  let default = *random.pick(&[
    "Profile",
    "Profil",
    "Профиль",
    "プロファイル",
    "New profile",
    "Account",
    "акк",
    "配置",
    "test",
    "Perfil",
  ]);
  let states = split(STATE_TAGS);
  (0..count)
    .map(|i| {
      if how == 6 {
        habits.filler = random.below(6) as u8;
      }
      let mut facts = one(random, None, &habits, i);
      match how {
        // The names that the app gives.
        0 => facts.name = format!("{default} {}", i + 1),
        // All are one thing.
        1 => {
          facts.name = format!("{base} {}", i + 1);
          if habits.sites > 0.5 {
            facts.sites.insert(0, site(used, true, false));
          }
        }
        2 => facts.name = random.pick(&split(FIRST_NAMES)).to_string(),
        3 => facts.name = format!("{}", 1000 + random.below(90_000)),
        4 => {
          facts.name = (0..5 + random.below(4))
            .map(|_| char::from(b'a' + random.below(26) as u8))
            .collect();
        }
        5 => {
          let word = random.pick(&split(COMMON_WORDS)).to_string();
          facts.name = if random.chance(0.3) {
            format!("{word} {}", random.pick(&states))
          } else {
            word
          };
        }
        _ => {}
      }
      facts
    })
    .collect()
}

pub fn case(random: &mut Random) -> Case {
  if random.chance(0.6) {
    return crate::messy::messy(random);
  }
  clean(random)
}

fn clean(random: &mut Random) -> Case {
  let language = random.below(LANGUAGES);
  let size = match random.below(10) {
    0..=4 => 6 + random.below(12),
    5 | 6 => 12 + random.below(20),
    7 | 8 => 20 + random.below(50),
    _ => 60 + random.below(140),
  };
  if random.chance(0.22) {
    return nothing(random, size);
  }
  let (kinds, by_client) = kinds(random, language);
  let mut habits = habits(random);
  if by_client && random.chance(0.6) {
    habits.channels = split(CHANNELS);
    random.shuffle(&mut habits.channels);
    habits.channels.truncate(2 + random.below(5));
  }
  let mut case = Case {
    groups: Vec::new(),
    facts: Vec::new(),
    labels: Vec::new(),
  };
  // Some of the groups exist, with some of their profiles in them.
  let existing = *random.pick(&[0.0, 0.0, 0.5, 1.0]);
  let mut left = Vec::new();
  for (at, kind) in kinds.iter().enumerate() {
    let share = 1 + random.below(2 * size / kinds.len() + 1);
    let inside = *random.pick(&[0.0, 0.4, 0.7, 0.9]);
    let group = random.chance(existing).then(|| {
      let name = if share >= 5 && inside >= 0.4 && random.chance(0.25) {
        // A name that says nothing about what is in it.
        random
          .pick(&[
            "A",
            "Group 1",
            "Team 2",
            "misc",
            "Разное",
            "Neu",
            "グループ1",
          ])
          .to_string()
      } else {
        random.pick(&kind.words).clone()
      };
      let name = if case.groups.contains(&name) {
        format!("{name} {}", at + 2)
      } else {
        name
      };
      case.groups.push(name);
      case.groups.len() - 1
    });
    for i in 0..share {
      let mut facts = one(random, Some(kind), &habits, i);
      if random.chance(inside) {
        facts.group = group;
      }
      case.facts.push(facts);
      case.labels.push(vec![group.map_or_else(
        || kind.label.clone(),
        |group| format!("={}", case.groups[group]),
      )]);
      left.push(at);
    }
  }
  // A few that belong nowhere, and a few in the wrong place.
  let part = *random.pick(&[4, 8]);
  let strays = random.below(1 + size / part);
  let facts = if random.chance(0.6) {
    (0..strays).map(|i| one(random, None, &habits, i)).collect()
  } else {
    disorder(random, strays)
  };
  for facts in facts {
    case.facts.push(facts);
    case.labels.push(Vec::new());
  }
  if !case.groups.is_empty() && random.chance(0.3) {
    for facts in &mut case.facts {
      if facts.group.is_some() && random.chance(0.1) {
        facts.group = Some(random.below(case.groups.len()));
      }
    }
  }
  // Where one profile alone has a word of a group, nobody can know it.
  case
}

/// Disorder, with or without groups that make no sense either.
fn nothing(random: &mut Random, size: usize) -> Case {
  let mut facts = disorder(random, size);
  let groups: Vec<String> = if random.chance(0.4) {
    (0..1 + random.below(4)).map(|_| proper(random)).collect()
  } else {
    Vec::new()
  };
  if !groups.is_empty() {
    for facts in &mut facts {
      if random.chance(0.5) {
        facts.group = Some(random.below(groups.len()));
      }
    }
  }
  Case {
    labels: vec![Vec::new(); facts.len()],
    groups,
    facts,
  }
}
