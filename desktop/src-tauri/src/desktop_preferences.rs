//! Desktop Settings adapter. The app chooses the scoped directory; the webview
//! only receives a typed draft and an opaque edit token, never a path.

use redmi_wire_core::{
    preferences_policy::{AppPreferences, Appearance, CloseBehavior},
    preferences_store::{LoadState, Loaded, PreferencesStore, StoreError},
};
use serde_json::{json, Value};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(crate) type Managed = Arc<Mutex<Editor>>;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
pub(crate) struct Editor {
    sequence: u64,
    loaded: Option<EditPoint>,
}

struct EditPoint {
    token: u64,
    directory: PathBuf,
    loaded: Option<Loaded>,
}

impl Editor {
    pub(crate) fn load(&mut self, directory: &Path) -> Result<Value> {
        self.loaded = None;
        let loaded = match PreferencesStore::in_app_directory(directory) {
            Ok(store) => Some(store.load().map_err(store_error)?),
            Err(StoreError::Io(ErrorKind::NotFound)) => None,
            Err(error) => return Err(store_error(error)),
        };
        let token = self.next_token()?;
        Ok(self.record(token, directory, loaded))
    }

    pub(crate) fn save(&mut self, directory: &Path, raw_token: &str, draft: &Value) -> Result<Value> {
        let token: u64 = raw_token.parse().map_err(|_| "reload-required")?;
        let preferences = decode(draft)?;
        if raw_token != token.to_string() || self.loaded.as_ref().is_none_or(|point| {
            point.token != token || point.directory != directory
        }) {
            return Err("reload-required");
        }
        let next_token = self.next_token()?;
        // Consume the edit point so a stale or failed save requires a reread.
        let EditPoint { loaded, .. } = self.loaded.take().ok_or("reload-required")?;
        let store = match PreferencesStore::in_app_directory(directory) {
            Ok(store) => store,
            Err(StoreError::Io(ErrorKind::NotFound)) if loaded.is_none() => {
                // Only explicit save may create the already scoped app directory.
                // Never manufacture additional ancestors or choose another path.
                match fs::create_dir(directory) {
                    Ok(()) => {}
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                    Err(_) => return Err("unavailable"),
                }
                PreferencesStore::in_app_directory(directory).map_err(store_error)?
            }
            Err(StoreError::Io(ErrorKind::NotFound)) => return Err("changed"),
            Err(error) => return Err(store_error(error)),
        };
        // Keep the same lock inode open for the entire load/compare/publication
        // transaction, including the first write to a newly created directory.
        let _writer = writer_lock(directory)?;
        let current = match loaded {
            Some(loaded) => loaded,
            None => {
                let newly_loaded = store.load().map_err(store_error)?;
                if newly_loaded.state() != LoadState::Missing {
                    return Err("changed");
                }
                newly_loaded
            }
        };
        let saved = store.save(&current, preferences).map_err(store_error)?;
        Ok(self.record(next_token, directory, Some(saved)))
    }

    fn next_token(&mut self) -> Result<u64> {
        self.sequence = self.sequence.checked_add(1).ok_or("unavailable")?;
        Ok(self.sequence)
    }

    fn record(&mut self, token: u64, directory: &Path, loaded: Option<Loaded>) -> Value {
        let (status, revision, preferences) = match loaded.as_ref().map(Loaded::state) {
            None | Some(LoadState::Missing) => ("missing", None, AppPreferences::default()),
            Some(LoadState::Present { revision, preferences }) =>
                ("present", Some(revision.to_string()), preferences),
        };
        self.loaded = Some(EditPoint { token, directory: directory.to_owned(), loaded });
        json!({
            "status": status,
            "revision": revision,
            "token": token.to_string(),
            "draft": {
                "appearance": preferences.appearance.as_str(),
                "closeBehavior": preferences.close_behavior.as_str(),
                "restoreOnConnect": preferences.restore_on_connect,
                "autostartDesired": preferences.autostart_desired,
            },
        })
    }
}

pub(crate) fn close_to_tray(directory: &Path) -> bool {
    let Ok(store) = PreferencesStore::in_app_directory(directory) else {
        return false;
    };
    matches!(
        store.load().map(|loaded| loaded.state()),
        Ok(LoadState::Present { preferences, .. })
            if preferences.close_behavior == CloseBehavior::CloseWindow
    )
}

const LOCK_NAME: &str = ".rms-app-preferences.lock";

/// Opens only an ordinary sibling under the already-validated private app
/// directory. Do not unlink the coordination name when dropping the guard:
/// another process may already have opened that same inode.
fn writer_lock(directory: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE,
        };
        // Refuse link traversal and do not share deletion while in use.
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(not(any(unix, windows)))]
    return Err("unavailable");

    let path = directory.join(LOCK_NAME);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if !ordinary_lock(&metadata) => return Err("unsafe-location"),
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("unavailable"),
    }
    let file = options.open(&path).map_err(|_| "unavailable")?;
    if !ordinary_lock(&file.metadata().map_err(|_| "unavailable")?) {
        return Err("unsafe-location");
    }
    // The OS releases the advisory lock when this handle closes, including on
    // process exit. Every Desktop writer must acquire the same fixed lock.
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err("busy"),
        Err(std::fs::TryLockError::Error(_)) => Err("unavailable"),
    }
}

fn ordinary_lock(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return false;
        }
    }
    metadata.is_file() && !metadata.file_type().is_symlink() && metadata.len() == 0
}

fn decode(value: &Value) -> Result<AppPreferences> {
    let invalid = "invalid-draft";
    let fields = value.as_object().filter(|fields| fields.len() == 4).ok_or(invalid)?;
    let appearance = match fields.get("appearance").and_then(Value::as_str) {
        Some("system") => Appearance::System,
        Some("light") => Appearance::Light,
        Some("dark") => Appearance::Dark,
        _ => return Err(invalid),
    };
    let close_behavior = match fields.get("closeBehavior").and_then(Value::as_str) {
        Some("closeWindow") => CloseBehavior::CloseWindow,
        Some("quitApp") => CloseBehavior::QuitApp,
        _ => return Err(invalid),
    };
    let restore_on_connect = fields.get("restoreOnConnect").and_then(Value::as_bool).ok_or(invalid)?;
    let autostart_desired = match fields.get("autostartDesired").ok_or(invalid)? {
        Value::Null => None,
        Value::Bool(desired) => Some(*desired),
        _ => return Err(invalid),
    };
    Ok(AppPreferences { appearance, close_behavior, restore_on_connect, autostart_desired })
}

fn store_error(error: StoreError) -> &'static str {
    match error {
        StoreError::Corrupt => "corrupt",
        StoreError::UnsupportedVersion => "unsupported-version",
        StoreError::UnsafeFile | StoreError::InvalidDirectory => "unsafe-location",
        StoreError::Changed | StoreError::ForeignSnapshot => "changed",
        StoreError::CommitUncertain => "commit-uncertain",
        _ => "unavailable",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use redmi_wire_core::preferences_store::FILE_NAME;

    struct TempFixture(PathBuf);

    impl TempFixture {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static NEXT: AtomicU64 = AtomicU64::new(0);
            loop {
                let name = format!(
                    "rms-d22-test-{}-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed),
                    fixture_time(),
                );
                let path = std::env::temp_dir().join(name);
                let mut dir = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    dir.mode(0o700);
                }
                match dir.create(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("could not create isolated fixture: {}", error.kind()),
                }
            }
        }
        fn path(&self) -> &Path { &self.0 }
    }

    impl Drop for TempFixture {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }


    fn token(report: &Value) -> &str { report["token"].as_str().unwrap() }
    fn draft() -> Value {
        json!({"appearance":"dark","closeBehavior":"quitApp","restoreOnConnect":false,"autostartDesired":false})
    }

    #[test]
    fn missing_reads_are_inert_until_explicit_save_and_reopen() {
        let tmp = TempFixture::new();
        let path = tmp.path().join("app-config");
        let mut editor = Editor::default();
        let loaded = editor.load(&path).unwrap();
        assert_eq!(loaded["status"], "missing");
        assert_eq!(loaded["revision"], Value::Null);
        assert_eq!(loaded["draft"]["autostartDesired"], Value::Null);
        assert!(!path.exists());
        let saved = editor.save(&path, token(&loaded), &draft()).unwrap();
        assert_eq!(saved["status"], "present");
        assert_eq!(saved["revision"], "1");
        assert_eq!(saved["draft"], draft());
        let bytes = fs::read(path.join(FILE_NAME)).unwrap();
        let mut reopened = Editor::default();
        let restored = reopened.load(&path).unwrap();
        assert_eq!(restored["draft"], draft());
        assert_eq!(fs::read(path.join(FILE_NAME)).unwrap(), bytes);
        assert_eq!(fs::read_dir(&path).unwrap().count(), 2);
        assert_eq!(fs::metadata(path.join(LOCK_NAME)).unwrap().len(), 0);
    }

    #[test]
    fn rejects_other_paths_and_invalid_drafts_before_writing() {
        let tmp = TempFixture::new();
        let path = tmp.path().join("app-config");
        let mut editor = Editor::default();
        let loaded = editor.load(&path).unwrap();
        let other = tmp.path().join("other");
        assert_eq!(editor.save(&other, token(&loaded), &draft()), Err("reload-required"));
        for change in [json!({"appearance":"always"}), json!({"autostartDesired":"false"}), json!({"path":"other"})] {
            let mut bad = draft();
            bad.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            assert_eq!(editor.save(&path, token(&loaded), &bad), Err("invalid-draft"));
        }
        assert!(!path.exists());
        assert!(!other.exists());
    }

    #[test]
    fn reread_retires_old_edit_and_store_changes_cannot_be_overwritten() {
        let tmp = TempFixture::new();
        let path = tmp.path();
        let mut editor = Editor::default();
        let old = editor.load(path).unwrap();
        let recent = editor.load(path).unwrap();
        assert_eq!(editor.save(path, token(&old), &draft()), Err("reload-required"));
        let competitor = PreferencesStore::in_app_directory(path).unwrap();
        let previous = competitor.load().unwrap();
        competitor.save(&previous, AppPreferences::default()).unwrap();
        let saved = fs::read(path.join(FILE_NAME)).unwrap();
        assert_eq!(editor.save(path, token(&recent), &draft()), Err("changed"));
        assert_eq!(editor.save(path, token(&recent), &draft()), Err("reload-required"));
        assert_eq!(fs::read(path.join(FILE_NAME)).unwrap(), saved);
    }

    #[test]
    fn corruption_and_new_directory_conflicts_do_not_become_defaults() {
        let tmp = TempFixture::new();
        let path = tmp.path().join("app-config");
        let mut editor = Editor::default();
        let missing = editor.load(&path).unwrap();
        fs::create_dir(&path).unwrap();
        let competitor = PreferencesStore::in_app_directory(&path).unwrap();
        let previous = competitor.load().unwrap();
        competitor.save(&previous, AppPreferences::default()).unwrap();
        assert_eq!(editor.save(&path, token(&missing), &draft()), Err("changed"));
        let file = path.join(FILE_NAME);
        fs::write(&file, b"not-json").unwrap();
        assert_eq!(editor.load(&path), Err("corrupt"));
        assert_eq!(fs::read(file).unwrap(), b"not-json");
    }

    #[test]
    fn independent_editors_cannot_publish_the_same_next_revision() {
        let tmp = TempFixture::new();
        let path = tmp.path();
        let mut first = Editor::default();
        let mut second = Editor::default();
        let initial = first.load(path).unwrap();
        first.save(path, token(&initial), &draft()).unwrap();
        let a = first.load(path).unwrap();
        let b = second.load(path).unwrap();
        let mut winner = draft();
        winner["appearance"] = "light".into();
        let mut loser = draft();
        loser["appearance"] = "system".into();
        assert_eq!(first.save(path, token(&a), &winner).unwrap()["revision"], "2");
        let after = fs::read(path.join(FILE_NAME)).unwrap();
        assert_eq!(second.save(path, token(&b), &loser), Err("changed"));
        assert_eq!(fs::read(path.join(FILE_NAME)).unwrap(), after);
        assert_eq!(second.load(path).unwrap()["draft"], winner);
        assert!(path.join(LOCK_NAME).is_file());
    }

    fn fixture_time() -> u128 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    }

    #[test]
    fn busy_independent_handle_does_not_create_an_archive() {
        let tmp = TempFixture::new();
        let path = tmp.path();
        let mut editor = Editor::default();
        let hold = writer_lock(path).unwrap();
        let missing = editor.load(path).unwrap();
        assert_eq!(editor.save(path, token(&missing), &draft()), Err("busy"));
        assert!(!path.join(FILE_NAME).exists());
        assert_eq!(fs::metadata(path.join(LOCK_NAME)).unwrap().len(), 0);
        drop(hold);
        let missing = editor.load(path).unwrap();
        assert_eq!(editor.save(path, token(&missing), &draft()).unwrap()["revision"], "1");
    }

    #[cfg(target_os = "linux")]
    struct ChildGuard(std::process::Child);

    #[cfg(target_os = "linux")]
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[cfg(target_os = "linux")]
    fn spawn_lock_helper(fixture: &TempFixture, handle: fs::File) -> ChildGuard {
        use std::process::{Command, Stdio};
        ChildGuard(Command::new(std::env::current_exe().unwrap())
            .args(["writer_lock_child", "--ignored", "--nocapture"])
            .env("RMS_D22_WRITER_TEST_MARK", fixture.path().file_name().unwrap())
            .stdin(Stdio::from(handle))
            .stdout(Stdio::piped())
            .spawn().unwrap())
    }

    #[cfg(target_os = "linux")]
    fn child_reports(child: &mut ChildGuard, message: &str) -> bool {
        use std::io::{BufRead, BufReader};
        BufReader::new(child.0.stdout.as_mut().unwrap()).lines()
            .any(|line| line.is_ok_and(|line| line.trim() == message))
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn busy_os_lock_in_another_process_cannot_overwrite() {
        let tmp = TempFixture::new();
        let path = tmp.path();
        let mut editor = Editor::default();
        let missing = editor.load(path).unwrap();
        editor.save(path, token(&missing), &draft()).unwrap();
        let bytes = fs::read(path.join(FILE_NAME)).unwrap();
        // Only the parent opens this just-created, fixed fixture lock file.
        let handle = fs::OpenOptions::new().read(true).write(true).open(path.join(LOCK_NAME)).unwrap();
        let mut child = spawn_lock_helper(&tmp, handle);
        assert!(child_reports(&mut child, "RMS child fixture locked"));

        let current = editor.load(path).unwrap();
        let mut edited = draft();
        edited["appearance"] = "light".into();
        assert_eq!(editor.save(path, token(&current), &edited), Err("busy"));
        assert_eq!(fs::read(path.join(FILE_NAME)).unwrap(), bytes);

        drop(child);
        let restored = editor.load(path).unwrap();
        assert_eq!(editor.save(path, token(&restored), &edited).unwrap()["revision"], "2");
        assert_eq!(fs::metadata(path.join(LOCK_NAME)).unwrap().len(), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn unrelated_inherited_handle_is_refused() {
        let tmp = TempFixture::new();
        let other = TempFixture::new();
        let path = other.path().join(LOCK_NAME);
        let wrong_handle = fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path).unwrap();
        let mut child = spawn_lock_helper(&tmp, wrong_handle);
        assert!(child_reports(&mut child, "RMS child fixture refused"));
        assert!(child.0.wait().unwrap().success());
        assert_eq!(fs::metadata(path).unwrap().len(), 0);
        assert!(!other.path().join(FILE_NAME).exists());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    /// Check the already inherited descriptor, never any user-supplied file
    /// path. The marker must name a fresh direct temp child of this parent.
    #[cfg(target_os = "linux")]
    fn inherited_fixture_lock() -> Option<fs::File> {
        use std::{io, os::{fd::AsFd, unix::fs::PermissionsExt}};
        // SAFETY: getppid takes no arguments and has no side effects.
        let parent = unsafe { libc::getppid() };
        let marker = std::env::var("RMS_D22_WRITER_TEST_MARK").ok()?;
        let suffix = marker.strip_prefix(&format!("rms-d22-test-{parent}-"))?;
        let (counter, created) = suffix.split_once('-')?;
        if !counter.bytes().all(|c| c.is_ascii_digit()) || counter.is_empty()
            || !created.bytes().all(|c| c.is_ascii_digit()) || created.is_empty()
            || fixture_time().checked_sub(created.parse::<u128>().ok()?)? > 30_000_000_000
        {
            return None;
        }
        let root = std::env::temp_dir().canonicalize().ok()?.join(marker);
        if fs::read_link("/proc/self/fd/0").ok()? != root.join(LOCK_NAME) {
            return None;
        }
        let metadata = fs::symlink_metadata(root).ok()?;
        if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
            return None;
        }
        let file = fs::File::from(io::stdin().as_fd().try_clone_to_owned().ok()?);
        ordinary_lock(&file.metadata().ok()?).then_some(file)
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "only the parent fixture harness can pass a verified inherited descriptor"]
    fn writer_lock_child() {
        let Some(handle) = inherited_fixture_lock() else {
            println!("RMS child fixture refused");
            return;
        };
        handle.try_lock().unwrap();
        println!("RMS child fixture locked");
        std::io::Write::flush(&mut std::io::stdout()).unwrap();
        // Parent ends this fixture process once its save attempt is checked.
        // The helper also exits by itself if its parent fails.
        std::thread::sleep(std::time::Duration::from_secs(10));
    }

    #[cfg(unix)]
    #[test]
    fn unsafe_lock_leaf_is_never_followed_or_replaced() {
        use std::os::unix::fs::symlink;
        let tmp = TempFixture::new();
        let path = tmp.path();
        let elsewhere = path.join("other-fixture");
        fs::write(&elsewhere, b"untouched").unwrap();
        let lock_path = path.join(LOCK_NAME);
        symlink(&elsewhere, &lock_path).unwrap();
        let mut editor = Editor::default();
        let missing = editor.load(path).unwrap();
        assert_eq!(editor.save(path, token(&missing), &draft()), Err("unsafe-location"));
        assert_eq!(fs::read(&elsewhere).unwrap(), b"untouched");
        assert!(fs::symlink_metadata(&lock_path).unwrap().file_type().is_symlink());
        assert!(!path.join(FILE_NAME).exists());
    }

    #[test]
    fn close_to_tray_is_false_when_archive_or_directory_is_missing() {
        let tmp = TempFixture::new();
        let dir = tmp.path().join("app-config");
        assert!(!close_to_tray(&dir));
        assert!(!dir.exists());
    }

    #[test]
    fn close_to_tray_reflects_saved_close_behavior_only() {
        let tmp = TempFixture::new();
        let dir = tmp.path().join("app-config");
        let mut editor = Editor::default();
        let loaded = editor.load(&dir).unwrap();
        let saved = editor
            .save(
                &dir,
                token(&loaded),
                &json!({
                    "appearance": "system",
                    "closeBehavior": "closeWindow",
                    "restoreOnConnect": false,
                    "autostartDesired": null,
                }),
            )
            .unwrap();
        assert!(close_to_tray(&dir));

        editor
            .save(
                &dir,
                token(&saved),
                &json!({
                    "appearance": "system",
                    "closeBehavior": "quitApp",
                    "restoreOnConnect": false,
                    "autostartDesired": null,
                }),
            )
            .unwrap();
        assert!(!close_to_tray(&dir));
    }
}
