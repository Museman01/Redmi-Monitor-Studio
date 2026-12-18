import {expect,test,type Page} from '@playwright/test'

async function setup(page:Page,unsupported=false){
  await page.addInitScript(unsupported=>{
    let requests:unknown[]=[]
    const state={source:29,volume:40,backlight:60,muted:false,capabilities:{
      volume:{min:0,max:100,step:1,unit:'percent'},backlight:{min:1,max:100,step:1,unit:'percent'},sourceTargets:[29,23,24]},
      receipt:'rule-receipt',receiptTtlSeconds:120}
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'ruleTestRequests',requests)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string,args:unknown)=>{
      switch(cmd){
        case 'windows_displays':return []
        case 'scan_ble':return [{address:'AA:BB:CC:DD:EE:FF',name:'Fixture BLE',rssi:-50}]
        case 'probe_ble':return state
        case 'plan_current_rule_event':
          requests.push({cmd,args})
          return {trigger:{kind:'hdr',value:true},actions:[
            {id:'night',action:{kind:'volume',value:30}},
            unsupported?{id:'unsupported',action:{kind:'source',value:30}}:{id:'desk',action:{kind:'backlight',value:70}}
          ]}
        case 'apply_ble':
          requests.push({cmd,args})
          return {...state,backlight:70,volume:30,receipt:'next',evidence:{backlight:'firmware_saved',volume:'android_audio'}}
        case 'switch_source':requests.push({cmd,args});throw Error('No transport fallback')
      }
    }})
  },unsupported)
  await page.goto('/')
  const ble=page.getByRole('region',{name:'蓝牙控制'})
  await ble.getByRole('button',{name:'搜索设备'}).click()
  await ble.getByLabel('设备',{exact:true}).selectOption('AA:BB:CC:DD:EE:FF')
  const authorize=async()=>{
    await ble.getByLabel('连接令牌').fill('fixture')
    await ble.getByRole('checkbox',{name:'确认设备'}).check()
  }
  await authorize()
  await ble.getByRole('button',{name:'连接并读取'}).click()
  await ble.getByRole('checkbox',{name:'允许控制'}).check()
  await ble.getByText('使用最近的 Windows 规则触发',{exact:true}).click()
  await ble.getByLabel('规则组').selectOption('virtual-2025')
  return {ble,authorize}
}

test('real Windows trigger stages rule changes and only explicit confirmation writes the BLE target',async({page})=>{
  const {ble,authorize}=await setup(page)
  await ble.getByRole('button',{name:'载入触发规则'}).click()
  await expect(ble.getByText(/Windows HDR 开启/)).toBeVisible()
  await expect(ble.locator('#ble-backlight')).toHaveValue('70')
  await expect(ble.locator('#ble-volume')).toHaveValue('30')
  expect(await page.evaluate(()=>Reflect.get(window,'ruleTestRequests'))).toEqual([
    {cmd:'plan_current_rule_event',args:{target:'virtual-2025'}}
  ])
  await expect(ble.getByRole('button',{name:'应用（2 项）'})).toBeDisabled()
  await authorize()
  await ble.getByRole('checkbox',{name:'确认更改'}).check()
  await ble.getByRole('button',{name:'应用（2 项）'}).click()
  await expect(ble.locator('p[role=status]')).toContainText('背光记录已更新，面板亮度待确认。')
  await expect(ble.locator('p[role=status]')).toContainText('音量已从系统音频读回。')
  expect(await page.evaluate(()=>Reflect.get(window,'ruleTestRequests')[1])).toEqual({
    cmd:'apply_ble',args:{address:'AA:BB:CC:DD:EE:FF',token:'fixture',receipt:'rule-receipt',confirmed:true,
      changes:[{kind:'backlight',expected:60,value:70},{kind:'volume',expected:40,value:30}]}
  })
})

test('unsupported rule target blocks the entire plan with no partial volume change',async({page})=>{
  const {ble}=await setup(page,true)
  await ble.getByRole('button',{name:'载入触发规则'}).click()
  await expect(ble.getByText('目标信号源不受当前设备支持，未载入任何规则。')).toBeVisible()
  await expect(ble.locator('#ble-volume')).toHaveValue('40')
  await expect(ble.getByRole('button',{name:'应用',exact:true})).toBeDisabled()
})
