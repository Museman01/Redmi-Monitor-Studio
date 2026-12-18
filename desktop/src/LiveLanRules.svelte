<script lang="ts">
  import {invoke} from '@tauri-apps/api/core'
  import {onMount} from 'svelte'
  import {foregroundStatus,hdrStatus,setForegroundObserver,setHdrObserver,setTimeObserver,timeStatus} from './lab'
  import type {ForegroundStatus,HdrStatus,TimeStatus,Trigger} from './lab'
  import {outputLabel,windowsDisplays} from './device'
  import type {WindowsDisplay} from './device'
  type Rule={id:string;enabled:boolean;priority:number;trigger:Trigger;volume:number}
  type Snapshot={rules:Rule[];storageWarning:string|null}
  type Req={op:'list'}|{op:'save';rule:Rule}|{op:'delete';id:string}
  let {disabled=false, changed=()=>{}}:{disabled?:boolean;changed?:()=>void}=$props()
  let snapshot=$state<Snapshot|null>(null)
  let busy=$state(false)
  let error=$state('')
  let status=$state('')
  let editing=$state<string|null>(null)
  let draft=$state<Rule>({id:'',enabled:true,priority:0,trigger:{kind:'hdr',value:true},volume:45})
  let fg=$state<ForegroundStatus|null>(null)
  let clock=$state<TimeStatus|null>(null)
  let hdr=$state<HdrStatus|null>(null)
  let outputs=$state<WindowsDisplay[]>([])
  let output=$state('')
  let sourcesLoaded=$state(false)
  function setKind(kind:Trigger['kind']){
    if(kind==='hdr')draft.trigger={kind,value:true}
    else if(kind==='foreground_app')draft.trigger={kind,value:''}
    else draft.trigger={kind,value:1200}
  }
  function parseClock(text:string){
    const m=/^(\d{2}):(\d{2})$/.exec(text)
    if(!m||+m[1]>23||+m[2]>59)return
    draft.trigger={kind:'minute',value:+m[1]*60 + +m[2]}
  }
  function clockText(v:number){
    return String(Math.floor(v/60)).padStart(2,'0')+':'+String(v%60).padStart(2,'0')
  }
  function label(t:Trigger){
    return t.kind==='hdr'?(t.value?'HDR 开启':'HDR 关闭'):t.kind==='foreground_app'?'前台应用 '+t.value:clockText(t.value)
  }
  async function run(request:Req){
    if(busy||disabled)return
    busy=true;error='';status=''
    try {
      snapshot=await invoke<Snapshot>('live_lan_volume_rules',{request})
      if(request.op!=='list'){changed();status=request.op==='save'?'规则已保存，未控制显示器。':'规则已删除。';editing=null;draft.id=''}
    }catch(e){error=String(e)}
    finally{busy=false}
  }
  function save(){
    if(!editing && snapshot?.rules.some(r=>r.id===draft.id)){error='已有同名规则，请用编辑。';return}
    void run({op:'save',rule:{...draft,trigger:{...draft.trigger}}})
  }
  function edit(r:Rule){editing=r.id;draft={...r,trigger:{...r.trigger}};error='';status=''}
  function newRule(){editing=null;draft={id:'',enabled:true,priority:0,trigger:{kind:'hdr',value:true},volume:45}}
  async function observers(change?:'foreground'|'time'|'hdr'){
    if(disabled||busy)return
    busy=true;error=''
    try{
      if(change==='foreground')fg=await setForegroundObserver(!fg?.active)
      if(change==='time')clock=await setTimeObserver(!clock?.active)
      if(change==='hdr')hdr=await setHdrObserver(!hdr?.active,hdr?.active?null:output)
      if(change)changed()
      const [f,c,h,d]=await Promise.all([foregroundStatus(),timeStatus(),hdrStatus(),windowsDisplays()])
      fg=f;clock=c;hdr=h;outputs=d;sourcesLoaded=true
      if(h?.active&&h.id)output=h.id
      else if(!d.some(x=>x.id===output))output=''
    }catch(e){error=String(e)}
    finally{busy=false}
  }
  onMount(()=>{void run({op:'list'})})
</script>

<p class="hint">这里的规则只保存触发条件和音量，不绑定设备。匹配后可在下方载入，仍需确认目标设备和音量；不会后台调节。</p>
{#if !snapshot}
  <button disabled={disabled||busy} onclick={()=>run({op:'list'})}>读取生产规则</button>
{:else if snapshot.storageWarning}
  <p class="error" role="alert">{snapshot.storageWarning}</p>
{:else}
  <form class="connect" onsubmit={e=>{e.preventDefault();save()}}>
    <fieldset disabled={disabled||busy}>
      <legend>{editing?'编辑音量规则':'新建音量规则'}</legend>
      <label for="lan-rule-id">规则名称（字母、数字、-、_）</label>
      <input id="lan-rule-id" required maxlength="64" pattern="[A-Za-z0-9_\-]+" bind:value={draft.id} readonly={editing!==null}/>
      <label for="lan-rule-priority">优先级</label><input id="lan-rule-priority" type="number" min="-100" max="100" required bind:value={draft.priority}/>
      <label for="lan-rule-kind">触发类型</label><select id="lan-rule-kind" value={draft.trigger.kind} onchange={e=>setKind(e.currentTarget.value as Trigger['kind'])}>
        <option value="hdr">HDR 状态变化</option><option value="foreground_app">前台程序变化</option><option value="minute">本地时间</option>
      </select>
      {#if draft.trigger.kind==='hdr'}
        <label for="lan-rule-trigger">HDR 条件</label>
        <select id="lan-rule-trigger" value={String(draft.trigger.value)} onchange={e=>draft.trigger={kind:'hdr',value:e.currentTarget.value==='true'}}><option value="true">开启</option><option value="false">关闭</option></select>
      {:else if draft.trigger.kind==='foreground_app'}
        <label for="lan-rule-trigger">应用文件名</label>
        <input id="lan-rule-trigger" placeholder="game.exe" maxlength="128" required bind:value={draft.trigger.value}/>
      {:else}
        <label for="lan-rule-trigger">每日时间</label>
        <input id="lan-rule-trigger" type="time" required step="60" value={clockText(draft.trigger.value)} oninput={e=>parseClock(e.currentTarget.value)}/>
      {/if}
      <label for="lan-rule-volume">规则音量（%）</label><input id="lan-rule-volume" type="number" min="0" max="100" required bind:value={draft.volume}/>
      <label><input type="checkbox" bind:checked={draft.enabled}/>允许载入此规则</label>
      <button type="submit">保存生产音量规则</button>
      {#if editing}<button type="button" onclick={newRule}>取消编辑</button>{/if}
    </fieldset>
  </form>
  <ul>
    {#each snapshot.rules as rule (rule.id)}
      <li>{rule.id} · {label(rule.trigger)} · {rule.volume}% · 优先级 {rule.priority} · {rule.enabled?'可载入':'停用'}
        <button disabled={disabled||busy} aria-label={'编辑音量规则 '+rule.id} onclick={()=>edit(rule)}>编辑</button>
        <button disabled={disabled||busy} aria-label={'删除音量规则 '+rule.id} onclick={()=>run({op:'delete',id:rule.id})}>删除</button>
      </li>
    {/each}
  </ul>
{/if}
{#if status}<p role="status">{status}</p>{/if}
{#if error}<p class="error" role="alert">{error}</p>{/if}
<details class="extra">
  <summary>Windows 触发来源</summary>
  <button disabled={disabled||busy} onclick={()=>observers()}>读取监听状态</button>
  {#if sourcesLoaded}
    <p class="hint">监听只接收 Windows 事件，不会控制显示器。开启后需要等一次新的事件才可载入规则。</p>
    <button disabled={disabled||busy||!fg?.supported} onclick={()=>observers('foreground')}>{fg?.active?'停止':'开启'}前台应用监听</button>
    <button disabled={disabled||busy||!clock?.supported} onclick={()=>observers('time')}>{clock?.active?'停止':'开启'}时间监听</button>
    <label for="lan-rule-hdr-display">HDR 监听的输出</label>
    <select id="lan-rule-hdr-display" bind:value={output} disabled={disabled||busy||hdr?.active}>
      <option value="">请选择</option>
      {#each outputs as d (d.id)}<option value={d.id}>{outputLabel(d,outputs)}</option>{/each}
    </select>
    <button disabled={disabled||busy||!hdr?.supported||(!hdr?.active&&!output)} onclick={()=>observers('hdr')}>{hdr?.active?'停止':'开启'} HDR 监听</button>
  {/if}
</details>
