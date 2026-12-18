<script lang="ts">
  import {onMount} from 'svelte'
  import {invoke} from '@tauri-apps/api/core'
  import {native,sourceName} from './device'
  import type {HostPlan} from './live-rules'
  let {disabled=false}:{disabled?:boolean}=$props()
  type Observation={name:string;volume:number;sources:number[];menuReceipt?:string}
  let ip=$state('')
  let observation=$state<Observation|null>(null)
  let pending=$state<'up'|'down'|null>(null)
  let target=$state<number|undefined>(undefined)
  let pendingTarget=$state<{value:number;viaRule:boolean;ticket?:string;preset?:string}|null>(null)
  const menuKeys=[['menu','菜单'],['up','上'],['down','下'],['left','左'],['right','右'],['enter','确定'],['back','返回']] as const
  type MenuKey=typeof menuKeys[number][0]
  let menuArmed=$state(false)
  const presetKey='rms:production-lan-volume-presets:v1'
  const maxPresets=12
  type VolumePreset={name:string;volume:number}
  let presets=$state<VolumePreset[]>([])
  let presetName=$state('')
  let selectedPreset=$state('')
  let ruleGroup=$state('')
  let rulesOpened=$state(false)
  let ruleRevision=0
  function rulesChanged(){++ruleRevision;if(pendingTarget?.viaRule)pendingTarget=null}
  const targetMin=$derived(Math.max(0,(observation?.volume??0)-8))
  const targetMax=$derived(Math.min(100,(observation?.volume??0)+8))
  function validTarget(value:unknown):value is number{
    return !!observation && typeof value==='number' && Number.isInteger(value)
      && value>=targetMin && value<=targetMax && value!==observation.volume
  }
  let busy=$state(false)
  let error=$state('')
  let status=$state('')
  function reset(){menuArmed=false;observation=null;pending=null;pendingTarget=null;target=undefined;error='';status=''}
  async function inspect(){
    if(!native||busy||disabled||!ip.trim())return
    reset();busy=true
    try{observation=await invoke<Observation>('inspect_lan_remote',{ip:ip.trim()})}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  async function sendMenu(key:MenuKey){
    if(!native||busy||disabled||!observation?.menuReceipt||!menuArmed||pending||pendingTarget)return
    const prior=observation
    busy=true;error='';status=''
    try{
      await invoke('press_lan_menu_key',{ip:ip.trim(),name:prior.name,sources:prior.sources,key,confirmed:true,receipt:prior.menuReceipt})
      status='显示器遥控服务已接收按键。请看屏幕确认菜单变化。'
    }catch(e){reset();error=String(e)}
    finally{busy=false}
  }
  async function step(){
    if(!native||busy||disabled||!observation||(pending===null||pendingTarget!==null))return
    const prior=observation
    const up=pending==='up'
    pending=null;busy=true;error='';status=''
    try{
      const volume=await invoke<number>('step_lan_volume',
        {ip:ip.trim(),name:prior.name,expected:prior.volume,up,confirmed:true})
      observation={...prior,volume};target=undefined
      status='显示器已回报音量 '+volume+'%。'
    }catch(e){observation=null;error=String(e)}
    finally{busy=false}
  }
  function stageTarget(){
    if(!native||busy||disabled||pending||pendingTarget||!validTarget(target))return
    error='';status='';pendingTarget={value:target,viaRule:false}
  }
  function validPresetName(name:unknown):name is string{
    return typeof name==='string'&&name.trim()===name&&name.length>0&&name.length<=32&&!/[\u0000-\u001f\u007f]/.test(name)
  }
  onMount(()=>{
    if(!native)return
    try {
      const stored=localStorage.getItem(presetKey)
      if(!stored||stored.length>4000)return
      const values:unknown=JSON.parse(stored)
      if(!Array.isArray(values)||values.length>maxPresets)return
      const seen=new Set<string>()
      for(const row of values){
        if(!row||!validPresetName(row.name)||!Number.isInteger(row.volume)||row.volume<0||row.volume>100||seen.has(row.name))return
        seen.add(row.name)
      }
      presets=values.map(({name,volume})=>({name,volume}))
    }catch{/* Corrupt/blocked storage must not create an executable preset. */}
  })
  function persistPresets(next:VolumePreset[]):boolean{
    try{localStorage.setItem(presetKey,JSON.stringify(next));presets=next;return true}
    catch{error='无法保存本地音量预设。';return false}
  }
  function savePreset(){
    if(!native||disabled||busy||!observation||pending||pendingTarget)return
    const name=presetName.trim(), volume=observation.volume
    if(!validPresetName(name)||!Number.isInteger(volume)||volume<0||volume>100)return
    error='';status=''
    if(presets.some(p=>p.name===name)){error='已有同名预设，请换一个名字。';return}
    if(presets.length>=maxPresets){error='最多保存 12 个音量预设。';return}
    if(persistPresets([...presets,{name,volume}])){
      selectedPreset=name;presetName='';status='已保存读到的音量 '+volume+'%，没有调节显示器。'
    }
  }
  function stagePreset(){
    if(!native||disabled||busy||!observation||pending||pendingTarget)return
    const preset=presets.find(p=>p.name===selectedPreset)
    if(!preset)return
    error='';status=''
    if(preset.volume===observation.volume){status='当前音量已和预设一致，未发送按键。';return}
    if(!validTarget(preset.volume)){error='预设与当前音量相差超过 8 个百分点，未发送按键。';return}
    target=preset.volume
    pendingTarget={value:preset.volume,viaRule:false,preset:preset.name}
  }
  function removePreset(){
    if(!native||disabled||busy||pending||pendingTarget||!selectedPreset)return
    if(persistPresets(presets.filter(p=>p.name!==selectedPreset)))selectedPreset=''
  }
  async function loadRule(){
    if(!native||busy||disabled||!observation||pending||pendingTarget||!ruleGroup)return
    const prior=observation, group=ruleGroup, revision=ruleRevision
    error='';status='';busy=true
    try{
      const p=group==='production'
        ? await invoke<HostPlan & {ticket?:string}>('live_lan_volume_rules',{request:{op:'plan',ip:ip.trim(),name:prior.name,expected:prior.volume}})
        : await invoke<HostPlan>('plan_current_rule_event',{target:group})
      if(observation!==prior||ruleGroup!==group||revision!==ruleRevision||disabled)return
      if(Array.isArray(p.actions)&&p.actions.length===0){status='最近的事件没有匹配到音量规则。';return}
      if(!Array.isArray(p.actions)||p.actions.length!==1||p.actions[0]?.action?.kind!=='volume')
        throw new Error('只允许载入仅含一个音量动作的规则。没有发送任何按键。')
      const value=p.actions[0].action.value
      if(value===prior.volume){status='当前音量已与规则一致，未发送按键。';return}
      if(!validTarget(value))throw new Error('规则目标超出当前音量 ±8 个百分点，未发送按键。')
      const ticket='ticket' in p?p.ticket:undefined
      if(group==='production'&&(typeof ticket!=='string'||!ticket)){
        throw new Error('未收到生效的规则凭证，未发送按键。')
      }
      target=value;pendingTarget={value,viaRule:true,...typeof ticket==='string'?{ticket}:{}}
    }catch(e){error=String(e)}
    finally{busy=false}
  }
  type TargetResult={outcome:'reached';volume:number}|{outcome:'stopped';last_read:number|null}
  async function applyTarget(){
    if(!native||busy||disabled||!observation||pending||!pendingTarget||!validTarget(pendingTarget.value))return
    const prior=observation, value=pendingTarget.value, ticket=pendingTarget.ticket
    pendingTarget=null;busy=true;error='';status=''
    try{
      const r=await invoke<TargetResult>('target_lan_volume',
        {ip:ip.trim(),name:prior.name,expected:prior.volume,target:value,confirmed:true,...ticket?{ruleTicket:ticket}:{}})
      if(r.outcome==='reached'&&r.volume===value){
        observation={...prior,volume:r.volume};status='显示器已回报目标音量 '+r.volume+'%。';target=undefined
      }else{
        observation=null;target=undefined
        error='已停止调节，未重发任何按键。'+
          (r.outcome==='stopped'&&r.last_read!==null?'最后一次读取为 '+r.last_read+'%。':'')+'请重新读取设备。'
      }
    }catch(e){observation=null;target=undefined;error=String(e)}
    finally{busy=false}
  }
</script>

<section aria-label="局域网遥控">
  <p class="hint">使用显示器内置的局域网遥控。不需要 ADB 或安装助手。该服务不验证身份，仅在可信局域网使用。</p>
  <form class="connect" onsubmit={e=>{e.preventDefault();void inspect()}}>
    <label for="mi-lan-target">遥控目标 IPv4</label>
    <input id="mi-lan-target" placeholder="192.168.x.x" bind:value={ip} oninput={reset} maxlength="15" disabled={disabled||busy}/>
    <button type="submit" disabled={!native||disabled||busy||!ip.trim()}>读取遥控设备</button>
  </form>
  {#if native}
    <details class="extra" ontoggle={e=>rulesOpened=e.currentTarget.open} aria-label="生产音量规则">
      <summary>生产音量规则</summary>
      {#if rulesOpened}{#await import('./LiveLanRules.svelte')}
        <p class="hint">正在加载…</p>
      {:then mod}
        <mod.default disabled={disabled||busy} changed={rulesChanged}/>
      {:catch}
        <p class="error">无法加载生产音量规则。</p>
      {/await}{/if}
    </details>
  {/if}
  {#if observation}
    <dl class="diagnostics">
      <div><dt>遥控设备</dt><dd>{observation.name}</dd></div>
      <div><dt>显示器音量</dt><dd>{observation.volume}%</dd></div>
      <div><dt>设备支持的输入</dt><dd>{observation.sources.map(sourceName).join(' / ')}</dd></div>
    </dl>
    {#if observation.menuReceipt}<details class="extra" aria-label="原厂菜单遥控" ontoggle={e=>{if(!e.currentTarget.open)menuArmed=false}}>
      <summary>原厂菜单遥控</summary>
      <p class="hint">一次只发一个按键，不会自动导航。请直接看显示器确认效果。这里没有一键切源、VRR 或 320Hz 模式；请勿在这里测试可能导致黑屏的选项。</p>
      <label><input type="checkbox" bind:checked={menuArmed} disabled={disabled||busy}/> 我正看着这台显示器，启用菜单按键</label>
      <div class="connect">
        {#each menuKeys as [key,label] (key)}
          <button type="button" disabled={disabled||busy||!menuArmed||pending!==null||pendingTarget!==null}
            onclick={()=>sendMenu(key)}>{label}</button>
        {/each}
      </div>
    </details>{/if}
    <button disabled={busy||disabled||pending!==null||pendingTarget!==null||observation.volume===0} onclick={()=>pending='down'}>降低显示器音量</button>
    <button disabled={busy||disabled||pending!==null||pendingTarget!==null||observation.volume===100} onclick={()=>pending='up'}>提高显示器音量</button>
    {#if pending!==null}
      <p class="hint">对 {observation.name} 发送一次{pending==='up'?'提高':'降低'}音量按键？</p>
      <button disabled={busy||disabled} onclick={step}>确认调节音量</button>
      <button disabled={busy} onclick={()=>pending=null}>取消调节</button>
    {/if}
    <details class="extra" aria-label="按目标调节音量">
      <summary>按目标调节音量</summary>
      <p class="hint">只接受当前音量 ±8 个百分点内的目标。逐步调节、每步读取设备；断开、超时或越过目标时停止，不反向补偿。</p>
      <form class="connect" onsubmit={e=>{e.preventDefault();stageTarget()}}>
        <label for="mi-lan-volume-target">目标音量（%）</label>
        <input id="mi-lan-volume-target" type="number" min={targetMin} max={targetMax} step="1"
          bind:value={target} disabled={busy||disabled||pending!==null||pendingTarget!==null}/>
        <button type="submit" disabled={busy||disabled||pending!==null||pendingTarget!==null||!validTarget(target)}>准备调到目标</button>
      </form>
      <div class="connect" aria-label="真实音量预设">
        <label for="mi-lan-preset-name">音量预设名称</label>
        <input id="mi-lan-preset-name" maxlength="32" bind:value={presetName}
          disabled={busy||disabled||pending!==null||pendingTarget!==null}/>
        <button type="button" disabled={busy||disabled||pending!==null||pendingTarget!==null||!presetName.trim()}
          onclick={savePreset}>保存当前显示器音量</button>
        {#if presets.length}
          <label for="mi-lan-preset-select">已保存音量预设</label>
          <select id="mi-lan-preset-select" bind:value={selectedPreset} disabled={busy||disabled||pending!==null||pendingTarget!==null}>
            <option value="">请选择预设</option>
            {#each presets as preset (preset.name)}<option value={preset.name}>{preset.name} · {preset.volume}%</option>{/each}
          </select>
          <button type="button" disabled={busy||disabled||pending!==null||pendingTarget!==null||!selectedPreset} onclick={stagePreset}>准备应用预设</button>
          <button type="button" disabled={busy||disabled||pending!==null||pendingTarget!==null||!selectedPreset} onclick={removePreset}>删除音量预设</button>
        {/if}
        <p class="hint">只保存名称和显示器回报的音量，不记录 IP，也不会自动应用。</p>
      </div>
      <div class="connect">
        <label for="mi-lan-rule-group">最近 Windows 事件的规则组</label>
        <select id="mi-lan-rule-group" bind:value={ruleGroup} disabled={busy||disabled||pending!==null||pendingTarget!==null}>
          <option value="">请选择规则组</option>
          <option value="production">生产音量规则</option>
          <option value="virtual-2025">模拟显示器 1 的规则</option>
          <option value="virtual-2026">模拟显示器 2 的规则</option>
        </select>
        <button disabled={busy||disabled||pending!==null||pendingTarget!==null||!ruleGroup} onclick={loadRule}>载入音量规则</button>
        <p class="hint">只载入最近 Windows 事件匹配的单一音量规则。不会载入切源、背光或混合动作，也不会自动应用。</p>
      </div>
      {#if pendingTarget}
        <p class="hint">{pendingTarget.viaRule?'规则目标：':pendingTarget.preset?'预设 '+pendingTarget.preset+'：':'手动目标：'}将 {observation.name} 音量从 {observation.volume}% 调到 {pendingTarget.value}%？</p>
        <button disabled={busy||disabled} onclick={applyTarget}>确认目标音量</button>
        <button disabled={busy} onclick={()=>pendingTarget=null}>取消目标</button>
      {/if}
    </details>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if status}<p class="hint" role="status">{status}</p>{/if}
</section>
