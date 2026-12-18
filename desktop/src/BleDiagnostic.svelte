<script lang="ts">
  import {invoke} from '@tauri-apps/api/core'
  import {native,sourceName} from './device'
  type Candidate={address:string;name:string;rssi:number|null}
  import {applyControl,availableBleSources,inControlRange as valid} from './control'
  import type {BleObservation as State,ControlRange as Range,BleChange as Change} from './control'
  import {captureLivePreset, livePresetKey, planLivePreset, readLivePresets} from './live-presets'
  import type {LivePreset} from './live-presets'
  import {stageHostPlan} from './live-rules'
  import type {HostPlan} from './live-rules'
  import {bleBasis,bleReadback,bleUncertain,type BleEntry} from './ble-evidence'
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
  let muted=$state<boolean|undefined>(undefined)
  let source=$state<number|undefined>(undefined)
  const sources=$derived(result?availableBleSources(result):[])
  let controlConfirmed=$state(false)
  let notice=$state.raw<BleEntry[]>([])
  let liveJournal=$state.raw<Array<{id:number;entries:BleEntry[]}>>([])
  let journalId=0
  function log(entries:BleEntry[]){
    liveJournal=[{id:++journalId,entries},...liveJournal].slice(0,16)
  }
  let ruleGroup=$state('')
  let ruleStatus=$state('')
  let ruleSummary=$state('')
  function formatTrigger(t:HostPlan['trigger']):string{
    if(t.kind==='hdr')return t.value?'Windows HDR 开启':'Windows HDR 关闭'
    if(t.kind==='foreground_app')return '前台应用 '+t.value
    return '本地时间 '+String(Math.floor(t.value/60)).padStart(2,'0')+':'+String(t.value%60).padStart(2,'0')
  }
  async function loadRules(){
    if(!result||!experimental||busy||disabled||!ruleGroup)return
    const target=ruleGroup
    const prior=result
    controlConfirmed=false;busy=true;ruleStatus='';ruleSummary=''
    try{
      const plan=await invoke<HostPlan>('plan_current_rule_event',{target})
      if(result!==prior||target!==ruleGroup||!experimental||disabled)return
      const planned=stageHostPlan(plan,prior)
      syncValues()
      for(const c of planned){
        if(c.kind==='backlight')backlight=c.value
        if(c.kind==='volume')volume=c.value
        if(c.kind==='source')source=c.value
      }
      ruleSummary=formatTrigger(plan.trigger)+(plan.actions.length?' · '+plan.actions.map(r=>r.id).join('、'):'')
      ruleStatus=planned.length?'已载入待确认的更改，未写入设备。':
        plan.actions.length?'本次设备回报已与规则一致。':'此次 Windows 事件没有匹配此规则组。'
    }catch(e){
      if(result===prior)syncValues()
      ruleStatus=e instanceof Error?e.message:String(e)
    }finally{busy=false}
  }
  function loadPresets(): {presets:LivePreset[]; error:string} {
    try{return {presets:readLivePresets(localStorage.getItem(livePresetKey)),error:''}}
    catch{return {presets:[],error:'真机预设无法读取，未覆盖原文件。'}}
  }
  const stored=loadPresets()
  let livePresets=$state<LivePreset[]>(stored.presets)
  let presetStorageBlocked=Boolean(stored.error)
  let livePresetName=$state('')
  let presetStatus=$state(stored.error)
  function savePreset(){
    if(!result||busy||disabled||presetStorageBlocked)return
    try{
      const preset=captureLivePreset(livePresetName,result)
      if(livePresets.some(p=>p.name===preset.name))throw new Error('真机预设名称已存在。')
      if(livePresets.length>=20)throw new Error('最多保存 20 个真机预设。')
      const next=[...livePresets,preset]
      localStorage.setItem(livePresetKey,JSON.stringify(next))
      livePresets=next;livePresetName='';presetStatus='已保存设备回报的数值。'
    }catch(e){presetStatus=e instanceof Error?e.message:'无法保存真机预设。'}
  }
  function stagePreset(preset:LivePreset){
    if(!result||!experimental||busy||disabled)return
    controlConfirmed=false
    try{
      const planned=planLivePreset(preset,result)
      syncValues()
      for(const c of planned){if(c.kind==='backlight')backlight=c.value;else volume=c.value}
      presetStatus=planned.length?'已载入待确认的更改，尚未写入。':'本次设备回报已与预设一致。'
    }catch(e){presetStatus=e instanceof Error?e.message:'无法载入真机预设。'}
  }
  function progress(value:number|undefined,range:Range):string{return ((value??range.min)-range.min)/Math.max(1,range.max-range.min)*100+'%'}
  const changes=$derived.by(()=>{
    const out:Change[]=[]
    if(!result)return out
    if(result.backlight!==null&&valid(backlight,result.capabilities.backlight)&&backlight!==result.backlight)out.push({kind:'backlight',expected:result.backlight,value:backlight})
    if(result.volume!==null&&valid(volume,result.capabilities.volume)&&volume!==result.volume)out.push({kind:'volume',expected:result.volume,value:volume})
    if(result.capabilities.mute===true&&result.muted!==null&&typeof muted==='boolean'&&muted!==result.muted)out.push({kind:'mute',expected:result.muted,value:muted})
    if(result.source!==null&&source!==undefined&&sources.includes(source)&&source!==result.source)out.push({kind:'source',expected:result.source,value:source})
    return out
  })
  const mixedSource=$derived(changes.length>1&&changes.some(c=>c.kind==='source'))
  const mixedMute=$derived(changes.length>1&&changes.some(c=>c.kind==='mute'))
  const validChange=$derived(result!==null&&changes.length>0&&!mixedSource&&!mixedMute&&(result.capabilities.backlight===null||valid(backlight,result.capabilities.backlight))&&(result.capabilities.volume===null||valid(volume,result.capabilities.volume)))
  function syncValues(){backlight=result?.backlight??undefined;volume=result?.volume??undefined;muted=result?.muted??undefined;source=result?.source??undefined;controlConfirmed=false}
  function resetControl(){ruleGroup='';ruleStatus='';ruleSummary='';experimental=false;backlight=undefined;volume=undefined;muted=undefined;source=undefined;controlConfirmed=false;notice=[]}
  async function scan(){
    if(!native||busy||disabled)return
    busy=true;error='';result=null;selected='';liveJournal=[];token='';authorized=false;candidates=null;resetControl()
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
    const observation=result
    const confirmed=controlConfirmed
    const secret=token
    busy=true;error='';notice=[];token='';authorized=false;controlConfirmed=false;result=null
    try{
      const after=await applyControl({transport:'ble',address:selected,token:secret,observation,changes:batch,confirmed})
      const entries=bleReadback(batch,after)
      result=after
      syncValues()
      notice=entries
      log(entries)
    }
    catch(e){error=String(e);resetControl();log(bleUncertain(batch))}
    finally{busy=false}
  }
</script>
<section class="panel" aria-label="蓝牙控制">
  <div class="panel-heading"><div><h2>蓝牙控制</h2></div><button onclick={scan} disabled={!native||busy||disabled}>{busy?'正在处理…':'搜索设备'}</button></div>
  <p class="hint">显示器需开启兼容的蓝牙控制服务。</p>
  {#if !native}<p class="hint">需要 Windows 桌面客户端。</p>{/if}
  {#if candidates}
    {#if candidates.length===0}<p class="hint">没找到可通过蓝牙控制的显示器。</p>
    {:else}
      <form class="connect" onsubmit={e=>{e.preventDefault();void probe()}}>
        <label for="ble-target">设备</label>
        <select id="ble-target" bind:value={selected} disabled={busy||disabled} onchange={()=>{token='';authorized=false;result=null;liveJournal=[];resetControl()}}><option value="">请选择</option>{#each candidates as c (c.address)}<option value={c.address}>{c.name} · {c.address}</option>{/each}</select>
        <label for="ble-token">连接令牌</label>
        <input id="ble-token" type="password" autocomplete="off" maxlength="113" required bind:value={token} disabled={busy||disabled}/>
        <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={authorized} disabled={busy||disabled}/> 确认设备</label>
        <button class="primary" type="submit" disabled={!native||busy||disabled||!selected||!token||!authorized}>连接并读取</button>
      </form>
    {/if}
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if result}
    <dl class="diagnostics"><div><dt>保存的输入源</dt><dd>{result.source===null?'未知':sourceName(result.source)}</dd></div><div><dt>保存的背光</dt><dd>{result.backlight??'未知'}{result.backlight===null?'':'%'}</dd></div><div><dt>音量</dt><dd>{result.volume??'未知'}{result.volume===null?'':'%'}</dd></div><div><dt>静音</dt><dd>{result.muted===null?'未知':result.muted?'是':'否'}</dd></div></dl>
    <p class="hint">状态来自蓝牙设备回报。背光和输入源的记录不等于面板已经生效。{bleBasis('volume',result)==='android_audio'||bleBasis('mute',result)==='android_audio'?'音量／静音来自系统音频。':''}</p>
    <p class="hint">已断开</p>
    {#if result.capabilities.backlight!==null||result.capabilities.volume!==null||livePresets.length>0}
      <details class="extra">
        <summary>真机背光与音量预设</summary>
        <p class="hint">保存蓝牙设备回报的背光和音量。不包含模拟画质、HDR、输入源或静音。</p>
        <form class="connect" onsubmit={e=>{e.preventDefault();savePreset()}}>
          <label for="live-preset-name">真机预设名称</label>
          <input id="live-preset-name" maxlength="24" bind:value={livePresetName} disabled={busy||disabled||presetStorageBlocked}/>
          <button type="submit" disabled={busy||disabled||presetStorageBlocked||!livePresetName.trim()}>保存读回值</button>
        </form>
        {#each livePresets as p (p.name)}
          <button disabled={!experimental||busy||disabled} onclick={()=>stagePreset(p)}>载入 {p.name}</button>
        {/each}
        {#if presetStatus}<p class="hint" aria-live="polite">{presetStatus}</p>{/if}
      </details>
    {/if}
    {#if result.capabilities.backlight!==null||result.capabilities.volume!==null||result.capabilities.mute===true||sources.length>0}
      <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={experimental} disabled={busy||disabled} onchange={syncValues}/> 允许控制</label>
      {#if experimental}
        <details class="extra">
          <summary>使用最近的 Windows 规则触发</summary>
          <p class="hint">先在模拟模式的自动化页编辑规则、开启 Windows 监听。这里的规则组不是设备；请选择要应用到当前已确认蓝牙设备的规则组。模拟触发不会出现在这里。</p>
          <label for="ble-live-rule-group">规则组</label>
          <select id="ble-live-rule-group" bind:value={ruleGroup} disabled={busy||disabled} onchange={()=>{ruleStatus='';ruleSummary='';syncValues()}}>
            <option value="">请选择规则组</option>
            <option value="virtual-2025">模拟显示器 1 的规则</option>
            <option value="virtual-2026">模拟显示器 2 的规则</option>
          </select>
          <button disabled={!ruleGroup||busy||disabled} onclick={loadRules}>载入触发规则</button>
          {#if ruleSummary}<p class="hint">{ruleSummary}</p>{/if}
          {#if ruleStatus}<p class="hint" aria-live="polite">{ruleStatus}</p>{/if}
        </details>
        <form class="connect" onsubmit={e=>{e.preventDefault();void apply()}}>
          {#if result.capabilities.backlight!==null}
            <div class="control-row"><label for="ble-backlight">背光</label><input id="ble-backlight" type="range" min={result.capabilities.backlight.min} max={result.capabilities.backlight.max} step={result.capabilities.backlight.step} bind:value={backlight} style:--progress={progress(backlight,result.capabilities.backlight)} disabled={busy||disabled} oninput={()=>controlConfirmed=false}/><output for="ble-backlight">{backlight}%</output></div>
          {/if}
          {#if result.capabilities.volume!==null}
            <div class="control-row"><label for="ble-volume">音量</label><input id="ble-volume" type="range" min={result.capabilities.volume.min} max={result.capabilities.volume.max} step={result.capabilities.volume.step} bind:value={volume} style:--progress={progress(volume,result.capabilities.volume)} disabled={busy||disabled} oninput={()=>controlConfirmed=false}/><output for="ble-volume">{volume}%</output></div>
          {/if}
          {#if result.capabilities.mute===true&&result.muted!==null}
            <label class="mode-switch"><input type="checkbox" class="toggle" checked={muted===true} disabled={busy||disabled} onchange={e=>{muted=e.currentTarget.checked;controlConfirmed=false}}/> 静音扬声器</label>
          {/if}
          {#if sources.length>0&&result.source!==null}
            <label for="ble-source">蓝牙目标信号源</label>
            <select id="ble-source" bind:value={source} disabled={busy||disabled} onchange={()=>controlConfirmed=false}>
              {#if !sources.includes(result.source)}<option value={result.source} disabled>{sourceName(result.source)}（当前记录）</option>{/if}
              {#each sources as id}<option value={id}>{sourceName(id)}</option>{/each}
            </select>
          {/if}
          {#if mixedSource}<p class="hint">切换信号源要单独应用。请先撤销信号源或其他未应用的更改。</p>
          {:else if mixedMute}<p class="hint">静音要单独应用。请先撤销静音或其他未应用的更改。</p>{/if}
          <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={controlConfirmed} disabled={busy||disabled}/> 确认更改</label>
          <p class="hint">应用前请确认设备并重新输入令牌。超过 {result.receiptTtlSeconds} 秒需重新读取。</p>
          <button class="primary" type="submit" disabled={!native||busy||disabled||!experimental||!validChange||!controlConfirmed||!token||!authorized}>应用{changes.length>0?'（'+changes.length+' 项）':''}</button>
        </form>
      {/if}
    {/if}
    {#if notice.length}<p class="hint" role="status">{notice.map(entry=>entry.text).join(' ')}</p>{/if}
  {/if}
  {#if liveJournal.length}
    <details class="extra" aria-label="本次蓝牙操作记录">
      <summary>本次蓝牙操作记录</summary>
      <p class="hint">只保留当前设备本次会话的最近 16 次操作，不保存令牌。</p>
      <ol>
        {#each liveJournal as row (row.id)}
          <li>{row.entries.map(entry=>entry.text).join(' ')}</li>
        {/each}
      </ol>
    </details>
  {/if}
</section>
