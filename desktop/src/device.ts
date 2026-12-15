import { invoke, isTauri } from '@tauri-apps/api/core'

export type Model = '2025' | '2026'
export type Input = 'DP' | 'HDMI 1' | 'HDMI 2' | 'USB-C'
export type Diagnostic = Record<string, { value: string } | { error: string }>

export const native = isTauri()
export const inputs = (model: Model): Input[] =>
  model === '2025' ? ['DP', 'HDMI 1', 'HDMI 2'] : ['DP', 'HDMI 1', 'HDMI 2', 'USB-C']

export async function diagnose(address: string): Promise<Diagnostic> {
  if (!native) throw new Error('真实设备诊断需要桌面客户端。')
  return invoke<Diagnostic>('diagnose', { address: address.trim() })
}

export const initial = {
  model: '2025' as Model,
  input: 'DP' as Input,
  brightness: 65,
  volume: 40,
  muted: false,
  hdr: false,
  dimming: '高',
  vrr: true,
  mode: '4K · 160 Hz',
  gamut: 'sRGB',
  temperature: '标准',
  crosshair: false,
  nightVision: false
}
