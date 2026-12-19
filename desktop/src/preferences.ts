import { initial, offlinePreview, previewInputs } from './device'
import type { Input } from './device'

export type Theme = 'system' | 'light' | 'dark'
export type Effects = 'glass' | 'lite'
export type DemoState = typeof initial
type Picture = Pick<DemoState, 'brightness' | 'hdr' | 'gamut' | 'dimming' | 'temperature' | 'vrr' | 'mode' | 'crosshair' | 'nightVision'>
export type Preset = { name: string; picture: Picture }
export type Preferences = { version: 2; theme: Theme; effects: Effects; device: DemoState; presets: Preset[] }
export const storageKey = 'redmi-monitor-studio.preferences.v1'
export const backupKey=storageKey+'.previous'

export function picture(s: DemoState): Picture {
  const { brightness, hdr, gamut, dimming, temperature, vrr, mode, crosshair, nightVision } = s
  return { brightness, hdr, gamut, dimming, temperature, vrr, mode, crosshair, nightVision }
}
export const builtins: Preset[] = [
  { name: '办公', picture: { ...picture(initial), brightness: 38, dimming: '低', temperature: '暖色', vrr: false } },
  { name: '游戏', picture: { ...picture(initial), brightness: 75, hdr: true, gamut: '原生' } },
  { name: '影音', picture: { ...picture(initial), brightness: 60, hdr: true, gamut: 'DCI-P3', vrr: false } }
]
export function defaults(): Preferences {
  return { version: 2, theme: 'system', effects: 'glass', device: { ...initial }, presets: [] }
}
function obj(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value)) throw new Error('配置格式无效')
  return value as Record<string, unknown>
}
function choice<T extends string>(value: unknown, allowed: readonly T[]): T {
  if (typeof value !== 'string' || !allowed.includes(value as T)) throw new Error('配置包含未知选项')
  return value as T
}
function integer(value: unknown, min: number, max: number): number {
  if (typeof value !== 'number' || !Number.isInteger(value) || value < min || value > max) throw new Error('参数超出范围')
  return value
}
function bool(value: unknown): boolean {
  if (typeof value !== 'boolean') throw new Error('布尔值无效')
  return value
}
function readPicture(value: unknown): Picture {
  const p = obj(value)
  return {
    brightness: integer(p.brightness, 1, 100), hdr: bool(p.hdr),
    gamut: choice(p.gamut, ['sRGB','DCI-P3','原生']),
    dimming: choice(p.dimming, ['关闭','低','中','高']),
    temperature: choice(p.temperature, ['标准','暖色','冷色']),
    vrr: bool(p.vrr), mode: choice(p.mode, ['4K · 160 Hz','FHD · 320 Hz']),
    crosshair: bool(p.crosshair), nightVision: bool(p.nightVision)
  }
}
export function presetName(value: unknown): string {
  if (typeof value !== 'string') throw new Error('请输入预设名称')
  const name = value.trim()
  if (!name || name.length > 24 || /[\x00-\x1f\x7f]/.test(name) || [...builtins.map(p => p.name), '自定义'].includes(name))
    throw new Error('预设名称无效或已被保留')
  return name
}
export function parsePreferences(text: string): Preferences {
  if (text.length > 65536) throw new Error('配置文件过大')
  const c = obj(JSON.parse(text))
  if (c.version !== 1 && c.version !== 2) throw new Error('不支持的配置版本')
  const d = obj(c.device)
  if (!Array.isArray(c.presets) || c.presets.length > 20) throw new Error('预设数量无效')
  const seen = new Set<string>()
  const presets = c.presets.map(value => {
    const p = obj(value)
    const name = presetName(p.name)
    if (seen.has(name)) throw new Error('预设名称重复')
    seen.add(name)
    return { name, picture: readPicture(p.picture) }
  })
  return {
    version: 2, theme: choice<Theme>(c.theme, ['system','light','dark']),
    effects: c.effects === undefined ? 'glass' : choice<Effects>(c.effects, ['glass','lite']),
    device: { ...readPicture(d), input: choice<Input>(d.input, previewInputs),
      volume: integer(d.volume, 0, 100), muted: bool(d.muted) },
    presets
  }
}
let lastVerifiedRaw: string | null = null

export function loadPreferences(): { value: Preferences; warning: string } {
  if (offlinePreview) return { value: defaults(), warning: '' }
  try {
    const raw = localStorage.getItem(storageKey)
    if (raw === null) return { value: defaults(), warning: '' }
    const value = parsePreferences(raw)
    lastVerifiedRaw = raw
    return { value, warning: '' }
  } catch {
    lastVerifiedRaw = null
    try{
      const backup=localStorage.getItem(backupKey)
      if(backup!==null)return {value:parsePreferences(backup),warning:'已恢复上一次有效配置。'}
    }catch{}
    return { value: defaults(), warning: '本地配置无法读取，已使用默认值。' }
  }
}
export function savePreferences(serialized: string): void {
  if (offlinePreview) return
  const previous=localStorage.getItem(storageKey)
  if(previous===serialized)return
  if(previous!==null){
    let valid=previous===lastVerifiedRaw
    if(!valid){
      try{parsePreferences(previous);valid=true}catch{}
    }
    if(valid)localStorage.setItem(backupKey,previous)
  }
  localStorage.setItem(storageKey, serialized)
  lastVerifiedRaw = serialized
}
