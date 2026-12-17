import { invoke } from '@tauri-apps/api/core'
import type { Model } from './device'

export type Trigger = {kind:'hdr';value:boolean} | {kind:'foreground_app';value:string} | {kind:'minute';value:number}
export type Action = {kind:'source'|'backlight'|'volume';value:number}
export type Fault = 'none'|'offline'|'reject_write'|'ignore_write'|'lost_readback'
export type Rule = {id:string;target:string;enabled:boolean;priority:number;trigger:Trigger;action:Action}
export type VirtualDevice = {id:string;model:Model;state:{source:number;volume:number;backlight:number;muted:boolean};writes:number;fault:Fault}
export type JournalEntry = {sequence:number;target:string;rule:string;action:Action;status:'confirmed'|'invalid_setting'|'not_confirmed'|'failed'|'skipped';detail:string}
export type Snapshot = {devices:VirtualDevice[];rules:Rule[];journal:JournalEntry[];matched:number|null;storageWarning:string|null}
export type Request = {op:'snapshot'|'clear_journal'|'reset'} | {op:'put_rule';rule:Rule} |
  {op:'delete_rule';id:string} | {op:'set_fault';target:string;fault:Fault} | {op:'dispatch';event:Trigger} | {op:'import_rules';document:string}

export function execute(request: Request): Promise<Snapshot> {
  return invoke<Snapshot>('offline_lab',{request})
}
export const faultNames: Record<Fault,string> = {
  none:'正常', offline:'离线', reject_write:'拒绝写入', ignore_write:'忽略写入', lost_readback:'回读丢失'
}
export const statusNames: Record<JournalEntry['status'],string> = {
  confirmed:'已确认', invalid_setting:'参数无效', not_confirmed:'未确认', failed:'执行失败', skipped:'故障后跳过'
}

export type ForegroundStatus = {active:boolean;supported:boolean;latest:string|null;changes:number;dispatched:number;dropped:number;error:string|null}
export function foregroundStatus():Promise<ForegroundStatus> {return invoke('foreground_status')}
export function setForegroundObserver(enabled:boolean):Promise<ForegroundStatus> {return invoke('set_foreground_observer',{enabled})}

export type TimeStatus={active:boolean;supported:boolean;minute:number|null;ticks:number;matched:number;dropped:number;error:string|null}
export function timeStatus():Promise<TimeStatus>{return invoke('time_status')}
export function setTimeObserver(enabled:boolean):Promise<TimeStatus>{return invoke('set_time_observer',{enabled})}

export type HdrStatus={active:boolean;supported:boolean;id:string|null;name:string|null;mode:'sdr'|'wcg'|'hdr'|'unknown'|null;samples:number;edges:number;matched:number;dropped:number;error:string|null}
export function hdrStatus():Promise<HdrStatus>{return invoke('hdr_status')}
export function setHdrObserver(enabled:boolean,id:string|null):Promise<HdrStatus>{return invoke('set_hdr_observer',{enabled,id})}
