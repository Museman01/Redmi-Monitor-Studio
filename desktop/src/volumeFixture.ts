const expected = {
  'ack-only': 'awaiting-readback',
  'matching-readback': 'confirmed',
  'mismatched-readback': 'mismatched',
  'wrong-readback-id': 'unverified',
} as const
export const volumeScenarios = ['ack-only', 'matching-readback', 'mismatched-readback', 'wrong-readback-id'] as const
export type VolumeScenario = typeof volumeScenarios[number]
type Status = typeof expected[VolumeScenario]
export type VolumeReport = {
  fixtureOnly: true; scenario: VolumeScenario; status: Status
  baseline: number; requested: number; afterAck: number; current: number | null
}
type Invoke = (name: 'preview_fixture_volume', args: { scenario: VolumeScenario }) => Promise<unknown>

function reading(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= 100
}
export async function simulateVolume(invoke: Invoke, scenario: VolumeScenario): Promise<VolumeReport> {
  if (!volumeScenarios.includes(scenario)) throw Error('不支持的虚构音量场景')
  const raw = await invoke('preview_fixture_volume', { scenario })
  if (!raw || typeof raw !== 'object') throw Error('虚构音量结果不一致')
  const {fixtureOnly, scenario: echo, status, baseline, requested, afterAck, current} = raw as Record<string, unknown>
  if (fixtureOnly !== true || echo !== scenario || status !== expected[scenario]
    || !reading(baseline) || !reading(requested) || requested === baseline || afterAck !== baseline
    || (current !== null && !reading(current))
    || (status === 'awaiting-readback' && current !== baseline)
    || (status === 'confirmed' && current !== requested)
    || (status === 'mismatched' && (current === null || current === requested || current === baseline))
    || (status === 'unverified' && current !== null)) throw Error('虚构音量结果不一致')
  return {fixtureOnly, scenario, status: expected[scenario], baseline, requested, afterAck: baseline, current}
}
