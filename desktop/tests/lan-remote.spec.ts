import {expect,test,type Page} from '@playwright/test'

async function enabled(page:Page, ambiguous=false){
  await page.addInitScript(ambiguous=>{
    const calls:unknown[]=[]
    Reflect.set(window,'lanTestWrites',calls)
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async (cmd:string,args:unknown)=>{
      if(cmd==='windows_displays')return []
      if(cmd==='inspect_lan_remote')return {name:'REDMI G Pro 27U',volume:50,sources:[29,23,24]}
      if(cmd==='step_lan_volume'){
        calls.push(args)
        if(ambiguous)throw Error('无法确认音量是否改变')
        return 49
      }
    }})
  },ambiguous)
  await page.goto('/')
  await page.getByText('显示器自带局域网遥控',{exact:true}).click()
  const lan=page.getByRole('region',{name:'局域网遥控'})
  await lan.getByLabel('遥控目标 IPv4').fill('192.168.1.200')
  await lan.getByRole('button',{name:'读取遥控设备'}).click()
  await expect(lan.getByText('DP / HDMI 1 / HDMI 2')).toBeVisible()
  return lan
}

test('stock LAN audio key only sends after confirmation and displays fresh readback',async({page})=>{
  const lan=await enabled(page)
  await lan.getByRole('button',{name:'降低显示器音量'}).click()
  await lan.getByRole('button',{name:'取消调节'}).click()
  expect(await page.evaluate(()=>Reflect.get(window,'lanTestWrites'))).toEqual([])
  await lan.getByRole('button',{name:'降低显示器音量'}).click()
  await lan.getByRole('button',{name:'确认调节音量'}).click()
  await expect(lan.getByRole('status')).toContainText('49%')
  expect(await page.evaluate(()=>Reflect.get(window,'lanTestWrites'))).toEqual([
    {ip:'192.168.1.200',name:'REDMI G Pro 27U',expected:50,up:false,confirmed:true}
  ])
})

test('ambiguous LAN audio change discards stale state and never retries',async({page})=>{
  const lan=await enabled(page,true)
  await lan.getByRole('button',{name:'降低显示器音量'}).click()
  await lan.getByRole('button',{name:'确认调节音量'}).click()
  await expect(lan.getByRole('alert')).toContainText('无法确认音量是否改变')
  await expect(lan.getByRole('button',{name:'降低显示器音量'})).toHaveCount(0)
  expect(await page.evaluate(()=>Reflect.get(window,'lanTestWrites').length)).toBe(1)
})
