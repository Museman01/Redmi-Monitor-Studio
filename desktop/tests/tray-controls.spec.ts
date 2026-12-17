import { expect, test } from '@playwright/test'

test('tray control requires a fresh confirmation and never sends a UI hardware write', async ({ page }, info) => {
  await page.addInitScript(()=>{
    Reflect.set(window,'isTauri',true)
    const calls:string[]=[]
    Reflect.set(window,'trayCalls',calls)
    const sample={source:29,volume:40,backlight:55,muted:false,receipt:'2',receiptTtlSeconds:120,capabilities:{volume:{min:0,max:100,step:1,unit:'percent'},backlight:{min:1,max:100,step:1,unit:'percent'}}}
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(command:string,args:unknown)=>{
      calls.push(command)
      switch(command){
        case 'windows_displays':return []
        case 'connection_epoch':return '0'
        case 'scan_ble':return [{address:'fixture-ble',name:'测试显示器',rssi:null}]
        case 'probe_ble':return sample
        case 'enable_tray_controls':{
          const {confirmed, address} = args as {confirmed:boolean;address:string}
          if(!confirmed||address!=='fixture-ble')throw new Error('Unexpected tray scope')
          return sample
        }
        case 'apply_ble':case 'switch_source':throw new Error('Unexpected write')
      }
    }})
  })
  await page.setViewportSize({width:390,height:844})
  await page.goto('/')
  const panel=page.getByRole('region',{name:'蓝牙控制'})
  const enable=panel.getByRole('button',{name:'启用托盘控制'})
  await expect(enable).toHaveCount(0)
  await panel.getByRole('button',{name:'搜索设备'}).click()
  await panel.getByLabel('设备',{exact:true}).selectOption('fixture-ble')
  await panel.getByLabel('连接令牌').fill('mock-token')
  await panel.getByLabel('确认设备').check()
  await panel.getByRole('button',{name:'连接并读取'}).click()
  await expect(enable).toBeDisabled()
  await panel.getByLabel('连接令牌').fill('mock-token')
  await expect(enable).toBeDisabled()
  await panel.getByLabel('确认设备').check()
  await enable.click()
  await expect(panel.getByLabel('连接令牌')).toHaveValue('')
  await expect(panel.getByRole('button',{name:'关闭托盘控制'})).toBeVisible()
  await page.screenshot({path:info.outputPath('tray-controls-narrow.png'),fullPage:true,animations:'disabled'})
  await panel.getByRole('button',{name:'关闭托盘控制'}).click()
  await expect(enable).toBeDisabled()
  const calls=await page.evaluate(()=>Reflect.get(window,'trayCalls') as string[])
  expect(calls.filter(command=>command==='enable_tray_controls')).toHaveLength(1)
  expect(calls.filter(command=>command==='disable_tray_controls')).toHaveLength(1)
  expect(calls).not.toContain('switch_source')
  expect(calls).not.toContain('apply_ble')
})

