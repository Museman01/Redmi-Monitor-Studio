//! Explicit persistence of non-secret application preferences. No setting is
//! applied by this module; startup and device restore are separate policies.

use crate::{
    local_file::{is_explicit_local_path, read_regular},
    preferences_policy::{
        AppPreferences, Appearance, CloseBehavior, APPEARANCE_KEY, CLOSE_KEY,
        LOGIN_DESIRED_KEY, RESTORE_KEY,
    },
    response::strict_json,
};
use serde_json::{json, Value};
use std::{
    fmt, fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::Mutex,
};

// A dedicated app-owned document, not the legacy CLI input, web localStorage,
// profile backup, OS setting, or the shortcut binding store.
pub const FILE_NAME: &str = "app-preferences.snapshot.json";
const FORMAT: &str = "redmi-monitor-studio.app-preferences";
const VERSION: u64 = 1;
const MAX_BYTES: usize = 4096;

// Competing instances in this process share one comparison/publication boundary.
// The directory is app-owned and must not be written by other processes.
// External changes before the final recheck are detected; this is not a cross-
// process lock or a defense against adversarial changes to parent directories.
static WRITER: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreError {
    InvalidDirectory,
    UnsafeFile,
    Io(io::ErrorKind),
    Corrupt,
    UnsupportedVersion,
    Changed,
    ForeignSnapshot,
    RevisionExhausted,
    WriterUnavailable,
    /// Replacement succeeded, but the Unix directory sync did not.
    /// Reload before retrying; do not assume the prior version survived.
    CommitUncertain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadState {
    Missing,
    Present { revision: u64, preferences: AppPreferences },
}

/// Opaque comparison point. A missing file is not an implicit default.
pub struct Loaded {
    directory: PathBuf,
    raw: Option<Vec<u8>>,
    state: LoadState,
}

impl Loaded {
    pub fn state(&self) -> LoadState {
        self.state
    }
}

impl fmt::Debug for Loaded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Loaded").field("state", &self.state).finish_non_exhaustive()
    }
}

pub struct PreferencesStore {
    directory: PathBuf,
}

fn io_error(error: io::Error) -> StoreError {
    StoreError::Io(error.kind())
}

fn ordinary(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    !metadata.file_type().is_symlink()
}

fn check_directory(directory: &Path) -> Result<(), StoreError> {
    if !directory.is_absolute() || !is_explicit_local_path(directory.as_os_str())
        || directory.components().any(|part| matches!(part, Component::ParentDir))
    {
        return Err(StoreError::InvalidDirectory);
    }
    #[cfg(windows)]
    if directory.components().any(|part| {
        matches!(part, Component::Normal(name) if name.as_encoded_bytes().contains(&b':'))
    }) {
        return Err(StoreError::InvalidDirectory);
    }
    let metadata = fs::symlink_metadata(directory).map_err(io_error)?;
    if !metadata.is_dir() || !ordinary(&metadata) {
        return Err(StoreError::InvalidDirectory);
    }
    Ok(())
}

impl PreferencesStore {
    /// Bind to an existing private app configuration directory selected by the
    /// owner. No directory creation, default home lookup or app startup work.
    /// Ancestors and other writers must be under the app owner's control.
    pub fn in_app_directory(directory: &Path) -> Result<Self, StoreError> {
        // Reject the original syntax before components collapse its leading
        // slashes. Remove trailing slash/dot so a symlink leaf cannot inherit
        // directory semantics that mask its file type during the guard.
        if !is_explicit_local_path(directory.as_os_str()) {
            return Err(StoreError::InvalidDirectory);
        }
        let directory: PathBuf = directory.components().collect();
        check_directory(&directory)?;
        Ok(Self { directory })
    }

    /// Read only the dedicated snapshot. Missing, invalid data and unsupported
    /// versions are distinct; errors never trigger writes or default application.
    pub fn load(&self) -> Result<Loaded, StoreError> {
        check_directory(&self.directory)?;
        let raw = read_snapshot(&self.directory.join(FILE_NAME))?;
        let state = match &raw {
            None => LoadState::Missing,
            Some(bytes) => decode(bytes)?,
        };
        Ok(Loaded { directory: self.directory.clone(), raw, state })
    }

    /// Commit a typed preference selection after explicitly loading this store.
    /// The latest on-disk bytes must still match the supplied load, including
    /// file absence; existing corrupt or unsupported data is never replaced.
    pub fn save(&self, loaded: &Loaded, preferences: AppPreferences) -> Result<Loaded, StoreError> {
        if loaded.directory != self.directory {
            return Err(StoreError::ForeignSnapshot);
        }
        let _guard = WRITER.lock().map_err(|_| StoreError::WriterUnavailable)?;
        let current = self.load()?;
        if loaded.raw != current.raw {
            return Err(StoreError::Changed);
        }
        let revision = match current.state {
            LoadState::Missing => 1,
            LoadState::Present { preferences: old, .. } if old == preferences => return Ok(current),
            LoadState::Present { revision, .. } => {
                revision.checked_add(1).ok_or(StoreError::RevisionExhausted)?
            }
        };
        let bytes = encode(revision, preferences)?;
        let mut draft = tempfile::Builder::new().prefix(".rms-app-prefs-")
            .tempfile_in(&self.directory).map_err(io_error)?;
        draft.write_all(&bytes).map_err(io_error)?;
        draft.as_file().sync_all().map_err(io_error)?;
        // Recheck after writing/syncing the draft, before publishing. Atomic
        // no-clobber on first save also treats an overlapping create as conflict.
        if self.load()?.raw != current.raw {
            return Err(StoreError::Changed);
        }
        let path = self.directory.join(FILE_NAME);
        if matches!(current.state, LoadState::Missing) {
            draft.persist_noclobber(&path).map_err(|error| {
                if error.error.kind() == io::ErrorKind::AlreadyExists {
                    StoreError::Changed
                } else {
                    io_error(error.error)
                }
            })?;
        } else {
            draft.persist(&path).map_err(|error| io_error(error.error))?;
        }
        #[cfg(unix)]
        fs::File::open(&self.directory).and_then(|dir| dir.sync_all())
            .map_err(|_| StoreError::CommitUncertain)?;
        Ok(Loaded {
            directory: self.directory.clone(),
            raw: Some(bytes),
            state: LoadState::Present { revision, preferences },
        })
    }
}

fn read_snapshot(path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(error)),
    };
    if !metadata.is_file() || !ordinary(&metadata) {
        return Err(StoreError::UnsafeFile);
    }
    if !(1..=MAX_BYTES as u64).contains(&metadata.len()) {
        return Err(StoreError::Corrupt);
    }
    // Disappearance after initial validation is an I/O error, not a fresh store.
    read_regular(path, 1, MAX_BYTES).map(Some).map_err(io_error)
}

fn decode(raw: &[u8]) -> Result<LoadState, StoreError> {
    let invalid = StoreError::Corrupt;
    let value = strict_json(raw).map_err(|_| invalid)?;
    let root = value.as_object().ok_or(invalid)?;
    if root.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(invalid);
    }
    if root.get("version").and_then(Value::as_u64).ok_or(invalid)? != VERSION {
        return Err(StoreError::UnsupportedVersion);
    }
    if root.len() != 4 {
        return Err(invalid);
    }
    let revision = root.get("revision").and_then(Value::as_u64).filter(|&n| n > 0).ok_or(invalid)?;
    let fields = root.get("preferences").and_then(Value::as_object).ok_or(invalid)?;
    if fields.keys().any(|key| !matches!(key.as_str(), APPEARANCE_KEY | CLOSE_KEY | RESTORE_KEY | LOGIN_DESIRED_KEY)) {
        return Err(invalid);
    }
    let appearance = match fields.get(APPEARANCE_KEY).and_then(Value::as_str) {
        Some("system") => Appearance::System,
        Some("light") => Appearance::Light,
        Some("dark") => Appearance::Dark,
        _ => return Err(invalid),
    };
    let close_behavior = match fields.get(CLOSE_KEY).and_then(Value::as_str) {
        Some("closeWindow") => CloseBehavior::CloseWindow,
        Some("quitApp") => CloseBehavior::QuitApp,
        _ => return Err(invalid),
    };
    let restore_on_connect = fields.get(RESTORE_KEY).and_then(Value::as_bool).ok_or(invalid)?;
    let autostart_desired = fields.get(LOGIN_DESIRED_KEY)
        .map(|value| value.as_bool().ok_or(invalid)).transpose()?;
    Ok(LoadState::Present {
        revision,
        preferences: AppPreferences { appearance, close_behavior, restore_on_connect, autostart_desired },
    })
}

fn encode(revision: u64, preferences: AppPreferences) -> Result<Vec<u8>, StoreError> {
    let mut bytes = serde_json::to_vec(&json!({
        "format": FORMAT,
        "version": VERSION,
        "revision": revision,
        "preferences": preferences.allowed_values(),
    })).map_err(|_| StoreError::Corrupt)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_BYTES {
        return Err(StoreError::Corrupt);
    }
    Ok(bytes)
}
