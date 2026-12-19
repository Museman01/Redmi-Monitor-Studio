# Win32 fixture notification icon (D18 source experiment)

Requires both the additional Cargo feature `windows-fixture-tray` and exactly
one runtime argument, `--tray`, to the separate `gpro-windows-fixture-preview`
binary. The default CLI does not use it. Building or checking either preview
feature never opens a window or registers an icon.

The icon belongs to the existing fixture window. The tooltip identifies
fictional data; its context menu shows disabled labels from the shared
`ShellState::tray_view()` snapshot: connection, backlight, Follow, volume (as
shell percentage), mute, and input. Missing facts stay unknown or unavailable.
The only actions are **Open preview** (restore/focus the same window and keep
the selected page) and **Exit preview**. Activating the icon also opens/focuses
the same preview. Closing the window still means exit, not background mode.
The live window uses the built-in normal fixture; partial/disconnected cases
are pure model tests only.

## Comparison with the pinned macOS source

[GProCopilot v1.0.6](https://github.com/silence1422/GProCopilot/tree/6786a876f9ee5fbd31fbb037bb026ab93da6ca9d),
`AppMenuBarPanel.swift` (blob `21dd0cedeeb0ca630e14532b79348453240056f6`)
and the D18 baseline's `StatusBarController.swift` surface: the Swift panel
shows connected controls for display brightness/Follow, volume/mute and source,
and a disconnected prompt. It refreshes and can act on the actual device; it
can also open main/settings, reconnect, check for updates or quit. This Windows
experiment preserves only the fictional readback categories, main-window
navigation and preview exit. It uses a standard notification-icon menu, not a
custom panel. No sliders, built-in brightness control, source choices, update
or connection actions, Shell reducer dispatch, device/OS settings, hotkeys,
persistence, background/login integration, Explorer restart restoration, live
data, network or credentials are wired. This does not close D17 or D18.

## Source checks (no native execution)

From `experiments/rust-core` with locked cached dependencies and the target
installed:

```sh
cargo test --offline --locked --features windows-fixture-tray --bin gpro-windows-fixture-preview --test shell_state
cargo check --offline --locked --target x86_64-pc-windows-gnu --features windows-fixture-tray --bin gpro-windows-fixture-preview
```

The UI thread owns one icon keyed by window and ID; successful version-4
registration enables callbacks, and failure after add rolls back. Destroying
the window clears its ownership before requesting icon deletion. The scoped
guard also deletes on abnormal message-loop exit if still owned. Menu strings
are copied by Win32, menus are destroyed after tracking, and the stock icon is a
borrowed system resource. The modal menu loop never holds a borrow of the model,
blocks nested tray callbacks, and accepts its selection only if the original
owner is still active. See Microsoft's
[notification-icon contract](https://learn.microsoft.com/en-us/windows/win32/api/shellapi/ns-shellapi-notifyicondataw)
and [popup tracking contract](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-trackpopupmenu).

## Later acceptance, only after explicit authorization for a Windows run

After native linkage is separately qualified, launch the preview alone (no
arguments) and verify that no notification icon is created. Then, on the
authorized Windows machine, explicitly run the same feature-enabled binary
with `--tray`. Verify the single icon (including notification overflow), the
fictional read-only labels, disabled rows and only the two actions. Test mouse
and keyboard activation, Escape/outside dismissal, menu re-open, focus and
restore after minimizing, and selected-page retention. Confirm that preview
Exit and window Close both end the process and remove the icon. Record the OS,
architecture and observed results. No monitor, credentials or firmware are
necessary; do not enable live/device features. These native checks have not
been performed.
