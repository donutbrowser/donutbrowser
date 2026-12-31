use super::*;
use std::path::Path;

fn history(folder: &Path, pages: &[(&str, i64)]) {
  let default = folder.join("Default");
  std::fs::create_dir_all(&default).unwrap();
  let connection = rusqlite::Connection::open(default.join("History")).unwrap();
  connection
    .execute_batch(
      "CREATE TABLE urls (id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR,
       visit_count INTEGER DEFAULT 0 NOT NULL, typed_count INTEGER DEFAULT 0 NOT NULL,
       last_visit_time INTEGER NOT NULL DEFAULT 0, hidden INTEGER DEFAULT 0 NOT NULL);
       BEGIN;",
    )
    .unwrap();
  for (url, visits) in pages {
    connection
      .execute(
        "INSERT INTO urls (url, visit_count) VALUES (?1, ?2)",
        rusqlite::params![url, visits],
      )
      .unwrap();
  }
  connection.execute_batch("COMMIT").unwrap();
}

fn cookie(folder: &Path, host: &str, name: &str) {
  let file = crate::cookie_manager::CookieManager::wayfern_cookie_path(folder);
  std::fs::create_dir_all(file.parent().unwrap()).unwrap();
  let connection = rusqlite::Connection::open(file).unwrap();
  connection
    .execute_batch("CREATE TABLE IF NOT EXISTS cookies (host_key TEXT, name TEXT, is_httponly INTEGER, is_secure INTEGER, has_expires INTEGER)")
    .unwrap();
  connection
    .execute(
      "INSERT INTO cookies VALUES (?1, ?2, 1, 1, 1)",
      rusqlite::params![host, name],
    )
    .unwrap();
}

fn cookies(folder: &Path) -> std::path::PathBuf {
  crate::cookie_manager::CookieManager::wayfern_cookie_path(folder)
}

fn nothing_known() -> Known<'static> {
  Known {
    groups: HashMap::new(),
    routes: HashMap::new(),
    extensions: HashMap::new(),
    launches: Default::default(),
  }
}

fn profile(name: &str) -> BrowserProfile {
  BrowserProfile {
    id: uuid::Uuid::new_v4(),
    name: name.to_string(),
    browser: "wayfern".to_string(),
    ..BrowserProfile::default()
  }
}

#[test]
fn the_weights_and_the_word_table_are_of_this_version() {
  assert!(Model::read(WEIGHTS).is_some());
  assert!(Table::read(WORD_TABLE).is_some());
  assert!(Model::read(&WEIGHTS[..WEIGHTS.len() - 4]).is_none());
}

#[test]
fn a_domain_is_cut_to_what_somebody_registered() {
  let cut = |host| sites::registered_domain(host);
  assert_eq!(cut("www.etsy.com").as_deref(), Some("etsy.com"));
  assert_eq!(cut("signin.ebay.co.uk").as_deref(), Some("ebay.co.uk"));
  assert_eq!(cut(".x.com").as_deref(), Some("x.com"));
  assert_eq!(cut("co.uk").as_deref(), Some("co.uk"));
  assert_eq!(cut("127.0.0.1"), None);
  assert_eq!(cut("localhost"), None);
  assert_eq!(
    sites::registered_domain_of_url("https://user:pass@shop.etsy.com/a?b=c").as_deref(),
    Some("etsy.com")
  );
  assert_eq!(
    sites::registered_domain_of_url("shop.example.com:8080/x").as_deref(),
    Some("example.com")
  );
  assert_eq!(sites::registered_domain_of_url("chrome://settings"), None);
  assert_eq!(sites::registered_domain_of_url("about:blank"), None);
  assert_eq!(sites::registered_domain_of_url("file:///a/b.html"), None);
}

#[test]
fn a_profile_names_the_sites_it_knows() {
  let folder = tempfile::tempdir().unwrap();
  history(
    folder.path(),
    &[
      ("https://www.etsy.com/your/orders", 9),
      ("https://www.etsy.com/messages", 4),
      ("https://www.instagram.com/", 7),
      ("https://shop.example.org/", 5),
      ("chrome://settings/", 40),
    ],
  );
  cookie(folder.path(), ".instagram.com", "ds_user_id");
  cookie(folder.path(), ".facebook.com", "c_user");
  cookie(folder.path(), ".amazon.de", "at-acbde");
  // One that looks like a session, one that everybody gets, and one of an
  // advertiser that nobody went to.
  cookie(folder.path(), "shop.example.org", "remember_login");
  cookie(folder.path(), ".etsy.com", "visitor_session");
  cookie(folder.path(), ".tracker.example", "auth_token");
  let default = folder.path().join("Default");
  let storage = default.join("Local Storage").join("leveldb");
  std::fs::create_dir_all(&storage).unwrap();
  std::fs::write(
    storage.join("000003.log"),
    b"\x01META:https://www.etsy.com\x08\x01_https://www.etsy.com\x00\x01key{\"a\":\"https://value.example.net\"}",
  )
  .unwrap();
  std::fs::write(
    default.join("Bookmarks"),
    r#"{"roots":{"bookmark_bar":{"children":[{"children":[{"url":"https://www.kept.example/x"}]}]}}}"#,
  )
  .unwrap();
  let found: Vec<String> = sites::known_to(
    folder.path(),
    &cookies(folder.path()),
    &["https://www.instagram.com".to_string()],
  )
  .into_iter()
  .map(|site| {
    let mut told = format!("{} {}", site.domain, site.visits);
    for (is, word) in [
      (site.signed_in, " signed-in"),
      (site.session, " session"),
      (site.storage, " storage"),
      (site.bookmark, " bookmark"),
    ] {
      told += if is { word } else { "" };
    }
    told
  })
  .collect();
  assert_eq!(
    found,
    [
      "instagram.com 7 signed-in session storage",
      "amazon.de 0 signed-in",
      "facebook.com 0 signed-in session",
      "etsy.com 13 storage",
      "example.org 5 session",
      "kept.example 0 bookmark",
    ]
  );
}

#[test]
fn a_profile_that_never_ran_names_no_site() {
  let folder = tempfile::tempdir().unwrap();
  assert!(sites::known_to(folder.path(), &cookies(folder.path()), &[]).is_empty());
}

#[test]
fn a_protected_profile_tells_only_its_name_and_settings() {
  for protect in [
    (|profile| profile.password_protected = true) as fn(&mut BrowserProfile),
    |profile| profile.ephemeral = true,
    |profile| profile.clear_on_close = true,
  ] {
    let mut own = profile("Nova 1");
    own.note = Some("the bank".to_string());
    own.tags = vec!["nova".to_string()];
    assert!(!tells_little(&own));
    protect(&mut own);
    assert!(tells_little(&own));
    let facts = facts_of(&own, &nothing_known());
    assert_eq!(facts.note, None);
    assert_eq!(facts.tags, ["nova"]);
  }
}

/// The answer for profiles that are saved in a data folder of the test.
fn answer_for(profiles: Vec<BrowserProfile>, groups: &[&str]) -> Vec<GroupSuggestion> {
  let folder = tempfile::tempdir().unwrap();
  let _guard = crate::app_dirs::set_test_data_dir(folder.path().to_path_buf());
  let ids: Vec<String> = groups
    .iter()
    .map(|name| {
      crate::group_manager::GroupManager::new()
        .add_group(name.to_string())
        .unwrap()
        .id
    })
    .collect();
  for mut profile in profiles {
    if let Some(place) = profile.group_id.as_deref() {
      profile.group_id = Some(ids[place.parse::<usize>().unwrap()].clone());
    }
    ProfileManager::instance().save_profile(&profile).unwrap();
  }
  let answer = answer().unwrap();
  for one in &answer {
    if let Some(id) = &one.group_id {
      assert!(ids.contains(id));
    }
  }
  answer
}

#[test]
fn profiles_go_to_the_group_they_fit_and_to_new_ones() {
  let mut profiles: Vec<BrowserProfile> = ["Ads CA", "Ads US", "Ads FR"].map(profile).into();
  for own in &mut profiles {
    own.group_id = Some("0".to_string());
  }
  profiles.extend(
    [
      "Ads ES",
      "Ads AU",
      "Falcon 01",
      "Falcon 02",
      "Falcon 03",
      "Falcon 04",
      "Banking",
      "Harbor",
    ]
    .map(profile),
  );
  let answer = answer_for(profiles, &["Ads"]);
  let as_json = serde_json::to_value(&answer).unwrap();
  let one = |place: usize| (&as_json[place]["name"], &as_json[place]["reason"]);
  assert_eq!(answer.len(), 2, "{as_json}");
  assert!(answer[0].group_id.is_some());
  assert_eq!(answer[0].profile_ids.len(), 2);
  assert_eq!(
    one(0),
    (
      &serde_json::json!({ "kind": "text", "value": "Ads" }),
      &serde_json::json!({ "kind": "names_start", "value": "Ads" })
    )
  );
  assert_eq!(answer[1].group_id, None);
  assert_eq!(answer[1].profile_ids.len(), 4);
  assert_eq!(one(1).0["value"], "Falcon");
}

#[test]
fn one_first_part_is_one_group_whatever_stands_behind_it() {
  let logins = [
    "kestrel88",
    "bo.wick",
    "marthaq92",
    "anna.miller",
    "greenhat01",
    "bankrider7",
    "lucas",
    "shopqueen",
  ];
  let mut profiles: Vec<BrowserProfile> = (0..120)
    .map(|i| {
      profile(&format!(
        "login-{}{i}@{}",
        logins[i % logins.len()],
        ["example.com", "example.org"][i % 2]
      ))
    })
    .collect();
  profiles.extend((1..8).map(|i| profile(&format!("game-steam{i}-{}", i % 3))));
  for name in ["Oak Studio", "Pine Works", "Family bank"] {
    let mut own = profile(name);
    own.group_id = Some("0".to_string());
    profiles.push(own);
  }
  profiles.extend(["holiday", "do not open", "Olga"].map(profile));
  let answer = answer_for(profiles, &["Personal"]);
  let told: Vec<(serde_json::Value, usize)> = answer
    .iter()
    .map(|one| {
      (
        serde_json::to_value(&one.name).unwrap(),
        one.profile_ids.len(),
      )
    })
    .collect();
  assert_eq!(
    told,
    [
      (serde_json::json!({ "kind": "text", "value": "Login" }), 120),
      (
        serde_json::json!({ "kind": "text", "value": "Game-steam" }),
        7
      ),
    ]
  );
}

#[test]
fn default_names_get_no_suggestion() {
  let profiles = (1..12)
    .map(|number| profile(&format!("Profile {number}")))
    .collect();
  assert!(answer_for(profiles, &[]).is_empty());
}

/// `cargo test --release two_thousand -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn two_thousand_profiles() {
  let folder = tempfile::tempdir().unwrap();
  let _guard = crate::app_dirs::set_test_data_dir(folder.path().to_path_buf());
  let used = ["etsy.com", "facebook.com", "ebay.com", "binance.com"];
  let words = ["Etsy", "FB", "eBay", "Wallet"];
  for i in 0..2000usize {
    let own = profile(&format!("{} {}", words[i % 4], i));
    ProfileManager::instance().save_profile(&own).unwrap();
    let data = own.get_profile_data_path(&ProfileManager::instance().get_profiles_dir());
    let pages: Vec<String> = (0..1500)
      .map(|page| format!("https://www.{}/p/{page}", used[(i + page % 2) % 4]))
      .collect();
    let pages: Vec<(&str, i64)> = pages
      .iter()
      .enumerate()
      .map(|(at, page)| (page.as_str(), (at % 30) as i64))
      .collect();
    history(&data, &pages);
    cookie(&data, ".facebook.com", "c_user");
  }
  let folders: Vec<_> = ProfileManager::instance()
    .list_profiles()
    .unwrap()
    .iter()
    .map(|own| own.get_profile_data_path(&ProfileManager::instance().get_profiles_dir()))
    .collect();
  let start = Instant::now();
  let sites: usize = thread::spread(&folders, |folder| {
    sites::known_to(folder, &cookies(folder), &[]).len()
  })
  .into_iter()
  .sum();
  println!("{sites} sites read in {} ms", start.elapsed().as_millis());
  for round in 0..2 {
    let start = Instant::now();
    let answer = answer().unwrap();
    println!(
      "round {round}: {} suggestions for {} profiles in {} ms",
      answer.len(),
      answer
        .iter()
        .map(|one| one.profile_ids.len())
        .sum::<usize>(),
      start.elapsed().as_millis()
    );
  }
}
