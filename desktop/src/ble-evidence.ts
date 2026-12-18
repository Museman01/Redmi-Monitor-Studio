import type { BleChange, BleObservation } from './control'

export type BleField = BleChange['kind']
type Basis = 'firmware_saved' | 'android_audio' | 'report_only' | 'unavailable'
export type BleEntry = { field:BleField; text:string; outcome:'report'|'unknown'; panelCheck:boolean }
export function bleBasis(field:BleField, state:BleObservation):Basis {
  const value=state[field==='mute'?'muted':field]
  if(value===undefined||value===null)return 'unavailable'
  if(field==='backlight'||field==='source')return 'firmware_saved'
  return state.evidence?.[field]==='android_audio'?'android_audio':'report_only'
}
const names:Record<BleField,string>={backlight:'背光',source:'输入源',volume:'音量',mute:'静音'}

export function bleReadback(changes:readonly BleChange[], state:BleObservation):BleEntry[]{
  return changes.map(({kind,value})=>{
    if(state[kind==='mute'?'muted':kind]!==value)
      throw new Error('设备回报与请求不一致，目前无法确认改动；请重新读取。')
    const basis=bleBasis(kind,state)
    if(basis==='firmware_saved')return {
      field:kind,text:kind==='source'?'输入源记录已更新，实际画面待确认。':'背光记录已更新，面板亮度待确认。',
      outcome:'report',panelCheck:true,
    }
    return {field:kind,text:names[kind]+(basis==='android_audio'?'已从系统音频读回。':'设备回报匹配。'),
      outcome:'report',panelCheck:false}
  })
}

export function bleUncertain(changes:readonly BleChange[]):BleEntry[]{
  return changes.map(c=>({field:c.kind,text:names[c.kind]+'：操作结果未确认，请重新读取。',
    outcome:'unknown',panelCheck:false}))
}
