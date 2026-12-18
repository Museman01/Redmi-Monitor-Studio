import { inControlRange } from './control'
import type { BleObservation, NumericControl, NumericChange } from './control'

export const livePresetKey = 'redmi-monitor-studio.live-ble-presets.v1'
export const numericFields: readonly NumericControl[] = ['backlight', 'volume']
export type LivePreset = { name: string; values: Partial<Record<NumericControl,number>> }

export function readLivePresets(raw: string | null): LivePreset[] {
  if (raw === null) return []
  if (raw.length > 8192) throw new Error('真机预设文件过大。')
  const parsed: unknown = JSON.parse(raw)
  if (!Array.isArray(parsed) || parsed.length > 20) throw new Error('真机预设格式无效。')
  const seen = new Set<string>()
  return parsed.map((record: LivePreset) => {
    if (!record || typeof record !== 'object' || Object.keys(record).some(k=>k!=='name'&&k!=='values'))
      throw new Error('真机预设格式无效。')
    const name = livePresetName(record.name)
    if (seen.has(name)) throw new Error('真机预设名称重复。')
    seen.add(name)
    if (!record.values || typeof record.values !== 'object' || Array.isArray(record.values))
      throw new Error('真机预设参数无效。')
    const entries = Object.entries(record.values)
    if (!entries.length || entries.some(([kind,value])=>
      (kind!=='backlight'&&kind!=='volume') || !Number.isInteger(value) || value<(kind==='backlight'?1:0) || value>100))
      throw new Error('真机预设参数超出范围。')
    return {name, values:Object.fromEntries(entries)}
  })
}

function livePresetName(input: unknown): string {
  if(typeof input!=='string' || !input.trim() || input.trim().length>24 || /[\x00-\x1f\x7f]/.test(input))
    throw new Error('请输入 1–24 个字符的预设名称。')
  return input.trim()
}

export function captureLivePreset(input: string, observed: BleObservation): LivePreset {
  const values: LivePreset['values'] = {}
  for(const kind of numericFields) {
    const value = observed[kind] ?? undefined
    if(inControlRange(value,observed.capabilities[kind])) values[kind] = value
  }
  if (!Object.keys(values).length) throw new Error('设备没有可保存的背光或音量。')
  return {name:livePresetName(input),values}
}

export function planLivePreset(preset: LivePreset, observed: BleObservation): NumericChange[] {
  const changes: NumericChange[] = []
  for(const kind of numericFields) {
    const value = preset.values[kind]
    if(value===undefined)continue
    const expected = observed[kind] ?? undefined
    const range = observed.capabilities[kind]
    if(!inControlRange(value,range)||!inControlRange(expected,range))
      throw new Error((kind==='backlight'?'背光':'音量')+'不受当前设备支持，未加载任何参数。')
    if(value!==expected)changes.push({kind,expected,value})
  }
  return changes
}
