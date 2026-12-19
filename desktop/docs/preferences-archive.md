# Settings: application preference archive

In the native desktop application, open **设置 → 应用偏好存档** and select
**读取存档**. If there is no archive, the editor shows a default draft without
creating one. An existing archive restores only the editable draft. Edit the
four allowed fields, then select **保存存档**. Neither operation applies theme,
window behavior, reconnect restore, login registration, or device settings.
The existing local configuration import/export and shortcut controls remain
unchanged.

Only the main webview can call the two preference archive commands. No path,
registry key, device identity, or command is accepted from it. The Rust
handler resolves the app-scoped config directory on invocation; only an
explicit save can create that one directory if absent. The managed editor
checks a per-load edit token. Explicit save takes an OS-backed advisory lock
on one fixed, empty coordination file before the core store revalidates and
publishes the snapshot. Another app process with a busy lock is not allowed to
write; once the other writer releases it, a stale draft still has to be reread.
The lock name is never removed while the app is running. It contains no
preferences and opening the Settings screen or reading the draft never creates
it. This contract covers cooperating app instances in a private local app
directory, not other writers or an adversarially changed directory.
Corrupt data or competing edits are surfaced without replacing the original. The archive is independent of browser
localStorage, and browser preview does not invoke persistence.

Verification can use mocked commands with
`node --test desktop/tests/desktop-preferences.test.mjs` at repository root.
The Rust adapter's tests are part of the native test target and use only
generated temporary fixtures. The core store remains directly testable
through the Rust `preferences_store` integration tests.
