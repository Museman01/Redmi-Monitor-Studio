<script lang="ts">
  import {invoke} from '@tauri-apps/api/core'
  import {native,sourceName} from './device'
  import type {HostPlan} from './live-rules'
  let {disabled=false}:{disabled?:boolean}=$props()
  type Observation={name:string;volume:number;sources:number[]}
  let ip=$state('')
  let observation=$state<Observation|null>(null)
  let pending=$state<'up'|'down'|null>(null)
  let target=$state<number|undefined>(undefined)
  let pendingTarget=$state<{value:number;viaRule:boolean}|null>(null)
  let ruleGroup=$state('')
  const targetMin=$derived(Math.max(0,(observation?.volume??0)-8))
  const targetMax=$derived(Math.min(100,(observation?.volume??0)+8))
  function validTarget(value:unknown):value is number{
    return !!observation && typeof value==='number' && Number.isInteger(value)
      && value>=targetMin && value<=targetMax && value!==observation.volume
  }
  let busy=$state(false)
  let error=$state('')
  let status=$state('')
  function reset(){observation=null;pending=null;pendingTarget=null;target=undefined;error='';status=''}
  async function inspect(){
    if(!native||busy||disabled||!ip.trim())return
    reset();busy=true
    try{observation=await invoke<Observation>('inspect_lan_remote',{ip:ip.trim()})}
    catch(e){error=String(e)}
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
  async function loadRule(){
    if(!native||busy||disabled||!observation||pending||pendingTarget||!ruleGroup)return
    const prior=observation, group=ruleGroup
    error='';status='';busy=true
    try{
      const p=await invoke<HostPlan>('plan_current_rule_event',{target:group})
      if(observation!==prior||ruleGroup!==group||disabled)return
      if(!Array.isArray(p.actions)||p.actions.length!==1||p.actions[0]?.action?.kind!=='volume')
        throw new Error('只允许载入仅含一个音量动作的规则。没有发送任何按键。')
      const value=p.actions[0].action.value
      if(value===prior.volume){status='当前音量已与规则一致，未发送按键。';return}
      if(!validTarget(value))throw new Error('规则目标超出当前音量 ±8 个百分点，未发送按键。')
      target=value;pendingTarget={value,viaRule:true}
    }catch(e){error=String(e)}
    finally{busy=false}
  }
  type TargetResult={outcome:'reached';volume:number}|{outcome:'stopped';last_read:number|null}
  async function applyTarget(){
    if(!native||busy||disabled||!observation||pending||!pendingTarget||!validTarget(pendingTarget.value))return
    const prior=observation, value=pendingTarget.value
    pendingTarget=null;busy=true;error='';status=''
    try{
      const r=await invoke<TargetResult>('target_lan_volume',
        {ip:ip.trim(),name:prior.name,expected:prior.volume,target:value,confirmed:true})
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
  {#if observation}
    <dl class="diagnostics">
      <div><dt>遥控设备</dt><dd>{observation.name}</dd></div>
      <div><dt>显示器音量</dt><dd>{observation.volume}%</dd></div>
      <div><dt>设备支持的输入</dt><dd>{observation.sources.map(sourceName).join(' / ')}</dd></div>
    </dl>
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
      <div class="connect">
        <label for="mi-lan-rule-group">最近 Windows 事件的规则组</label>
        <select id="mi-lan-rule-group" bind:value={ruleGroup} disabled={busy||disabled||pending!==null||pendingTarget!==null}>
          <option value="">请选择规则组</option>
          <option value="virtual-2025">模拟显示器 1 的规则</option>
          <option value="virtual-2026">模拟显示器 2 的规则</option>
        </select>
        <button disabled={busy||disabled||pending!==null||pendingTarget!==null||!ruleGroup} onclick={loadRule}>载入音量规则</button>
        <p class="hint">只载入最近 Windows 事件匹配的单一音量规则。不会载入切源、背光或混合动作，也不会自动应用。</p>
      </div>
      {#if pendingTarget}
        <p class="hint">{pendingTarget.viaRule?'规则目标：':'手动目标：'}将 {observation.name} 音量从 {observation.volume}% 调到 {pendingTarget.value}%？</p>
        <button disabled={busy||disabled} onclick={applyTarget}>确认目标音量</button>
        <button disabled={busy} onclick={()=>pendingTarget=null}>取消目标</button>
      {/if}
    </details>
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if status}<p class="hint" role="status">{status}</p>{/if}
</section>
