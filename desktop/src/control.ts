import { invoke } from '@tauri-apps/api/core'
import { native, sourceIds } from './device'
import type { Input, LiveConnection } from './device'

export type NumericControl = 'backlight' | 'volume'
export type ControlRange = { min: number; max: number; step: number; unit: 'percent' }
export type BleObservation = {
  source: number | null
  volume: number | null
  backlight: number | null
  muted: boolean | null
  capabilities: Record<NumericControl, ControlRange | null> & {mute?: boolean;sourceTargets?: number[]}
  evidence?: Partial<Record<BleChange['kind'], 'firmware_saved' | 'android_audio' | null>>
  receipt: string
  receiptTtlSeconds: number
}
export type NumericChange = { kind: NumericControl; expected: number; value: number }
export type BleChange = NumericChange | {kind:'mute';expected:boolean;value:boolean} | {kind:'source';expected:number;value:number}
const bleSourceTargets = [sourceIds.DP,sourceIds['HDMI 1'],sourceIds['HDMI 2']] as readonly number[]
export function availableBleSources(observation:BleObservation): number[] {
  if (observation.source===null || !Object.values(sourceIds).some(id=>id===observation.source)) return []
  return bleSourceTargets.filter(id=>observation.capabilities.sourceTargets?.includes(id))
}

export function inControlRange(value: number | undefined, range: ControlRange | null): value is number {
  return range !== null && value !== undefined && Number.isInteger(value) &&
    value >= range.min && value <= range.max && range.step > 0 && (value - range.min) % range.step === 0
}

export function canControlSource(connection: LiveConnection | null, source: Input): connection is LiveConnection {
  return Boolean(connection?.bound && connection.canSwitch &&
    connection.capabilities.sourceControl.status === 'available' &&
    connection.capabilities.sourceControl.inputs.includes(source))
}

type AdbWrite = { transport: 'adb'; connection: LiveConnection; source: Input; authorized: boolean }
type BleWrite = {
  transport: 'ble'
  address: string
  token: string
  observation: BleObservation
  changes: readonly BleChange[]
  confirmed: boolean
}

export function applyControl(request: AdbWrite): Promise<number>
export function applyControl(request: BleWrite): Promise<BleObservation>
export async function applyControl(request: AdbWrite | BleWrite): Promise<number | BleObservation> {
  if (!native) throw new Error('设备控制需要桌面程序。')
  switch (request.transport) {
    case 'adb': {
      const { connection, source, authorized } = request
      if (!authorized || !canControlSource(connection, source)) throw new Error('该信号源不可用。')
      return invoke<number>('switch_source', { sessionId: connection.session, source: sourceIds[source] })
    }
    case 'ble': {
      const { address, token, observation, changes, confirmed } = request
      const seen = new Set<BleChange['kind']>()
      if (!confirmed || !address || !token || !observation.receipt || changes.length < 1 || changes.length > 2) {
        throw new Error('请重新读取设备并确认写入。')
      }
      for (const { kind, expected, value } of changes) {
        const valid = kind === 'mute'
          ? changes.length === 1 && observation.capabilities.mute === true &&
            typeof expected === 'boolean' && typeof value === 'boolean' && observation.muted === expected
          : kind === 'source'
            ? changes.length === 1 && observation.source === expected && availableBleSources(observation).includes(value)
            : observation[kind] === expected && inControlRange(value, observation.capabilities[kind])
        if (seen.has(kind) || !valid || expected === value) {
          throw new Error('设置与设备读到的状态不符，请重新读取。')
        }
        seen.add(kind)
      }
      // Pass bound evidence to the native handler. Its fresh readback and receipt
      // checks still apply. Never retry a write through a different transport.
      return invoke<BleObservation>('apply_ble', { address, token, changes, receipt: observation.receipt, confirmed })
    }
    default: throw new Error('该控制方式不可用。')
  }
}
