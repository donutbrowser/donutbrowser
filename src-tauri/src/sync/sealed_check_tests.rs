use super::*;

const KEY: [u8; 32] = [7; 32];

fn file(path: &str, size: u64, object: Option<String>) -> ManifestFileEntry {
  ManifestFileEntry {
    path: path.to_string(),
    size,
    hash: blake3::hash(path.as_bytes()).to_hex().to_string(),
    object,
    ..serde_json::from_value(serde_json::json!({
      "path": "", "size": 0, "hash": "", "mtime": 0
    }))
    .unwrap()
  }
}

fn sealed_name(path: &str) -> String {
  let hash = blake3::hash(path.as_bytes()).to_hex().to_string();
  format!("{OBJECTS}{}", content_name(Some(&KEY), &hash))
}

fn plain_name(path: &str) -> String {
  format!("{OBJECTS}{}", blake3::hash(path.as_bytes()).to_hex())
}

fn manifest(files: Vec<ManifestFileEntry>) -> SyncManifest {
  SyncManifest {
    files,
    ..SyncManifest::new("p".to_string(), Vec::new())
  }
}

#[test]
fn sizes_and_names_tell_an_encrypted_copy() {
  let manifest = manifest(vec![
    file("a", 100, Some(sealed_name("a"))),
    file("empty", 0, None),
  ]);
  let (a, old) = (sealed_name("a"), "files/a");
  let listed = [(a.as_str(), 128, 9), (old, 128, 9), ("files/empty", 28, 9)];
  assert!(audit(&manifest, &listed, &KEY).is_clean());
}

#[test]
fn an_old_mixed_profile_shows_each_open_copy() {
  let manifest = manifest(vec![
    // Encrypted, but the copy for older apps was never replaced.
    file("stale-copy", 100, Some(sealed_name("stale-copy"))),
    // Stored by a sync that ran while the mode changed.
    file("plain", 50, Some(plain_name("plain"))),
    file("old-server", 0, None),
    file("fine", 1, None),
  ]);
  let (sealed, plain) = (sealed_name("stale-copy"), plain_name("plain"));
  let listed = [
    (sealed.as_str(), 128, 9),
    ("files/stale-copy", 100, 9),
    (plain.as_str(), 50, 9),
    ("files/plain", 50, 9),
    ("files/old-server", 0, 9),
    ("files/fine", 29, 9),
    ("files/left-behind", 10, UPLOAD_IN_PROGRESS_SECS),
    ("files/just-sent", 10, 5),
  ];
  let found = audit(&manifest, &listed, &KEY);
  let open: HashSet<String> = ["stale-copy", "plain", "old-server"]
    .map(str::to_string)
    .into();
  assert_eq!(found.open, open);
  assert_eq!(found.unnamed, vec![plain]);
  assert_eq!(found.strays, vec!["files/left-behind".to_string()]);
  assert_eq!(found.new_strays, 1);
}

#[test]
fn a_file_sealed_with_an_older_password_is_sent_again() {
  let manifest = manifest(vec![file("a", 100, Some(sealed_name("a")))]);
  let name = sealed_name("a");
  assert!(!audit(&manifest, &[(name.as_str(), 128, 9)], &[8; 32]).is_clean());
}

#[test]
#[serial_test::serial]
fn a_profile_stays_checked_until_its_mode_changes() {
  let dir = tempfile::TempDir::new().unwrap();
  let _dirs = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
  assert!(!state_of("p").files_clean, "an update starts with a check");
  change("p", |state| {
    state.files_clean = true;
    state.points_clean = true;
  });
  assert!(state_of("p").files_clean);
  switched_to_encrypted("p");
  let state = state_of("p");
  assert!(!state.files_clean && !state.points_clean && state.delete_points);
  let saved = std::fs::read_to_string(crate::app_dirs::data_dir().join("encryption_checks.json"));
  assert!(saved.unwrap().contains("\"delete_points\":true"));
  forget("p");
  assert_eq!(state_of("p"), ProfileState::default());
}

#[test]
#[serial_test::serial]
fn a_sealed_object_is_as_long_as_the_check_expects() {
  let dir = tempfile::TempDir::new().unwrap();
  let _dirs = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
  encryption::store_e2e_password(&crate::test_secrets::password()).unwrap();
  for len in [0usize, 1, 2, 3, 1000] {
    let (sealed, _) = encryption::maybe_seal_for_upload(&vec![b'x'; len]).unwrap();
    assert_eq!(sealed.len() as u64, envelope_len(len as u64));
    assert!(encryption::is_envelope(&sealed));
  }
  assert!(!encryption::is_envelope(b"{\"id\":\"a\"}"));
}
