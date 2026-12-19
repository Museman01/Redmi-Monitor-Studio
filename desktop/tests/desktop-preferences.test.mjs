import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { loadDesktopPreferences, preferenceError, saveDesktopPreferences } from '../src/desktopPreferences.ts'

const draft = {
  appearance: 'dark',
  closeBehavior: 'quitApp',
  restoreOnConnect: false,
  autostartDesired: null,
}

test('explicit load/save uses only the closed bridge and preserves unset intent', async () => {
  const calls = []
  const invoke = async (...args) => {
    calls.push(args)
    if (args[0] === 'load_desktop_preferences') return { token: '1', revision: null, status: 'missing', draft }
    return { token: '2', revision: '1', status: 'present', draft: args[1].draft }
  }
  const loaded = await loadDesktopPreferences(invoke)
  assert.equal(loaded.draft.autostartDesired, null)
  const saved = await saveDesktopPreferences(invoke, loaded.token, { ...draft, autostartDesired: false, path: 'not sent' })
  assert.equal(saved.draft.autostartDesired, false)
  assert.deepEqual(calls, [
    ['load_desktop_preferences'],
    ['save_desktop_preferences', { token: '1', draft: { ...draft, autostartDesired: false } }],
  ])
})

test('invalid token or unsuccessful/mismatched response does not invoke a fallback', async () => {
  let calls = 0
  const invoke = async () => { calls++; throw 'changed' }
  await assert.rejects(saveDesktopPreferences(invoke, '01', draft), /reload-required/)
  assert.equal(calls, 0)
  await assert.rejects(saveDesktopPreferences(invoke, '1', draft), reason => reason === 'changed')
  assert.equal(calls, 1)
  assert.match(preferenceError('changed'), /重新读取/)
  assert.match(preferenceError('busy'), /另一个应用实例/)
  await assert.rejects(loadDesktopPreferences(async () => ({ token: '1', revision: '1', status: 'missing', draft })), /invalid-response/)
  await assert.rejects(loadDesktopPreferences(async () => ({ token: '1', revision: '1', status: 'present', draft: { ...draft, autostartDesired: 'false' } })), /invalid-response/)
  await assert.rejects(saveDesktopPreferences(async () => ({ token: '1', revision: '1', status: 'present', draft }), '1', draft), /invalid-response/)
})

test('normal Settings entry is lazy and explicit, with no startup or live-setting hook', async () => {
  const app = await readFile(new URL('../src/App.svelte', import.meta.url), 'utf8')
  const panel = await readFile(new URL('../src/DesktopPreferences.svelte', import.meta.url), 'utf8')
  const main = await readFile(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8')
  assert.match(app, /import\('\.\/DesktopPreferences.svelte'\)/)
  assert.match(panel, /onclick=\{readArchive\}/)
  assert.match(panel, /onclick=\{saveArchive\}/)
  assert.doesNotMatch(panel, /onMount|\$effect|from '\.\/device'|from '\.\/preferences'|localStorage/)
  assert.match(main, /async fn load_desktop_preferences\([\s\S]+?window\.label\(\) != "main"[\s\S]+?app_config_dir\(\)/)
  assert.match(main, /async fn save_desktop_preferences\([\s\S]+?window\.label\(\) != "main"[\s\S]+?app_config_dir\(\)/)
  assert.match(main, /\.manage\(desktop_preferences::Managed::default\(\)\)/)
  assert.match(main, /generate_handler!\[[^\]]*load_desktop_preferences, save_desktop_preferences/)
  assert.doesNotMatch(main, /\.setup\(\|app\|[\s\S]+?\.invoke_handler\(tauri::generate_handler!\[[^\]]*(?:load_desktop_preferences|save_desktop_preferences)\(/)
})
