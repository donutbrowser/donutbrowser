//! What words and sites are about: brands, countries and a few topics.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::words::{fold, stem};

/// The topics, by the key that the app has a name for.
pub const THEMES: [&str; 12] = [
  "social", "shops", "ads", "crypto", "private", "testing", "games", "research", "betting", "jobs",
  "dating", "mail",
];

/// Topic, then a word in our languages. Words with an ending are stemmed.
const LEXICON: [(&str, &str); 12] = [
  ("social", "social smm socials influencer creator reels stories tiktoker follower community soziale medien соцсети соцсеть смм блогер блогеры паблик сторис рилс social redes sociales reseaux sociaux createur influenceur redes criador sns ソーシャル インフルエンサー フォロワー 社交 社媒 自媒体 网红 粉丝 소셜 인플루언서 sosyal medya mang xa hoi"),
  ("shops", "shop shops store stores storefront seller sellers marketplace ecommerce ecom merch dropshipping dropship laden handler verkaufer handel магазин магазины продавец маркетплейс маркетплейсы товары продажи витрина tienda tiendas vendedor boutique boutiques vendeur loja lojas vendas 店 店舗 ショップ 出品 販売 せどり 転売 店铺 店 卖家 电商 开店 网店 상점 쇼핑몰 스토어 셀러 magaza satici cua hang shop"),
  ("ads", "ads ad advertising advert campaign campaigns ppc adset media buying farm werbung anzeigen werbekonto kampagne kampagnen werbe реклама рекламный рекл рк кабинет арбитраж арбитражник кампания таргет таргетолог anuncio anuncios publicidad campana campanas publicite pub annonces campagne campagnes anuncio trafego 広告 運用 キャンペーン 出稿 广告 投放 推广 광고 캠페인 reklam kampanya quang cao"),
  ("crypto", "crypto wallet wallets airdrop airdrops defi nft web3 staking testnet node bridge degen krypto borse крипта крипто кошелек кошельки аирдроп дроп дропы ретро тестнет cripto billetera cartera portefeuille carteira 仮想通貨 ウォレット エアドロ エアドロップ 暗号 钱包 空投 撸毛 链 币 코인 지갑 에어드랍 kripto cuzdan vi tien"),
  ("private", "private personal family bank banking travel flights holiday health doctor insurance taxes home privat personlich familie banking bank reisen reise urlaub gesundheit arzt versicherung steuer steuern личное личный личная семья банк банки путешествия отпуск здоровье врач налоги дом госуслуги privado personal familia banco viajes viaje salud impuestos prive personnel famille banque voyages voyage sante impots pessoal familia viagem viagens saude 個人 私用 プライベート 家族 銀行 旅行 病院 税金 保険 私人 个人 家庭 银行 旅行 개인 가족 은행 여행 ozel kisisel banka seyahat ca nhan ngan hang du lich"),
  ("testing", "test tests testing qa staging checkout regression bug bugs debug sandbox e2e smoke tester testen prufung fehler тест тесты тестирование стейдж баг отладка prueba pruebas essai essais recette teste testes テスト 検証 動作確認 不具合 测试 验证 调试 테스트 검증 deneme kiem thu"),
  ("games", "game games gaming guild raid mmo farm boost spiel spiele zocken игра игры гильдия juego juegos jeu jeux jogo jogos ゲーム 攻略 周回 リセマラ 游戏 代练 게임 oyun tro choi"),
  ("research", "research prices price competitor competitors market monitor monitoring scraping scraper parser suppliers supplier reviews analysis intel recherche preise preis konkurrenz wettbewerber markt lieferanten bewertungen исследование цены конкуренты конкурент рынок мониторинг парсинг парсер поставщики отзывы анализ investigacion precios competencia mercado proveedores resenas prix concurrents concurrence marche fournisseurs avis pesquisa precos concorrentes fornecedores 調査 リサーチ 価格 競合 市場 仕入れ 仕入先 口コミ 分析 监控 比价 竞品 市场 供应商 采集 调研 조사 가격 경쟁사 시장 arastirma fiyat nghien cuu"),
  ("betting", "bet bets betting bookmaker bookie odds sportsbook casino poker matched wetten wette ставки ставка букмекер букмекеры казино покер вилки apuestas casino paris sportifs apostas aposta 競馬 賭け カジノ ブックメーカー 博彩 投注 체육 베팅 카지노 bahis kumarhane ca cuoc"),
  ("jobs", "job jobs hiring recruiting recruiter sourcing candidates hr career vacancy stellen bewerbung bewerbungen personal kandidaten работа вакансии вакансия кандидаты рекрутинг рекрутер найм резюме empleo trabajo candidatos emploi recrutement candidats vagas emprego recrutamento 採用 求人 転職 候補者 スカウト 招聘 求职 候选人 猎头 채용 구인 is ilani tuyen dung"),
  ("dating", "dating date singles знакомства дейтинг dating citas rencontre rencontres namoro 出会い マッチング 婚活 交友 约会 相亲 소개팅 데이트 flort hen ho"),
  ("mail", "mail mails email emails inbox mailbox newsletter post postfach почта почты имейл correo correos courriel courrier メール 邮箱 邮件 메일 eposta"),
];

/// Topic, then the brand names of its sites. The first word of each is what
/// the domain says, the others are what people write for it.
const BRANDS: [(&str, &str); 13] = [
  ("social", "facebook:fb:meta:фб:фейсбук instagram:ig:insta:inst:инста:инстаграм:インスタ:インスタグラム:인스타 tiktok:tt:тикток:ティックトック:틱톡 twitter:x.com:твиттер:ツイッター:ツイ youtube:yt:ютуб:ユーチューブ:유튜브 linkedin:линкедин reddit:реддит pinterest:пинтерест snapchat threads vk:vkontakte:вк:вконтакте ok:одноклассники telegram:tg:тг:телеграм:телега:テレグラム discord:дискорд whatsapp:wa:ватсап line:ライン weibo:微博 xiaohongshu:小红书:rednote douyin:抖音 bilibili:b站 mastodon bluesky:bsky zalo naver:네이버 kakao:카카오 wechat:微信 quora medium twitch:твич onlyfans fansly note.com"),
  ("shops", "amazon:amz:амазон:アマゾン:亚马逊:아마존 ebay:ебей:ибей etsy:этси shopify:шопифай walmart aliexpress:ali:алиэкспресс:速卖通 alibaba temu shein wildberries:wb:вб:вайлдберриз ozon:озон avito:авито mercadolibre:mercadolivre:meli rakuten:楽天 mercari:メルカリ yahoo-auctions:ヤフオク:ラクマ shopee:虾皮:シーピー lazada taobao:淘宝 tmall:天猫 jd:京东 pinduoduo:拼多多 kleinanzeigen:ebaykleinanzeigen otto zalando kaufland vinted:винтед depop poshmark allegro leboncoin cdiscount fnac wallapop olx:олх bol coupang:쿠팡 trendyol hepsiburada tiki sendo base stores minne creema bigcartel woocommerce gumroad stockx goat grailed offerup craigslist bigcommerce magalu americanas"),
  ("ads", "googleads:gads:adwords:адвордс doubleclick taboola outbrain propellerads mgid adsterra exoclick criteo bing-ads keitaro voluum binom"),
  ("crypto", "binance:бинанс:币安 coinbase kraken bybit:байбит okx:окх kucoin metamask:метамаск phantom uniswap opensea etherscan solscan zksync layerzero:l0 starknet arbitrum optimism galxe zealy debank bitflyer coincheck bitget mexc gate htx huobi upbit bithumb raydium jupiter blur magiceden linea scroll berachain monad hyperliquid pancakeswap"),
  ("private", "paypal:пэйпал revolut wise n26 sparkasse dkb ing commerzbank deutsche-bank postbank chase bankofamerica wellsfargo citi capitalone hsbc barclays monzo starling santander bbva caixabank bnpparibas:bnp boursorama creditagricole:labanquepostale sberbank:сбер:сбербанк tinkoff:тинькофф:tbank alfabank:альфа vtb gosuslugi:госуслуги booking:букинг airbnb:эйрбнб expedia skyscanner tripadvisor bahn:sncf:renfe ryanair lufthansa easyjet aviasales trivago agoda jalan ana jal smbc mufg:三菱ufj mizuho doctolib elster ameli impots nubank:itau bradesco alipay:支付宝 ctrip:携程"),
  ("testing", "browserstack saucelabs sentry jira:atlassian vercel:netlify localhost testrail cypress circleci bitbucket"),
  ("games", "steampowered:steam:steamcommunity:стим roblox:роблокс epicgames ea ubisoft battle:battlenet:blizzard riotgames:riot faceit minecraft playstation xbox nintendo genshin:hoyoverse:mihoyo:原神 funpay g2g eldorado playerauctions wargaming lichess chess runescape"),
  ("research", "similarweb semrush ahrefs keepa camelcamelcamel junglescout helium10 idealo geizhals trustpilot crunchbase kakaku:価格 g2 statista pricerunner google-trends builtwith"),
  ("betting", "bet365 pinnacle betfair 1xbet:onexbet williamhill bwin tipico unibet draftkings fanduel stake pokerstars betway fonbet:фонбет winline:винлайн betano sportingbet winamax oddsportal parimatch paddypower ladbrokes betclic"),
  ("jobs", "indeed glassdoor stepstone xing hh:headhunter:хх superjob monster ziprecruiter upwork:апворк fiverr:файвер freelancer kwork toptal wantedly doda rikunabi infojobs malt lever greenhouse workday welcometothejungle 51job zhipin:boss直聘 catho gupy"),
  ("dating", "tinder:тиндер bumble hinge badoo:баду okcupid match lovoo parship mamba:мамба pairs:ペアーズ omiai grindr happn meetic tantan:探探"),
  // Everyday work, which is no topic of its own.
  ("", "netflix:нетфликс spotify:спотифай github gitlab:гитлаб notion slack trello asana figma canva dropbox zoom hubspot salesforce mailchimp zendesk intercom stripe wordpress wix squarespace chatgpt openai claude airtable miro monday klaviyo typeform zapier"),
  ("mail", "gmail:гмейл:gメール outlook:hotmail:live proton:protonmail:protonme icloud gmx web.de mail.ru:mailru yandex-mail firstmail tutanota:tuta fastmail zoho aol mailfence rambler seznam onet libero"),
];

struct Brand {
  name: &'static str,
  theme: Option<usize>,
}

static BRAND: LazyLock<HashMap<String, Brand>> = LazyLock::new(|| {
  let mut all = HashMap::new();
  for (theme, list) in BRANDS {
    let theme = THEMES.iter().position(|one| *one == theme);
    for brand in list.split_whitespace() {
      let mut names = brand.split(':');
      let Some(name) = names.next() else { continue };
      let name = name.split('.').next().unwrap_or(name);
      for word in std::iter::once(name).chain(names) {
        all.entry(fold(word)).or_insert(Brand { name, theme });
      }
    }
  }
  all
});

static WORD_THEME: LazyLock<HashMap<String, usize>> = LazyLock::new(|| {
  let mut all = HashMap::new();
  for (theme, (_, list)) in LEXICON.iter().enumerate() {
    for word in list.split_whitespace() {
      let word = fold(word);
      if word.chars().count() > 1 || !word.is_ascii() {
        all.entry(stem(&word)).or_insert(theme);
      }
    }
  }
  all
});

/// Words that are a brand and also a plain word, so they need a site or a
/// capital letter. Here they are no brand.
const PLAIN: [&str; 22] = [
  "x", "ok", "line", "base", "goat", "gate", "wise", "ana", "match", "pairs", "stake", "monster",
  "phantom", "scroll", "optimism", "blur", "lever", "medium", "threads", "monday", "notion", "ea",
];

/// "insta" is "instagram". Only for words in a text.
pub fn brand_of_word(folded: &str) -> Option<&'static str> {
  (!PLAIN.contains(&folded))
    .then(|| BRAND.get(folded).map(|brand| brand.name))
    .flatten()
}

/// The topic of a word, by its folded text and its key.
pub fn theme_of_word(key: &str) -> Option<usize> {
  if let Some(theme) = WORD_THEME.get(key) {
    return Some(*theme);
  }
  (!PLAIN.contains(&key))
    .then(|| BRAND.get(key).and_then(|brand| brand.theme))
    .flatten()
}

pub fn theme_of_brand(brand: &str) -> Option<usize> {
  BRAND.get(brand).and_then(|brand| brand.theme)
}

/// "etsy" for etsy.com and etsy.de.
pub fn brand_of_domain(domain: &str) -> String {
  if domain == "x.com" {
    return "twitter".to_string();
  }
  let label = fold(domain.split('.').next().unwrap_or(domain));
  match BRAND.get(&label) {
    Some(brand) => brand.name.to_string(),
    None => label,
  }
}

/// Everybody uses these, and pages about the browser itself.
const EVERYBODY: &str = "google bing yahoo duckduckgo wikipedia yandex baidu msn microsoft microsoftonline gstatic office apple \
  whoer browserleaks ipinfo whatismyip whatismyipaddress browserscan pixelscan creepjs iphey ipleak dnsleaktest 2ip \
  speedtest fast cloudflare archive translate deepl weather donutbrowser example";

pub fn is_everybodys(brand: &str) -> bool {
  EVERYBODY.split_whitespace().any(|one| one == brand)
}

/// How far along a profile is. It cuts through every group.
const STATES: &str = "hot cold aged fresh new warm warmed warming ready banned ban blocked active inactive paused verified check checked todo done \
  neu aktiv gesperrt bereit fertig pausiert новый прогрев бан готов активный проверен nuevo activo listo bloqueado nouveau actif pret bloque \
  novo ativo pronto 新規 停止中 停止 確認済 稼働中 新 已封 正常 活跃";

pub fn is_state(key: &str) -> bool {
  static SET: LazyLock<Vec<String>> = LazyLock::new(|| {
    STATES
      .split_whitespace()
      .map(|word| stem(&fold(word)))
      .collect()
  });
  SET.iter().any(|one| one == key)
}

/// How a brand writes itself, where a capital letter is not enough.
pub fn brand_name(brand: &str) -> Option<&'static str> {
  Some(match brand {
    "facebook" => "Facebook",
    "instagram" => "Instagram",
    "tiktok" => "TikTok",
    "twitter" => "X",
    "youtube" => "YouTube",
    "linkedin" => "LinkedIn",
    "vk" => "VK",
    "ebay" => "eBay",
    "aliexpress" => "AliExpress",
    "whatsapp" => "WhatsApp",
    "googleads" => "Google Ads",
    "rakuten" => "Rakuten",
    "mercadolibre" => "Mercado Libre",
    "opensea" => "OpenSea",
    "metamask" => "MetaMask",
    "okx" => "OKX",
    "paypal" => "PayPal",
    "github" => "GitHub",
    "steampowered" => "Steam",
    "1xbet" => "1xBet",
    "hh" => "hh.ru",
    "olx" => "OLX",
    "xiaohongshu" => "小红书",
    "taobao" => "淘宝",
    "douyin" => "抖音",
    "bilibili" => "bilibili",
    "stockx" => "StockX",
    "zksync" => "zkSync",
    "layerzero" => "LayerZero",
    _ => return None,
  })
}

/// Code, then the names of the country and its big cities as people type them.
const COUNTRIES: &str = "US:usa:america:сша:アメリカ:米国:美国:미국:eeuu:etats-unis:amerika GB:uk:britain:england:англия:イギリス:英国:영국 \
  DE:germany:deutschland:германия:alemania:allemagne:alemanha:ドイツ:德国:독일:almanya FR:france:frankreich:франция:francia:franca:フランス:法国:프랑스 \
  IT:italy:italien:италия:italia:italie:イタリア:意大利 ES:spain:spanien:испания:espana:espagne:espanha:スペイン:西班牙 \
  JP:japan:япония:japon:japao:日本:일본 CN:china:китай:中国:중국 KR:korea:корея:韓国:韩国:한국 RU:russia:russland:россия:рф:rusia:russie:ロシア:俄罗斯 \
  UA:ukraine:украина:ucrania PL:poland:polen:польша:polonia:pologne:ポーランド:波兰 TR:turkey:turkei:турция:turquia:turquie:turkiye:土耳其 \
  BR:brazil:brasilien:бразилия:brasil:bresil:ブラジル:巴西 MX:mexico:mexiko:мексика:mexique:墨西哥 AR:argentina:argentinien:аргентина CO:colombia:kolumbien:колумбия \
  CL:chile:чили PE:peru:перу CA:canada:kanada:канада:カナダ:加拿大 AU:australia:australien:австралия:australie:オーストラリア:澳大利亚:澳洲 \
  NL:netherlands:niederlande:holland:нидерланды:голландия:paises-bajos:オランダ:荷兰 BE:belgium:belgien:бельгия:belgica:belgique CH:switzerland:schweiz:швейцария:suiza:suisse:瑞士 \
  AT:austria:osterreich:австрия:autriche SE:sweden:schweden:швеция:suecia:suede:瑞典 NO:norway:norwegen:норвегия:noruega DK:denmark:danemark:дания FI:finland:finnland:финляндия \
  PT:portugal:португалия:葡萄牙 CZ:czechia:tschechien:чехия RO:romania:rumanien:румыния HU:hungary:ungarn:венгрия GR:greece:griechenland:греция BG:bulgaria:bulgarien:болгария \
  IN:india:indien:индия:インド:印度 ID:indonesia:indonesien:индонезия:印尼 VN:vietnam:вьетнам:ベトナム:越南 TH:thailand:таиланд:タイランド:泰国 SG:singapore:singapur:сингапур:シンガポール:新加坡 \
  MY:malaysia:малайзия:马来西亚 PH:philippines:philippinen:филиппины:菲律宾 TW:taiwan:тайвань:台湾 HK:hongkong:гонконг:香港 AE:uae:dubai:оаэ:дубай IL:israel:израиль \
  KZ:kazakhstan:kasachstan:казахстан:кз BY:belarus:беларусь:рб GE:georgia:грузия LT:lithuania:litauen:литва LV:latvia:lettland:латвия EE:estonia:estland:эстония \
  SK:slovakia:slowakei:словакия HR_:croatia:kroatien:хорватия RS:serbia:serbien:сербия IE:ireland:irland:ирландия ZA:suedafrika:юар EG:egypt:египет NG:nigeria:нигерия MA:morocco:marokko AL:albania:albanien:албания CY:cyprus:zypern:кипр";

/// By code, and by folded name.
type Countries = (
  HashMap<&'static str, &'static str>,
  HashMap<String, &'static str>,
);
static COUNTRY: LazyLock<Countries> = LazyLock::new(|| {
  let mut codes = HashMap::new();
  let mut names = HashMap::new();
  for entry in COUNTRIES.split_whitespace() {
    let mut parts = entry.split(':');
    let Some(code) = parts.next() else { continue };
    // "HR" in a name is an office, not Croatia.
    let own = code.trim_end_matches('_');
    if own == code {
      codes.insert(code, code);
    }
    let code = own;
    for name in parts {
      names.insert(fold(name), code);
    }
  }
  codes.insert("UK", "GB");
  (codes, names)
});

/// Codes that are also words or endings of a name in one of our languages.
const AMBIGUOUS: &str =
  "it no in is at me to be am as so la my id se ch al ma co ca il ge es ar th by br pl cl sg cn";

/// "DE" is a country; "it" is one only in capital letters, and any code only
/// at the start or the end when it is in small ones. `place` is the number of
/// the word and how many there are.
pub fn country_of_code(raw: &str, place: Option<(usize, usize)>) -> Option<&'static str> {
  if raw.len() != 2 || !raw.is_ascii() {
    return None;
  }
  let upper = raw.to_ascii_uppercase();
  let code = COUNTRY.0.get(upper.as_str()).copied()?;
  if raw == upper {
    return Some(code);
  }
  let (at, count) = place?;
  let edge = count > 1 && (at == 0 || at + 1 == count || at + 2 == count);
  (raw.chars().all(|sign| sign.is_ascii_lowercase())
    && edge
    && !AMBIGUOUS.split_whitespace().any(|one| one == raw))
  .then_some(code)
}

/// Two small letters that may be a country or a plain word: neither says enough.
pub fn is_code(raw: &str) -> bool {
  AMBIGUOUS.split_whitespace().any(|one| one == raw)
}

pub fn country_of_word(folded: &str) -> Option<&'static str> {
  COUNTRY.1.get(folded).copied()
}
