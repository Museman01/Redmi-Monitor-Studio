import assert from 'node:assert/strict'
import test from 'node:test'
import { civilResolution, createCivilRulePreview } from '../src/civilRulePreview.ts'

const resolved = { date: '2026-12-19', time: '20:10', offset: '+08:00', resolution: 'resolved' }
function fake(overrides = {}) {
  let revision = 4, generation = 0, sequence = 0, phase = 'baseline'
  const calls = []
  const request = async payload => {
    calls.push(payload)
    if (overrides[payload.kind]) return overrides[payload.kind](payload)
    if (payload.kind === 'rebaseline') { generation = payload.generation; sequence = 0; phase = 'baseline' }
    const status = payload.kind === 'rebaseline' ? 'rebaselined'
      : payload.kind === 'observe' ? phase : payload.kind === 'status' ? undefined : 'preview'
    if (payload.kind === 'observe') { sequence = payload.sequence; phase = 'current' }
    return { revision, generation, sequence, status, target: payload.target, executed: false, matchingRuleIds: ['evening'], minute: 1210 }
  }
  return { request, calls, edit() { ++revision } }
}

test('explicit baseline, simulated resume, IDs only and same-minute edit refresh', async () => {
  const api = fake()
  const ctx = { revision: 4, target: 'virtual-2025' }
  const ui = createCivilRulePreview(api.request, () => ctx)
  assert.match((await ui.run('tick', resolved)).message, /先设定/)
  assert.match((await ui.run('baseline', resolved)).message, /已设定/)
  assert.equal(api.calls.find(call => call.kind === 'observe').event, 'tick')
  assert.deepEqual((await ui.run('resume', resolved)).ids, ['evening'])
  ++ctx.revision
  api.edit()
  assert.deepEqual((await ui.run('refresh', resolved)).ids, ['evening'])
  assert.equal(api.calls.at(-2).target, 'virtual-2025')
  assert.equal(api.calls.filter(call => call.kind === 'observe').length, 2)
  assert.ok(api.calls.every(call => ['status', 'rebaseline', 'observe', 'inspect', 'refresh'].includes(call.kind)))
})

test('rejects altered target and stale revision, and discards midflight target/edit changes', async () => {
  const ctx = { revision: 4, target: 'virtual-2025' }
  let finish, received
  const reached = new Promise(resolve => { received = resolve })
  const api = fake({ inspect: () => { received(); return new Promise(resolve => { finish = resolve }) } })
  const ui = createCivilRulePreview(api.request, () => ctx)
  await ui.run('baseline', resolved)
  const pending = ui.run('resume', resolved)
  await reached
  ctx.target = 'virtual-2026'
  ++ctx.revision
  finish({ status: 'preview', target: 'virtual-2025', revision: 4, generation: 1, sequence: 2 })
  assert.equal(await pending, null)

  ctx.revision = 4
  const wrong = fake({ inspect: payload => ({ ...payload, status: 'preview', target: 'virtual-2025', executed: false, matchingRuleIds: ['wrong'], minute: 1210 }) })
  const ui2 = createCivilRulePreview(wrong.request, () => ctx)
  await ui2.run('baseline', resolved)
  assert.equal((await ui2.run('resume', resolved)).ids, undefined)
  ++ctx.revision
  assert.match((await ui2.run('resume', resolved)).message, /已变更/)
})

test('request supersession and changed final server stamp cannot display old output', async () => {
  let finish
  const api = fake({ status: () => new Promise(resolve => { finish = resolve }) })
  const ui = createCivilRulePreview(api.request, () => ({ revision: 4, target: 'virtual-2025' }))
  const first = ui.run('tick', resolved)
  const second = ui.run('tick', { ...resolved, time: '' })
  assert.match((await second).message, /有效日期/)
  finish({ revision: 4, sequence: 0, generation: 0 })
  assert.equal(await first, null)

  let count = 0
  const shifted = fake({ status() {
    ++count
    return { revision: count === 3 ? 5 : 4, sequence: count === 1 ? 0 : count === 2 ? 1 : 2, generation: count === 1 ? 0 : 1 }
  } })
  const ui2 = createCivilRulePreview(shifted.request, () => ({ revision: 4, target: 'virtual-2025' }))
  await ui2.run('baseline', resolved)
  assert.match((await ui2.run('resume', resolved)).message, /已变更/)
})

test('validates civil fields without a clock and localizes gap, fold and backward UTC', async () => {
  assert.equal(civilResolution({ ...resolved, date: '2100-02-29' }), null)
  assert.equal(civilResolution({ ...resolved, offset: '-03:30' }).utc_offset_minutes, -210)
  for (const [input, err, expected] of [
    [{ ...resolved, resolution: 'nonexistent' }, 'Unresolved', /不存在/],
    [{ ...resolved, resolution: 'unresolved_fold' }, 'Unresolved', /偏移/],
    [resolved, 'EarlierInstant', /重新设定基线/],
  ]) {
    const ui = createCivilRulePreview(async payload => {
      if (payload.kind === 'status') return { revision: 0, generation: 1, sequence: 9 }
      throw Error(err)
    }, () => ({ revision: 0, target: 'virtual-2025' }))
    assert.match((await ui.run('tick', input)).message, expected)
  }
})

test('invalidates delayed final IPC at mutation start, including unchanged revision after failed edit', async () => {
  for (const failedEdit of [false, true]) {
    const ctx = { revision: 4, target: 'virtual-2025', epoch: 1, mutating: false }
    let count = 0, finish, reached
    const finalPending = new Promise(resolve => { reached = resolve })
    const ui = createCivilRulePreview(async payload => {
      const stamp = { revision: 4, generation: 1, sequence: payload.sequence ?? 9 }
      if (payload.kind === 'observe') return { ...stamp, status: 'current' }
      if (payload.kind === 'inspect') return {
        ...stamp, status: 'preview', target: payload.target, executed: false, minute: 1210, matchingRuleIds: ['old']
      }
      if (++count === 1) return stamp
      reached()
      return new Promise(resolve => { finish = resolve })
    }, () => ctx)
    const pending = ui.run('tick', resolved)
    await finalPending
    ++ctx.epoch
    ctx.mutating = true
    assert.equal(await ui.run('refresh', resolved), null)
    if (failedEdit) ctx.mutating = false
    finish({ revision: 4, generation: 1, sequence: 10 })
    assert.equal(await pending, null)
  }
})

test('native authorizes an exact remount duplicate but another fold offset has no preview', async () => {
  for (const retained of [true, false]) {
    const calls = []
    const ui = createCivilRulePreview(async payload => {
      calls.push(payload.kind)
      if (payload.kind === 'status') return { revision: 4, generation: 3, sequence: calls.length === 1 ? 7 : 8 }
      if (payload.kind === 'observe') return { revision: 4, generation: 3, sequence: 8, status: 'duplicate' }
      if (!retained) throw Error('No current civil-time preview')
      return { revision: 4, generation: 3, sequence: 8, status: 'preview', target: payload.target,
        executed: false, minute: 1210, matchingRuleIds: ['known'] }
    }, () => ({ revision: 4, target: 'virtual-2025', epoch: 0, mutating: false }))
    const result = await ui.run('tick', { ...resolved, offset: retained ? '+08:00' : '+07:00' })
    assert.deepEqual(calls, retained ? ['status', 'observe', 'inspect', 'status'] : ['status', 'observe', 'inspect'])
    if (retained) assert.deepEqual(result.ids, ['known'])
    else {
      assert.equal(result.ids, undefined)
      assert.match(result.message, /重复时刻没有/)
      assert.doesNotMatch(result.message, /刷新/)
    }
  }
})

test('a discarded reset leaves native sequence zero; only baseline may supply the initial sample', async () => {
  const calls = []
  const ui = createCivilRulePreview(async payload => {
    calls.push(payload.kind)
    if (payload.kind === 'status') return { revision: 4, generation: 9, sequence: 0 }
    if (payload.kind === 'rebaseline') return { revision: 4, generation: 10, sequence: 0, status: 'rebaselined' }
    return { revision: 4, generation: 10, sequence: 1, status: 'current' }
  }, () => ({ revision: 4, target: 'virtual-2025', epoch: 0, mutating: false }))
  assert.match((await ui.run('tick', resolved)).message, /先设定基线|先设定时间基线/)
  assert.match((await ui.run('resume', resolved)).message, /先设定基线|先设定时间基线/)
  assert.deepEqual(calls, ['status', 'status'])
  const result = await ui.run('baseline', resolved)
  assert.equal(result.ids, undefined)
  assert.doesNotMatch(result.message, /已设定基线/)
  assert.deepEqual(calls, ['status', 'status', 'status', 'rebaseline', 'observe'])
})
