import assert from 'node:assert/strict'
import test from 'node:test'
import { decodeSoundEffects } from '../src/agentSoundEffects.ts'

test('audio observations preserve open decimal IDs and unknown signal values', () => {
  const mode = '900719925474099313359'
  const raw = {status:'observed', mode_id:mode, output_id:'-1', dap:[0,null,10],eq:[-10,0,2,10,null]}
  assert.deepEqual(decodeSoundEffects(raw), {
    status:'observed', modeId:mode, outputId:'-1', dap:[0,null,10],eq:[-10,0,2,10,null],
  })
  for (const bad of [
    {...raw, mode_id:Number(mode)}, {...raw, output_id:'1e2'},
    {...raw, dap:[11,0,1]}, {...raw, eq:[0,0,0,0,1.1]}, {...raw, eq:Array(5)},
  ]) assert.equal(decodeSoundEffects(bad), null)
  assert.deepEqual(decodeSoundEffects({status:'unsupported'}), {status:'unsupported'})
})
