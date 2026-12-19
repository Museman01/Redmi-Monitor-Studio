# Native Windows fixture preview

This is a separate, opt-in Win32 preview binary, not a new default application.
It displays a built-in fictional scene through the existing shell and overview
models. The seven page buttons only change the local view. Overview, Picture,
Audio, and Game show sample values; Light, Automation, and Settings explicitly
state what is not supplied. Tab moves between buttons; Space activates a focused
button. Closing the window ends the preview process.

No device, external inputs, live readings, network, tray, startup registration,
system settings, or persistent preferences are used. The simulated connection is
not evidence of a real device. Shell intents are never dispatched.

From `experiments/rust-core`, to test the synthetic model without opening a
window:

```text
cargo test --locked --features windows-fixture-preview --bin gpro-windows-fixture-preview
```

To type-check the Windows source without opening a window (target already installed):

```text
cargo check --locked --target x86_64-pc-windows-gnu --features windows-fixture-preview --bin gpro-windows-fixture-preview
```

The regular `redmi-wire-core` CLI remains the existing entry point. The preview
has no launch integration. Enabling the feature does not open a window; on
Windows the preview must be explicitly started as its own binary.
