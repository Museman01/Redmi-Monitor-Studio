import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'

test('legacy device and write IPC commands enforce the main window label guard', async () => {
  const main = await readFile(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8')
  for (const name of [
    'diagnose', 'inspect_lan_remote', 'step_lan_volume', 'target_lan_volume',
    'discover_adb', 'close_session', 'authorize_source', 'vendor_probe',
    'picture_evidence', 'switch_source', 'windows_displays', 'change_windows_hdr',
    'scan_ble', 'probe_ble', 'apply_ble',
  ]) {
    const pattern = new RegExp(`async fn ${name}\\(window: tauri::WebviewWindow[\\s\\S]+?if window\\.label\\(\\) != "main"`)
    assert.match(main, pattern, `expected main-window label guard on ${name}`)
  }
})

test('Windows HDR bindings and TimeObserver validate lifecycle power epochs', async () => {
  const display = await readFile(new URL('../src-tauri/src/display_query.rs', import.meta.url), 'utf8')
  const timer = await readFile(new URL('../src-tauri/src/time_observer.rs', import.meta.url), 'utf8')
  assert.match(display, /fn binding_key\(adapter: LUID, id: u32, path: &str, epoch: u64\)/)
  assert.match(display, /crate::lifecycle::epoch\(\)/)
  assert.match(display, /crate::lifecycle::unchanged\(epoch\)/)
  assert.match(timer, /crate::lifecycle::epoch\(\)/)
  assert.match(timer, /crate::lifecycle::unchanged\(epoch\)/)
  assert.match(timer, /clear_host_event\(\)/)
})
