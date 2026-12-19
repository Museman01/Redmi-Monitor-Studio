import assert from 'node:assert/strict'
import test from 'node:test'
import { readFile } from 'node:fs/promises'
import { simulateVolume, volumeScenarios } from '../src/volumeFixture.ts'

const values = { fixtureOnly: true, baseline: 26, requested: 48, afterAck: 26 }
test('only the closed volume fixture IPC is invoked for every expected outcome', async () => {
  const cases = [['ack-only', 'awaiting-readback', 26], ['matching-readback', 'confirmed', 48],
    ['mismatched-readback', 'mismatched', 39], ['wrong-readback-id', 'unverified', null]]
  assert.deepEqual(volumeScenarios, cases.map(([scenario]) => scenario))
  for (const [scenario, status, current] of cases) {
    const report = { ...values, scenario, status, current }
    const observed = await simulateVolume(async (command, args) => {
      assert.equal(command, 'preview_fixture_volume')
      assert.deepEqual(args, {scenario})
      return report
    }, scenario)
    assert.deepEqual(observed, report)
  }
})
test('cannot promote ACK echo, wrong scenario, phantom mismatch or unknown to observed', async () => {
  const ack = { ...values, scenario: 'ack-only', status: 'awaiting-readback', current: 26 }
  for (const raw of [null, { ...ack, afterAck: 48 }, { ...ack, fixtureOnly: false },
    { ...ack, current: 48 }, { ...ack, current: null }, { ...ack, status: 'confirmed' },
    { ...ack, scenario: 'matching-readback' }]) {
    await assert.rejects(simulateVolume(async () => raw, 'ack-only'), /不一致/)
  }
  let called = false
  await assert.rejects(simulateVolume(async () => { called = true }, 'volume.set'), /不支持/)
  assert.equal(called, false)
})
test('normal app routes this explicit drill to the read-only fixture module', async () => {
  const panel = await readFile(new URL('../src/FixturePreview.svelte', import.meta.url), 'utf8')
  const ui = await readFile(new URL('../src/VolumeFixture.svelte', import.meta.url), 'utf8')
  const desktop = await readFile(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8')
  assert.match(panel, /\{#if native\}<VolumeFixture \/>\{\/if\}/)
  assert.match(ui, /onclick=\{run\}/)
  assert.match(ui, /report\.current \?\? '未知'/)
  assert.match(desktop, /fn preview_fixture_volume\(scenario: String\) -> Result<Value, String> \{\s+fixture_preview::volume\(&scenario\)\s+\}/)
})
