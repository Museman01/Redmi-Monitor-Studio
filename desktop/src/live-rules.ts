import {availableBleSources,inControlRange} from './control'
import type {BleChange,BleObservation} from './control'
import type {Action,Trigger} from './lab'

export type HostPlan={trigger:Trigger;actions:Array<{id:string;action:Action}>}

export function stageHostPlan(plan:HostPlan, observed:BleObservation):BleChange[]{
  if(!Array.isArray(plan.actions)||plan.actions.length>3)throw new Error('规则计划无效。')
  const edits:BleChange[]=[]
  const seen=new Set<Action['kind']>()
  for(const {action:{kind,value}} of plan.actions){
    if(seen.has(kind))throw new Error('规则计划包含重复操作。')
    seen.add(kind)
    if(kind==='source'){
      const expected=observed.source
      if(expected===null||!availableBleSources(observed).includes(value))
        throw new Error('目标信号源不受当前设备支持，未载入任何规则。')
      if(value!==expected)edits.push({kind,expected,value})
    }else if(kind==='backlight'||kind==='volume'){
      const expected=observed[kind]??undefined
      const range=observed.capabilities[kind]
      if(!inControlRange(value,range)||!inControlRange(expected,range))
        throw new Error((kind==='backlight'?'背光':'音量')+'不受当前设备支持，未载入任何规则。')
      if(value!==expected)edits.push({kind,expected,value})
    }else throw new Error('未知规则操作。')
  }
  if(edits.length>1&&edits.some(c=>c.kind==='source'))
    throw new Error('切换输入必须单独确认；请拆分同时更改音量或背光的规则。未载入任何规则。')
  return edits
}
