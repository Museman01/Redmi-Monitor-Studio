import {expect,test} from '@playwright/test'

test('production volume rules can be created, armed for planning and used without switching to the simulation',async({page})=>{
  await page.addInitScript(()=>{
    const actions:Array<{cmd:string;args:unknown}>=[]
    Reflect.set(window,'productionRuleCalls',actions)
    Reflect.set(window,'isTauri',true)
    let rules:Array<{id:string;volume:number;enabled:boolean}>=[]
    let listening=false
    const display={id:'windows-fixture',name:'Windows monitor',color:{mode:'sdr'}}
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string,args:any)=>{
      actions.push({cmd,args})
      switch(cmd){
        case 'windows_displays':return [display]
        case 'inspect_lan_remote':return {name:'REDMI G Pro 27U',volume:50,sources:[29,23,24]}
        case 'foreground_status':case 'time_status':return {supported:true,active:false}
        case 'hdr_status':return {supported:true,active:listening,id:listening?display.id:null}
        case 'set_hdr_observer':listening=args.enabled;return {supported:true,active:listening,id:listening?display.id:null}
        case 'live_lan_volume_rules':{
          const {op,rule,id}=args.request
          if(op==='save')rules=[...rules.filter(r=>r.id!==rule.id),rule]
          if(op==='delete')rules=rules.filter(r=>r.id!==id)
          if(op==='plan')return {trigger:{kind:'hdr',value:true},ticket:'one-ticket',actions:listening?
            rules.filter(r=>r.enabled).slice(0,1).map(r=>({id:r.id,action:{kind:'volume',value:r.volume}})):[]}
          return {rules,storageWarning:null}
        }
        case 'target_lan_volume':return {outcome:'reached',volume:args.target}
      }
    }})
  })
  await page.goto('/')
  await page.getByText('显示器自带局域网遥控',{exact:true}).click()
  const lan=page.getByRole('region',{name:'局域网遥控'})
  await lan.locator('details[aria-label="生产音量规则"] summary').click()
  const editor=lan.getByLabel('生产音量规则',{exact:true})
  await editor.getByLabel('规则名称（字母、数字、-、_）').fill('hdr-night')
  await editor.getByLabel('规则音量（%）').fill('54')
  await editor.getByRole('button',{name:'保存生产音量规则'}).click()
  await expect(editor.getByRole('status')).toContainText('未控制显示器')
  await editor.getByText('Windows 触发来源',{exact:true}).click()
  await editor.getByRole('button',{name:'读取监听状态'}).click()
  await editor.getByLabel('HDR 监听的输出').selectOption('windows-fixture')
  await editor.getByRole('button',{name:'开启 HDR 监听'}).click()
  await expect(editor.getByRole('button',{name:'停止 HDR 监听'})).toBeVisible()
  await lan.getByLabel('遥控目标 IPv4').fill('192.168.1.200')
  await lan.getByRole('button',{name:'读取遥控设备'}).click()
  await lan.getByText('按目标调节音量',{exact:true}).click()
  await lan.getByLabel('最近 Windows 事件的规则组').selectOption('production')
  await lan.getByRole('button',{name:'载入音量规则'}).click()
  await expect(lan.getByText(/规则目标：.*54%/)).toBeVisible()
  let calls=await page.evaluate(()=>Reflect.get(window,'productionRuleCalls') as Array<{cmd:string;args:any}>)
  expect(calls.some(c=>c.cmd==='target_lan_volume'||c.cmd==='offline_lab')).toBe(false)
  const saved=calls.find(c=>c.cmd==='live_lan_volume_rules'&&c.args.request.op==='save')
  expect(saved?.args).toEqual({request:{op:'save',rule:{id:'hdr-night',enabled:true,priority:0,trigger:{kind:'hdr',value:true},volume:54}}})
  await lan.getByRole('button',{name:'确认目标音量'}).click()
  await expect(lan.getByText(/已回报目标音量 54%/)).toBeVisible()
  await editor.getByRole('button',{name:'删除音量规则 hdr-night'}).click()
  await expect(editor.getByText('规则已删除。')).toBeVisible()
  calls=await page.evaluate(()=>Reflect.get(window,'productionRuleCalls') as Array<{cmd:string;args:any}>)
  expect(calls.filter(c=>c.cmd==='target_lan_volume')).toEqual([{cmd:'target_lan_volume',
    args:{ip:'192.168.1.200',expected:50,name:'REDMI G Pro 27U',target:54,confirmed:true,ruleTicket:'one-ticket'}}])
})
