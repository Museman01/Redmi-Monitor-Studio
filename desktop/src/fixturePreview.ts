export const scenarios = ['normal', 'partial', 'disconnected'] as const
export type Scenario = typeof scenarios[number]

type Reading<T> = {
  status: 'observed' | 'hint' | 'read-failed' | 'source-unconfirmed' | 'unsupported' | 'unknown'
  value: T | null
}

export type FixtureFrame = {
  revision: number
  page: string | null
  tray: { status: 'connected'; backlight: number | null; volumePercent: number | null; matchesMain: boolean }
    | { status: 'connection-prompt'; action: string }
  retiredResult: 'obsolete' | null
  current: null | {
    backlight: Reading<number>
    volumeNative: Reading<number>
    volumeMax: Reading<number>
    muted: Reading<boolean>
    hdr: Reading<boolean>
    source: Reading<string>
    pictureMode: { status: string; mode: number | null }
    audioStatus: string
    gameMode: boolean | null
    crosshairGate: string
  }
}

export type FixtureReport = { fixtureOnly: true; scenario: Scenario; frames: FixtureFrame[] }
type InvokeFixture = (command: 'preview_fixture_session', args: { scenario: Scenario }) => Promise<FixtureReport>

export async function replayFixture(invoke: InvokeFixture, name: Scenario): Promise<FixtureReport> {
  if (!scenarios.includes(name)) throw new Error('不支持的虚构场景')
  const result = await invoke('preview_fixture_session', { scenario: name })
  if (result.fixtureOnly !== true || result.scenario !== name) throw new Error('虚构场景结果不一致')
  return result
}

const statuses: Record<Reading<unknown>['status'], string> = {
  observed: '观测',
  hint: '仅提示',
  'read-failed': '读取失败',
  'source-unconfirmed': '信号源未确认',
  unsupported: '不支持',
  unknown: '未知',
}

export function formatReading(reading: Reading<string | number | boolean>): string {
  const status = statuses[reading.status]
  return reading.value === null ? status : `${String(reading.value)}（${status}）`
}

export function formatSwitchReading(reading: Reading<boolean>): string {
  const status = statuses[reading.status]
  return reading.value === null ? status : `${reading.value ? '开' : '关'}（${status}）`
}

export const brightnessScenarios = ['ack-only', 'matching-readback', 'mismatched-readback'] as const
export type BrightnessScenario = typeof brightnessScenarios[number]

const brightnessStatuses = ['awaiting-readback', 'confirmed', 'mismatched'] as const
type BrightnessStatus = typeof brightnessStatuses[number]
export type BrightnessReport = {
  fixtureOnly: true
  scenario: BrightnessScenario
  baseline: number
  requested: number
  afterAck: number | null
  current: number | null
  status: BrightnessStatus
}
type InvokeBrightness = (
  command: 'preview_fixture_brightness',
  args: { scenario: BrightnessScenario },
) => Promise<BrightnessReport>

export async function simulateBrightness(
  invoke: InvokeBrightness, name: BrightnessScenario,
): Promise<BrightnessReport> {
  if (!brightnessScenarios.includes(name)) throw new Error('不支持的虚构背光场景')
  const result = await invoke('preview_fixture_brightness', { scenario: name })
  if (result?.fixtureOnly !== true || result.scenario !== name || !brightnessStatuses.includes(result.status)) {
    throw new Error('虚构背光结果不一致')
  }
  return result
}
