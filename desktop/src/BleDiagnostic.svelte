<script lang="ts">
  import {invoke} from '@tauri-apps/api/core'
  import {onDestroy} from 'svelte'
  import {native,sourceName} from './device'
  type Candidate={address:string;name:string;rssi:number|null}
  import {applyControl,inControlRange as valid} from './control'
  import type {BleObservation as State,ControlRange as Range,NumericChange as Change} from './control'
  let {disabled=false}: {disabled?:boolean}=$props()
  let candidates=$state<Candidate[]|null>(null)
  let selected=$state('')
  let token=$state('')
  let authorized=$state(false)
  let busy=$state(false)
  let error=$state('')
  let result=$state<State|null>(null)
  let experimental=$state(false)
  let backlight=$state<number|undefined>(undefined)
  let volume=$state<number|undefined>(undefined)
  let controlConfirmed=$state(false)
  let notice=$state('')
  let trayEnabled=$state(false)
  let trayTimer: ReturnType<typeof setTimeout> | undefined
  let closed=false
  function clearTrayTimer() {
    if(trayTimer!==undefined)clearTimeout(trayTimer)
    trayTimer=undefined
  }
  function revokeTray() {
    clearTrayTimer()
    if(trayEnabled)void invoke('disable_tray_controls').catch(()=>{})
    trayEnabled=false
  }
  onDestroy(()=>{closed=true;revokeTray()})
  async function enableTray(){
    if(!native||closed||busy||disabled||trayEnabled||!selected||!token||!authorized||!result||
      (!result.capabilities.backlight&&!result.capabilities.volume))return
    busy=true;error='';notice=''
    const secret=token;token='';authorized=false
    try{
      const next=await invoke<State>('enable_tray_controls',{address:selected,token:secret,confirmed:true})
      if(closed){void invoke('disable_tray_controls').catch(()=>{});return}
      result=next
      syncValues()
      trayEnabled=true
      clearTrayTimer()
      trayTimer=setTimeout(()=>{trayEnabled=false;trayTimer=undefined},Math.min(120,next.receiptTtlSeconds)*1000)
    }
    catch(e){error=String(e);result=null;resetControl()}
    finally{busy=false}
  }
  function progress(value:number|undefined,range:Range):string{return ((value??range.min)-range.min)/Math.max(1,range.max-range.min)*100+'%'}
  const changes=$derived.by(()=>{
    const out:Change[]=[]
    if(!result)return out
    if(result.backlight!==null&&valid(backlight,result.capabilities.backlight)&&backlight!==result.backlight)out.push({kind:'backlight',expected:result.backlight,value:backlight})
    if(result.volume!==null&&valid(volume,result.capabilities.volume)&&volume!==result.volume)out.push({kind:'volume',expected:result.volume,value:volume})
    return out
  })
  const validChange=$derived(result!==null&&changes.length>0&&(result.capabilities.backlight===null||valid(backlight,result.capabilities.backlight))&&(result.capabilities.volume===null||valid(volume,result.capabilities.volume)))
  function syncValues(){backlight=result?.backlight??undefined;volume=result?.volume??undefined;controlConfirmed=false}
  function resetControl(){experimental=false;backlight=undefined;volume=undefined;controlConfirmed=false;notice=''}
  async function scan(){
    if(!native||busy||disabled)return
    revokeTray();busy=true;error='';result=null;selected='';token='';authorized=false;candidates=null;resetControl()
    try{candidates=await invoke<Candidate[]>('scan_ble')}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  async function probe(){
    if(!native||busy||disabled||!selected||!token||!authorized)return
    revokeTray();busy=true;error='';result=null;resetControl()
    const secret=token;token='';authorized=false
    try{result=await invoke<State>('probe_ble',{address:selected,token:secret});syncValues()}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  async function apply(){
    if(!native||busy||disabled||!experimental||!controlConfirmed||!authorized||!selected||!token||!validChange||!result)return
    revokeTray()
    const batch=changes.map(c=>({...c}))
    const observation=result
    const confirmed=controlConfirmed
    const secret=token
    busy=true;error='';notice='';token='';authorized=false;controlConfirmed=false;result=null
    try{
      result=await applyControl({transport:'ble',address:selected,token:secret,observation,changes:batch,confirmed})
      syncValues()
      notice='已应用。'
    }
    catch(e){error=String(e);resetControl()}
    finally{busy=false}
  }
</script>
<section class="panel" aria-label="蓝牙控制">
  <div class="panel-heading"><div><h2>蓝牙控制</h2></div><button onclick={scan} disabled={!native||busy||disabled}>{busy?'正在处理…':'搜索设备'}</button></div>
  <p class="hint">连接兼容的蓝牙显示器后，可调节背光和音量。</p>
  {#if !native}<p class="hint">需要 Windows 桌面客户端。</p>{/if}
  {#if candidates}
    {#if candidates.length===0}<p class="hint">没找到可通过蓝牙控制的显示器。</p>
    {:else}
      <form class="connect" onsubmit={e=>{e.preventDefault();void probe()}}>
        <label for="ble-target">设备</label>
        <select id="ble-target" bind:value={selected} disabled={busy||disabled} onchange={()=>{revokeTray();token='';authorized=false;result=null;resetControl()}}><option value="">请选择</option>{#each candidates as c (c.address)}<option value={c.address}>{c.name} · {c.address}</option>{/each}</select>
        <label for="ble-token">连接令牌</label>
        <input id="ble-token" type="password" autocomplete="off" maxlength="113" required bind:value={token} disabled={busy||disabled}/>
        <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={authorized} disabled={busy||disabled}/> 确认设备</label>
        <button class="primary" type="submit" disabled={!native||busy||disabled||!selected||!token||!authorized}>连接并读取</button>
      </form>
    {/if}
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if result}
    <dl class="diagnostics"><div><dt>输入源</dt><dd>{result.source===null?'未知':sourceName(result.source)}</dd></div><div><dt>背光</dt><dd>{result.backlight??'未知'}{result.backlight===null?'':'%'}</dd></div><div><dt>音量</dt><dd>{result.volume??'未知'}{result.volume===null?'':'%'}</dd></div><div><dt>静音</dt><dd>{result.muted===null?'未知':result.muted?'是':'否'}</dd></div></dl>
    <p class="hint">已读取设备状态</p>
    {#if result.capabilities.backlight!==null||result.capabilities.volume!==null}
      <div class="control-row">
        <span>托盘快捷控制</span>
        {#if trayEnabled}
          <button type="button" onclick={revokeTray} disabled={busy}>关闭托盘控制</button>
        {:else}
          <button type="button" onclick={enableTray} disabled={!native||busy||disabled||!token||!authorized}>启用托盘控制</button>
        {/if}
      </div>
      <p class="hint">{trayEnabled?'已启用，右键点击托盘图标使用。':'再次输入令牌并确认设备，即可在托盘调节支持的项目，最多 2 分钟。'}</p>
      <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={experimental} disabled={busy||disabled} onchange={syncValues}/> 允许控制</label>
      {#if experimental}
        <form class="connect" onsubmit={e=>{e.preventDefault();void apply()}}>
          {#if result.capabilities.backlight!==null}
            <div class="control-row"><label for="ble-backlight">背光</label><input id="ble-backlight" type="range" min={result.capabilities.backlight.min} max={result.capabilities.backlight.max} step={result.capabilities.backlight.step} bind:value={backlight} style:--progress={progress(backlight,result.capabilities.backlight)} disabled={busy||disabled} oninput={()=>controlConfirmed=false}/><output for="ble-backlight">{backlight}%</output></div>
          {/if}
          {#if result.capabilities.volume!==null}
            <div class="control-row"><label for="ble-volume">音量</label><input id="ble-volume" type="range" min={result.capabilities.volume.min} max={result.capabilities.volume.max} step={result.capabilities.volume.step} bind:value={volume} style:--progress={progress(volume,result.capabilities.volume)} disabled={busy||disabled} oninput={()=>controlConfirmed=false}/><output for="ble-volume">{volume}%</output></div>
          {/if}
          <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={controlConfirmed} disabled={busy||disabled}/> 确认更改</label>
          <p class="hint">应用前请确认设备并重新输入令牌。超过 {result.receiptTtlSeconds} 秒需重新读取。</p>
          <button class="primary" type="submit" disabled={!native||busy||disabled||!experimental||!validChange||!controlConfirmed||!token||!authorized}>应用{changes.length>0?'（'+changes.length+' 项）':''}</button>
        </form>
      {/if}
    {/if}
    {#if notice}<p class="hint" role="status">{notice}</p>{/if}
  {/if}
</section>
