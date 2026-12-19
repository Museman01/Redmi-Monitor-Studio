import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { formatReading, replayFixture, scenarios } from '../src/fixturePreview.ts'

test('all choices invoke only the closed mock fixture command', async () => {
  const calls = []
  for (const scenario of scenarios) {
    const report = { fixtureOnly: true, scenario, frames: [] }
    const result = await replayFixture(async (command, args) => {
      calls.push([command, args])
      return report
    }, scenario)
    assert.equal(result, report)
  }
  assert.deepEqual(calls, [
    ['preview_fixture_session', { scenario: 'normal' }],
    ['preview_fixture_session', { scenario: 'partial' }],
    ['preview_fixture_session', { scenario: 'disconnected' }],
  ])
})

test('bad fixture selections and bridge failures never dispatch a fallback', async () => {
  let calls = 0
  const invoke = async () => { calls++; throw new Error('bridge unavailable') }
  for (const name of ['input.json', '192.0.2.1', 'normal ', '--adb', 'NORMAL']) {
    await assert.rejects(replayFixture(invoke, name), /不支持/)
  }
  assert.equal(calls, 0)
  await assert.rejects(replayFixture(invoke, 'normal'), /bridge unavailable/)
  assert.equal(calls, 1)
  await assert.rejects(replayFixture(async () => ({ fixtureOnly: false, scenario: 'normal' }), 'normal'), /不一致/)
  await assert.rejects(replayFixture(async () => ({ fixtureOnly: true, scenario: 'partial' }), 'normal'), /不一致/)
})

test('hints and absent observations remain distinct from false and zero', () => {
  assert.equal(formatReading({ status: 'hint', value: 42 }), '42（仅提示）')
  assert.equal(formatReading({ status: 'observed', value: false }), 'false（观测）')
  assert.equal(formatReading({ status: 'observed', value: 0 }), '0（观测）')
  assert.equal(formatReading({ status: 'read-failed', value: null }), '读取失败')
  assert.equal(formatReading({ status: 'source-unconfirmed', value: null }), '信号源未确认')
})

test('the fixture navigation selects its own lazy branch, not the native monitor lab', async () => {
  const app = await readFile(new URL('../src/App.svelte', import.meta.url), 'utf8')
  const component = await readFile(new URL('../src/FixturePreview.svelte', import.meta.url), 'utf8')
  const native = await readFile(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8')
  assert.match(app, /let page = \$state<Page>\('overview'\)/)
  const branch = app.match(/\{#if page === 'fixture'\}([\s\S]+?)\{:else if !demo && page !== 'settings'\}/)
  assert.ok(branch)
  assert.match(branch[1], /import\('\.\/FixturePreview.svelte'\)/)
  assert.doesNotMatch(branch[1], /OfflineLab|DisplayStatus/)
  assert.match(component, /if \(!native \|\| busy\) return/)
  assert.match(component, /onclick=\{replay\}/)
  assert.doesNotMatch(component, /onMount|\$effect|from '\.\/device'|from '\.\/lab'/)
  assert.match(native, /fn preview_fixture_session\(scenario: String\) -> Result<Value, String> \{\s+fixture_preview::replay\(&scenario\)\s+\}/)
  assert.match(native, /generate_handler!\[[^\]]*\bpreview_fixture_session\b/)
})
