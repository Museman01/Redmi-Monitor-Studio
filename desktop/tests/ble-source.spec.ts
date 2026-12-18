import {expect,test,type Page} from '@playwright/test'

async function setup(page:Page, fail:boolean|'mismatch') {
  await page.addInitScript(fail=>{
    const writes:Array<{cmd:string;args:unknown}>=[]
    const state={source:30,volume:40,backlight:null,muted:false,capabilities:{
      backlight:null,volume:{min:0,max:100,step:1,unit:'percent'},mute:true,
      sourceTargets:[29,23,24,30,99]},receipt:'fresh',receiptTtlSeconds:120}
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'sourceFixtureWrites',writes)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string,args:unknown)=>{
      switch(cmd){
        case 'windows_displays':return []
        case 'connection_epoch':return '0'
        case 'scan_ble':return [{address:'AA:BB:CC:DD:EE:FF',name:'Fixture BLE',rssi:-50}]
        case 'probe_ble':return state
        case 'apply_ble':
          writes.push({cmd,args})
          if(fail===true)throw Error('回读不一致')
          if(fail==='mismatch')return {...state,receipt:'next'}
          return {...state,source:24,receipt:'next',evidence:{source:'android_audio'}}
        case 'switch_source':
          writes.push({cmd,args})
          throw Error('Unexpected ADB fallback')
        default:return undefined
      }
    }})
  },fail)
  await page.goto('/')
  const ble=page.getByRole('region',{name:'蓝牙控制'})
  await ble.getByRole('button',{name:'搜索设备'}).click()
  await ble.getByLabel('设备',{exact:true}).selectOption('AA:BB:CC:DD:EE:FF')
  await ble.getByLabel('连接令牌').fill('fixture')
  await ble.getByRole('checkbox',{name:'确认设备'}).check()
  await ble.getByRole('button',{name:'连接并读取'}).click()
  await ble.getByRole('checkbox',{name:'允许控制'}).check()
  return ble
}

test('BLE source must be allowlisted, staged alone and explicitly confirmed', async ({page})=>{
  const ble=await setup(page,false)
  const source=ble.getByLabel('蓝牙目标信号源')
  await expect(source.getByRole('option')).toHaveText(['USB-C（当前记录）','DP','HDMI 1','HDMI 2'])
  await expect(source.getByRole('option',{name:/USB-C/})).toBeDisabled()
  await source.selectOption('24')
  await ble.locator('#ble-volume').fill('30')
  await expect(ble.getByText(/切换信号源要单独应用/)).toBeVisible()
  await expect(ble.getByRole('button',{name:/应用/})).toBeDisabled()
  await ble.locator('#ble-volume').fill('40')
  await expect(ble.getByRole('button',{name:/应用/})).toBeDisabled()
  expect(await page.evaluate(()=>Reflect.get(window,'sourceFixtureWrites'))).toEqual([])
  await ble.getByLabel('连接令牌').fill('fixture')
  await ble.getByRole('checkbox',{name:'确认设备'}).check()
  await ble.getByRole('checkbox',{name:'确认更改'}).check()
  await ble.getByRole('button',{name:'应用（1 项）'}).click()
  await expect(ble.locator('p[role=status]')).toHaveText('输入源记录已更新，实际画面待确认。')
  await expect(source).toHaveValue('24')
  expect(await page.evaluate(()=>Reflect.get(window,'sourceFixtureWrites'))).toEqual([
    {cmd:'apply_ble',args:{address:'AA:BB:CC:DD:EE:FF',token:'fixture',receipt:'fresh',confirmed:true,changes:[{kind:'source',expected:30,value:24}]}}
  ])
})

test('ambiguous BLE source failure needs a new reading, never an ADB fallback',async({page})=>{
  const ble=await setup(page,true)
  await ble.getByLabel('蓝牙目标信号源').selectOption('24')
  await ble.getByLabel('连接令牌').fill('fixture')
  await ble.getByRole('checkbox',{name:'确认设备'}).check()
  await ble.getByRole('checkbox',{name:'确认更改'}).check()
  await ble.getByRole('button',{name:'应用（1 项）'}).click()
  await expect(ble.getByRole('alert')).toContainText('回读不一致')
  await expect(ble.getByLabel('蓝牙目标信号源')).toHaveCount(0)
  await expect(ble.getByRole('button',{name:'连接并读取'})).toBeDisabled()
  expect(await page.evaluate(()=>(Reflect.get(window,'sourceFixtureWrites') as Array<{cmd:string}>).map(x=>x.cmd))).toEqual(['apply_ble'])
})

test('a resolved command with the wrong saved input remains unknown in the BLE log',async({page})=>{
  const ble=await setup(page,'mismatch')
  await ble.getByLabel('蓝牙目标信号源').selectOption('24')
  await ble.getByLabel('连接令牌').fill('fixture')
  await ble.getByRole('checkbox',{name:'确认设备'}).check()
  await ble.getByRole('checkbox',{name:'确认更改'}).check()
  await ble.getByRole('button',{name:'应用（1 项）'}).click()
  await expect(ble.getByRole('alert')).toContainText('设备回报与请求不一致')
  await expect(ble.getByLabel('蓝牙目标信号源')).toHaveCount(0)
  await ble.locator('details[aria-label="本次蓝牙操作记录"] summary').click()
  const journal=ble.getByLabel('本次蓝牙操作记录')
  await expect(journal).toContainText('输入源：操作结果未确认')
  await expect(journal).not.toContainText('fixture')
  expect(await page.evaluate(()=>Reflect.get(window,'sourceFixtureWrites').length)).toBe(1)
  await ble.getByRole('button',{name:'搜索设备'}).click()
  await expect(journal).toHaveCount(0)
})
