# Desktop preview

Svelte 5 / TypeScript, Vite and Tauri 2. The demo is an interactive UI preview; its model and control values are local simulation data, never sent to real hardware.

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

Switch off demo mode to diagnose a user-selected IPv4 ADB target. On recognized 2025 hardware with a valid source record, explicit DP/HDMI activation is available. The native session checks model and firmware fingerprint again before writing; the endpoint and fingerprint do not uniquely prove physical identity. Firmware readback is not visual confirmation. Failures invalidate the session; reconnect before another write. Brightness, volume, BLE GATT, preset scheduling, microphone and 4K UI remain unconnected.

    npm run tauri build -- --no-bundle

UI language: simplified Chinese. Theme: system/light/dark. Desktop tray, shortcuts, localization and installer packaging are subsequent integrations.

Browser interaction tests: `npx playwright install chromium`, then `npm run test:ui`. Use only a directly observed, authorized monitor for hardware tests.

## Local settings and presets

Theme, simulated device settings and up to 20 named picture presets are stored locally with a versioned validated schema. Export/import JSON in Settings. Invalid backups leave the current settings unchanged. Device IPs, authentication, diagnostic output and actual hardware session state are not persisted. Presets do not change audio or source. Actual automation events remain unconnected.

## Windows shell

The native tray menu supports opening, hiding and quitting the application. The opt-in Ctrl+Shift+M shortcut raises the main window and never sends a hardware command. Shortcut registration is session-only; failures are shown in Settings. Browser preview disables the native shortcut control. Closing the main window retains the normal Tauri exit behavior.

## Windows x64 and ARM64 builds

The desktop CI builds the same source on native Windows x64 and Windows ARM64 runners. Each architecture runs the Rust core tests, builds a native desktop executable and NSIS installer, verifies the executable's PE machine type (0x8664 or 0xAA64), and uploads both files with SHA-256 checksums. The NSIS bootstrapper itself may be x86. These are unsigned preview builds; WebView2 and an authorized ADB installation are required for real-device diagnostics. Native GUI launch, installation/uninstallation and hardware I/O require separate runtime tests.

    npm run tauri build -- --target x86_64-pc-windows-msvc --bundles nsis
    npm run tauri build -- --target aarch64-pc-windows-msvc --bundles nsis

## Liquid Utility visual system

Default glass mode uses static gradients, thin edge highlights, limited shadows, and a single small toolbar backdrop blur (8 px, with CSS support fallback). It does not sample the desktop wallpaper or reproduce Apple's refraction shader. The low-overhead mode removes the backdrop blur, large surface shadows and transitions; operating-system reduced-motion preferences remove animated movement. Controls retain native semantics. All animation is finite and event-driven; no new dependency, timer loop or GPU shader is introduced. Preferences are saved 180 ms after the last change and flushed on page hide. Old version-1 backups default to glass. Browser tests check filter count, finite animations, keyboard operation, preference migration and coalesced storage. The native WebView2 CPU/GPU usage and frame timing still need measurement on representative machines.

## Offline simulation engine

The Rust core now offers a bounded virtual fleet and explicit-event automation with priority resolution per device and setting. It is independent of ADB, Bluetooth, OS event collection and wall-clock scheduling. Run the simulation example without any monitor: `cargo run --manifest-path experiments/rust-core/Cargo.toml --example offline_lab`. The native desktop Automation page now exposes a dedicated offline lab through typed IPC. It is separate from the browser demo and live ADB state. Rules are persisted in the app configuration directory as offline-rules.json and support separate JSON export/import. Journal, faults and virtual device state are process-local. Restoring rules never dispatches events. No real event polling or hardware writes. See [offline engine notes](../docs/OFFLINE_ENGINE.md).

The offline lab also provides an opt-in Windows foreground event observer. It uses a blocking message loop, not polling, and dispatches only to virtual devices. It is disabled at startup and does not store application names on disk. Refresh the lab to inspect results. Native runtime behavior still requires testing.

System page: manually inspect active Windows display outputs and distinguish HDR, WCG, SDR or unknown. The query is read-only and does not trigger rules. Native desktop unit tests now run in both architecture jobs before packaging.

## ADB discovery and recovery

The real device page can list existing IPv4 TCP ADB entries and legacy tabular mDNS connect advertisements on demand. Candidates are not verified monitors; manual selection and diagnostics are required. No subnet scanning, pairing, or explicit auto-connect to discovered targets is performed by the app; the shared ADB server retains its own mDNS behavior. Newer JSON mDNS output and IPv6 are not parsed yet. The optional bounded retry applies only to the explicit connect/get-state handshake (offline or timeout, up to 3 attempts); authorization errors and all control writes are never retried. Closing the control session invalidates its token without globally disconnecting the shared ADB server. Physical identity still relies on model/fingerprint checks, not unique serial verification. Persistent automatic reconnection is not yet implemented; see the separate experimental BLE path below.

## Experimental BLE diagnostic (Windows)

The real-device page can explicitly scan the first Bluetooth adapter for a compatible custom MonitorSwitch GATT service, select a candidate and authenticate/read state. A compatible monitor-side companion must already be installed/configured by the user; no APK/JAR is bundled or deployed. Discovery is bounded, uses the service UUID, and stops before connecting. AUTH and STATE are used for diagnostics. Explicit, opt-in experimental BACKLIGHT and VOLUME operations are available after a successful probe; the connection is closed after each operation. The token is not persisted or logged. The UUID/address are not cryptographic identity and the user must recognize the target. Actual BLE link encryption, MTU, notification timing and hardware interoperability remain to be verified. Core tests cover framed brightness/volume requests, stale pre-read rejection and readback failure. Actual hardware interoperability is not yet verified.

## Picture control contract

The Rust core includes a firmware-scoped typed picture-control layer with dynamic capability/range validation, SDR/HDR and input context binding, preflight validation, per-setting readback and partial completion reporting. It has no concrete MTK transport or physical writes yet. See [picture control notes](../docs/PICTURE_CONTROL.md).

## Device binding and platform evidence

ADB diagnosis now requires a stable, non-placeholder ro.serialno property to enable the existing source operation. The property is kept in memory, not displayed or persisted; it is rechecked with model and firmware fingerprint before writes/readbacks. This is additional binding evidence, not a cryptographic identity or proof of globally unique serial. A new session needs explicit source-control authorization. Native ADB and BLE operations share an exclusive gate and never fail over automatically. The bound ADB session can explicitly inspect ro.hardware, ro.board.platform and whether pm path mitv.service reports a package path; this does not establish callable MTK capabilities. BLE remains independent of ADB identity binding, with explicit experimental numeric control only. The app still does not have a verified multi-transport physical identity registry or MTK write backend.

Experimental BLE numeric control: after a successful state probe, explicitly enable control, choose a supported absolute parameter, re-enter the companion token and confirm the individual operation. The native path authenticates again, compares the observed value against the last displayed value, issues at most one write, rereads state and disconnects. Unknown/stale values prevent writes; unchanged values skip writes. Backlight 1–100, volume 0–100. No persistent session, automatic write retry, source switching or silent failover. The protocol lacks transaction IDs and atomic compare-and-set; concurrent external changes or stale replies remain possible. Only use a known, authorized compatible companion.

## Local time rules

Automation tests support daily HH:MM rules using Windows local time. The opt-in native observer sleeps until the next minute boundary, stays active when the page is hidden, stops on explicit disable/exit, and never touches physical devices. The initial minute is a baseline; skipped minutes and repeated/backward local times are not replayed within the observer session. Busy lab events are dropped. No automatic startup or persistent observer state. Foreground and time dispatch avoid building the complete UI snapshot and do not save rule files.

## Interface copy

Use short task names, action labels, and current state. Omit inactive development placeholders from normal pages; document unsupported features and verification status in README and release notes. Keep simulation mode explicit, required connection prerequisites, operational confirmations, and actionable errors. Avoid redundant subtitles, footer slogans, and repeated technical implementation notes. References: [Windows app writing style](https://learn.microsoft.com/en-us/windows/apps/design/style/writing-style), [Windows desktop UI text](https://learn.microsoft.com/en-us/windows/win32/uxguide/text-ui), and [Monitorian](https://github.com/emoacht/Monitorian) as a functional display utility reference. No third-party UI text or code is copied verbatim.

## Performance

Optional automation, Windows display and BLE views are imported on demand. Configuration changes are coalesced over 180 ms; snapshot construction and serialization happen only on flush, and unchanged state does not write to storage. Visibility/page exit flushes pending changes. Prepared automation rules are compiled on edit/import, not on every event; internal dispatch records the journal without cloning a discarded result. Public Fleet dispatch still validates external rules. The CI release-mode event benchmark compares 20,000 unmatched and matched foreground events with 64 rules against the previous per-event compile/validate path. Timings are informational, not absolute pass thresholds. Native process-tree CPU/memory, startup latency and GPU frame times require separate runtime measurement.

Native runtime measurements: see [performance notes](../docs/PERFORMANCE.md) for the Windows process-tree sampler and metric definitions. Hidden documents disable transient visual effects and restore them on visibility change. Windows ADB uses process-handle waits instead of fixed 10 ms polling, retaining bounded output checks and timeout cleanup.

BLE backlight and volume sliders stage values locally and apply changes in one bounded authenticated transaction. Both parameters are preflighted and read back; partial failure stops the batch and requires a new state read. No slider-driven radio traffic or persistent connection.
