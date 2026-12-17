import {expect,test} from '@playwright/test'
import {readFile} from 'node:fs/promises'

test('Windows display report exports observations, not native secrets, and never writes',async({page})=>{
  await page.addInitScript(()=>{
    const calls:string[]=[]
    Reflect.set(window,'displayReportCalls',calls)
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string)=>{
      calls.push(cmd)
      if(cmd==='connection_epoch')return '0'
      if(cmd==='windows_displays')return [
        {id:'PRIVATE_ID',name:'PRIVATE_NAME',binding:'PRIVATE_PATH',nameError:null,
          signal:{desktopResolution:{width:1920,height:1080,device:'PRIVATE_DEVICE'},
            signalResolution:{width:3840,height:2160},
            signalRefresh:{numerator:159980,denominator:1000,private:'PRIVATE_TIMING'},connector:'HDMI'},
          color:{mode:'sdr',hdrSupported:true,bitsPerChannel:10,error:null,api:'advanced_color_2',
            hdrControl:{binding:'PRIVATE_TOKEN',enabled:false}}},
        {id:'SECOND_PRIVATE_ID',name:'SECOND_PRIVATE_NAME',nameError:2,
          signal:{desktopResolution:null,signalResolution:null,
            signalRefresh:{numerator:60,denominator:0},connector:'PRIVATE_CONNECTOR'},
          color:{mode:'unknown',hdrSupported:null,bitsPerChannel:null,api:'unavailable',
            error:'PRIVATE_ERROR'}}
      ]
      return undefined
    }})
  })
  await page.goto('/')
  const exportButton=page.getByRole('button',{name:'导出显示诊断'})
  await expect(exportButton).toBeVisible()
  await page.getByRole('button',{name:'开启 Windows HDR'}).click()
  await expect(exportButton).toBeDisabled()
  await page.getByRole('button',{name:'取消',exact:true}).click()
  const before=await page.evaluate(()=>Reflect.get(window,'displayReportCalls').filter((s:string)=>s==='windows_displays'))
  const [download]=await Promise.all([page.waitForEvent('download'),exportButton.click()])
  expect(download.suggestedFilename()).toBe('redmi-windows-display-report.json')
  const raw=await readFile((await download.path())!,'utf8')
  expect(raw).not.toContain('PRIVATE')
  const report=JSON.parse(raw)
  expect(report).toEqual({
    schema:1,kind:'windows_display_snapshot',observedAtUtc:expect.stringMatching(/^\d{4}-\d{2}-\d{2}T.+Z$/),
    displays:[
      {output:1,desktopResolution:{width:1920,height:1080},signalResolution:{width:3840,height:2160},
        signalRefresh:{numerator:159980,denominator:1000},connector:'HDMI',
        colorMode:'sdr',bitsPerChannel:10,hdrSupported:true,hdrControl:'available',colorReadStatus:'current'},
      {output:2,desktopResolution:null,signalResolution:null,signalRefresh:null,connector:null,
        colorMode:'unknown',bitsPerChannel:null,hdrSupported:null,hdrControl:'read_only',colorReadStatus:'unavailable'}
    ],
  })
  const calls=await page.evaluate(()=>Reflect.get(window,'displayReportCalls'))
  expect(calls.filter((s:string)=>s==='windows_displays')).toEqual(before)
  expect(calls).not.toContain('change_windows_hdr')
})
