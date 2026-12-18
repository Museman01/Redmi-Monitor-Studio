<script lang="ts">
  import {invoke} from '@tauri-apps/api/core'
  import {native,sourceName} from './device'
  let {disabled=false}:{disabled?:boolean}=$props()
  type Observation={name:string;volume:number;sources:number[]}
  let ip=$state('')
  let observation=$state<Observation|null>(null)
  let pending=$state<'up'|'down'|null>(null)
  let busy=$state(false)
  let error=$state('')
  let status=$state('')
  function reset(){observation=null;pending=null;error='';status=''}
  async function inspect(){
    if(!native||busy||disabled||!ip.trim())return
    reset();busy=true
    try{observation=await invoke<Observation>('inspect_lan_remote',{ip:ip.trim()})}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  async function step(){
    if(!native||busy||disabled||!observation||pending===null)return
    const prior=observation
    const up=pending==='up'
    pending=null;busy=true;error='';status=''
    try{
      const volume=await invoke<number>('step_lan_volume',
        {ip:ip.trim(),name:prior.name,expected:prior.volume,up,confirmed:true})
      observation={...prior,volume}
      status='显示器已回报音量 '+volume+'%。'
    }catch(e){observation=null;error=String(e)}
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
    <button disabled={busy||disabled||pending!==null||observation.volume===0} onclick={()=>pending='down'}>降低显示器音量</button>
    <button disabled={busy||disabled||pending!==null||observation.volume===100} onclick={()=>pending='up'}>提高显示器音量</button>
    {#if pending!==null}
      <p class="hint">对 {observation.name} 发送一次{pending==='up'?'提高':'降低'}音量按键？</p>
      <button disabled={busy||disabled} onclick={step}>确认调节音量</button>
      <button disabled={busy} onclick={()=>pending=null}>取消调节</button>
    {/if}
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if status}<p class="hint" role="status">{status}</p>{/if}
</section>
