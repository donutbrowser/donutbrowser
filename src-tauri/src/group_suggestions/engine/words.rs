//! Cuts names, tags and notes into words that can be compared.

use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};

use super::people::{address, is_address_part, is_domain_end, is_first_name};
use super::themes::{
  brand_of_word, country_of_code, country_of_word, is_code, is_state, theme_of_word,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
  Word,
  Number,
  /// Two capital letters of the country it names.
  Country(&'static str),
  /// Says nothing about a profile: "profile", "new", the name of a system.
  Empty,
  /// A first name. It can be a part of the name of a client, never more.
  Person,
  /// A part of a login or of a number: "kestrel88", the front of an address.
  Login,
}

#[derive(Debug, Clone)]
pub struct Word {
  /// Folded and without its ending, to compare.
  pub key: String,
  pub kind: Kind,
  /// Bytes of the text it is in.
  pub start: usize,
  pub end: usize,
}

/// Lower case without accents.
pub fn fold(text: &str) -> String {
  let lower = text.to_lowercase();
  if lower.is_ascii() {
    return lower;
  }
  let apart = DecomposingNormalizerBorrowed::new_nfkd().normalize(&lower);
  let bare: String = apart
    .chars()
    // The voiced mark of Japanese stays: it makes another letter.
    .filter(|sign| !matches!(sign, '\u{300}'..='\u{36f}'))
    .map(|sign| match sign {
      'đ' => 'd',
      'ı' => 'i',
      'ł' => 'l',
      'ø' => 'o',
      'ё' => 'е',
      _ => sign,
    })
    .collect();
  ComposingNormalizerBorrowed::new_nfc()
    .normalize(&bare.replace('ß', "ss"))
    .into_owned()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
  None,
  Number,
  Han,
  Hiragana,
  Katakana,
  Hangul,
  Letter,
}

fn script(sign: char) -> Script {
  match sign {
    '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}' | '々' => Script::Han,
    '\u{3040}'..='\u{309f}' => Script::Hiragana,
    '\u{30a1}'..='\u{30fa}' | 'ー' | '\u{ff66}'..='\u{ff9f}' => Script::Katakana,
    '\u{ac00}'..='\u{d7af}' => Script::Hangul,
    _ if sign.is_numeric() => Script::Number,
    '\u{300}'..='\u{36f}' => Script::Letter,
    _ if sign.is_alphabetic() => Script::Letter,
    _ => Script::None,
  }
}

/// Words that a name has by default, or that tell copies apart.
const EMPTY: &str = "profile profil profiel perfil perfile profilo профиль профил пр プロファイル プロフィール 프로필 配置文件 配置 资料 個人 ho so hồ sơ \
  new neu neue neues nouveau nouvelle nuevo nueva novo nova новый новая новое 新しい 新規 新建 新 새 moi yeni \
  copy kopie copie copia копия コピー 복사본 副本 kopya clone klon клон \
  account acc accs accounts konto konten compte comptes cuenta cuentas conta contas аккаунт аккаунты акк акки アカウント 垢 계정 账号 账户 帐号 tai khoan hesap \
  browser browsers браузер ブラウザ 浏览器 donut wayfern chrome firefox windows win win10 win11 mac macos linux android ios iphone pc desktop laptop mobile \
  main haupt principal основной メイン old alt viejo antigo старый 旧 temp tmp untitled unnamed unbenannt без имени названия default standard \
  a b c d e f g h i j k l m n o p q r s t u v w x y z not this that one do dont is are we all ask don nicht kein pas une uno una не это тут там nao não esto esta este the of and und et y e i для и в на с в за der die das den fur für mit von \
  le la les de du des el los las del para con por en in on at to for my mein meine meiner mi mon ma meu minha мой моя мои do da dos \
  no nr num number nummer № номер vol part id user nutzer usuario benutzer \
  の と 用 的 号 が を は に で";

fn is_empty_word(key: &str) -> bool {
  use std::collections::HashSet;
  use std::sync::LazyLock;
  static SET: LazyLock<HashSet<String>> = LazyLock::new(|| {
    EMPTY
      .split_whitespace()
      .flat_map(|word| {
        let word = fold(word);
        [stem(&word), word]
      })
      .collect()
  });
  SET.contains(key)
}

/// The word without the ending of its plural or its case, so that "Shops" is
/// "Shop" and "Магазины" is "Магазин".
pub fn stem(word: &str) -> String {
  let signs: Vec<char> = word.chars().collect();
  let long = signs.len();
  let Some(last) = signs.last() else {
    return String::new();
  };
  let cut = |by: usize| signs[..long - by].iter().collect::<String>();
  if matches!(last, 'а'..='я') && long >= 5 {
    let ends = |end: &str| word.ends_with(end);
    if long >= 7
      && [
        "ами", "ями", "ого", "ому", "ые", "ый", "ая", "ое", "ов", "ев", "ам", "ах", "ой", "ия",
        "ии", "ие",
      ]
      .iter()
      .any(|end| ends(end))
    {
      let by = if ends("ами") || ends("ями") || ends("ого") || ends("ому") {
        3
      } else {
        2
      };
      return cut(by);
    }
    if matches!(last, 'а' | 'ы' | 'и' | 'у' | 'е' | 'я' | 'ь' | 'й' | 'о') {
      return cut(1);
    }
  } else if last.is_ascii_lowercase() {
    if long >= 5 && word.ends_with("ies") {
      return format!("{}y", cut(3));
    }
    if long >= 3 && *last == 's' && !matches!(signs[long - 2], 's' | 'u' | 'i') {
      return if long >= 6
        && ["shes", "ches", "xes", "sses"]
          .iter()
          .any(|end| word.ends_with(end))
      {
        cut(2)
      } else {
        cut(1)
      };
    }
    if long >= 7 && word.ends_with("en") {
      return cut(2);
    }
  }
  word.to_string()
}

fn word(text: &str, start: usize, end: usize, place: Option<(usize, usize)>) -> Word {
  let raw = &text[start..end];
  let folded = fold(raw);
  let kind = if raw.chars().all(char::is_numeric) {
    Kind::Number
  } else if let Some(country) = country_of_code(raw, place) {
    Kind::Country(country)
  } else if let Some(country) = country_of_word(&folded) {
    Kind::Country(country)
  } else if is_empty_word(&folded)
    || is_code(raw)
    || is_address_part(&folded)
    || is_state(&stem(&folded))
  {
    Kind::Empty
  } else if is_first_name(&folded) {
    Kind::Person
  } else {
    Kind::Word
  };
  let key = brand_of_word(&folded).map_or_else(|| stem(&folded), str::to_string);
  Word {
    key,
    kind,
    start,
    end,
  }
}

/// The words of a text in their order.
pub fn words(text: &str) -> Vec<Word> {
  // Runs of one script first, then the humps of "FacebookAds".
  let mut runs: Vec<(usize, usize, Script)> = Vec::new();
  let mut last = Script::None;
  for (at, sign) in text.char_indices() {
    let own = script(sign);
    // A mark belongs to its letter.
    let end = at + sign.len_utf8();
    if own != Script::None {
      match runs.last_mut() {
        Some(run) if last == own => run.1 = end,
        _ => runs.push((at, end, own)),
      }
    }
    last = own;
  }
  // "bet365" is one word.
  let mut i = 0;
  while i + 1 < runs.len() {
    let (start, middle, _) = runs[i];
    let (next, end, _) = runs[i + 1];
    if middle == next && brand_of_word(&fold(&text[start..end])).is_some() {
      runs[i] = (start, end, Script::Letter);
      runs.remove(i + 1);
    }
    i += 1;
  }
  let mut parts: Vec<(usize, usize)> = Vec::new();
  for (start, end, own) in runs {
    let raw = &text[start..end];
    if own != Script::Letter || brand_of_word(&fold(raw)).is_some() {
      parts.push((start, end));
      continue;
    }
    let mut cuts = vec![start];
    let mut before = false;
    for (at, sign) in raw.char_indices() {
      if before && sign.is_uppercase() {
        cuts.push(start + at);
      }
      before = sign.is_lowercase();
    }
    cuts.push(end);
    if cuts
      .windows(2)
      .all(|cut| text[cut[0]..cut[1]].chars().count() >= 2)
    {
      parts.extend(cuts.windows(2).map(|cut| (cut[0], cut[1])));
    } else {
      parts.push((start, end));
    }
  }
  let count = parts.len();
  let address = address(text);
  let mut out: Vec<Word> = Vec::with_capacity(count);
  for (i, (start, end)) in parts.iter().copied().enumerate() {
    let mut own = word(text, start, end, Some((i, count)));
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    if let Some((front, at, back)) = address {
      if start > at && start < back {
        own.kind = Kind::Empty;
      } else if start >= front && start < at {
        // "login-kestrel88@...": somebody put "login" there.
        let put = i == 0 && matches!(after, Some('-' | '_' | '.' | '+'));
        if !(put && own.kind == Kind::Word) {
          own.kind = Kind::Login;
        }
      }
    }
    if before == Some('.') && is_domain_end(&own.key) {
      own.kind = Kind::Empty;
    }
    out.push(own);
  }
  // "bo.wick" is a login too, and "tundra.io" is not.
  let bare = text.trim();
  if address.is_none()
    && bare.contains('.')
    && !bare.contains([' ', '-', '_', ':', '/', '|', '#'])
    && !out.last().is_some_and(|last| last.kind == Kind::Empty)
  {
    for word in &mut out {
      if word.kind == Kind::Word {
        word.kind = Kind::Login;
      }
    }
  }
  // Letters and digits in one piece are a login, unless the letters are the
  // first thing, as in "Shop01", or a word that says something.
  for i in 0..out.len() {
    let glued = |a: &Word, b: &Word| {
      a.end == b.start
        && text[a.start..b.end].is_ascii()
        && (a.kind == Kind::Number) != (b.kind == Kind::Number)
    };
    let next = out.get(i + 1).is_some_and(|next| glued(&out[i], next));
    let last = i > 0 && glued(&out[i - 1], &out[i]);
    if out[i].kind == Kind::Word
      && (last || (next && i > 0))
      && theme_of_word(&out[i].key).is_none()
    {
      out[i].kind = Kind::Login;
    }
  }
  out
}

/// The country that a text names, by two capital letters.
#[allow(dead_code)]
pub fn country_in(text: &str) -> Option<&'static str> {
  words(text).into_iter().find_map(|word| match word.kind {
    Kind::Country(code) => Some(code),
    _ => None,
  })
}

/// Pieces of a run of Chinese signs, which has no spaces: "店铺美国" has "店铺".
pub fn pieces(word: &Word) -> Vec<String> {
  let signs: Vec<char> = word.key.chars().collect();
  if signs.len() < 3 || !signs.iter().all(|sign| script(*sign) == Script::Han) {
    return Vec::new();
  }
  let mut out = Vec::new();
  for size in 2..signs.len().min(5) {
    for piece in signs.windows(size) {
      out.push(piece.iter().collect());
    }
  }
  out
}

#[cfg(test)]
mod tests {
  use super::*;

  fn keys(text: &str) -> Vec<String> {
    words(text).into_iter().map(|word| word.key).collect()
  }

  #[test]
  fn words_are_cut_where_a_person_sees_a_border() {
    assert_eq!(keys("FacebookAds_DE-01"), ["facebook", "ad", "de", "01"]);
    assert_eq!(keys("eBay shops"), ["ebay", "shop"]);
    assert_eq!(keys("Магазины 3"), ["магазин", "3"]);
    assert_eq!(keys("楽天ショップ2"), ["rakuten", "ショップ", "2"]);
    assert_eq!(keys("Café Zürich"), ["cafe", "zurich"]);
  }

  #[test]
  fn a_country_code_is_no_word() {
    let kinds = |text| {
      words(text)
        .into_iter()
        .map(|word| word.kind)
        .collect::<Vec<_>>()
    };
    assert_eq!(kinds("Ads CA")[1], Kind::Country("CA"));
    assert_eq!(kinds("shop de")[1], Kind::Country("DE"));
    assert_eq!(kinds("Shop IT")[1], Kind::Country("IT"));
    assert_eq!(kinds("make it work")[1], Kind::Empty);
    assert_eq!(kinds("Германия 2")[0], Kind::Country("DE"));
    assert_eq!(kinds("Profile 12"), [Kind::Empty, Kind::Number]);
  }

  #[test]
  fn a_login_is_no_word() {
    let kinds = |text| {
      words(text)
        .into_iter()
        .map(|word| word.kind)
        .collect::<Vec<_>>()
    };
    use Kind::*;
    assert_eq!(
      kinds("login-kestrel88@example.com"),
      [Word, Login, Login, Empty, Empty]
    );
    assert_eq!(kinds("anna.k@example.com")[0], Login);
    assert_eq!(kinds("roblox-pete1987"), [Word, Login, Number]);
    assert_eq!(kinds("Seller01"), [Word, Number]);
    assert_eq!(kinds("Lena"), [Person]);
    assert_eq!(kinds("bo.wick"), [Login, Login]);
    assert_eq!(kinds("www.tundra.io"), [Empty, Word, Empty]);
  }
}
