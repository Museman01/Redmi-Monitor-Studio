<script lang="ts">
  import {invoke} from '@tauri-apps/api/core'
  import {native,sourceName} from './device'
  type Candidate={address:string;name:string;rssi:number|null}
  type Range={min:number;max:number;step:number;unit:'percent'}
  type State={source:number|null;volume:number|null;backlight:number|null;muted:boolean|null;capabilities:{backlight:Range|null;volume:Range|null};receipt:string;receiptTtlSeconds:number}
  let {disabled=false}: {disabled?:boolean}=$props()
  let candidates=$state<Candidate[]|null>(null)
  let selected=$state('')
  let token=$state('')
  let authorized=$state(false)
  let busy=$state(false)
  let error=$state('')
  let result=$state<State|null>(null)
  let experimental=$state(false)
  type Change={kind:'backlight'|'volume';expected:number;value:number}
  let backlight=$state<number|undefined>(undefined)
  let volume=$state<number|undefined>(undefined)
  let controlConfirmed=$state(false)
  let notice=$state('')
  function valid(value:number|undefined,range:Range|null):value is number{return range!==null&&value!==undefined&&Number.isInteger(value)&&value>=range.min&&value<=range.max&&range.step>0&&(value-range.min)%range.step===0}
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
    busy=true;error='';result=null;selected='';token='';authorized=false;candidates=null;resetControl()
    try{candidates=await invoke<Candidate[]>('scan_ble')}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  async function probe(){
    if(!native||busy||disabled||!selected||!token||!authorized)return
    busy=true;error='';result=null;resetControl()
    const secret=token;token='';authorized=false
    try{result=await invoke<State>('probe_ble',{address:selected,token:secret});syncValues()}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  async function apply(){
    if(!native||busy||disabled||!experimental||!controlConfirmed||!authorized||!selected||!token||!validChange||!result)return
    const batch=changes.map(c=>({...c}))
    const receipt=result.receipt
    const secret=token
    busy=true;error='';notice='';token='';authorized=false;controlConfirmed=false;result=null
    try{
      result=await invoke<State>('apply_ble',{address:selected,token:secret,changes:batch,receipt,confirmed:true})
      syncValues()
      notice='已确认，已断开连接。'
    }
    catch(e){error=String(e);resetControl()}
    finally{busy=false}
  }
</script>
<section class="panel" aria-label="BLE 设备控制">
  <div class="panel-heading"><div><h2>BLE 设备控制</h2><p>GATT</p></div><button onclick={scan} disabled={!native||busy||disabled}>{busy?'正在处理…':'搜索设备'}</button></div>
  <p class="hint">需要兼容的 BLE 伴侣服务。</p>
  {#if !native}<p class="hint">需要 Windows 桌面客户端。</p>{/if}
  {#if candidates}
    {#if candidates.length===0}<p class="hint">未发现兼容服务，请检查蓝牙和显示器端服务。</p>
    {:else}
      <form class="connect" onsubmit={e=>{e.preventDefault();void probe()}}>
        <label for="ble-target">设备</label>
        <select id="ble-target" bind:value={selected} disabled={busy||disabled} onchange={()=>{token='';authorized=false;result=null;resetControl()}}><option value="">请选择</option>{#each candidates as c (c.address)}<option value={c.address}>{c.name} · {c.address}</option>{/each}</select>
        <label for="ble-token">认证令牌</label>
        <input id="ble-token" type="password" autocomplete="off" maxlength="113" required bind:value={token} disabled={busy||disabled}/>
        <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={authorized} disabled={busy||disabled}/> 确认设备</label>
        <button class="primary" type="submit" disabled={!native||busy||disabled||!selected||!token||!authorized}>连接并读取</button>
      </form>
    {/if}
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if result}
    <dl class="diagnostics"><div><dt>输入源</dt><dd>{result.source===null?'未知':sourceName(result.source)}</dd></div><div><dt>背光</dt><dd>{result.backlight??'未知'}{result.backlight===null?'':'%'}</dd></div><div><dt>音量</dt><dd>{result.volume??'未知'}{result.volume===null?'':'%'}</dd></div><div><dt>静音</dt><dd>{result.muted===null?'未知':result.muted?'是':'否'}</dd></div></dl>
    <p class="hint">已断开</p>
    {#if result.capabilities.backlight!==null||result.capabilities.volume!==null}
      <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={experimental} disabled={busy||disabled} onchange={syncValues}/> 允许控制</label>
      {#if experimental}
        <form class="connect" onsubmit={e=>{e.preventDefault();void apply()}}>
          {#if result.capabilities.backlight!==null}
            <div class="control-row"><label for="ble-backlight">背光</label><input id="ble-backlight" type="range" min={result.capabilities.backlight.min} max={result.capabilities.backlight.max} step={result.capabilities.backlight.step} bind:value={backlight} style:--progress={progress(backlight,result.capabilities.backlight)} disabled={busy||disabled} oninput={()=>controlConfirmed=false}/><output for="ble-backlight">{backlight}%</output></div>
          {/if}
          {#if result.capabilities.volume!==null}
            <div class="control-row"><label for="ble-volume">音量</label><input id="ble-volume" type="range" min={result.capabilities.volume.min} max={result.capabilities.volume.max} step={result.capabilities.volume.step} bind:value={volume} style:--progress={progress(volume,result.capabilities.volume)} disabled={busy||disabled} oninput={()=>controlConfirmed=false}/><output for="ble-volume">{volume}%</output></div>
          {/if}
          <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={controlConfirmed} disabled={busy||disabled}/> 确认写入</label>
          <p class="hint">重新输入令牌。读取凭证有效期 {result.receiptTtlSeconds} 秒，过期后重新读取。</p>
          <button class="primary" type="submit" disabled={!native||busy||disabled||!experimental||!validChange||!controlConfirmed||!token||!authorized}>应用{changes.length>0?'（'+changes.length+' 项）':''}</button>
        </form>
      {/if}
    {/if}
    {#if notice}<p class="hint" role="status">{notice}</p>{/if}
  {/if}
</section>
