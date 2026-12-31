//! The sites a profile knows, from its own history, cookies, storage and
//! bookmarks. Only registered domains and yes or no come out, never a page, a
//! value of a cookie or of the storage, or a time.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use super::engine::Site;

/// Enough to say what a profile is for.
const MOST: usize = 14;
/// Pages that are read, the most visited first.
const PAGES: usize = 400;
/// A larger file would take longer than the answer is worth.
const LARGEST: u64 = 96 * 1024 * 1024;
/// Of the files of the Local Storage, the newest ones.
const STORAGE_BYTES: u64 = 1024 * 1024;

/// Cookies that a site sets only for somebody who is signed in, by the first
/// part of its domain. A name with a star at its end is the start of one. Only
/// a site of this list is ever called "signed in".
const SIGNED_IN: &str = "facebook c_user|instagram ds_user_id|threads ds_user_id|x auth_token|twitter auth_token|linkedin li_at|tiktok sessionid|\
  douyin sessionid|reddit reddit_session|youtube LOGIN_INFO|github user_session|gitlab remember_user_token|vk remixsid|ok AUTHCODE|mail Mpop|\
  yandex yandex_login|steampowered steamLoginSecure|steamcommunity steamLoginSecure|roblox .ROBLOSECURITY|epicgames EPIC_BEARER_TOKEN|\
  funpay golden_key|netflix NetflixId|spotify sp_dc|twitch auth-token|bilibili SESSDATA|zhihu z_c0|jd pt_key|taobao unb|shopee SPC_ST|\
  amazon at-main|amazon at-acb*|live MSPAuth|proton AUTH-*|icloud X-APPLE-WEBAUTH-USER|binance p20t|upwork master_access_token|\
  snapchat __Host-sc-a-auth-session|chatgpt __Secure-next-auth.session-token*|claude sessionKey|notion token_v2|wordpress wordpress_logged_in*";

/// Parts of the name of a cookie that keeps somebody signed in.
const SESSION: [&str; 8] = [
  "sess", "auth", "token", "login", "logged", "remember", "user", "sid",
];
/// Those that every visitor gets.
const EVERYBODYS: [&str; 20] = [
  "phpsessid",
  "jsessionid",
  "asp.net_sessionid",
  "connect.sid",
  "laravel_session",
  "csrf",
  "xsrf",
  "visitor",
  "anon",
  "guest",
  "session-id",
  "sessionid_ss",
  "cf_",
  "bm_",
  "consent",
  "device",
  "track",
  "stats",
  "analytics",
  "test",
];

/// Second parts of a domain that belong to a country, as "co" in "co.uk".
const SECOND: [&str; 14] = [
  "co", "com", "org", "net", "edu", "gov", "gouv", "gob", "gen", "ac", "or", "ne", "go", "in",
];

/// "ebay.co.uk" for "www.ebay.co.uk", nothing for an address or one name.
pub fn registered_domain(host: &str) -> Option<String> {
  let host = host.trim_matches('.').to_ascii_lowercase();
  let labels: Vec<&str> = host.split('.').collect();
  let count = labels.len();
  let last = *labels.last()?;
  if count < 2 || labels.contains(&"") || last.bytes().all(|byte| byte.is_ascii_digit()) {
    return None;
  }
  let keep = if count > 2 && last.len() == 2 && SECOND.contains(&labels[count - 2]) {
    3
  } else {
    2
  };
  Some(labels[count - keep..].join("."))
}

/// Thousands of pages go through here, and only their host counts.
pub fn registered_domain_of_url(url: &str) -> Option<String> {
  let rest = match url.split_once("://") {
    Some((scheme, rest))
      if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") =>
    {
      rest
    }
    Some(_) => return None,
    // A start page can be typed without it, and "about:blank" is no site.
    None => match url.split_once(':') {
      Some((_, port)) if !port.starts_with(|sign: char| sign.is_ascii_digit()) => return None,
      _ => url,
    },
  };
  let place = rest.split(['/', '?', '#']).next()?;
  let host = place.rsplit('@').next()?;
  registered_domain(host.split(':').next()?)
}

fn open(file: &Path) -> Option<Connection> {
  let size = std::fs::metadata(file).ok()?.len();
  let path = file.to_str()?;
  if size == 0 || size > LARGEST || path.contains(['?', '#', '%']) {
    return None;
  }
  // `immutable` takes no lock, so a browser that starts now is not held up.
  Connection::open_with_flags(
    format!("file:{path}?mode=ro&immutable=1"),
    OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX,
  )
  .ok()
}

fn visits(history: &Path) -> Option<HashMap<String, u32>> {
  let connection = open(history)?;
  let mut pages = connection
    .prepare(
      "SELECT url, visit_count FROM urls WHERE hidden = 0 AND visit_count > 0 \
       ORDER BY visit_count DESC LIMIT ?1",
    )
    .ok()?;
  let mut sums: HashMap<String, u32> = HashMap::new();
  let rows = pages
    .query_map([PAGES as i64], |row| {
      Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?))
    })
    .ok()?;
  for (url, count) in rows.flatten() {
    if let Some(domain) = registered_domain_of_url(&url) {
      let sum = sums.entry(domain).or_default();
      *sum = sum.saturating_add(count);
    }
  }
  Some(sums)
}

/// How a site knows the profile: by its login cookie, or by one that looks
/// like it.
#[derive(Default, Clone, Copy)]
struct Known {
  signed_in: bool,
  session: bool,
}

fn known(cookies: &Path) -> Option<HashMap<String, Known>> {
  let connection = open(cookies)?;
  let mut names = connection
    .prepare(
      "SELECT DISTINCT host_key, name, is_httponly AND is_secure AND has_expires FROM cookies",
    )
    .ok()?;
  let rows = names
    .query_map([], |row| {
      Ok((
        row.get::<_, String>(0)?,
        row.get::<_, String>(1)?,
        row.get::<_, bool>(2)?,
      ))
    })
    .ok()?;
  let mut all: HashMap<String, Known> = HashMap::new();
  for (host, name, kept) in rows.flatten() {
    let Some(domain) = registered_domain(&host) else {
      continue;
    };
    let label = domain.split('.').next().unwrap_or_default();
    let signed_in = SIGNED_IN
      .split('|')
      .filter_map(|entry| entry.trim().split_once(' '))
      .any(|(site, cookie)| {
        site == label
          && match cookie.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => name == cookie,
          }
      });
    let lower = name.to_ascii_lowercase();
    let session = kept
      && SESSION.iter().any(|part| lower.contains(part))
      && !EVERYBODYS.iter().any(|part| lower.contains(part));
    if signed_in || session {
      let own = all.entry(domain).or_default();
      own.signed_in |= signed_in;
      own.session |= session;
    }
  }
  Some(all)
}

/// The hosts that the Local Storage has entries of. The files are searched for
/// the names of origins, and nothing else of them is looked at.
fn stored(folder: &Path) -> Vec<String> {
  let Ok(entries) = std::fs::read_dir(folder) else {
    return Vec::new();
  };
  let mut files: Vec<_> = entries
    .flatten()
    .filter(|entry| {
      let name = entry.file_name();
      let name = name.to_string_lossy();
      name.ends_with(".log") || name.ends_with(".ldb")
    })
    .filter_map(|entry| {
      let about = entry.metadata().ok()?;
      Some((about.modified().ok()?, about.len(), entry.path()))
    })
    .collect();
  files.sort_by_key(|(modified, ..)| std::cmp::Reverse(*modified));
  let mut left = STORAGE_BYTES;
  let mut found: Vec<String> = Vec::new();
  for (_, size, path) in files {
    if size > left {
      continue;
    }
    left -= size;
    let Ok(bytes) = std::fs::read(path) else {
      continue;
    };
    // The key of an entry is "_https://host" and of an origin "META:https://host".
    let start = b"https://";
    let mut at = 1;
    while let Some(next) = bytes
      .get(at..)
      .and_then(|rest| rest.windows(start.len()).position(|some| some == start))
    {
      let front = at + next;
      at = front + start.len();
      if !matches!(bytes[front - 1], b'_' | b':') {
        continue;
      }
      let end = bytes[at..]
        .iter()
        .position(|byte| !(byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')))
        .map_or(bytes.len(), |end| at + end);
      let host = std::str::from_utf8(&bytes[at..end])
        .ok()
        .and_then(registered_domain);
      if let Some(domain) = host.filter(|domain| !found.contains(domain)) {
        found.push(domain);
      }
    }
  }
  found
}

fn bookmarked(file: &Path) -> Vec<String> {
  if std::fs::metadata(file).map_or(true, |about| about.len() > STORAGE_BYTES) {
    return Vec::new();
  }
  let Some(all) = std::fs::read(file)
    .ok()
    .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
  else {
    return Vec::new();
  };
  let mut found = Vec::new();
  let mut open: Vec<&serde_json::Value> = all["roots"]
    .as_object()
    .map(|roots| roots.values().collect())
    .unwrap_or_default();
  while let Some(entry) = open.pop() {
    if let Some(domain) = entry["url"].as_str().and_then(registered_domain_of_url) {
      found.push(domain);
    }
    open.extend(entry["children"].as_array().into_iter().flatten());
  }
  found
}

/// What the browser data in `data` says about sites, the most used ones first.
/// `cookies` is where its cookies are, and `indexed` the origins that have an
/// IndexedDB. Empty for a profile that never ran, or whose files do not open.
pub fn known_to(data: &Path, cookies: &Path, indexed: &[String]) -> Vec<Site> {
  let folder = data.join("Default");
  let visits = visits(&folder.join("History")).unwrap_or_default();
  let known = known(cookies).unwrap_or_default();
  let mut stored = stored(&folder.join("Local Storage").join("leveldb"));
  stored.extend(
    indexed
      .iter()
      .filter_map(|origin| registered_domain_of_url(origin)),
  );
  let bookmarked = bookmarked(&folder.join("Bookmarks"));

  let mut sites: HashMap<String, Site> = HashMap::new();
  for (domain, count) in visits {
    sites.entry(domain).or_default().visits = count;
  }
  for (domain, own) in known {
    // An advertiser sets cookies too, and nobody ever goes there.
    if own.signed_in || sites.contains_key(&domain) {
      let site = sites.entry(domain).or_default();
      site.signed_in = own.signed_in;
      site.session = own.session;
    }
  }
  for domain in stored {
    if let Some(site) = sites.get_mut(&domain) {
      site.storage = true;
    }
  }
  for domain in bookmarked {
    sites.entry(domain).or_default().bookmark = true;
  }
  let mut sites: Vec<Site> = sites
    .into_iter()
    .map(|(domain, site)| Site { domain, ..site })
    .collect();
  sites.sort_by(|a, b| {
    (b.signed_in, b.visits)
      .cmp(&(a.signed_in, a.visits))
      .then_with(|| a.domain.cmp(&b.domain))
  });
  sites.truncate(MOST);
  sites
}
