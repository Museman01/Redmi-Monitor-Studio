# Desktop preview

Svelte 5, TypeScript, Vite and Tauri 2. Demo mode uses simulated devices.

## Browser

    cd desktop
    npm install
    npm run check
    npm run dev

## Windows desktop

Install the Tauri 2 prerequisites (MSVC Build Tools, Rust, WebView2) and Android platform-tools (adb on PATH).

    cd desktop
    npm install
    npm run tauri dev

Turn off demo mode to diagnose a selected IPv4 ADB target. Compatible 2025 monitors can activate DP, HDMI 1 or HDMI 2 after a valid source read. The app checks model and firmware before sending the command and reads back the stored source. Confirm the visible input on the monitor. Reconnect after a failed operation.

    npm run tauri build -- --no-bundle

The interface uses Simplified Chinese and supports system, light and dark themes. The Windows app includes a tray menu, keyboard shortcut and NSIS installer.

Browser interaction tests: `npx playwright install chromium`, then `npm run test:ui`.

## Local settings and presets

Theme, simulated device settings and up to 20 named picture presets are stored locally with a versioned validated schema. Export/import JSON in Settings. Invalid backups leave the current settings unchanged. Device IPs, authentication, diagnostic output and actual hardware session state are not persisted. Presets do not change audio or source. Actual automation events remain unconnected.

## Windows shell

The native tray menu supports opening, hiding and quitting the application. The opt-in Ctrl+Shift+M shortcut raises the main window and never sends a hardware command. Shortcut registration is session-only; failures are shown in Settings. Browser preview disables the native shortcut control. Closing the main window retains the normal Tauri exit behavior.

## Windows x64 and ARM64 builds

CI builds a standalone executable and an NSIS installer on native Windows x64 and ARM64 runners, checks the executable architecture, and uploads SHA-256 checksums. The preview binaries are unsigned. Install WebView2 to run the app and Android platform-tools for ADB diagnostics.

    npm run tauri build -- --target x86_64-pc-windows-msvc --bundles nsis
    npm run tauri build -- --target aarch64-pc-windows-msvc --bundles nsis

## Liquid Utility visual system

Default glass mode uses static gradients, thin edge highlights, limited shadows, and a single small toolbar backdrop blur (8 px, with CSS support fallback). The low-overhead mode removes the backdrop blur, large surface shadows and transitions; operating-system reduced-motion preferences remove animated movement. Controls retain native semantics. Animations are finite and event-driven. Preferences are saved 180 ms after the last change and flushed on page hide. Old version-1 backups default to glass. Browser tests check filter count, finite animations, keyboard operation, preference migration and coalesced storage.

## Offline simulation engine

The Rust core now offers a bounded virtual fleet and explicit-event automation with priority resolution per device and setting. It is independent of ADB, Bluetooth, OS event collection and wall-clock scheduling. Run the simulation example without any monitor: `cargo run --manifest-path experiments/rust-core/Cargo.toml --example offline_lab`. The native desktop Automation page now exposes a dedicated offline lab through typed IPC. It is separate from the browser demo and live ADB state. Rules are persisted in the app configuration directory as offline-rules.json and support separate JSON export/import. Journal, faults and virtual device state are process-local. Restoring rules never dispatches events. No real event polling or hardware writes. See [offline engine notes](../docs/OFFLINE_ENGINE.md).

The offline lab also provides an opt-in Windows foreground event observer. It uses a blocking message loop, not polling, and dispatches only to virtual devices. It is disabled at startup and does not store application names on disk. Refresh the lab to inspect results.

System page: manually inspect active Windows display outputs and distinguish HDR, WCG, SDR or unknown. The query is read-only and does not trigger rules. Native desktop unit tests now run in both architecture jobs before packaging.

## ADB discovery and recovery

The real-device page lists IPv4 TCP ADB entries and legacy tabular mDNS advertisements on demand. Select a candidate and run diagnostics before controlling it. The optional retry applies to the connect/get-state handshake, up to three attempts for offline or timeout. A control write is a single attempt. Closing the session clears its authorization. Discovery supports IPv4 TCP and legacy tabular mDNS; use the shared ADB server for other discovery and pairing.

## Bluetooth diagnostics and control (Windows)

Scan on the first Bluetooth adapter, select a monitor running a compatible MonitorSwitch GATT companion, and run a state probe. Install and configure the companion separately. A successful probe enables the supported controls for that device. The app authenticates for each operation, closes the connection afterward and keeps the token in memory for the operation.

## Picture control contract

The Rust core includes a firmware-scoped typed picture-control layer with dynamic capability/range validation, SDR/HDR and input context binding, preflight validation, per-setting readback and partial completion reporting. It has no concrete MTK transport or physical writes yet. See [picture control notes](../docs/PICTURE_CONTROL.md).

## Device binding and platform evidence

ADB source control requires a non-placeholder serial property, model and firmware fingerprint. The app rechecks them around the operation and keeps the serial in memory. The platform probe reports `ro.hardware`, `ro.board.platform` and the `mitv.service` package path. ADB and BLE are separate control paths.

Experimental BLE numeric control: after a successful state probe, explicitly enable control, choose a supported absolute parameter, re-enter the companion token and confirm the individual operation. The native path authenticates again, compares the observed value against the last displayed value, issues at most one write, rereads state and disconnects. Unknown/stale values prevent writes; unchanged values skip writes. Backlight 1–100, volume 0–100. No persistent session, automatic write retry, source switching or silent failover. The protocol lacks transaction IDs and atomic compare-and-set; concurrent external changes or stale replies remain possible. Only use a known, authorized compatible companion.

## Local time rules

Automation tests support daily HH:MM rules using Windows local time. The opt-in native observer sleeps until the next minute boundary, stays active when the page is hidden, stops on explicit disable/exit, and never touches physical devices. The initial minute is a baseline; skipped minutes and repeated/backward local times are not replayed within the observer session. Busy lab events are dropped. No automatic startup or persistent observer state. Foreground and time dispatch avoid building the complete UI snapshot and do not save rule files.

## Interface copy

Use short labels that describe the action or current state. Mark simulation mode and show connection prerequisites and actionable errors. References: [Windows app writing style](https://learn.microsoft.com/en-us/windows/apps/design/style/writing-style), [Windows desktop UI text](https://learn.microsoft.com/en-us/windows/win32/uxguide/text-ui) and [Monitorian](https://github.com/emoacht/Monitorian).

## Performance

Optional automation, Windows display and BLE views are imported on demand. Configuration changes are coalesced over 180 ms; snapshot construction and serialization happen only on flush, and unchanged state does not write to storage. Visibility/page exit flushes pending changes. Prepared automation rules are compiled on edit/import, not on every event; internal dispatch records the journal without cloning a discarded result. Public Fleet dispatch still validates external rules. The CI release-mode event benchmark compares 20,000 unmatched and matched foreground events with 64 rules against the previous per-event compile/validate path. See [performance notes](../docs/PERFORMANCE.md) for Windows runtime metrics.

Native runtime measurements: see [performance notes](../docs/PERFORMANCE.md) for the Windows process-tree sampler and metric definitions. Hidden documents disable transient visual effects and restore them on visibility change. Windows ADB uses process-handle waits instead of fixed 10 ms polling, retaining bounded output checks and timeout cleanup.

BLE backlight and volume sliders stage values locally and apply changes in one bounded authenticated transaction. Both parameters are preflighted and read back; partial failure stops the batch and requires a new state read. No slider-driven radio traffic or persistent connection.

### Offline native preview on Windows

Start the Windows application executable with `--offline-ui-preview` to
preview the layout using fictional data. This opens a separate native window,
uses session-only preferences, and does not initialize the normal device
backend, OS display/settings integrations, transport discovery, or global
shortcuts. The connection toggle is unavailable in this mode. Closing the
window ends the preview.

The private migration packaging workflow uses `--offline-ui-smoke` on its
hosted Windows runner. The isolated process returns exit code 65 only once its
bundled renderer mounts and acknowledges readiness. This is an executable
startup check, not installation, a hardware test, or a functional-parity claim.

### Explicit Agent read-only window

On Windows, the application accepts `--agent-read-only-config <local-json-file>`
for a separately provisioned deployment. This is **not** discovery or pairing.
The file is version 1 and contains only these fields:

- `agentHost`, `agentPort`, and `deviceId`: the exact approved Agent identity.
- `socket`: a fixed IP literal with port for the verified endpoint or dedicated relay.
- `tlsName`: the exact expected certificate DNS name.
- `privateCaDerHex`: the dedicated CA certificate bytes, in lowercase hexadecimal.

Before opening the read-only window, check the selected file and trust-anchor
format with the offline Rust CLI from this checkout (run from the repository
root):

```powershell
cargo run --locked --manifest-path experiments/rust-core/Cargo.toml --features agent-verified-tls --bin redmi-wire-core -- check-agent-config --file "C:\path\agent-deployment.json"
```

A locally accepted file produces
`{"configuration":"accepted","connectionChecked":false,"credentialsChecked":false}`.
A rejected file exits with status 2 without echoing its path, identity or
contents. This checks local configuration only: it does not connect, inspect
the Windows credential store, pair a device, or establish that the configured
server is the intended Agent. The desktop still performs its own checks.

No credential belongs in the file. The selected Agent credential is stored
separately in Windows Credential Manager by approved provisioning. Missing
routes or malformed data yield an inert read-only window. Starting this mode
does not look up credentials or open connections; only an explicit connection
action for the selected target can do that. This mode does not offer installation,
discovery, firmware actions or monitor writes, and does not load the normal
desktop device backend.
