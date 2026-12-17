import {expect,test} from '@playwright/test'

test('shows physical signal separately from desktop resolution without inventing missing timings', async ({page})=>{
  await page.addInitScript(()=>{
    const color={mode:'hdr',hdrSupported:true,bitsPerChannel:10,api:'fixture',error:null}
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string)=>{
      if(cmd==='windows_displays')return [
        {id:'redmi',name:'Fixture 4K display',nameError:null,color,signal:{
          desktopResolution:{width:1920,height:1080},signalResolution:{width:3840,height:2160},
          signalRefresh:{numerator:159970,denominator:1000},connector:'DisplayPort'}},
        {id:'other',name:'Fixture missing timing',nameError:null,color,signal:{
          desktopResolution:null,signalResolution:null,signalRefresh:null,connector:null}},
        {id:'legacy',name:'Fixture old backend',nameError:null,color},
        {id:'fixed',name:'Fixture integer timing',nameError:null,color,signal:{
          desktopResolution:{width:1920,height:1080},signalResolution:{width:1920,height:1080},
          signalRefresh:{numerator:60,denominator:1},connector:'HDMI'}},
      ]
      if(cmd==='connection_epoch')return '0'
      return undefined
    }})
  })
  await page.goto('/')
  const displays=page.getByRole('region',{name:'电脑连接的显示器'})
  const output=(name:string)=>displays.locator('.output').filter({hasText:name})
  await expect(output('Fixture 4K display')).toContainText('输出信号：3840 × 2160 · 159.97 Hz · DisplayPort')
  await expect(output('Fixture 4K display')).toContainText('桌面分辨率：1920 × 1080')
  await expect(output('Fixture 4K display')).toContainText('色深：10 bit')
  await expect(output('Fixture missing timing')).toContainText('输出信号：未知 · 未知 · 接口未知')
  await expect(output('Fixture old backend').getByText(/输出信号/)).toHaveCount(0)
  await expect(output('Fixture integer timing')).toContainText('输出信号：1920 × 1080 · 60 Hz · HDMI')
  await expect(output('Fixture integer timing').getByText(/桌面分辨率/)).toHaveCount(0)
})
