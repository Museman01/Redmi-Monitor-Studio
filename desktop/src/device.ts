import { invoke, isTauri } from '@tauri-apps/api/core'

export type Input = 'DP' | 'HDMI 1' | 'HDMI 2' | 'USB-C'
export type Diagnostic = Record<string, { value: string } | { error: string }>

export type DeviceCapabilities = {schema:1;model:string;profile:string|null;platformProbe:boolean;pictureEvidence:boolean;sourceControl:{status:'available'|'identity_required'|'protocol_unverified'|'source_unavailable';inputs:Input[]};pictureWrite:false}
export type LiveConnection = { session: number; epoch: string; canSwitch: boolean; bound: boolean; capabilities:DeviceCapabilities; report: Diagnostic }
export const sourceIds = { 'DP': 29, 'HDMI 1': 23, 'HDMI 2': 24, 'USB-C': 30 } as const
export function sourceName(id: string | number | undefined): string {
  return Object.entries(sourceIds).find(([, value]) => String(value) === String(id))?.[0] ?? '未知'
}
export const offlinePreview = (globalThis as { __RMS_OFFLINE_PREVIEW__?: unknown }).__RMS_OFFLINE_PREVIEW__ === true
export const native = isTauri() && !offlinePreview
export async function signalOfflinePreviewReady(): Promise<void> {
  if (offlinePreview && isTauri()) await invoke('offline_preview_ready')
}
export function displayName(model: string | null | undefined): string {
  const name = model?.trim()
  return name?.toLowerCase() === 'mitv-mffu1' ? 'REDMI G Pro 27U' : name || '显示器'
}
export const previewInputs = Object.keys(sourceIds) as Input[]

export async function diagnose(address: string, retry = false): Promise<LiveConnection> {
  if (!native) throw new Error('设备诊断需要桌面程序。')
  return invoke<LiveConnection>('diagnose', { address: address.trim(), retry })
}

export const initial = {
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

export async function shortcutEnabled(): Promise<boolean> {
  return native ? invoke<boolean>('shortcut_enabled') : false
}
export async function setWindowShortcut(enabled: boolean): Promise<boolean> {
  if (!native) throw new Error('需要桌面客户端')
  return invoke<boolean>('set_window_shortcut', { enabled })
}

type OutputResolution={width:number;height:number}
export type OutputSignal={
  desktopResolution:OutputResolution|null;
  signalResolution:OutputResolution|null;
  signalRefresh:{numerator:number;denominator:number}|null;
  connector:string|null;
}
export type WindowsDisplay = {id:string;name:string;nameError:number|null;signal?:OutputSignal;color:{
  mode:'sdr'|'wcg'|'hdr'|'unknown';hdrSupported:boolean|null;bitsPerChannel:number|null;
  api:string;error:string|null;advancedColorEnabled?:boolean;hdrControl?:{binding:string;enabled:boolean}}}
export function outputLabel(display: WindowsDisplay, outputs: WindowsDisplay[]): string {
  const namesakes = outputs.filter(other => other.name === display.name)
  return namesakes.length > 1 ? display.name+' · '+(namesakes.findIndex(other=>other.id===display.id) + 1) : display.name
}
export async function windowsDisplays():Promise<WindowsDisplay[]> {
  if(!native) throw new Error('需要 Windows 桌面客户端')
  return invoke<WindowsDisplay[]>('windows_displays')
}

export async function changeWindowsHdr(id:string,binding:string,expected:boolean,enabled:boolean):Promise<void>{
  if(!native) throw new Error('需要 Windows 桌面客户端')
  return invoke('change_windows_hdr',{id,binding,expected,enabled})
}

export type Candidate = {address:string;state:string;model:string|null;mdns:boolean}
export type Discovery = {candidates:Candidate[];warning:string|null}
export async function discoverAdb():Promise<Discovery> {if(!native)throw new Error('需要桌面客户端');return invoke('discover_adb')}
export async function closeSession(sessionId:number):Promise<void> {return invoke('close_session',{sessionId})}

export function authorizeSource(sessionId:number,enabled:boolean):Promise<boolean>{return invoke('authorize_source',{sessionId,enabled})}
export type VendorProbe = {hardware?:{value?:string;error?:string};board?:{value?:string;error?:string};mitv_service?:{present?:boolean;error?:string}}
export function vendorProbe(sessionId:number):Promise<VendorProbe>{return invoke('vendor_probe',{sessionId})}

export function syncWindowMemory():Promise<void>{return invoke('sync_window_memory')}

export function reportUiReady(elapsedMs:number):Promise<void>{return invoke('report_ui_ready',{elapsedMs})}

export function connectionEpoch():Promise<string>{return invoke('connection_epoch')}

export type CacheValue={status:'present'|'missing'|'invalid';value:number|null}
export type PictureEvidence={schema:1;evidence:'android_global_cache';profile:string|null;model:string;firmware:string;context:'stable_cache'|'unknown';source:CacheValue;pictureMode:CacheValue;values:Record<string,CacheValue>;presentCount:number;invalidCount:number;runtimeCapabilities:null;writable:false}
export function pictureEvidence(sessionId:number):Promise<PictureEvidence>{return invoke('picture_evidence',{sessionId})}
