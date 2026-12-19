import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'

test('native offline smoke uses only a private renderer acknowledgement command', async () => {
  const native = await readFile(new URL('../src-tauri/src/offline_startup.rs', import.meta.url), 'utf8')
  const main = await readFile(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8')
  assert.match(main, /if let Some\(mode\) = offline_startup::command_line\(\) \{\s*offline_startup::run\(mode\);\s*return;/)
  assert.match(native, /generate_handler!\[offline_preview_ready\]/)
  assert.match(native, /config_mut\(\)\.app\.windows\.clear\(\)/)
  assert.match(native, /incognito\(true\)/)
  assert.doesNotMatch(native, /\.plugin\(|LiveDevice|observe|discover_adb|scan_ble|change_windows_hdr/)
})
