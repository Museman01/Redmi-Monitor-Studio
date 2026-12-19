import { test, expect } from '@playwright/test'

test('shared state across pages', async ({ page }) => {
  await page.goto('/')
  await page.locator('#brightness').fill('83')
  await page.getByRole('button', {name:'显示', exact:true}).click()
  await expect(page.locator('#display-brightness')).toHaveValue('83')
  await page.getByRole('checkbox', {name:'HDR', exact:true}).check()
  await page.getByRole('button', {name:'概览', exact:true}).click()
  await expect(page.getByRole('button', {name:'HDR 开启 画质'})).toBeVisible()
})

test('generic preview without a year picker and reset', async ({ page }) => {
  await page.goto('/')
  await expect(page.getByRole('heading',{name:'模拟显示器'})).toBeVisible()
  await expect(page.getByLabel('选择型号')).toHaveCount(0)
  await expect(page.locator('#source option')).toHaveText(['DP','HDMI 1','HDMI 2','USB-C'])
  await page.locator('#source').selectOption('USB-C')
  await page.reload()
  await expect(page.locator('#source')).toHaveValue('USB-C')
  await page.getByRole('button', {name:'办公', exact:true}).click()
  await expect(page.locator('#brightness')).toHaveValue('38')
  await page.getByRole('button', {name:'设置', exact:true}).click()
  await page.getByRole('button', {name:'重置', exact:true}).click()
  await page.getByRole('button', {name:'概览', exact:true}).click()
  await expect(page.locator('#brightness')).toHaveValue('65')
})

test('browser never exposes real hardware writes', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('checkbox', {name:'模拟模式'}).uncheck()
  await page.getByLabel('显示器 IP 地址').fill('192.0.2.1')
  await expect(page.getByRole('button', {name:'连接',exact:true})).toBeDisabled()
  await expect(page.getByRole('button', {name:'切换信号源'})).toHaveCount(0)
  await page.getByRole('checkbox', {name:'模拟模式'}).check()
  await expect(page.locator('#brightness')).toBeVisible()
})

test('compact navigation and themes', async ({ page }) => {
  await page.setViewportSize({width:680, height:640})
  await page.goto('/')
  await page.getByRole('button', {name:'设置', exact:true}).click()
  await page.getByLabel('主题').selectOption('dark')
  await expect(page.locator('.shell')).toHaveAttribute('data-theme','dark')
  await page.getByRole('button', {name:'音频', exact:true}).click()
  await expect(page.locator('#audio-volume')).toBeVisible()
})

test('local preferences survive reload', async ({page}) => {
  await page.goto('/')
  await page.locator('#brightness').fill('88')
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await page.getByLabel('主题').selectOption('dark')
  await page.reload()
  await expect(page.locator('.shell')).toHaveAttribute('data-theme','dark')
  await expect(page.locator('#brightness')).toHaveValue('88')
  await expect(page.getByRole('checkbox',{name:'模拟模式'})).toBeChecked()
})
test('custom presets save apply delete and restore after reload', async ({page}) => {
  await page.goto('/')
  await page.locator('#brightness').fill('82')
  await page.locator('#volume').fill('71')
  await page.getByRole('button',{name:'自动化',exact:true}).click()
  await page.getByLabel('保存当前画质为自定义预设').fill('夜间办公')
  await page.getByRole('button',{name:'保存预设'}).click()
  await expect(page.getByRole('button',{name:'删除预设 夜间办公'})).toBeVisible()
  await page.reload()
  await expect(page.getByRole('button',{name:'夜间办公',exact:true})).toBeVisible()
  await page.getByRole('button',{name:'办公',exact:true}).click()
  await expect(page.locator('#brightness')).toHaveValue('38')
  await page.getByRole('button',{name:'夜间办公',exact:true}).click()
  await expect(page.locator('#brightness')).toHaveValue('82')
  await expect(page.locator('#volume')).toHaveValue('71')
  await page.getByRole('button',{name:'自动化',exact:true}).click()
  await page.getByRole('button',{name:'删除预设 夜间办公'}).click()
  await page.reload()
  await expect(page.getByRole('button',{name:'夜间办公',exact:true})).toHaveCount(0)
})
test('backup export and transactional import', async ({page}) => {
  await page.goto('/')
  await page.getByRole('button',{name:'设置',exact:true}).click()
  const download = page.waitForEvent('download')
  await page.getByRole('button',{name:'导出配置'}).click()
  const d = await download
  const stream = await d.createReadStream()
  const chunks: Buffer[] = []
  for await (const chunk of stream!) chunks.push(Buffer.from(chunk))
  const raw = JSON.parse(Buffer.concat(chunks).toString('utf8'))
  expect(Object.keys(raw).sort()).toEqual(['device','effects','presets','theme','version'])
  expect(raw.version).toBe(2)
  expect(raw.device).not.toHaveProperty('model')
  raw.device.brightness = 91
  raw.theme = 'dark'
  const input = page.getByLabel('导入配置')
  await input.setInputFiles({name:'settings.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify(raw))})
  await expect(page.getByText('配置已恢复。')).toBeVisible()
  raw.device.brightness = 101
  await input.setInputFiles({name:'invalid.json',mimeType:'application/json',buffer:Buffer.from(JSON.stringify(raw))})
  await expect(page.getByText(/导入失败/)).toBeVisible()
  await page.getByRole('button',{name:'概览',exact:true}).click()
  await expect(page.locator('#brightness')).toHaveValue('91')
})
test('corrupt preferences fall back to defaults', async ({page}) => {
  await page.addInitScript(() => localStorage.setItem('redmi-monitor-studio.preferences.v1','{bad json'))
  await page.goto('/')
  await expect(page.locator('#brightness')).toHaveValue('65')
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await expect(page.getByText('本地配置无法读取，已使用默认值。')).toBeVisible()
})


test('glass budget, lite mode and persisted preference', async ({page}) => {
  await page.goto('/')
  await expect(page.locator('.shell')).toHaveAttribute('data-effects','glass')
  const countBlur = () => page.locator('.shell *').evaluateAll(elements => elements.filter(el => getComputedStyle(el).backdropFilter !== 'none').length)
  expect(await countBlur()).toBeLessThanOrEqual(1)
  expect(await page.evaluate(() => document.getAnimations().filter(a => a.effect?.getTiming().iterations === Infinity).length)).toBe(0)
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await page.getByLabel('视觉效果').selectOption('lite')
  await expect(page.locator('.shell')).toHaveAttribute('data-effects','lite')
  // The data attribute changes independently of the browser's rendered CSS.
  // Keep the zero-blur requirement, but allow the style to settle.
  await expect.poll(countBlur, { timeout: 1000 }).toBe(0)
  await page.reload()
  await expect(page.locator('.shell')).toHaveAttribute('data-effects','lite')
  await expect.poll(countBlur, { timeout: 1000 }).toBe(0)
  await page.getByRole('button',{name:'显示',exact:true}).click()
  await page.getByRole('checkbox',{name:'HDR',exact:true}).check()
  await expect(page.getByRole('checkbox',{name:'HDR',exact:true})).toBeChecked()
})

test('reduced motion, keyboard slider and visual captures', async ({page}, info) => {
  await page.emulateMedia({reducedMotion:'reduce'})
  await page.setViewportSize({width:1040,height:760})
  await page.goto('/')
  expect(await page.getByRole('button',{name:'显示',exact:true}).evaluate(el=>getComputedStyle(el).transitionDuration)).toBe('0s, 0s, 0s')
  await page.locator('#brightness').focus()
  await page.keyboard.press('ArrowRight')
  await expect(page.locator('#brightness')).toHaveValue('66')
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await page.getByLabel('主题').selectOption('light')
  await page.getByRole('button',{name:'概览',exact:true}).click()
  await page.screenshot({path:info.outputPath('glass-light.png'),animations:'disabled'})
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await page.getByLabel('主题').selectOption('dark')
  await page.getByRole('button',{name:'概览',exact:true}).click()
  await page.screenshot({path:info.outputPath('glass-dark.png'),animations:'disabled'})
})

test('legacy backup defaults to glass and slider writes are coalesced', async ({page}) => {
  await page.addInitScript(() => {
    const raw = {version:1, theme:'light', device:{model:'2026',input:'USB-C',brightness:65,volume:40,muted:false,hdr:false,dimming:'高',vrr:true,mode:'4K · 160 Hz',gamut:'sRGB',temperature:'标准',crosshair:false,nightVision:false},presets:[]}
    localStorage.setItem('redmi-monitor-studio.preferences.v1', JSON.stringify(raw))
    const original = Storage.prototype.setItem
    let count = 0
    Storage.prototype.setItem = function(key,value) {
      if (key === 'redmi-monitor-studio.preferences.v1') count++
      original.call(this,key,value)
    }
    Object.defineProperty(window,'preferenceWrites',{get:()=>count})
  })
  await page.goto('/')
  await expect(page.locator('.shell')).toHaveAttribute('data-effects','glass')
  await expect(page.locator('#source')).toHaveValue('USB-C')
  await page.waitForTimeout(300)
  const before = await page.evaluate(() => Reflect.get(window,'preferenceWrites') as number)
  await page.locator('#brightness').evaluate(el => {
    const input = el as HTMLInputElement
    for(let v=30;v<=90;v++) {
      input.value = String(v)
      input.dispatchEvent(new Event('input',{bubbles:true}))
    }
  })
  await expect(page.locator('#brightness')).toHaveValue('90')
  await page.waitForTimeout(350)
  expect((await page.evaluate(() => Reflect.get(window,'preferenceWrites') as number))-before).toBe(1)
})


test('browser lab clearly requires native engine', async ({page}) => {
  await page.goto('/')
  await page.getByRole('button',{name:'自动化',exact:true}).click()
  await page.getByText('试用自动化规则',{exact:true}).click()
  const lab = page.getByRole('region',{name:'自动化测试'})
  await expect(lab.getByText('自动化测试需要桌面程序。')).toBeVisible()
  await expect(lab.getByRole('button',{name:'触发事件'})).toHaveCount(0)
  await expect(page.getByRole('button',{name:'办公',exact:true})).toBeVisible()
})


test('functional copy and explicit capability status', async ({page}) => {
  await page.goto('/')
  await expect(page.getByText('v0.1.0',{exact:true})).toBeVisible()
  await expect(page.getByText('基本设置',{exact:true})).toBeVisible()
  await expect(page.getByRole('checkbox',{name:'模拟模式'})).toBeChecked()
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await expect(page.getByLabel('视觉效果').locator('option[value="glass"]')).toHaveText('透明与动画（默认）')
  await expect(page.getByLabel('视觉效果').locator('option[value="lite"]')).toHaveText('关闭模糊与动画')
  await page.getByRole('checkbox',{name:'模拟模式'}).uncheck()
  await expect(page.getByRole('region',{name:'蓝牙控制'})).toBeVisible()
  await expect(page.getByText('显示器需开启兼容的蓝牙控制服务。')).toBeVisible()
  await expect(page.locator('footer')).toHaveCount(0)
  await expect(page.getByText(/未经实机验证|未实现|尚未实机验证/)).toHaveCount(0)
  await expect(page.getByRole('button',{name:'连接',exact:true})).toBeDisabled()
})


test('unavailable functions are omitted from settings',async({page})=>{
  await page.goto('/')
  await page.getByRole('button',{name:'音频',exact:true}).click()
  await expect(page.getByRole('heading',{name:'内置麦克风'})).toHaveCount(0)
  await page.getByRole('button',{name:'系统',exact:true}).click()
  await expect(page.getByRole('heading',{name:'原生 4K UI'})).toHaveCount(0)
  await expect(page.getByRole('heading',{name:'电脑连接的显示器'})).toBeVisible()
})


test('unchanged preferences do not write on startup or hide',async({page})=>{
  await page.addInitScript(()=>{
    const original=Storage.prototype.setItem
    let writes=0
    Storage.prototype.setItem=function(key,value){
      if(key==='redmi-monitor-studio.preferences.v1')writes++
      original.call(this,key,value)
    }
    Object.defineProperty(window,'preferenceWrites',{get:()=>writes})
  })
  await page.goto('/')
  await page.waitForTimeout(300)
  await page.evaluate(()=>window.dispatchEvent(new Event('pagehide')))
  expect(await page.evaluate(()=>Reflect.get(window,'preferenceWrites'))).toBe(0)
  await page.locator('#brightness').fill('72')
  await page.waitForTimeout(300)
  await page.evaluate(()=>window.dispatchEvent(new Event('pagehide')))
  expect(await page.evaluate(()=>Reflect.get(window,'preferenceWrites'))).toBe(1)
})
test('optional pages are loaded on demand',async({page})=>{
  const requests:string[]=[]
  page.on('request',r=>requests.push(r.url()))
  await page.goto('/')
  await expect(page.locator('#brightness')).toBeVisible()
  expect(requests.some(u=>u.includes('/OfflineLab.svelte'))).toBe(false)
  expect(requests.some(u=>u.includes('/BleDiagnostic.svelte'))).toBe(false)
  await page.getByRole('button',{name:'自动化',exact:true}).click()
  await expect(page.getByRole('region',{name:'自动化测试'})).toHaveCount(0)
  await page.getByText('试用自动化规则',{exact:true}).click()
  await expect(page.getByRole('region',{name:'自动化测试'})).toBeVisible()
  expect(requests.some(u=>u.includes('/OfflineLab.svelte'))).toBe(true)
  await page.getByRole('checkbox',{name:'模拟模式'}).uncheck()
  await expect(page.getByRole('region',{name:'蓝牙控制'})).toBeVisible()
  expect(requests.some(u=>u.includes('/BleDiagnostic.svelte'))).toBe(true)
})


test('continuous slider frame timing',async({page},info)=>{
  await page.setViewportSize({width:1040,height:760})
  await page.goto('/')
  await expect(page.locator('#brightness')).toBeVisible()
  await expect.poll(()=>page.evaluate(()=>performance.getEntriesByName('rms-ui-ready').length)).toBe(1)
  const samples=[]
  for(const mode of ['glass','lite']){
    await page.getByRole('button',{name:'设置',exact:true}).click()
    await page.getByLabel('视觉效果').selectOption(mode)
    await page.getByRole('button',{name:'概览',exact:true}).click()
    const result=await page.evaluate(async()=>{
      const input=document.querySelector<HTMLInputElement>('#brightness')!
      const values:number[]=[]
      let prev=0
      for(let i=0;i<181;i++){
        await new Promise<void>(resolve=>requestAnimationFrame(now=>{
          if(i>0)values.push(now-prev)
          prev=now
          input.value=String(1+(i*7)%100)
          input.dispatchEvent(new Event('input',{bubbles:true}))
          resolve()
        }))
      }
      values.sort((a,b)=>a-b)
      return {frames:values.length,medianMs:values[Math.floor(values.length/2)],p95Ms:values[Math.ceil(values.length*.95)-1],maxMs:values[values.length-1],meanFps:1000*values.length/values.reduce((a,b)=>a+b,0)}
    })
    expect(result.frames).toBe(180)
    expect(Number.isFinite(result.meanFps)).toBe(true)
    await expect(page.locator('#brightness')).toHaveValue('61')
    samples.push({mode,...result})
  }
  const json=JSON.stringify({kind:'headless-chromium-rAF',samples},null,2)
  console.log(json)
  await info.attach('frame-metrics',{body:json,contentType:'application/json'})
  const fs=await import('node:fs/promises')
  await fs.writeFile(info.outputPath('frame-metrics.json'),json)
})


test('last known valid preferences recover without overwriting the corrupt source',async({page})=>{
  await page.goto('/')
  await page.locator('#brightness').fill('72')
  await page.waitForTimeout(250)
  await page.locator('#brightness').fill('82')
  await page.waitForTimeout(250)
  await page.evaluate(()=>localStorage.setItem('redmi-monitor-studio.preferences.v1','{broken'))
  await page.reload()
  await expect(page.locator('#brightness')).toHaveValue('72')
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await expect(page.getByText('已恢复上一次有效配置。')).toBeVisible()
  expect(await page.evaluate(()=>localStorage.getItem('redmi-monitor-studio.preferences.v1'))).toBe('{broken')
})

test('all seven pages at common logical DPI widths',async({page},info)=>{
  test.setTimeout(120000)
  for(const [width,height] of [[1040,760],[680,520],[390,844]]){
    await page.setViewportSize({width,height})
    await page.goto('/')
    for(const theme of ['light','dark']){
      await page.getByRole('button',{name:'设置',exact:true}).click()
      await page.getByLabel('主题').selectOption(theme)
      for(const [i,name] of ['概览','显示','游戏','音频','系统','自动化','设置'].entries()){
        await page.getByRole('button',{name,exact:true}).click()
        await expect(page.getByRole('heading',{level:1,name,exact:true})).toBeVisible()
        if(name==='系统')await expect(page.getByRole('region',{name:'电脑连接的显示器'})).toBeVisible()
        if(name==='自动化')await expect(page.getByText('试用自动化规则',{exact:true})).toBeVisible()
        {
      const layout=await page.evaluate(()=>({
        scrollWidth:document.documentElement.scrollWidth, viewport:innerWidth,
        overflow:Array.from(document.querySelectorAll<HTMLElement>('main *')).filter(el=>el.getBoundingClientRect().right>innerWidth+1).slice(0,12).map(el=>({tag:el.tagName,class:String(el.className),right:Math.round(el.getBoundingClientRect().right)}))
      }))
      expect(layout.scrollWidth<=layout.viewport+1,JSON.stringify(layout)).toBe(true)
    }
        await page.screenshot({path:info.outputPath('page-'+width+'-'+theme+'-'+i+'.png'),animations:'disabled',fullPage:true})
      }
    }
  }
})


test('native-shaped BLE controls and journal pagination at narrow width',async({page},info)=>{
  test.setTimeout(60000)
  // Local browser IPC fixture: never invokes native services or physical devices.
  await page.addInitScript(()=>{
    const calls:Array<{cmd:string;args:Record<string,unknown>|undefined}>=[]
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'rmsMockCalls',calls)
    const state={source:29,volume:40,backlight:65,muted:false,capabilities:{backlight:{min:1,max:100,step:1,unit:'percent'},volume:{min:0,max:100,step:1,unit:'percent'}},receipt:'1',receiptTtlSeconds:120}
    let hdrActive=false
    const data={
      devices:[{id:'virtual-2025',model:'2025',state,writes:128,fault:'none'}],
      rules:[{id:'long-rule-name-for-layout',target:'virtual-2025',enabled:true,priority:10,trigger:{kind:'foreground_app',value:'a-long-application-name.exe'},action:{kind:'backlight',value:85}}],
      journal:Array.from({length:128},(_,i)=>({sequence:128-i,target:'virtual-2025',rule:'long-rule-name-for-layout',action:{kind:'backlight',value:85},status:i===0?'failed':'confirmed',detail:i===0?'A-long-unbroken-error-value-0123456789012345678901234567890123456789':''})),
      matched:null,storageWarning:null
    }
    Reflect.set(window,'__TAURI_INTERNALS__',{
      invoke:async(cmd:string,args?:Record<string,unknown>)=>{
        calls.push({cmd,args})
        switch(cmd){
          case 'report_ui_ready':case 'sync_window_memory':case 'close_session':return
          case 'shortcut_enabled':return false
          case 'connection_epoch':return '0'
          case 'foreground_status':return {active:false,supported:true,latest:null,changes:0,dispatched:0,dropped:0,error:null}
          case 'time_status':return {active:false,supported:true,minute:720,ticks:0,matched:0,dropped:0,error:null}
          case 'windows_displays':return [{id:'00000000:00000001:1',name:'Fixture Display',nameError:null,color:{mode:'sdr',hdrSupported:true,bitsPerChannel:10,api:'advanced_color_2',error:null}}]
          case 'set_hdr_observer':hdrActive=args?.enabled===true
          // fall through to status: only fixture state is changed
          case 'hdr_status':return {active:hdrActive,supported:true,id:hdrActive?'00000000:00000001:1':null,name:hdrActive?'Fixture Display':null,mode:hdrActive?'sdr':null,samples:hdrActive?1:0,edges:0,matched:0,dropped:0,error:null}
          case 'offline_lab':return data
          case 'scan_ble':return [{address:'AA:BB:CC:DD:EE:FF',name:'Fixture BLE',rssi:-50}]
          case 'probe_ble':return state
          case 'apply_ble':return {...state,backlight:82,volume:25,receipt:'2'}
          default:throw Error('Unexpected fixture IPC: '+cmd)
        }
      }
    })
  })
  await page.setViewportSize({width:390,height:844})
  await page.goto('/')
  await expect(page.getByRole('checkbox',{name:'模拟模式'})).not.toBeChecked()
  await expect(page.getByText('Fixture Display',{exact:true})).toBeVisible()
  await page.getByRole('checkbox',{name:'模拟模式'}).check()
  await page.getByRole('button',{name:'自动化',exact:true}).click()
  await page.getByText('试用自动化规则',{exact:true}).click()
  await expect(page.getByText('模拟显示器 1',{exact:true}).first()).toBeVisible()
  await expect(page.locator('.lab-entry')).toHaveCount(24)
  await expect(page.getByRole('button',{name:'启用 HDR 监听'})).toBeDisabled()
  await page.getByRole('button',{name:'读取显示输出'}).click()
  await page.getByLabel('监听输出').selectOption('00000000:00000001:1')
  await page.getByRole('button',{name:'启用 HDR 监听'}).click()
  await expect(page.getByRole('button',{name:'停止 HDR 监听'})).toBeVisible()
  await expect(page.getByText(/运行中 · Fixture Display · SDR/)).toBeVisible()
  await page.getByRole('button',{name:'停止 HDR 监听'}).click()
  await expect(page.getByRole('button',{name:'启用 HDR 监听'})).toBeVisible()
  const hdrCalls=await page.evaluate(()=> (Reflect.get(window,'rmsMockCalls') as Array<{cmd:string;args:unknown}>).filter(c=>c.cmd==='set_hdr_observer'))
  expect(hdrCalls.map(c=>c.args)).toEqual([{enabled:true,id:'00000000:00000001:1'},{enabled:false,id:null}])
  await expect(page.locator('.lab-entry').first()).toContainText('#128')
  for(let i=0;i<5;i++)await page.getByRole('button',{name:'下一页',exact:true}).click()
  await expect(page.locator('.lab-entry')).toHaveCount(8)
  await expect(page.locator('.lab-entry').last()).toContainText('#1')
  await expect(page.getByRole('button',{name:'下一页',exact:true})).toBeDisabled()
  {
      const layout=await page.evaluate(()=>({
        scrollWidth:document.documentElement.scrollWidth, viewport:innerWidth,
        overflow:Array.from(document.querySelectorAll<HTMLElement>('main *')).filter(el=>el.getBoundingClientRect().right>innerWidth+1).slice(0,12).map(el=>({tag:el.tagName,class:String(el.className),right:Math.round(el.getBoundingClientRect().right)}))
      }))
      expect(layout.scrollWidth<=layout.viewport+1,JSON.stringify(layout)).toBe(true)
    }
  await page.screenshot({path:info.outputPath('native-shaped-journal-narrow.png'),fullPage:true,animations:'disabled'})
  await page.getByRole('checkbox',{name:'模拟模式'}).uncheck()
  const ble=page.getByRole('region',{name:'蓝牙控制'})
  await ble.getByRole('button',{name:'搜索设备'}).click()
  await ble.getByLabel('设备',{exact:true}).selectOption('AA:BB:CC:DD:EE:FF')
  await ble.getByLabel('连接令牌').fill('fixture-token')
  await ble.getByRole('checkbox',{name:'确认设备'}).check()
  await ble.getByRole('button',{name:'连接并读取'}).click()
  await ble.getByRole('checkbox',{name:'允许控制'}).check()
  await page.locator('#ble-backlight').fill('82')
  await page.locator('#ble-volume').fill('25')
  expect(await page.evaluate(()=> (Reflect.get(window,'rmsMockCalls') as Array<{cmd:string}>).filter(c=>c.cmd==='apply_ble').length)).toBe(0)
  await ble.getByLabel('连接令牌').fill('fixture-token')
  await ble.getByRole('checkbox',{name:'确认设备'}).check()
  await ble.getByRole('checkbox',{name:'确认更改'}).check()
  await page.screenshot({path:info.outputPath('native-shaped-ble-narrow.png'),fullPage:true,animations:'disabled'})
  await ble.getByRole('button',{name:'应用（2 项）'}).click()
  await expect(ble.locator('p[role=status]')).toContainText('背光记录已更新，面板亮度待确认。')
  const applies=await page.evaluate(()=> (Reflect.get(window,'rmsMockCalls') as Array<{cmd:string;args:unknown}>).filter(c=>c.cmd==='apply_ble'))
  expect(applies).toHaveLength(1)
  expect(applies[0].args).toMatchObject({confirmed:true,receipt:'1',changes:[{kind:'backlight',expected:65,value:82},{kind:'volume',expected:40,value:25}]})
  {
      const layout=await page.evaluate(()=>({
        scrollWidth:document.documentElement.scrollWidth, viewport:innerWidth,
        overflow:Array.from(document.querySelectorAll<HTMLElement>('main *')).filter(el=>el.getBoundingClientRect().right>innerWidth+1).slice(0,12).map(el=>({tag:el.tagName,class:String(el.className),right:Math.round(el.getBoundingClientRect().right)}))
      }))
      expect(layout.scrollWidth<=layout.viewport+1,JSON.stringify(layout)).toBe(true)
    }
})

test('120 and 160 input events per burst retain final slider value',async({page})=>{
  await page.addInitScript(()=>{
    const original=Storage.prototype.setItem
    let writes=0
    Storage.prototype.setItem=function(key,value){
      if(key==='redmi-monitor-studio.preferences.v1')writes++
      original.call(this,key,value)
    }
    Object.defineProperty(window,'preferenceWrites',{get:()=>writes})
  })
  await page.goto('/')
  await page.getByRole('checkbox',{name:'模拟模式'}).check()
  for(const count of [120,160]){
    const before=await page.evaluate(()=>Number(Reflect.get(window,'preferenceWrites')))
    await page.locator('#brightness').evaluate(async(el,n)=>{
      const input=el as HTMLInputElement
      for(let i=0;i<n;i++){
        input.value=String(1+(i%100))
        input.dispatchEvent(new Event('input',{bubbles:true}))
        await new Promise<void>(resolve=>setTimeout(resolve,Math.floor(1000/n)))
      }
    },count)
    await expect(page.locator('#brightness')).toHaveValue(String(1+(count-1)%100))
    await page.waitForTimeout(300)
    expect((await page.evaluate(()=>Number(Reflect.get(window,'preferenceWrites'))))-before).toBe(1)
  }
})


test('scaled desktop viewports and keyboard controls',async({browser,baseURL},info)=>{
  test.setTimeout(120000)
  // Emulated device pixel ratio; not a physical Windows monitor or refresh-rate test.
  for(const scale of [1.25,1.5,2]){
    const context=await browser.newContext({
      baseURL, viewport:{width:Math.floor(1920/scale),height:Math.floor(1080/scale)},
      deviceScaleFactor:scale, reducedMotion:'reduce'
    })
    try{
      const page=await context.newPage()
      await page.goto('/')
      expect(await page.evaluate(()=>devicePixelRatio)).toBe(scale)
      await page.locator('#brightness').focus()
      const old=Number(await page.locator('#brightness').inputValue())
      await page.keyboard.press('ArrowRight')
      await expect(page.locator('#brightness')).toHaveValue(String(Math.min(100,old+1)))
      for(const name of ['概览','显示','游戏','音频','系统','自动化','设置']){
        await page.getByRole('button',{name,exact:true}).click()
        await expect(page.getByRole('heading',{level:1,name,exact:true})).toBeVisible()
        if(name==='系统')await expect(page.getByRole('region',{name:'电脑连接的显示器'})).toBeVisible()
        if(name==='自动化')await expect(page.getByText('试用自动化规则',{exact:true})).toBeVisible()
        const layout=await page.evaluate(()=>({
          width:innerWidth,scroll:document.documentElement.scrollWidth
        }))
        expect(layout.scroll).toBeLessThanOrEqual(layout.width+1)
        await page.screenshot({path:info.outputPath('dpi-'+scale+'-'+name+'.png'),animations:'disabled',fullPage:true})
      }
    }finally{await context.close()}
  }
})


test('bound read-only picture evidence and export',async({page},info)=>{
  await page.addInitScript(()=>{
    const calls:string[]=[]
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'pictureCalls',calls)
    Reflect.set(window,'__TAURI_INTERNALS__',{
      invoke:async(cmd:string)=>{
        calls.push(cmd)
        switch(cmd){
          case 'report_ui_ready':case 'sync_window_memory':case 'close_session':return
          case 'connection_epoch':return '0'
          case 'diagnose':return {session:1,epoch:'0',bound:true,canSwitch:false,capabilities:{schema:1,model:'Future-Monitor',profile:null,platformProbe:true,pictureEvidence:true,sourceControl:{status:'protocol_unverified',inputs:[]},pictureWrite:false},report:{model:{value:'Future-Monitor'},fingerprint:{value:'fixture/fw'},source:{value:'29'}}}
          case 'picture_evidence':return {schema:1,evidence:'android_global_cache',profile:null,model:'Future-Monitor',presentCount:2,invalidCount:0,firmware:'fixture/fw',context:'stable_cache',source:{status:'present',value:29},pictureMode:{status:'present',value:14},values:{picture_backlight:{status:'present',value:65},xiaomi_picture_backlight:{status:'present',value:66},picture_red_gain:{status:'missing',value:null}},runtimeCapabilities:null,writable:false}
          default:throw Error('Unexpected fixture call '+cmd)
        }
      }
    })
  })
  await page.setViewportSize({width:390,height:844})
  await page.goto('/')
  await expect(page.getByRole('checkbox',{name:'模拟模式'})).not.toBeChecked()
  await page.getByLabel('显示器 IP 地址').fill('192.0.2.1')
  await page.getByRole('button',{name:'连接',exact:true}).click()
  await expect(page.getByText('这台显示器暂不支持切换信号源。')).toBeVisible()
  await expect(page.getByRole('heading',{name:'Future-Monitor'})).toBeVisible()
  await expect(page.getByText('fixture/fw',{exact:true})).toBeHidden()
  await page.getByText('诊断详情',{exact:true}).click()
  await expect(page.getByText('fixture/fw',{exact:true})).toBeVisible()
  await page.getByText('诊断详情',{exact:true}).click()
  await expect(page.getByRole('button',{name:'允许切换'})).toHaveCount(0)
  const panel=page.locator('details[aria-label="画质记录"]')
  await expect(panel).toBeVisible()
  await expect(panel.getByRole('button',{name:'读取画质记录'})).toBeHidden()
  await panel.getByText('画质记录',{exact:true}).click()
  await panel.getByRole('button',{name:'读取画质记录'}).click()
  await expect(panel.getByText('65',{exact:true})).toBeVisible()
  await expect(panel.getByText('66',{exact:true})).toBeVisible()
  await expect(panel.getByText('无记录',{exact:true})).toBeVisible()
  await page.screenshot({path:info.outputPath('picture-evidence-narrow.png'),fullPage:true,animations:'disabled'})
  const download=page.waitForEvent('download')
  await panel.getByRole('button',{name:'导出画质记录'}).click()
  expect((await download).suggestedFilename()).toBe('redmi-picture-evidence.json')
  await page.getByRole('button',{name:'断开连接'}).click()
  await expect(panel).toHaveCount(0)
  const calls=await page.evaluate(()=>Reflect.get(window,'pictureCalls') as string[])
  expect(calls.filter(c=>c==='picture_evidence')).toHaveLength(1)
  expect(calls.some(c=>c==='switch_source'||c==='apply_ble')).toBe(false)
})

test('control dispatch checks the selected adapter and never falls back after a write error', async ({page}) => {
  await page.addInitScript(() => {
    Reflect.set(window, 'isTauri', true)
    Reflect.set(window, 'rmsControlCalls', [])
    Reflect.set(window, '__TAURI_INTERNALS__', {
      invoke: async (command: string, args: unknown) => {
        if (command !== 'switch_source' && command !== 'apply_ble') return
        Reflect.get(window, 'rmsControlCalls').push({command, args})
        if (command === 'switch_source') throw new Error('Fixture: source readback did not confirm')
        return {volume: 45}
      }
    })
  })
  await page.goto('/')
  const outcome = await page.evaluate(async () => {
    const path = '/src/control.ts'
    const {applyControl} = await import(path) as typeof import('../src/control')
    const adb = {
      transport:'adb' as const, source:'HDMI 1' as const, authorized:true,
      connection:{session:7, epoch:'1', bound:true, canSwitch:true, report:{}, capabilities:{
        schema:1 as const,model:'Fixture',profile:'2025' as const,platformProbe:true,pictureEvidence:false,
        sourceControl:{status:'available' as const,inputs:['DP', 'HDMI 1'] as Array<'DP'|'HDMI 1'>},
        pictureWrite:false as const
      }}
    }
    const ble = {
      transport:'ble' as const,address:'AA:BB:CC:DD:EE:FF',token:'fixture-token',confirmed:true,
      observation:{source:null,volume:40,backlight:null,muted:null,receipt:'1',receiptTtlSeconds:120,
        capabilities:{volume:{min:0,max:100,step:1,unit:'percent' as const},backlight:null}},
      changes:[{kind:'volume' as const,expected:40,value:45}]
    }
    const rejects = async (operation: Promise<unknown>) => {
      try { await operation; return false } catch { return true }
    }
    const denied = [
      await rejects(applyControl({...adb,authorized:false})),
      await rejects(applyControl({...adb,source:'USB-C'})),
      await rejects(applyControl({...adb,connection:{...adb.connection,bound:false}})),
      await rejects(applyControl({...ble,observation:{...ble.observation,receipt:''}})),
      await rejects(applyControl({...ble,changes:[{kind:'volume',expected:39,value:45}]})),
      await rejects(applyControl({...ble,changes:[...ble.changes,...ble.changes]})),
      await rejects(applyControl({...ble,changes:[{kind:'backlight',expected:40,value:45}]}))
    ]
    const failedWrite = await rejects(applyControl(adb))
    const callsAfterFailure = Reflect.get(window, 'rmsControlCalls').map(({command}: {command:string}) => command)
    const result = await applyControl(ble)
    return {denied,failedWrite,callsAfterFailure,volume:result.volume,calls:Reflect.get(window, 'rmsControlCalls')}
  })
  expect(outcome.denied).toEqual([true,true,true,true,true,true,true])
  expect(outcome.failedWrite).toBe(true)
  expect(outcome.callsAfterFailure).toEqual(['switch_source'])
  expect(outcome.volume).toBe(45)
  expect(outcome.calls).toEqual([
    {command:'switch_source',args:{sessionId:7,source:23}},
    {command:'apply_ble',args:{address:'AA:BB:CC:DD:EE:FF',token:'fixture-token',
      changes:[{kind:'volume',expected:40,value:45}],receipt:'1',confirmed:true}}
  ])
})

test('desktop starts with the actual display and only offers the connected display inputs', async ({page},info) => {
  await page.addInitScript(()=>{
    Reflect.set(window,'isTauri',true)
    const writes: unknown[] = []
    Reflect.set(window,'nativeSourceWrites',writes)
    Reflect.set(window,'__TAURI_INTERNALS__',{
      invoke:async(cmd:string,args:unknown)=>{
        if(cmd==='windows_displays')return [
          {id:'private-output-id',name:'Desk Display',nameError:null,color:{mode:'hdr',hdrSupported:true,bitsPerChannel:10,api:'private-api',error:null}},
          {id:'second-private-id',name:'Desk Display',nameError:null,color:{mode:'sdr',hdrSupported:true,bitsPerChannel:8,api:'private-api',error:null}}
        ]
        if(cmd==='diagnose')return {session:7,epoch:'0',bound:true,canSwitch:true,capabilities:{
          schema:1,model:'MiTV-MFFU1',profile:'2025',platformProbe:true,pictureEvidence:false,
          sourceControl:{status:'available',inputs:['HDMI 2']},pictureWrite:false
        },report:{model:{value:'MiTV-MFFU1'},source:{value:'24'}}}
        if(cmd==='authorize_source')return true
        if(cmd==='switch_source'){writes.push(args);return 24}
        if(cmd==='connection_epoch')return '0'
        if(cmd==='shortcut_enabled')return false
        return undefined
      }
    })
  })
  await page.setViewportSize({width:1040,height:760})
  await page.goto('/')
  await expect(page.getByRole('heading',{name:'显示器',exact:true})).toBeVisible()
  await expect(page.getByText('Desk Display · 1',{exact:true})).toBeVisible()
  await expect(page.getByText('Desk Display · 2',{exact:true})).toBeVisible()
  await expect(page.getByText(/private-output-id|second-private-id|private-api/)).toHaveCount(0)
  await expect(page.getByRole('checkbox',{name:'模拟模式'})).not.toBeChecked()
  await page.getByRole('button',{name:'设置',exact:true}).click()
  await expect(page.getByLabel('主题')).toBeVisible()
  await page.getByRole('button',{name:'显示器',exact:true}).click()
  await page.getByLabel('显示器 IP 地址').fill('192.0.2.1')
  await page.getByRole('button',{name:'连接',exact:true}).click()
  await expect(page.getByRole('heading',{name:'REDMI G Pro 27U'})).toBeVisible()
  await expect(page.locator('#live-source option')).toHaveText(['HDMI 2'])
  await expect(page.getByRole('button',{name:'切换信号源'})).toBeDisabled()
  await page.getByRole('button',{name:'允许切换',exact:true}).click()
  await page.getByRole('button',{name:'切换信号源'}).click()
  await expect(page.getByText('设备记录为 HDMI 2，实际画面待确认。')).toBeVisible()
  expect(await page.evaluate(()=>Reflect.get(window,'nativeSourceWrites'))).toEqual([{sessionId:7,source:24}])
  await page.screenshot({path:info.outputPath('connected-display.png'),fullPage:true,animations:'disabled'})
})

test('live BLE mute stages a single confirmed write without changing volume', async ({page}) => {
  await page.addInitScript(()=>{
    const writes:unknown[]=[]
    const state={source:29,volume:40,backlight:65,muted:false,capabilities:{
      backlight:{min:1,max:100,step:1,unit:'percent'},
      volume:{min:0,max:100,step:1,unit:'percent'},mute:true},receipt:'1',receiptTtlSeconds:120}
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'muteFixtureWrites',writes)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string,args:unknown)=>{
      switch(cmd){
        case 'windows_displays':return []
        case 'connection_epoch':return '0'
        case 'scan_ble':return [{address:'AA:BB:CC:DD:EE:FF',name:'Fixture BLE',rssi:-50}]
        case 'probe_ble':return state
        case 'apply_ble':
          writes.push(args)
          return {...state,muted:true,receipt:'2',evidence:{mute:'android_audio'}}
        default:return undefined
      }
    }})
  })
  await page.goto('/')
  const ble=page.getByRole('region',{name:'蓝牙控制'})
  await ble.getByRole('button',{name:'搜索设备'}).click()
  await ble.getByLabel('设备',{exact:true}).selectOption('AA:BB:CC:DD:EE:FF')
  await ble.getByLabel('连接令牌').fill('fixture')
  await ble.getByRole('checkbox',{name:'确认设备'}).check()
  await ble.getByRole('button',{name:'连接并读取'}).click()
  await ble.getByRole('checkbox',{name:'允许控制'}).check()
  const mute=ble.getByRole('checkbox',{name:'静音扬声器'})
  await expect(mute).not.toBeChecked()
  await mute.check()
  await ble.locator('#ble-volume').fill('30')
  await expect(ble.getByText(/静音要单独应用/)).toBeVisible()
  await expect(ble.getByRole('button',{name:/应用/})).toBeDisabled()
  await ble.locator('#ble-volume').fill('40')
  await expect(ble.getByRole('button',{name:/应用/})).toBeDisabled()
  expect(await page.evaluate(()=>Reflect.get(window,'muteFixtureWrites'))).toEqual([])
  await ble.getByLabel('连接令牌').fill('fixture')
  await ble.getByRole('checkbox',{name:'确认设备'}).check()
  await ble.getByRole('checkbox',{name:'确认更改'}).check()
  await ble.getByRole('button',{name:'应用（1 项）'}).click()
  await expect(ble.locator('p[role=status]')).toHaveText('静音已从系统音频读回。')
  await expect(mute).toBeChecked()
  await expect(ble.locator('#ble-volume')).toHaveValue('40')
  expect(await page.evaluate(()=>Reflect.get(window,'muteFixtureWrites'))).toEqual([
    {address:'AA:BB:CC:DD:EE:FF',token:'fixture',receipt:'1',confirmed:true,changes:[{kind:'mute',expected:false,value:true}]}
  ])
})
