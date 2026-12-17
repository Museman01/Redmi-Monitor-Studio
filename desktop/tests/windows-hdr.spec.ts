import {expect, test} from '@playwright/test'

async function fixture(page: import('@playwright/test').Page, fail = false){
  await page.addInitScript(({fail})=>{
    let enabled = false
    const writes:unknown[] = []
    Reflect.set(window,'hdrWrites',writes)
    Reflect.set(window,'isTauri',true)
    Reflect.set(window,'__TAURI_INTERNALS__',{invoke:async(cmd:string,args:unknown)=>{
      if(cmd==='windows_displays')return [
        {id:'a',name:'Redmi HDMI',nameError:null,color:{mode:enabled?'hdr':'sdr',bitsPerChannel:10,
          hdrSupported:true,api:'advanced_color_2',error:null,hdrControl:{binding:'private-key',enabled}},
          signal:{desktopResolution:{width:1920,height:1080},signalResolution:{width:3840,height:2160},
            signalRefresh:{numerator:159980,denominator:1000},connector:'HDMI'}},
        {id:'b',name:'Legacy screen',nameError:null,color:{mode:'unknown',bitsPerChannel:8,
          hdrSupported:null,api:'legacy_advanced_color',error:null}},
        {id:'c',name:'Policy-limited',nameError:null,color:{mode:'sdr',bitsPerChannel:10,
          hdrSupported:true,api:'advanced_color_2',error:null}}
      ]
      if(cmd==='change_windows_hdr'){
        writes.push(args)
        if(fail)throw '无法确认结果'
        enabled=(args as {enabled:boolean}).enabled
      }
      if(cmd==='connection_epoch')return '0'
      if(cmd==='shortcut_enabled')return false
      return undefined
    }})
  },{fail})
  await page.goto('/')
  return page.getByRole('region',{name:'电脑连接的显示器'})
}

test('Windows HDR requires confirmation, is scoped to one output, and refreshes confirmed state',async({page})=>{
  const region=await fixture(page)
  const enable=region.getByRole('button',{name:'开启 Windows HDR',exact:true})
  await expect(enable).toHaveCount(1)
  await expect(region.getByText('输出信号：3840 × 2160 · 159.98 Hz · HDMI')).toBeVisible()
  await expect(region.getByText('private-key')).toHaveCount(0)
  await enable.click()
  await expect(region.getByText(/Redmi HDMI.*短暂闪黑/)).toBeVisible()
  const calls=()=>page.evaluate(()=>Reflect.get(window,'hdrWrites'))
  expect(await calls()).toEqual([])
  await region.getByRole('button',{name:'取消',exact:true}).click()
  expect(await calls()).toEqual([])
  await enable.click()
  await region.getByRole('button',{name:'刷新列表'}).click()
  await expect(region.getByRole('button',{name:'确认开启 HDR'})).toHaveCount(0)
  await enable.click()
  await region.getByRole('button',{name:'确认开启 HDR'}).click()
  await expect(region.getByRole('status')).toHaveText('Redmi HDMI：Windows HDR 已开启')
  await expect(region.getByText('输出信号：3840 × 2160 · 159.98 Hz · HDMI')).toBeVisible()
  await region.getByRole('button',{name:'关闭 Windows HDR',exact:true}).click()
  await region.getByRole('button',{name:'确认关闭 HDR'}).click()
  await expect(region.getByRole('status')).toHaveText('Redmi HDMI：Windows HDR 已关闭')
  expect(await calls()).toEqual([
    {id:'a',binding:'private-key',expected:false,enabled:true},
    {id:'a',binding:'private-key',expected:true,enabled:false},
  ])
})

test('Windows HDR never reports an ambiguous write as applied or retries it',async({page})=>{
  const region=await fixture(page,true)
  await region.getByRole('button',{name:'开启 Windows HDR',exact:true}).click()
  await region.getByRole('button',{name:'确认开启 HDR'}).click()
  await expect(region.getByRole('alert')).toHaveText('无法确认结果')
  await expect(region.getByRole('status')).toHaveCount(0)
  await expect(region.getByRole('button',{name:'开启 Windows HDR',exact:true})).toBeVisible()
  expect(await page.evaluate(()=>Reflect.get(window,'hdrWrites'))).toHaveLength(1)
})

test('desktop demo page stays read-only even when Windows reports HDR controls',async({page})=>{
  await fixture(page)
  await page.getByRole('checkbox',{name:'模拟模式'}).check()
  await page.getByRole('button',{name:'系统',exact:true}).click()
  const region=page.getByRole('region',{name:'电脑连接的显示器'})
  await region.getByRole('button',{name:'刷新列表'}).click()
  await expect(region.getByText('Redmi HDMI',{exact:true})).toBeVisible()
  await expect(region.getByRole('button',{name:'开启 Windows HDR'})).toHaveCount(0)
})
