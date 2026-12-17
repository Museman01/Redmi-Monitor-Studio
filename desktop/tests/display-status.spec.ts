import { expect, test } from '@playwright/test'

test('shows the active signal separately from HDR support and refreshes on return',async({page},info)=>{
  await page.addInitScript(()=>{
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'displayReads',0)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string)=>{
      if(cmd!=='windows_displays')return cmd==='connection_epoch'?'0':undefined
      const reads=Number(Reflect.get(window,'displayReads'))+1
      Reflect.set(window,'displayReads',reads)
      const color={mode:reads===1?'sdr':'hdr',hdrSupported:true,bitsPerChannel:10,api:'fixture',error:null}
      return [
        {id:'stable',name:'Test display',nameError:null,color,signal:{resolution:{width:3840,height:2160},refresh:{numerator:60000,denominator:1001}}},
        {id:'virtual',name:'Test virtual output',nameError:null,color:{...color,mode:'unknown',hdrSupported:null,bitsPerChannel:null},signal:null}
      ]
    }})
  })
  await page.setViewportSize({width:390,height:844})
  await page.goto('/')
  const panel=page.getByRole('region',{name:'电脑连接的显示器'})
  await expect(panel.getByText('3840 × 2160',{exact:true})).toBeVisible()
  await expect(panel.getByText('59.94 Hz',{exact:true})).toBeVisible()
  await expect(panel.getByText('是',{exact:true})).toBeVisible()
  await expect(panel.getByText('关闭',{exact:true})).toBeVisible()
  await expect(panel.getByText('10 bit',{exact:true})).toBeVisible()
  await expect(panel.getByRole('definition').filter({hasText:'未知'})).toHaveCount(5)
  await page.evaluate(()=>window.dispatchEvent(new Event('focus')))
  await expect(panel.getByText('开启',{exact:true})).toBeVisible()
  await expect(panel.getByText('关闭',{exact:true})).toHaveCount(0)
  await panel.getByRole('button',{name:'刷新列表'}).click()
  await expect.poll(()=>page.evaluate(()=>Number(Reflect.get(window,'displayReads')))).toBeGreaterThanOrEqual(3)
  for(const width of [390,1280]){
    await page.setViewportSize({width,height:844})
    await expect(panel.getByText('开启',{exact:true})).toBeVisible()
    await expect.poll(()=>page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true)
    await panel.screenshot({path:info.outputPath('windows-signal-'+width+'.png'),animations:'disabled'})
  }
})

