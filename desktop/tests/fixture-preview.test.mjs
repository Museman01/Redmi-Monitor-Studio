import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import test from 'node:test'
import { brightnessScenarios, formatReading, formatSwitchReading, replayFixture, scenarios, simulateBrightness } from '../src/fixturePreview.ts'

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

test('brightness uses only the fixed mock fixture bridge and preserves independent readings', async () => {
  const calls = []
  const expected = [
    ['ack-only', 26, 'awaiting-readback'],
    ['matching-readback', 48, 'confirmed'],
    ['mismatched-readback', 39, 'mismatched'],
  ]
  assert.deepEqual(brightnessScenarios, expected.map(([scenario]) => scenario))
  for (const [scenario, current, status] of expected) {
    const report = { fixtureOnly: true, scenario, baseline: 26, requested: 48, afterAck: 26, current, status }
    const result = await simulateBrightness(async (command, args) => {
      calls.push([command, args])
      return report
    }, scenario)
    assert.equal(result, report)
  }
  assert.deepEqual(calls, expected.map(([scenario]) => ['preview_fixture_brightness', { scenario }]))
})

test('brightness rejects raw inputs, live/unmatched results, and bridge failures', async () => {
  let calls = 0
  const invoke = async () => { calls++; throw new Error('bridge unavailable') }
  for (const name of ['backlight.set', '48', 'ack-only ', 'fixture.json']) {
    await assert.rejects(simulateBrightness(invoke, name), /不支持/)
  }
  assert.equal(calls, 0)
  await assert.rejects(simulateBrightness(invoke, 'ack-only'), /bridge unavailable/)
  assert.equal(calls, 1)
  const valid = { fixtureOnly: true, scenario: 'ack-only', status: 'awaiting-readback' }
  for (const bad of [{ fixtureOnly: false }, { scenario: 'matching-readback' }, { status: 'live' }]) {
    await assert.rejects(simulateBrightness(async () => ({ ...valid, ...bad }), 'ack-only'), /不一致/)
  }
})

test('brightness drill is manually triggered and has no live-control handoff', async () => {
  const component = await readFile(new URL('../src/FixturePreview.svelte', import.meta.url), 'utf8')
  const native = await readFile(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8')
  assert.match(component, /if \(!native \|\| brightnessBusy\) return/)
  assert.match(component, /onclick=\{runBrightness\}/)
  assert.match(component, /brightnessReport\.requested/)
  assert.match(component, /brightnessReport\.current \?\? '未知'/)
  assert.match(native, /fn preview_fixture_brightness\(scenario: String\) -> Result<Value, String> \{\s+fixture_preview::brightness\(&scenario\)\s+\}/)
  assert.match(native, /generate_handler!\[[^\]]*\bpreview_fixture_brightness\b/)
})

test('renders independent simulated audio values without converting false or missing to each other', async () => {
  assert.equal(formatSwitchReading({ status: 'observed', value: false }), '关（观测）')
  assert.equal(formatSwitchReading({ status: 'observed', value: true }), '开（观测）')
  assert.equal(formatSwitchReading({ status: 'read-failed', value: null }), '读取失败')
  assert.equal(formatSwitchReading({ status: 'unsupported', value: null }), '不支持')
  const component = await readFile(new URL('../src/FixturePreview.svelte', import.meta.url), 'utf8')
  assert.match(component, /formatReading\(frame\.current\.volumeNative\)/)
  assert.match(component, /formatReading\(frame\.current\.volumeMax\)/)
  assert.match(component, /formatSwitchReading\(frame\.current\.muted\)/)
  assert.match(component, /frame\.current\.gameMode === null/)
})
