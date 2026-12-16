<script lang="ts">
  import {native,windowsDisplays} from './device'
  import type {WindowsDisplay} from './device'
  let outputs=$state<WindowsDisplay[]|null>(null)
  let busy=$state(false)
  let error=$state('')
  const modes={sdr:'SDR',wcg:'广色域 WCG',hdr:'HDR',unknown:'未知'}
  async function refresh(){
    if(!native||busy)return
    busy=true; error=''; outputs=null
    try{outputs=await windowsDisplays()}
    catch(e){error=String(e)}
    finally{busy=false}
  }
</script>
<section class="panel" aria-label="Windows 显示输出">
  <div class="panel-heading"><div><h2>Windows 显示输出</h2><p>只读检测操作系统当前的显示色彩模式</p></div><button disabled={!native||busy} onclick={refresh}>{busy?'正在读取…':'读取显示输出'}</button></div>
  <p class="hint">按需读取，不轮询。不代表显示器内部画质状态，不与实体控制绑定。</p>
  {#if !native}<p class="hint">需要 Windows 桌面客户端。</p>{/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if outputs}
    {#each outputs as d (d.id)}
      <div class="output"><div class="output-title"><strong>{d.name}</strong><span class="tag">{modes[d.color.mode]}</span></div>
        <small>{d.id} · {d.color.api}</small>
        <p class="hint">HDR 支持：{d.color.hdrSupported===null?'未知':d.color.hdrSupported?'是':'否'} · 色深：{d.color.bitsPerChannel??'未知'}{d.color.bitsPerChannel===null?'':' bit'}</p>
        {#if d.color.api==='legacy_advanced_color' && d.color.mode==='unknown'}<p class="hint">旧接口无法可靠区分 HDR 和广色域，未推断 HDR 状态。</p>{/if}
        {#if d.color.error}<p class="error">{d.color.error}</p>{/if}
        {#if d.nameError!==null}<p class="hint">设备名称读取失败：{d.nameError}</p>{/if}
      </div>
    {:else}<p class="hint">未检测到活动显示输出。</p>{/each}
  {/if}
</section>
<style>
  .output{border-top:1px solid var(--rim);padding:12px 0;overflow-wrap:anywhere}
  .output-title{display:flex;align-items:center;justify-content:space-between;gap:8px}
  small{display:block;font-size:11px;color:var(--muted);margin-top:5px}
</style>
