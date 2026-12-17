<script lang="ts">
  import {onMount} from 'svelte'
  import {native,windowsDisplays,outputLabel,changeWindowsHdr} from './device'
  import type {WindowsDisplay} from './device'
  import {displayReport} from './display-report'
  let {auto=false,allowHdr=false}: {auto?:boolean;allowHdr?:boolean} = $props()
  let outputs=$state<WindowsDisplay[]|null>(null)
  let observedAt=$state<string|null>(null)
  let busy=$state(false)
  let error=$state('')
  let status=$state('')
  let pending=$state<{id:string;binding:string;enabled:boolean;label:string}|null>(null)
  const modes={sdr:'SDR',wcg:'广色域 WCG',hdr:'HDR',unknown:'未知'}
  function resolution(v:{width:number;height:number}|null):string{
    return v? v.width+' × '+v.height:'未知'
  }
  function frequency(v:{numerator:number;denominator:number}|null):string{
    if(!v||!Number.isFinite(v.numerator)||!Number.isFinite(v.denominator)||v.numerator<=0||v.denominator<=0)return '未知'
    return (v.numerator/v.denominator).toFixed(2).replace(/\.?0+$/,'')+' Hz'
  }
  const connectorNames:Record<string,string>={internal:'内置',virtual:'虚拟',indirect:'间接连接'}
  async function readOutputs(){
    outputs=await windowsDisplays()
    observedAt=new Date().toISOString()
  }
  function exportReport(){
    if(!native||busy||pending||!outputs||!observedAt)return
    const report=displayReport(outputs,observedAt)
    const url=URL.createObjectURL(new Blob([JSON.stringify(report,null,2)],{type:'application/json'}))
    const download=document.createElement('a')
    download.href=url
    download.download='redmi-windows-display-report.json'
    download.click()
    setTimeout(()=>URL.revokeObjectURL(url),1000)
  }
  async function refresh(){
    if(!native||busy)return
    busy=true; error=''; status=''; pending=null; outputs=null
    try{await readOutputs()}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  function prepare(d:WindowsDisplay){
    if(busy||pending||!allowHdr||!native||!outputs||!d.color.hdrControl)return
    const {binding,enabled}=d.color.hdrControl
    status=''; error=''
    pending={id:d.id,binding,enabled,label:outputLabel(d,outputs)}
  }
  async function apply(){
    if(!native||!allowHdr||busy||!pending)return
    const request=pending
    pending=null; busy=true; outputs=null
    try {
      await changeWindowsHdr(request.id,request.binding,request.enabled,!request.enabled)
      status=request.label+'：Windows HDR 已'+(request.enabled?'关闭':'开启')
    } catch(e) { error=String(e) }
    try { await readOutputs() }
    catch(e) { error=[error,'刷新失败：'+String(e)].filter(Boolean).join('；') }
    finally { busy=false }
  }
  onMount(()=>{if(auto&&native)void refresh()})
</script>
<section class="panel" aria-label="电脑连接的显示器">
  <div class="panel-heading"><div><h2>电脑连接的显示器</h2></div><button disabled={!native||busy} onclick={refresh}>{busy?'处理中…':'刷新列表'}</button></div>
  {#if native && outputs && observedAt}
    <div class="control-row">
      <span class="hint">诊断只记录本次读取的显示参数，不含设备名称和标识。</span>
      <button disabled={busy||pending!==null} onclick={exportReport}>导出显示诊断</button>
    </div>
  {/if}
  {#if !native}<p class="hint">需要 Windows 桌面客户端。</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if status}<p role="status" class="hint">{status}</p>{/if}
  {#if outputs}
    {#each outputs as d (d.id)}
      <div class="output"><div class="output-title"><strong>{outputLabel(d, outputs)}</strong><span class="tag">{modes[d.color.mode]}</span></div>

        <p class="hint">HDR 支持：{d.color.hdrSupported===null?'未知':d.color.hdrSupported?'是':'否'} · 色深：{d.color.bitsPerChannel??'未知'}{d.color.bitsPerChannel===null?'':' bit'}</p>
        {#if d.signal}
          <p class="hint">输出信号：{resolution(d.signal.signalResolution)} · {frequency(d.signal.signalRefresh)} · {d.signal.connector ? connectorNames[d.signal.connector] ?? d.signal.connector : '接口未知'}</p>
          {#if d.signal.desktopResolution && (!d.signal.signalResolution || d.signal.desktopResolution.width!==d.signal.signalResolution.width || d.signal.desktopResolution.height!==d.signal.signalResolution.height)}
            <p class="hint">桌面分辨率：{resolution(d.signal.desktopResolution)}</p>
          {/if}
        {/if}
        {#if native && allowHdr && d.color.hdrControl}
          {#if pending?.id===d.id}
            <p class="hint">确认{pending.enabled?'关闭':'开启'} {pending.label} 的 Windows HDR？画面可能短暂闪黑。</p>
            <button disabled={busy} onclick={apply}>确认{pending.enabled?'关闭':'开启'} HDR</button>
            <button onclick={()=>pending=null}>取消</button>
          {:else}
            <button disabled={busy||pending!==null} onclick={()=>prepare(d)}>{d.color.hdrControl.enabled?'关闭':'开启'} Windows HDR</button>
          {/if}
        {/if}
        {#if d.color.error||d.nameError!==null}<details><summary>查看读取详情</summary>
          {#if d.color.error}<p class="error">{d.color.error}</p>{/if}
          {#if d.nameError!==null}<p class="hint">名称读取失败：{d.nameError}</p>{/if}
        </details>{/if}
      </div>
    {:else}<p class="hint">未检测到活动显示输出。</p>{/each}
  {/if}
</section>
<style>
  .output{border-top:1px solid var(--rim);padding:12px 0;overflow-wrap:anywhere}
  .output-title{display:flex;align-items:center;justify-content:space-between;gap:8px}
</style>
