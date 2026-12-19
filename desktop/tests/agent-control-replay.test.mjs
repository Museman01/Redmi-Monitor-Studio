import assert from 'node:assert/strict'
import test from 'node:test'
import { decodeReplay } from '../src/agentControlReplay.ts'

test('desktop renders only a distinct readback for the requested fixture control', () => {
  const target = {kind: 'volume', value: 22}
  const baseline = {kind: 'volume', value: 15}
  const outcome = {status: 'confirmed', observed: target}
  const report = { target, baseline, outcome, readback: { volume: 22, muted: false } }
  assert.equal(decodeReplay(report, target), '独立回读已确认：22')
  assert.equal(decodeReplay({...report, readback: null}, target), null)
  assert.equal(decodeReplay({...report, readback: { ...report.readback, muted: true }}, target), null)
  assert.equal(decodeReplay({...report, target: baseline}, target), null)
  assert.equal(decodeReplay({
    ...report, outcome: {status: 'mismatch', observed: baseline}, readback: { volume: 15, muted: true }
  }, target), '独立回读不匹配：15')
  assert.match(decodeReplay({...report, outcome: {status: 'unknown'}, readback: null}, target), /无法确认/)
  assert.equal(decodeReplay({...report, outcome: {status: 'unknown'}}, target), null)
})

test('input result distinguishes a current HDMI port from Android desktop', () => {
  const target = {kind: 'input', value: 'hdmi2'}
  const baseline = {kind: 'input', value: 'dp'}
  assert.equal(decodeReplay({
    target, baseline, outcome: {status: 'confirmed', observed: target}, readback: {activeInput: 'hdmi2'}
  }, target), '独立回读已确认：HDMI 2')
  assert.equal(decodeReplay({
    target, baseline, outcome: {status: 'mismatch', observed: {kind: 'input', value: 'desktop'}}, readback: {activeInput: 'desktop'}
  }, target), '独立回读不匹配：安卓桌面')
})
