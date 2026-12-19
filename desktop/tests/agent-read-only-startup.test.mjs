import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'

test('opt-in Agent runtime cannot expose device writes or fall back on invalid configuration', async () => {
  const custom = await readFile(new URL('../src-tauri/src/agent_read_only_startup.rs', import.meta.url), 'utf8')
  const app = await readFile(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8')
  const invoke = custom.match(/generate_handler!\[([\s\S]+?)\]/)
  assert.ok(invoke)
  assert.deepEqual([...invoke[1].matchAll(/crate::([a-z_]+)/g)].map(m => m[1]), [
    'agent_selection_status', 'select_agent_candidate', 'cancel_agent_selection',
    'connect_selected_agent', 'refresh_agent_dashboard', 'read_agent_picture',
  ])
  assert.match(app, /Intent::Invalid => return agent_read_only_startup::run\(None\)/)
  assert.doesNotMatch(custom,/\.plugin\(|\.discover\(|\.connect\(|\.write\(/)
})
