use redmi_wire_core::{
    preferences_policy::{AppPreferences, Appearance, CloseBehavior, LOGIN_DESIRED_KEY},
    preferences_store::{LoadState, PreferencesStore, StoreError, FILE_NAME},
};
use serde_json::{json, Value};
use std::{fs, path::Path, sync::{Arc, Barrier}, thread};

fn preferences(intent: Option<bool>) -> AppPreferences {
    AppPreferences {
        appearance: Appearance::Dark,
        close_behavior: CloseBehavior::QuitApp,
        restore_on_connect: false,
        autostart_desired: intent,
    }
}

fn present(revision: u64, preferences: AppPreferences) -> LoadState {
    LoadState::Present { revision, preferences }
}

fn document(revision: u64) -> Value {
    json!({
        "format": "redmi-monitor-studio.app-preferences",
        "version": 1,
        "revision": revision,
        "preferences": preferences(None).allowed_values(),
    })
}

#[test]
fn missing_explicit_save_and_restore_across_independent_store_instances() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    let a = PreferencesStore::in_app_directory(dir.path()).unwrap();
    let missing = a.load().unwrap();
    assert_eq!(missing.state(), LoadState::Missing);
    assert!(!file.exists());
    let first = a.save(&missing, preferences(None)).unwrap();
    assert_eq!(first.state(), present(1, preferences(None)));
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap(), document(1));
    let b = PreferencesStore::in_app_directory(dir.path()).unwrap();
    let loaded = b.load().unwrap();
    assert_eq!(loaded.state(), present(1, preferences(None)));
    let second = b.save(&loaded, preferences(Some(false))).unwrap();
    assert_eq!(second.state(), present(2, preferences(Some(false))));
    let third = a.save(&second, preferences(Some(true))).unwrap();
    assert_eq!(third.state(), present(3, preferences(Some(true))));
    let fourth = b.save(&third, preferences(None)).unwrap();
    assert_eq!(fourth.state(), present(4, preferences(None)));
    let wire: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(wire["preferences"].get(LOGIN_DESIRED_KEY).is_none());
    let bytes = fs::read(&file).unwrap();
    assert_eq!(b.save(&fourth, preferences(None)).unwrap().state(), fourth.state());
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn stale_missing_or_present_and_foreign_snapshot_cannot_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let other_dir = tempfile::tempdir().unwrap();
    let store = PreferencesStore::in_app_directory(dir.path()).unwrap();
    let other = PreferencesStore::in_app_directory(other_dir.path()).unwrap();
    let missing = store.load().unwrap();
    assert_eq!(other.save(&missing, preferences(None)).unwrap_err(), StoreError::ForeignSnapshot);
    let first = store.save(&missing, preferences(None)).unwrap();
    assert_eq!(store.save(&missing, preferences(Some(true))).unwrap_err(), StoreError::Changed);
    let second = store.save(&first, preferences(Some(false))).unwrap();
    assert_eq!(store.save(&first, preferences(Some(true))).unwrap_err(), StoreError::Changed);
    assert_eq!(store.load().unwrap().state(), second.state());
    assert!(!other_dir.path().join(FILE_NAME).exists());
}

#[test]
fn only_one_concurrent_same_revision_commit_wins_inside_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let store = PreferencesStore::in_app_directory(dir.path()).unwrap();
    store.save(&store.load().unwrap(), preferences(None)).unwrap();
    let gate = Arc::new(Barrier::new(2));
    let outcomes = thread::scope(|scope| {
        let runners: Vec<_> = [true, false].into_iter().map(|intent| {
            let path = dir.path();
            let gate = gate.clone();
            scope.spawn(move || {
                let store = PreferencesStore::in_app_directory(path).unwrap();
                let same_revision = store.load().unwrap();
                gate.wait();
                store.save(&same_revision, preferences(Some(intent))).map(|state| state.state())
            })
        }).collect();
        runners.into_iter().map(|result| result.join().unwrap()).collect::<Vec<_>>()
    });
    assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(outcomes.contains(&Err(StoreError::Changed)));
    assert_eq!(store.load().unwrap().state(), outcomes.into_iter().find_map(Result::ok).unwrap());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn changed_bytes_are_not_overwritten_even_if_the_fields_decode_identically() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    let store = PreferencesStore::in_app_directory(dir.path()).unwrap();
    let initial = store.save(&store.load().unwrap(), preferences(None)).unwrap();
    let changed = serde_json::to_vec_pretty(&document(1)).unwrap();
    fs::write(&file, &changed).unwrap();
    assert_eq!(store.load().unwrap().state(), initial.state());
    assert_eq!(store.save(&initial, preferences(Some(true))).unwrap_err(), StoreError::Changed);
    assert_eq!(fs::read(&file).unwrap(), changed);
}

#[test]
fn corrupt_and_unsupported_documents_are_distinct_and_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    let store = PreferencesStore::in_app_directory(dir.path()).unwrap();
    let missing = store.load().unwrap();

    let mut bad_enum = document(1);
    bad_enum["preferences"]["gpro.ui.appearance"] = "custom".into();
    let mut null_intent = document(1);
    null_intent["preferences"][LOGIN_DESIRED_KEY] = Value::Null;
    let mut int_intent = document(1);
    int_intent["preferences"][LOGIN_DESIRED_KEY] = 1.into();
    let mut secret_field = document(1);
    secret_field["preferences"]["example_forbidden_metadata"] = "fixture-only".into();
    let mut future_version = document(1);
    future_version["version"] = 2.into();
    let duplicate = serde_json::to_string(&document(1)).unwrap().replacen(
        "\"revision\":1", "\"revision\":1,\"rev\\u0069sion\":1", 1);
    let dup_nested = serde_json::to_string(&document(1)).unwrap().replacen(
        "\"gpro.monitor.restoreOnConnect\":false",
        "\"gpro.monitor.restoreOnConnect\":false,\"gpro.monitor.restoreOnConnect\":true", 1);
    let mut corrupt = vec![Vec::new(), b"[".to_vec(), b"[]".to_vec(), vec![b' '; 4097],
        duplicate.into_bytes(), dup_nested.into_bytes()];
    corrupt.extend([bad_enum, null_intent, int_intent, secret_field, document(0)]
        .iter().map(|doc| serde_json::to_vec(doc).unwrap()));
    let mut cases: Vec<_> = corrupt.into_iter().map(|bytes| (bytes, StoreError::Corrupt)).collect();
    cases.push((serde_json::to_vec(&future_version).unwrap(), StoreError::UnsupportedVersion));
    for (contents, expected) in cases {
        fs::write(&file, &contents).unwrap();
        assert_eq!(store.load().unwrap_err(), expected);
        assert_eq!(store.save(&missing, preferences(None)).unwrap_err(), expected);
        assert_eq!(fs::read(&file).unwrap(), contents);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn revision_exhaustion_and_unsafe_file_fail_closed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join(FILE_NAME);
    assert_eq!(PreferencesStore::in_app_directory(Path::new(".")).err(), Some(StoreError::InvalidDirectory));
    let store = PreferencesStore::in_app_directory(dir.path()).unwrap();
    fs::create_dir(&file).unwrap();
    assert_eq!(store.load().unwrap_err(), StoreError::UnsafeFile);
    fs::remove_dir(&file).unwrap();
    let bytes = serde_json::to_vec(&document(u64::MAX)).unwrap();
    fs::write(&file, &bytes).unwrap();
    let loaded = store.load().unwrap();
    assert_eq!(loaded.state(), present(u64::MAX, preferences(None)));
    assert_eq!(store.save(&loaded, preferences(Some(true))).unwrap_err(), StoreError::RevisionExhausted);
    assert_eq!(fs::read(&file).unwrap(), bytes);
}

#[cfg(unix)]
#[test]
fn directory_and_leaf_symlinks_are_not_followed() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let inside = dir.path().join("app");
    let alias = dir.path().join("alias");
    fs::create_dir(&inside).unwrap();
    symlink(&inside, &alias).unwrap();
    assert_eq!(PreferencesStore::in_app_directory(&alias).err(), Some(StoreError::InvalidDirectory));
    assert_eq!(PreferencesStore::in_app_directory(&alias.join(".")).err(), Some(StoreError::InvalidDirectory));
    let store = PreferencesStore::in_app_directory(&inside).unwrap();
    let missing = store.load().unwrap();
    let other = dir.path().join("other-fixture.json");
    fs::write(&other, b"untouched").unwrap();
    symlink(&other, inside.join(FILE_NAME)).unwrap();
    assert_eq!(store.load().unwrap_err(), StoreError::UnsafeFile);
    assert_eq!(store.save(&missing, preferences(None)).unwrap_err(), StoreError::UnsafeFile);
    assert_eq!(fs::read(&other).unwrap(), b"untouched");
}
