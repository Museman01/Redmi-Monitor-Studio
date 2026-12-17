<script lang="ts">
  import {onMount} from 'svelte'
  import {native,windowsDisplays,outputLabel} from './device'
  import type {WindowsDisplay} from './device'
  let {auto=false}: {auto?:boolean} = $props()
  let outputs=$state<WindowsDisplay[]|null>(null)
  let busy=$state(false)
  let error=$state('')
  const modes={sdr:'SDR',wcg:'广色域 WCG',hdr:'HDR',unknown:'未知'}
  function resolution(v:{width:number;height:number}|null):string{
    return v? v.width+' × '+v.height:'未知'
  }
  function frequency(v:{numerator:number;denominator:number}|null):string{
    if(!v||!Number.isFinite(v.numerator)||!Number.isFinite(v.denominator)||v.numerator<=0||v.denominator<=0)return '未知'
    return (v.numerator/v.denominator).toFixed(2).replace(/\.?0+$/,'')+' Hz'
  }
  const connectorNames:Record<string,string>={internal:'内置',virtual:'虚拟',indirect:'间接连接'}
  async function refresh(){
    if(!native||busy)return
    busy=true; error=''; outputs=null
    try{outputs=await windowsDisplays()}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  onMount(()=>{if(auto&&native)void refresh()})
</script>
<section class="panel" aria-label="电脑连接的显示器">
  <div class="panel-heading"><div><h2>电脑连接的显示器</h2></div><button disabled={!native||busy} onclick={refresh}>{busy?'正在读取…':'刷新列表'}</button></div>
  {#if !native}<p class="hint">需要 Windows 桌面客户端。</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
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
