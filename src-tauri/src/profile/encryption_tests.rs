use super::*;
use crate::test_secrets::{password, wrong_password};
use tempfile::TempDir;

fn make_key() -> [u8; 32] {
  derive_profile_key(&password(), &generate_salt()).unwrap()
}

#[test]
fn test_hmac_filename_deterministic() {
  let key = [7u8; 32];
  let a = hmac_filename(&key, "Default/Cookies");
  let b = hmac_filename(&key, "Default/Cookies");
  assert_eq!(a, b);
  assert_eq!(a.len(), HMAC_FILENAME_LEN);
}

#[test]
fn test_hmac_filename_different_keys() {
  let a = hmac_filename(&[1u8; 32], "Default/Cookies");
  let b = hmac_filename(&[2u8; 32], "Default/Cookies");
  assert_ne!(a, b);
}

#[test]
fn test_hmac_filename_different_paths() {
  let key = [1u8; 32];
  let a = hmac_filename(&key, "Default/Cookies");
  let b = hmac_filename(&key, "Default/Login Data");
  assert_ne!(a, b);
}

#[test]
fn test_file_roundtrip() {
  let key = make_key();
  let original = b"hello world".to_vec();
  let encrypted = encrypt_profile_file(&key, "Default/Cookies", &original).unwrap();
  let (path, content) = decrypt_profile_file(&key, &encrypted).unwrap();
  assert_eq!(path, "Default/Cookies");
  assert_eq!(content, original);
}

#[test]
fn test_file_wrong_key_fails() {
  let key1 = make_key();
  let key2 = make_key();
  let encrypted = encrypt_profile_file(&key1, "Cookies", b"data").unwrap();
  assert!(matches!(
    decrypt_profile_file(&key2, &encrypted),
    Err(PasswordError::WrongPassword)
  ));
}

#[test]
fn test_file_truncated_ciphertext() {
  let key = make_key();
  let encrypted = encrypt_profile_file(&key, "x", b"y").unwrap();
  // Drop the auth tag
  let truncated = &encrypted[..encrypted.len() - 1];
  assert!(decrypt_profile_file(&key, truncated).is_err());
}

#[test]
fn test_dir_roundtrip() {
  let key = make_key();
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(plain.join("Default")).unwrap();
  std::fs::write(plain.join("Default/Cookies"), b"sqlite-data").unwrap();
  std::fs::write(plain.join("Default/Bookmarks"), b"{\"x\":1}").unwrap();
  std::fs::write(plain.join("Local State"), b"state").unwrap();

  encrypt_profile_dir(&key, &plain, &enc, &[]).unwrap();

  // No plaintext filenames on disk
  let names: Vec<String> = std::fs::read_dir(&enc)
    .unwrap()
    .filter_map(|e| e.ok())
    .map(|e| e.file_name().to_string_lossy().into_owned())
    .collect();
  for n in &names {
    assert!(!n.contains("Cookies"), "plaintext leaked: {n}");
    assert!(!n.contains("Bookmarks"));
    assert!(!n.contains("Local State"));
  }

  // Verify file present
  assert!(enc.join(VERIFY_FILE_NAME).exists());

  let restored = work.path().join("restored");
  let decrypted = decrypt_profile_dir(&key, &enc, &restored).unwrap();
  assert_eq!(decrypted.baseline.len(), 3);
  assert_eq!(decrypted.unreadable, 0);

  assert_eq!(
    std::fs::read(restored.join("Default/Cookies")).unwrap(),
    b"sqlite-data"
  );
  assert_eq!(
    std::fs::read(restored.join("Default/Bookmarks")).unwrap(),
    b"{\"x\":1}"
  );
  assert_eq!(
    std::fs::read(restored.join("Local State")).unwrap(),
    b"state"
  );
}

#[test]
fn test_dir_excludes() {
  let key = make_key();
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(plain.join("Default/Cache")).unwrap();
  std::fs::write(plain.join("Default/Cookies"), b"keep").unwrap();
  std::fs::write(plain.join("Default/Cache/data"), b"drop").unwrap();

  encrypt_profile_dir(&key, &plain, &enc, &["**/Cache/**"]).unwrap();

  let restored = work.path().join("restored");
  let baseline = decrypt_profile_dir(&key, &enc, &restored).unwrap().baseline;

  // Only Cookies (1 file) should be present, not Cache contents
  assert_eq!(baseline.len(), 1);
  assert!(baseline.contains_key("Default/Cookies"));
  assert!(restored.join("Default/Cookies").exists());
  assert!(!restored.join("Default/Cache/data").exists());
}

#[test]
fn test_verify_against_wrong_key() {
  let key1 = make_key();
  let key2 = make_key();
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(&plain).unwrap();
  std::fs::write(plain.join("file"), b"data").unwrap();
  encrypt_profile_dir(&key1, &plain, &enc, &[]).unwrap();
  assert!(verify_key_against_dir(&key1, &enc).is_ok());
  assert!(matches!(
    verify_key_against_dir(&key2, &enc),
    Err(PasswordError::WrongPassword)
  ));
}

#[test]
fn test_reencrypt_skips_unchanged() {
  let key = make_key();
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(&plain).unwrap();
  std::fs::write(plain.join("a"), b"AAA").unwrap();
  std::fs::write(plain.join("b"), b"BBB").unwrap();
  encrypt_profile_dir(&key, &plain, &enc, &[]).unwrap();

  let restored = work.path().join("restored");
  let snapshot = decrypt_profile_dir(&key, &enc, &restored).unwrap().baseline;

  // Capture pre-rewrite ciphertext bytes
  let name_a = hmac_filename(&key, "a");
  let name_b = hmac_filename(&key, "b");
  let cipher_a_before = std::fs::read(enc.join(&name_a)).unwrap();
  let cipher_b_before = std::fs::read(enc.join(&name_b)).unwrap();

  // Modify only "a" in the restored tree
  std::thread::sleep(std::time::Duration::from_millis(1100));
  std::fs::write(restored.join("a"), b"AAA-CHANGED").unwrap();

  let (rewrote, sealed) = reencrypt_changed_files(&key, &restored, &enc, &[], &snapshot).unwrap();
  assert_eq!(rewrote, 1);
  assert_eq!(sealed["b"], snapshot["b"]);
  assert_ne!(sealed["a"], snapshot["a"]);

  // Sealed again from the new baseline, nothing has changed.
  let (rewrote, _) = reencrypt_changed_files(&key, &restored, &enc, &[], &sealed).unwrap();
  assert_eq!(rewrote, 0);

  let cipher_a_after = std::fs::read(enc.join(&name_a)).unwrap();
  let cipher_b_after = std::fs::read(enc.join(&name_b)).unwrap();
  assert_ne!(
    cipher_a_before, cipher_a_after,
    "changed file should have new ciphertext"
  );
  assert_eq!(
    cipher_b_before, cipher_b_after,
    "unchanged file should have stable ciphertext"
  );
}

#[test]
fn test_reencrypt_handles_added_and_removed() {
  let key = make_key();
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(&plain).unwrap();
  std::fs::write(plain.join("keep"), b"k").unwrap();
  std::fs::write(plain.join("delete"), b"d").unwrap();
  encrypt_profile_dir(&key, &plain, &enc, &[]).unwrap();

  let restored = work.path().join("restored");
  let snapshot = decrypt_profile_dir(&key, &enc, &restored).unwrap().baseline;

  std::fs::remove_file(restored.join("delete")).unwrap();
  std::fs::write(restored.join("new"), b"n").unwrap();

  reencrypt_changed_files(&key, &restored, &enc, &[], &snapshot).unwrap();

  let names: HashSet<String> = std::fs::read_dir(&enc)
    .unwrap()
    .filter_map(|e| e.ok())
    .map(|e| e.file_name().to_string_lossy().into_owned())
    .collect();

  assert!(names.contains(&hmac_filename(&key, "keep")));
  assert!(names.contains(&hmac_filename(&key, "new")));
  assert!(!names.contains(&hmac_filename(&key, "delete")));
  assert!(names.contains(VERIFY_FILE_NAME));
}

#[test]
fn test_rekey_changes_filenames_and_content() {
  let old = make_key();
  let new = make_key();
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(&plain).unwrap();
  std::fs::write(plain.join("x"), b"data").unwrap();
  encrypt_profile_dir(&old, &plain, &enc, &[]).unwrap();

  let old_name = hmac_filename(&old, "x");
  let new_name = hmac_filename(&new, "x");
  assert_ne!(old_name, new_name);

  rekey_profile_dir(&old, &new, &enc).unwrap();

  assert!(!enc.join(&old_name).exists());
  assert!(enc.join(&new_name).exists());
  verify_key_against_dir(&new, &enc).unwrap();
  assert!(matches!(
    verify_key_against_dir(&old, &enc),
    Err(PasswordError::WrongPassword)
  ));

  let restored = work.path().join("restored");
  decrypt_profile_dir(&new, &enc, &restored).unwrap();
  assert_eq!(std::fs::read(restored.join("x")).unwrap(), b"data");
}

#[test]
fn test_atomic_write_leaves_original_intact_if_tmp_lingers() {
  let work = TempDir::new().unwrap();
  let target = work.path().join("file");
  std::fs::write(&target, b"original").unwrap();

  // Simulate a stale tmp from a crashed write
  std::fs::write(target.with_extension("donut-tmp"), b"partial").unwrap();

  // A successful write should overwrite the original even when stale tmp exists
  atomic_write(&target, b"new").unwrap();
  assert_eq!(std::fs::read(&target).unwrap(), b"new");
}

#[test]
fn test_key_cache_lifecycle() {
  let id = uuid::Uuid::new_v4();
  assert!(!has_cached_key(&id));
  cache_key(id, [9u8; 32]);
  assert!(has_cached_key(&id));
  assert_eq!(get_cached_key(&id), Some([9u8; 32]));
  drop_cached_key(&id);
  assert!(!has_cached_key(&id));
}

#[test]
fn test_unlock_helper() {
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(&plain).unwrap();
  std::fs::write(plain.join("x"), b"data").unwrap();

  let salt = generate_salt();
  let key = derive_profile_key(&password(), &salt).unwrap();
  encrypt_profile_dir(&key, &plain, &enc, &[]).unwrap();

  let id = uuid::Uuid::new_v4();
  drop_cached_key(&id);
  assert!(unlock(id, &wrong_password(), &salt, &enc).is_err());
  assert!(!has_cached_key(&id));
  assert!(unlock(id, &password(), &salt, &enc).is_ok());
  assert!(has_cached_key(&id));
  drop_cached_key(&id);
}

#[test]
fn decrypt_checks_the_key_and_skips_damaged_and_unfinished_files() {
  let key = make_key();
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(&plain).unwrap();
  std::fs::write(plain.join("good"), b"good").unwrap();
  encrypt_profile_dir(&key, &plain, &enc, &[]).unwrap();
  std::fs::write(enc.join("damaged"), b"not ciphertext at all").unwrap();
  // What a crash in the middle of atomic_write leaves.
  std::fs::write(
    enc
      .join(hmac_filename(&key, "good"))
      .with_extension("donut-tmp"),
    b"partial",
  )
  .unwrap();

  let out = work.path().join("out");
  assert!(matches!(
    decrypt_profile_dir(&make_key(), &enc, &out),
    Err(PasswordError::WrongPassword)
  ));
  assert!(!out.exists(), "a wrong key must write nothing");

  let decrypted = decrypt_profile_dir(&key, &enc, &out).unwrap();
  assert_eq!(decrypted.unreadable, 1);
  assert_eq!(decrypted.baseline.len(), 1);
  assert_eq!(std::fs::read(out.join("good")).unwrap(), b"good");
}

#[test]
fn the_sealed_exclusions_keep_what_a_database_needs() {
  let excludes = build_excludes(SEALED_EXCLUDE_PATTERNS);
  for kept in [
    "Default/Network/Cookies",
    "Default/Network/Cookies-journal",
    "Default/History-wal",
    "Default/Secure Preferences",
    "Default/Session Storage/000003.log",
    "Default/Service Worker/ScriptCache/index",
    "Default/Service Worker/CacheStorage/index.txt",
    "Local State",
    "os_crypt_key",
  ] {
    assert!(!excludes.is_match(kept), "{kept} must be sealed");
  }
  for dropped in [
    "Default/Cache/Cache_Data/index",
    "Default/Code Cache/js/index",
    "Default/History-shm",
    "Default/Local Storage/leveldb/LOCK",
    "SingletonLock",
    "wayfern-identity.json",
    "wayfern-identity-result.json",
    BASELINE_FILE_NAME,
    "Default/x.donut-tmp",
  ] {
    assert!(excludes.is_match(dropped), "{dropped} must not be sealed");
  }
}

#[test]
fn a_seal_never_drops_or_blanks_the_key_files() {
  const LOCAL_STATE: &[u8] = b"{\"os_crypt\":{}}";
  let key = make_key();
  let work = TempDir::new().unwrap();
  let plain = work.path().join("plain");
  let enc = work.path().join("enc");
  std::fs::create_dir_all(plain.join("Default")).unwrap();
  std::fs::write(plain.join("os_crypt_key"), [7u8; 32]).unwrap();
  std::fs::write(plain.join("Local State"), LOCAL_STATE).unwrap();
  std::fs::write(plain.join("Default/Cookies"), b"rows").unwrap();
  encrypt_profile_dir(&key, &plain, &enc, &[]).unwrap();

  // Damage from outside the browser: one key file zero-filled in place, the
  // other deleted.
  let copy = work.path().join("copy");
  let baseline = decrypt_profile_dir(&key, &enc, &copy).unwrap().baseline;
  std::fs::write(copy.join("os_crypt_key"), [0u8; 32]).unwrap();
  std::fs::remove_file(copy.join("Local State")).unwrap();
  reencrypt_changed_files(&key, &copy, &enc, &[], &baseline).unwrap();

  let fresh = work.path().join("fresh");
  decrypt_profile_dir(&key, &enc, &fresh).unwrap();
  assert_eq!(
    std::fs::read(fresh.join("os_crypt_key")).unwrap(),
    [7u8; 32]
  );
  assert_eq!(
    std::fs::read(fresh.join("Local State")).unwrap(),
    LOCAL_STATE
  );

  assert_eq!(restore_key_material(&key, &enc, &copy).unwrap(), 2);
  assert_eq!(std::fs::read(copy.join("os_crypt_key")).unwrap(), [7u8; 32]);
  assert_eq!(
    std::fs::read(copy.join("Local State")).unwrap(),
    LOCAL_STATE
  );
  assert_eq!(restore_key_material(&key, &enc, &copy).unwrap(), 0);
}
