import {expect,test,type Page} from '@playwright/test'

async function enabled(page:Page, ambiguous=false, mixed=false, stopped=false){
  await page.addInitScript(({ambiguous,mixed,stopped})=>{
    const calls:unknown[]=[]
    Reflect.set(window,'lanTestWrites',calls)
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async (cmd:string,args:unknown)=>{
      if(cmd==='windows_displays')return []
      if(cmd==='inspect_lan_remote')return {name:'REDMI G Pro 27U',volume:50,sources:[29,23,24]}
      if(cmd==='plan_current_rule_event')return {trigger:{kind:'hdr',value:true},actions:[
        {id:'volume-rule',action:{kind:'volume',value:54}},
        ...(mixed?[{id:'source-rule',action:{kind:'source',value:29}}]:[])
      ]}
      if(cmd==='target_lan_volume'){
        calls.push(args)
        return stopped?{outcome:'stopped',last_read:52}:{outcome:'reached',volume:(args as {target:number}).target}
      }
      if(cmd==='step_lan_volume'){
        calls.push(args)
        if(ambiguous)throw Error('无法确认音量是否改变')
        return 49
      }
    }})
  },{ambiguous,mixed,stopped})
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

async function openTarget(lan:Awaited<ReturnType<typeof enabled>>){
  await lan.getByText('按目标调节音量',{exact:true}).click()
}
test('stock LAN target rejects large changes and only sends after confirmation',async({page})=>{
  const lan=await enabled(page);await openTarget(lan)
  const field=lan.getByLabel('目标音量（%）')
  await field.fill('62')
  await expect(lan.getByRole('button',{name:'准备调到目标'})).toBeDisabled()
  await field.fill('55')
  await lan.getByRole('button',{name:'准备调到目标'}).click()
  expect(await page.evaluate(()=>Reflect.get(window,'lanTestWrites'))).toEqual([])
  await lan.getByRole('button',{name:'取消目标'}).click()
  await lan.getByRole('button',{name:'准备调到目标'}).click()
  await lan.getByRole('button',{name:'确认目标音量'}).click()
  await expect(lan.getByRole('status')).toContainText('目标音量 55%')
  expect(await page.evaluate(()=>Reflect.get(window,'lanTestWrites'))).toEqual([
    {ip:'192.168.1.200',name:'REDMI G Pro 27U',expected:50,target:55,confirmed:true}
  ])
})
test('Windows LAN volume rule is staged, confirmed once and stops on uncertain readback',async({page})=>{
  const lan=await enabled(page,false,false,true);await openTarget(lan)
  await lan.getByLabel('最近 Windows 事件的规则组').selectOption('virtual-2025')
  await lan.getByRole('button',{name:'载入音量规则'}).click()
  await expect(lan.getByText(/规则目标：.*54%/)).toBeVisible()
  expect(await page.evaluate(()=>Reflect.get(window,'lanTestWrites'))).toEqual([])
  await lan.getByRole('button',{name:'确认目标音量'}).click()
  await expect(lan.getByRole('alert')).toContainText('最后一次读取为 52%')
  await expect(lan.getByRole('button',{name:'确认目标音量'})).toHaveCount(0)
  await expect(lan.getByRole('button',{name:'提高显示器音量'})).toHaveCount(0)
  expect(await page.evaluate(()=>Reflect.get(window,'lanTestWrites').length)).toBe(1)
})
test('a mixed Windows rule cannot write just its volume part',async({page})=>{
  const lan=await enabled(page,false,true);await openTarget(lan)
  await lan.getByLabel('最近 Windows 事件的规则组').selectOption('virtual-2025')
  await lan.getByRole('button',{name:'载入音量规则'}).click()
  await expect(lan.getByRole('alert')).toContainText('只允许载入仅含一个音量动作的规则')
  await expect(lan.getByRole('button',{name:'确认目标音量'})).toHaveCount(0)
  expect(await page.evaluate(()=>Reflect.get(window,'lanTestWrites'))).toEqual([])
})
