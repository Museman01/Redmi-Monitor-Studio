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

Switch off demo mode to query a user-supplied display IP over ADB. Only the Rust read-only diagnostic command is exposed by IPC. The actual device writes, BLE GATT, preset scheduling, microphone and 4K UI are not wired into the frontend yet.

    npm run tauri build -- --no-bundle

UI language: simplified Chinese. Theme: system/light/dark. Desktop tray, shortcuts, localization and installer packaging are subsequent integrations.
