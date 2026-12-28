use super::*;

fn settings() -> TableSettings {
  TableSettings {
    default_name: "Profile {n}".to_string(),
    ..Default::default()
  }
}

fn writer(existing: Existing) -> Writer {
  Writer {
    existing,
    proxy_names: HashSet::new(),
    version: "1.0.0".to_string(),
    new_proxies: 0,
    new_groups: 0,
  }
}

#[test]
fn the_header_can_be_switched_off_and_never_shows_a_secret() {
  let table = Table::new(read::from_text("Shop,10.0.0.1:80:u:p\nMail,10.0.0.2:80:u:p").unwrap());
  let reading = table.read(&settings());
  assert!(!reading.has_header);
  assert_eq!(reading.columns.proxy, Some(1));
  let reading = table.read(&TableSettings {
    has_header: Some(true),
    ..settings()
  });
  assert_eq!(reading.titles, [Some("Shop".to_string()), None]);
  assert_eq!(reading.body.len(), 1);
}

#[test]
fn a_written_row_is_a_whole_profile() {
  let dir = tempfile::tempdir().unwrap();
  let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
  let table = Table::new(
    read::from_text(
      "id,name,group,tags,note,cookies,2fa\n\
       7,Shop,Shops,\"a, b\",hello,\".shop.example\tTRUE\t/\tFALSE\t0\tsid\t1\",JBSWY3DPEHPK3PXP",
    )
    .unwrap(),
  );
  let settings = settings();
  let reading = table.read(&settings);
  let draft = plan(reading.body, &reading, &settings, &Existing::default())
    .remove(0)
    .draft
    .unwrap();
  let mut writer = writer(Existing::default());
  writer
    .profile(&reading.body[0], draft, &reading.columns, None)
    .unwrap();

  let profiles = ProfileManager::instance().list_profiles().unwrap();
  let [profile] = profiles.as_slice() else {
    panic!("{} profiles", profiles.len());
  };
  assert_eq!(profile.external_id.as_deref(), Some("7"));
  assert_eq!(profile.tags, ["a", "b"]);
  assert_eq!(profile.note.as_deref(), Some("hello"));
  assert!(profile.group_id.is_some() && writer.new_groups == 1);
  let id = profile.id.to_string();
  let keys = crate::profile_totp::list(&id).unwrap();
  assert_eq!(keys[0].label, "Shop");
  let cookies = crate::cookie_manager::CookieManager::export_cookies(&id, "json").unwrap();
  assert!(cookies.contains("\"sid\""));

  // The same table again: the row is there already.
  let known = Existing::load().unwrap();
  let again = plan(reading.body, &reading, &settings, &known).remove(0);
  assert_eq!(again.preview.outcome, Outcome::Skip);
}

#[test]
fn a_row_that_cannot_be_written_leaves_nothing() {
  let dir = tempfile::tempdir().unwrap();
  let _data = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
  let row = Row {
    number: 2,
    cells: vec!["Shop".to_string(), "not cookies".to_string()],
  };
  let draft = Draft {
    name: "Shop".to_string(),
    proxy: None,
    group: None,
    tags: Vec::new(),
    note: None,
    external_id: None,
  };
  let columns = Columns {
    name: Some(0),
    cookies: Some(1),
    ..Default::default()
  };
  let error = writer(Existing::default())
    .profile(&row, draft, &columns, None)
    .unwrap_err();
  assert!(error.contains("TABLE_COOKIES_INVALID"));
  assert!(ProfileManager::instance()
    .list_profiles()
    .unwrap()
    .is_empty());
}
