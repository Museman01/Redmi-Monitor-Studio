# Performance measurement

## Reproducible checks

- Run `cargo test --release --manifest-path experiments/rust-core/Cargo.toml benchmark_event_dispatch -- --ignored --nocapture`. Reports previous per-event compilation and validation versus prepared dispatch for 20,000 foreground events with 64 rules, both matching and nonmatching. Verifies final state and journal equality. Same process/runner, sequential samples; not end-to-end hardware latency.
- Run `npm run test:ui` in desktop. Tests lazy optional component loading, zero redundant storage writes, batched slider writes, glass blur count and animation constraints.
- Compare initial Vite JS chunk and asynchronous chunks using `npm run build`. Compare raw and gzip bytes separately.

## Native acceptance (not yet measured)

Test signed/unsigned builds under comparable Windows/WebView2 versions and hardware. Measure all process-tree private memory and working set (including WebView2), startup to visible usable UI, 60 s idle CPU with observers disabled and enabled, and frame times during sliders. Compare the default transparent/animated mode and reduced-effects mode. Do not infer native CPU or GPU performance from JS bundle size or the Rust microbenchmark. No target requires removing existing visual effects.

Current optimizations preserve the connection/authorization checks and all existing readback semantics. ADB process transport and BLE handshake remain separate potential bottlenecks; neither has been changed in this pass.

## Windows native sampler

On an interactive Windows desktop, close existing app instances and run `pwsh -File desktop/scripts/measure-native.ps1 -Exe <path-to-standalone.exe> -SampleSeconds 60 -Output native-performance.json`. Use the same standalone binary and environment for repeated comparisons. The script launches a fresh process with a temporary WebView2 profile, records time to a visible window (not UI-ready), samples process-tree private bytes and summed working sets including observed WebView2 descendants, hides/restores the window, and records CPU time delta normalized by logical processor count. Memory figures are endpoint samples, not peaks; summed working sets may double-count shared pages. CPU is a lower bound if the process set changes. Process discovery is based on parent PID; shared or reparented processes can be missed. The report labels incomplete runs and never treats them as passing targets. The CI runner uses 15-second samples and the optional measurement cannot fail a successful build. The script does not run hardware commands or terminate unrelated processes. It is not a benchmark of GPU frame time, installation, or actual tray menu event handling.

Windows ADB now waits on the child process handle, with up to 50 ms slices for output checks; process exit wakes the wait immediately. Non-Windows retains its 10 ms polling. The final read cap remains unchanged; temporary-file size checks are sampled, so transient disk output can exceed the cap between checks. No console window is created for ADB commands. The hidden document disables blur and transitions until visible again; WebView2 is not forcibly suspended. The Windows API behavior is documented at https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-waitforsingleobject and WebView2 profile overrides at https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/webview2-idl.

## Adaptive WebView2 memory target

The Windows host uses ICoreWebView2_19.MemoryUsageTargetLevel (Microsoft WebView2 Win32 API, introduced in 1.0.1823.32). Set LOW only for a hidden or minimized main window and NORMAL on restore; query native HWND visibility at execution on the WebView thread. Tray commands, native focus events and document visibility changes request reconciliation. Read back the target, skip identical assignments, and leave unsupported runtimes functional. No suspension, forced working-set trimming, or polling. The COM dependency matches the verified Tauri 2.13.1 / webview2-com 0.39.1 build; Tauri's minor version is constrained because its native platform handle type may change.

CI runs the same EXE twice on each architecture, normal target and adaptive target, with fresh isolated profiles. The optional benchmark records the actual target readback in each phase; if a phase is not verified, the report is incomplete and cannot establish a memory improvement. The normal target is a benchmark-only environment override. No trace in normal use. Microsoft documents LOW as best effort, potentially paging memory to disk, not a private-memory cap. Measure both memory and recovery latency before judging results. https://learn.microsoft.com/en-us/microsoft-edge/webview2/reference/win32/icorewebview2_19
