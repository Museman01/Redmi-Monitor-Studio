<script lang="ts">
  import {onMount} from 'svelte'
  import {native,windowsDisplays,outputLabel} from './device'
  import type {WindowsDisplay} from './device'
  let {auto=false}: {auto?:boolean} = $props()
  let outputs=$state<WindowsDisplay[]|null>(null)
  let busy=$state(false)
  let error=$state('')
  const modes={sdr:'SDR',wcg:'广色域 WCG',hdr:'HDR',unknown:'未知'}
  const hz=new Intl.NumberFormat('zh-CN',{maximumFractionDigits:2,useGrouping:false})
  function refreshText(rate:NonNullable<WindowsDisplay['signal']>['refresh']|undefined):string {
    if(!rate||!Number.isFinite(rate.numerator)||!Number.isFinite(rate.denominator)||rate.numerator<=0||rate.denominator<=0)return '未知'
    return hz.format(rate.numerator/rate.denominator)+' Hz'
  }
  function hdrText(color:WindowsDisplay['color']):string {
    if(color.mode==='hdr')return '开启'
    if(color.mode==='sdr'||color.mode==='wcg')return '关闭'
    return '未知'
  }
  async function refresh(){
    if(!native||busy)return
    busy=true; error=''; outputs=null
    try{outputs=await windowsDisplays()}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  onMount(()=>{
    if(!auto||!native)return
    void refresh()
    let timeout:ReturnType<typeof setTimeout>|undefined
    function refreshWhenVisible(){
      clearTimeout(timeout)
      if(document.visibilityState==='visible')timeout=setTimeout(()=>{
        if(document.visibilityState!=='visible')return
        if(busy)refreshWhenVisible()
        else void refresh()
      },220)
    }
    document.addEventListener('visibilitychange',refreshWhenVisible)
    window.addEventListener('focus',refreshWhenVisible)
    window.addEventListener('resize',refreshWhenVisible)
    return ()=>{
      clearTimeout(timeout)
      document.removeEventListener('visibilitychange',refreshWhenVisible)
      window.removeEventListener('focus',refreshWhenVisible)
      window.removeEventListener('resize',refreshWhenVisible)
    }
  })
</script>
<section class="panel" aria-label="电脑连接的显示器">
  <div class="panel-heading"><div><h2>电脑连接的显示器</h2></div><button disabled={!native||busy} onclick={refresh}>{busy?'正在读取…':'刷新列表'}</button></div>
  {#if !native}<p class="hint">需要 Windows 桌面客户端。</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if outputs}
    {#each outputs as d (d.id)}
      <div class="output"><div class="output-title"><strong>{outputLabel(d, outputs)}</strong><span class="tag">{modes[d.color.mode]}</span></div>

        <dl class="display-status">
          <div><dt>信号分辨率</dt><dd>{d.signal?.resolution ? d.signal.resolution.width+' × '+d.signal.resolution.height : '未知'}</dd></div>
          <div><dt>信号刷新率</dt><dd>{refreshText(d.signal?.refresh)}</dd></div>
          <div><dt>HDR 状态</dt><dd>{hdrText(d.color)}</dd></div>
          <div><dt>HDR 支持</dt><dd>{d.color.hdrSupported===null?'未知':d.color.hdrSupported?'是':'否'}</dd></div>
          <div><dt>色深</dt><dd>{d.color.bitsPerChannel ? d.color.bitsPerChannel+' bit' : '未知'}</dd></div>
        </dl>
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
  .display-status{display:grid;grid-template-columns:repeat(auto-fit,minmax(88px,1fr));gap:8px 16px;margin:9px 0 0}
  .display-status dt{font-size:.8rem;color:var(--muted)}
  .display-status dd{margin:2px 0 0;font-variant-numeric:tabular-nums}
  .output-title{display:flex;align-items:center;justify-content:space-between;gap:8px}
</style>
