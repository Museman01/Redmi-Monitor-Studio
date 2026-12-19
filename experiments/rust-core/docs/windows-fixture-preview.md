# Native Windows fixture preview

This is a separate, opt-in Win32 preview binary, not a new default application.
It displays the final frame of the same built-in `normal` scenario used by
`redmi-wire-core fixture-session normal`. The sidebar uses the shared shell
projection; Overview, Picture, Audio, and Game show the accepted fictional
overview, picture mode, audio observations, and gaming readback. Light,
Automation, and Settings state what is not supplied. The CLI and model tests
also cover partial data and disconnect; the window has no scenario selector.
The seven page buttons only change the local view. Tab moves between buttons;
Space activates a focused button. Closing the window ends the preview process.

No device, external inputs, live readings, network, Windows tray, startup
registration, system settings, or persistent preferences are used. The simulated connection is
not evidence of a real device. Shell intents are never dispatched.

From `experiments/rust-core`, to test the synthetic model without opening a
window (including the fixture CLI contract):

```text
cargo test --locked --features windows-fixture-preview --bin gpro-windows-fixture-preview --test fixture_session_cli
```

To type-check the Windows source without opening a window (target already installed):

```text
cargo check --locked --target x86_64-pc-windows-gnu --features windows-fixture-preview --bin gpro-windows-fixture-preview
```

The regular `redmi-wire-core` CLI remains the existing entry point. The preview
has no launch integration. Enabling the feature does not open a window; on
Windows the operator must explicitly start the preview as its own binary after
approval for a native preview run.

There is a separate, doubly opt-in [notification icon source
experiment](windows-fixture-tray.md). The preview documented above still
registers no icon, even in a tray-capable build, unless launched with the exact
`--tray` argument.
