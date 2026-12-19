import assert from 'node:assert/strict'
import test from 'node:test'
import { acceptsAgentSelectionStatus as accepts, parseAgentSelectionStatus as parse } from '../src/agentSelectionStatus.ts'

const row = { id: 0, host: '192.0.2.1', port: 9876 }
const disconnected = { revision: 1, generation: 1, providerConfigured: true, selectedId: null, phase: 'disconnected', candidates: [row] }
const pending = { ...disconnected, generation: 2, selectedId: 0, phase: 'pending' }
const verified = { ...pending, phase: 'provider_verified' }
const cancelled = { ...disconnected, generation: 3 }

test('recognizes native default and exact fixture status; copies reply rows', () => {
  const absent = { ...disconnected, revision: 0, generation: 0, providerConfigured: false, candidates: [] }
  assert.deepEqual(parse(absent), absent)
  const copy = parse(verified)
  assert.deepEqual(copy, verified)
  assert.notEqual(copy.candidates[0], row)
  assert.ok(accepts('status', null, parse(absent)))
  assert.equal(accepts('select', null, parse(pending), 0), false)
})

test('drops malformed, contradictory or unaddressable status before it reaches the page', () => {
  for (const fixture of [null, [], { ...verified, revision: -1 }, { ...verified, generation: Number.MAX_SAFE_INTEGER + 1 },
    { ...verified, candidates: { 0: row } }, { ...verified, candidates: [row, row] },
    { ...verified, candidates: [{ ...row, host: '' }] }, { ...verified, candidates: [{ ...row, port: 65536 }] },
    { ...verified, selectedId: 1 }, { ...verified, providerConfigured: false }, { ...verified, selectedId: null },
    { ...verified, phase: 'disconnected' }, { ...verified, phase: 'connected' }]) {
    assert.equal(parse(fixture), null)
  }
})

test('select and cancel can only echo the exact selection and next generation', () => {
  assert.ok(accepts('select', disconnected, pending, 0))
  assert.ok(accepts('cancel', pending, cancelled))
  assert.equal(accepts('select', disconnected, pending, 1), false)
  assert.equal(accepts('select', disconnected, verified, 0), false)
  assert.equal(accepts('select', disconnected, { ...pending, generation: 5 }, 0), false)
  assert.equal(accepts('cancel', pending, { ...cancelled, revision: 2 }), false)
})

test('status accepts completion on the exact pending generation, not rewind or target substitution', () => {
  assert.ok(accepts('status', pending, verified))
  assert.ok(accepts('status', pending, { ...pending, phase: 'failed' }))
  assert.ok(accepts('status', verified, cancelled))
  assert.equal(accepts('status', verified, pending), false)
  assert.equal(accepts('status', cancelled, verified), false)
  assert.equal(accepts('status', pending, { ...verified, revision: 2 }), false)
  assert.equal(accepts('status', pending, { ...verified, candidates: [{ ...row, port: 1234 }] }), false)
})
