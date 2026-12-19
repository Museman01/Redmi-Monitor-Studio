import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'

test('Agent read-only window installs a standalone power observer that retires sessions', async () => {
  const startup = await readFile(new URL('../src-tauri/src/agent_read_only_startup.rs', import.meta.url), 'utf8')
  const lifecycle = await readFile(new URL('../src-tauri/src/lifecycle.rs', import.meta.url), 'utf8')
  assert.match(lifecycle, /pub fn is_power_transition\(wparam: usize\) -> bool/)
  assert.match(lifecycle, /WM_POWERBROADCAST/)
  assert.match(lifecycle, /pub fn install_power_observer/)
  assert.match(startup, /crate::lifecycle::install_power_observer/)
  assert.match(startup, /power_owner\.cancel\(status\.revision, status\.generation\)/)
  assert.match(startup, /power_worker\.notify_retire\(\)/)
})
