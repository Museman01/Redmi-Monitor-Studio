# D22 app-owned preferences snapshot

The Rust shell owner can explicitly call
`preferences_store::PreferencesStore::in_app_directory` with its existing,
private local configuration directory. This API does not look up the
user's home or make the directory. It reads and writes one dedicated
`app-preferences.snapshot.json`, not the existing frontend's localStorage,
the portable `preferences show` input, shortcut settings, profile imports,
or platform settings.

`load` returns `LoadState::Missing` or `LoadState::Present` with revision and
the typed `AppPreferences`. Missing and malformed data are distinct; the caller
may explicitly choose defaults only for a missing document. The version-1 JSON
object has a format marker, a positive revision, and exactly the existing
allowlisted app fields: theme, closing behavior, restore-on-connect preference,
and optional desired login bool. Missing desired login differs from false.
It stores no observed login state, credentials, device identity, or shortcut
bindings. Oversize, malformed, duplicate, unknown, unsupported version, and
unsafe file shapes fail without rewriting the destination.

Call `save` with the opaque load point and new typed preferences. Byte-for-byte
revalidation detects stale or external changes before publication. A process-wide
lock serializes writers in the running app; a directory must be owned by this
app and must not have other writing processes. Simultaneous external changes
between the final comparison and replacement, network mounts, or adversarial
ancestor replacement are not supported. Sibling staging syncs the completed
file before atomic no-clobber creation or same-directory replacement. Unix
also syncs the directory and reports uncertain commit separately if that fails.
The Windows path uses same-directory tempfile publication with synced payload;
it does not promise directory entry survival across power loss on every
filesystem. Loading or saving only restores or records preferences **as data**:
no login registration, OS or frontend preference changes, startup application,
network, or device command is done by this API.

The existing read-only CLI, frontend preferences and reconnect policy do not
change. A future Tauri shell can call this API at an explicitly authorized
preferences load/save boundary without coupling it to an app startup hook
or monitor control.
