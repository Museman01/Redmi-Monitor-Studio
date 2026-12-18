import {expect,test,type Page} from '@playwright/test'

async function start(page:Page){
  await page.addInitScript(()=>{
    let observations=0
    const calls:unknown[]=[]
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'presetWrites',calls)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string,args:unknown)=>{
      const backlight={min:1,max:100,step:1,unit:'percent'},volume={min:0,max:100,step:1,unit:'percent'}
      switch(cmd){
        case 'windows_displays':return []
        case 'scan_ble':return [{address:'AA:BB:CC:DD:EE:FF',name:'Fixture BLE',rssi:-50}]
        case 'probe_ble':{
          const n=++observations
          return {source:null,volume:n===1?40:50,backlight:n===1?30:65,muted:null,
            capabilities:{backlight:n===3?null:backlight,volume},receipt:'fresh-'+n,receiptTtlSeconds:120}
        }
        case 'apply_ble':
          calls.push(args)
          return {source:null,volume:40,backlight:30,muted:null,
            capabilities:{backlight,volume},receipt:'next',receiptTtlSeconds:120}
      }
    }})
  })
  await page.goto('/')
  const ble=page.getByRole('region',{name:'蓝牙控制'})
  await ble.getByRole('button',{name:'搜索设备'}).click()
  await ble.getByLabel('设备',{exact:true}).selectOption('AA:BB:CC:DD:EE:FF')
  const authorize=async()=>{
    await ble.getByLabel('连接令牌').fill('test-token')
    await ble.getByRole('checkbox',{name:'确认设备'}).check()
  }
  const probe=async()=>{
    await authorize()
    await ble.getByRole('button',{name:'连接并读取'}).click()
    await ble.getByRole('checkbox',{name:'允许控制'}).check()
  }
  await probe()
  await ble.getByText('真机背光与音量预设',{exact:true}).click()
  await ble.getByLabel('真机预设名称').fill('夜间')
  await ble.getByRole('button',{name:'保存读回值'}).click()
  await expect(ble.getByText('已保存设备回报的数值。')).toBeVisible()
  return {ble, authorize, probe, reveal:async()=>{
    const button=ble.getByRole('button',{name:'载入 夜间'})
    if(!await button.isVisible())await ble.getByText('真机背光与音量预设',{exact:true}).click()
  }}
}

test('real preset captures observed values and stages a native batch only after confirmation',async({page})=>{
  const {ble,authorize,probe,reveal}=await start(page)
  await probe()
  await reveal()
  await ble.getByRole('button',{name:'载入 夜间'}).click()
  await expect(ble.locator('#ble-backlight')).toHaveValue('30')
  await expect(ble.locator('#ble-volume')).toHaveValue('40')
  await expect(ble.getByRole('button',{name:/应用/})).toBeDisabled()
  expect(await page.evaluate(()=>Reflect.get(window,'presetWrites'))).toEqual([])
  expect(await page.evaluate(()=>localStorage.getItem('redmi-monitor-studio.live-ble-presets.v1'))).toBe('[{"name":"夜间","values":{"backlight":30,"volume":40}}]')
  await authorize()
  await ble.getByRole('checkbox',{name:'确认更改'}).check()
  await ble.getByRole('button',{name:'应用（2 项）'}).click()
  await expect(ble.locator('p[role=status]')).toContainText('背光记录已更新，面板亮度待确认。')
  await expect(ble.locator('p[role=status]')).toContainText('音量设备回报匹配。')
  await ble.locator('details[aria-label="本次蓝牙操作记录"] summary').click()
  const journal=ble.getByLabel('本次蓝牙操作记录')
  await expect(journal).toContainText('面板亮度待确认')
  await expect(journal).not.toContainText('test-token')
  expect(await page.evaluate(()=>Reflect.get(window,'presetWrites'))).toEqual([{
    address:'AA:BB:CC:DD:EE:FF',token:'test-token',receipt:'fresh-2',confirmed:true,
    changes:[{kind:'backlight',expected:65,value:30},{kind:'volume',expected:50,value:40}]
  }])
})

test('real preset rejects the whole preset if even one capability is absent',async({page})=>{
  const {ble,probe,reveal}=await start(page)
  await probe()
  await probe()
  await reveal()
  await ble.getByRole('button',{name:'载入 夜间'}).click()
  await expect(ble.getByText('背光不受当前设备支持，未加载任何参数。')).toBeVisible()
  await expect(ble.locator('#ble-volume')).toHaveValue('50')
  expect(await page.evaluate(()=>Reflect.get(window,'presetWrites'))).toEqual([])
})
