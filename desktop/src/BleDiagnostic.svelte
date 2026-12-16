<script lang="ts">
  import {invoke} from '@tauri-apps/api/core'
  import {native,sourceName} from './device'
  type Candidate={address:string;name:string;rssi:number|null}
  type State={source:number|null;volume:number|null;backlight:number|null;muted:boolean|null}
  let {disabled=false}: {disabled?:boolean}=$props()
  let candidates=$state<Candidate[]|null>(null)
  let selected=$state('')
  let token=$state('')
  let authorized=$state(false)
  let busy=$state(false)
  let error=$state('')
  let result=$state<State|null>(null)
  let experimental=$state(false)
  let kind=$state<'backlight'|'volume'>('backlight')
  let desired=$state<number|undefined>(undefined)
  let controlConfirmed=$state(false)
  let notice=$state('')
  const expected=$derived(result?.[kind]??null)
  const validChange=$derived(expected!==null && desired!==undefined && Number.isInteger(desired) && desired>=(kind==='backlight'?1:0) && desired<=100)
  function resetControl(){experimental=false;desired=undefined;controlConfirmed=false;notice=''}
  function chooseKind(value:'backlight'|'volume'){kind=value;desired=result?.[value]??undefined;controlConfirmed=false}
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
    try{result=await invoke<State>('probe_ble',{address:selected,token:secret})}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  async function apply(){
    if(!native||busy||disabled||!experimental||!controlConfirmed||!authorized||!selected||!token||!validChange||expected===null||desired===undefined)return
    const change={kind,expected,value:desired}
    const secret=token
    busy=true;error='';notice='';token='';authorized=false;controlConfirmed=false;result=null
    try{
      result=await invoke<State>('apply_ble',{address:selected,token:secret,change,confirmed:true})
      desired=result[kind]??undefined
      notice='伴侣回读已确认，连接已结束。请核对实际显示或音量。'
    }
    catch(e){error=String(e);resetControl()}
    finally{busy=false}
  }
</script>
<section class="panel" aria-label="BLE 通信诊断">
  <div class="panel-heading"><div><h2>BLE 通信诊断</h2><p>实验性 · 兼容自定义 GATT 服务</p></div><button onclick={scan} disabled={!native||busy||disabled}>{busy?'正在处理…':'搜索 BLE 服务'}</button></div>
  <p class="hint">需要显示器端已配置兼容伴侣服务，不代表原厂蓝牙协议。请仅选择自己确认的设备。认证令牌会发送给所选伴侣，不保存、不用于自动配对。BLE 独立于 ADB 绑定，不自动切换通道。实验控制默认关闭，只有已读取并确认的绝对背光、音量参数可修改。</p>
  {#if !native}<p class="hint">需要 Windows 桌面客户端。</p>{/if}
  {#if candidates}
    {#if candidates.length===0}<p class="hint">没有发现兼容服务；请检查显示器端伴侣和蓝牙状态。</p>
    {:else}
      <form class="connect" onsubmit={e=>{e.preventDefault();void probe()}}>
        <label for="ble-target">目标伴侣</label>
        <select id="ble-target" bind:value={selected} disabled={busy||disabled} onchange={()=>{token='';authorized=false;result=null;resetControl()}}><option value="">请选择</option>{#each candidates as c (c.address)}<option value={c.address}>{c.name} · {c.address}</option>{/each}</select>
        <label for="ble-token">认证令牌</label>
        <input id="ble-token" type="password" autocomplete="off" maxlength="113" required bind:value={token} disabled={busy||disabled}/>
        <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={authorized} disabled={busy||disabled}/> 我确认这是自己的兼容伴侣设备</label>
        <button class="primary" type="submit" disabled={!native||busy||disabled||!selected||!token||!authorized}>认证并读取状态</button>
      </form>
    {/if}
  {/if}
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if result}
    <dl class="diagnostics"><div><dt>输入源</dt><dd>{result.source===null?'未知':sourceName(result.source)}</dd></div><div><dt>背光</dt><dd>{result.backlight??'未知'}{result.backlight===null?'':'%'}</dd></div><div><dt>音量</dt><dd>{result.volume??'未知'}{result.volume===null?'':'%'}</dd></div><div><dt>静音</dt><dd>{result.muted===null?'未知':result.muted?'是':'否'}</dd></div></dl>
    <p class="hint">伴侣协议状态回读，连接已结束；不表示画面或扬声器经过实测验证。</p>
    {#if result.backlight!==null||result.volume!==null}
      <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={experimental} disabled={busy||disabled} onchange={()=>{controlConfirmed=false;chooseKind(result?.backlight!==null?'backlight':'volume')}}/> 启用实验性 BLE 数值控制</label>
      {#if experimental}
        <p class="hint">重新认证并确认后才发送单次控制。若设备当前值与上次读取不同，则拒绝写入并要求刷新。</p>
        <form class="connect" onsubmit={e=>{e.preventDefault();void apply()}}>
          <label for="ble-parameter">参数</label>
          <select id="ble-parameter" value={kind} disabled={busy||disabled} onchange={e=>chooseKind(e.currentTarget.value as 'backlight'|'volume')}><option value="backlight" disabled={result.backlight===null}>背光</option><option value="volume" disabled={result.volume===null}>音量</option></select>
          <label for="ble-value">目标值（当前 {expected??'未知'}%）</label>
          <input id="ble-value" type="number" min={kind==='backlight'?1:0} max="100" step="1" required bind:value={desired} disabled={busy||disabled} oninput={()=>controlConfirmed=false}/>
          <label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={controlConfirmed} disabled={busy||disabled}/> 确认执行本次实体设备实验控制</label>
          <p class="hint">请在上方重新输入认证令牌并勾选设备确认。</p>
          <button class="primary" type="submit" disabled={!native||busy||disabled||!experimental||!validChange||!controlConfirmed||!token||!authorized}>应用并回读</button>
        </form>
      {/if}
    {/if}
    {#if notice}<p class="hint" role="status">{notice}</p>{/if}
  {/if}
</section>
