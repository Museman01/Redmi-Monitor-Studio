<script lang="ts">
  import { onMount } from 'svelte'
  import CivilRulePreview from "./CivilRulePreview.svelte"
  import { native, sourceName, windowsDisplays, outputLabel } from './device'
  import type { WindowsDisplay } from './device'
  import { execute, faultNames, statusNames, foregroundStatus, setForegroundObserver, timeStatus, setTimeObserver, hdrStatus, setHdrObserver } from './lab'
  import type { Action, Fault, Request, Rule, Snapshot, Trigger, ForegroundStatus, TimeStatus, HdrStatus } from './lab'

  let data = $state<Snapshot | null>(null)
  let observer = $state<ForegroundStatus | null>(null)
  let clock = $state<TimeStatus | null>(null)
  let hdr = $state<HdrStatus | null>(null)
  let outputs = $state<WindowsDisplay[]>([])
  let outputId = $state('')
  const hdrModes:Record<string,string>={sdr:'SDR',wcg:'WCG',hdr:'HDR',unknown:'未知'}
  let busy = $state(false)
  let rulesMutationEpoch = $state(0)
  let rulesMutating = $state(false)
  const rulePreviewContext = () => ({
    revision: data?.rulesRevision, epoch: rulesMutationEpoch, mutating: rulesMutating
  })
  let error = $state('')
  let draft = $state<Rule>({id:'hdr-brightness',target:'virtual-2025',enabled:true,priority:10,
    trigger:{kind:'hdr',value:true},action:{kind:'backlight',value:85}})
  let event = $state<Trigger>({kind:'hdr',value:true})
  let faultTarget = $state('virtual-2025')
  let fault = $state<Fault>('none')
  let filter = $state('all')
  let logPage=$state(0)
  const PAGE_SIZE=24
  let confirmReset = $state(false)
  let importDocument = $state<string | null>(null)
  const devices = $derived(data?.devices ?? [])
  function displayLabel(id: string): string {
    const index = devices.findIndex(device => device.id === id)
    return index < 0 ? '模拟显示器' : '模拟显示器 '+(index + 1)
  }
  const allowedInputs = $derived(devices.find(device=>device.id===draft.target)?.inputs ?? [29,23,24])
  function chooseTarget(id:string){
    draft.target=id
    const available=devices.find(device=>device.id===id)?.inputs ?? [29,23,24]
    if(draft.action.kind==='source' && !available.includes(draft.action.value)) draft.action={kind:'source',value:available[0]??29}
  }
  const entries = $derived((data?.journal ?? []).filter(e => filter === 'all' || e.target === filter))
  const pageCount=$derived(Math.max(1,Math.ceil(entries.length/PAGE_SIZE)))
  const currentPage=$derived(Math.min(logPage,pageCount-1))
  const visibleEntries=$derived(entries.slice(currentPage*PAGE_SIZE,(currentPage+1)*PAGE_SIZE))
  const faults = Object.entries(faultNames) as [Fault,string][]
  function defaultTrigger(kind: Trigger['kind']): Trigger {
    if(kind === 'hdr') return {kind,value:true}
    if(kind === 'foreground_app') return {kind,value:'game.exe'}
    return {kind,value:1380}
  }
  function actionText(a: Action): string {
    return a.kind === 'source' ? '信号源 '+sourceName(a.value) : (a.kind === 'volume' ? '音量 ' : '亮度 ')+a.value+'%'
  }
  function formatMinute(minute:number):string {
    return String(Math.floor(minute/60)).padStart(2,'0')+':'+String(minute%60).padStart(2,'0')
  }
  function parseMinute(text:string):number|null {
    if(!/^\d{2}:\d{2}$/.test(text))return null
    const [h,m]=text.split(':').map(Number)
    return h<24&&m<60?h*60+m:null
  }
  function triggerText(t: Trigger): string {
    if(t.kind === 'hdr') return t.value ? 'HDR 开启' : 'HDR 关闭'
    if(t.kind === 'foreground_app') return '应用 '+t.value
    return formatMinute(t.value)
  }
  async function run(request: Request) {
    if(!native || busy) return
    const mutatesRules = request.op === 'put_rule' || request.op === 'delete_rule' ||
      request.op === 'import_rules' || request.op === 'reset'
    if (mutatesRules) {
      ++rulesMutationEpoch
      rulesMutating = true
    }
    busy = true; error = ''
    try { data = await execute(request); if(request.op!=='snapshot')logPage=0 }
    catch(e) { error = String(e) }
    finally { if (mutatesRules) rulesMutating = false; busy = false }
  }
  function exportRules() {
    if (!data) return
    const url = URL.createObjectURL(new Blob([JSON.stringify({version:1,rules:data.rules},null,2)],{type:'application/json'}))
    const a = document.createElement('a'); a.href=url; a.download='monitor-studio-offline-rules.json'; a.click()
    setTimeout(()=>URL.revokeObjectURL(url),1000)
  }
  async function chooseImport(e: Event) {
    const el=e.currentTarget as HTMLInputElement
    const file=el.files?.[0]; el.value=''
    if(!file) return
    importDocument=null; error=''
    if(file.size>65536) {error='规则文件过大';return}
    try {importDocument=await file.text()}
    catch(e){error=String(e)}
  }
  function edit(rule: Rule) { draft = { ...rule, trigger:{...rule.trigger}, action:{...rule.action} } }
  function save() { void run({op:'put_rule',rule:{...draft,trigger:{...draft.trigger},action:{...draft.action}}}) }
  async function refreshObserver(enabled?:boolean) {
    if(!native || busy) return
    busy=true; error=''
    try {
      const [nextObserver,nextClock,nextHdr]=await Promise.all([enabled===undefined?foregroundStatus():setForegroundObserver(enabled),timeStatus(),hdrStatus()])
      observer=nextObserver;clock=nextClock;hdr=nextHdr
      if(nextHdr.active&&nextHdr.id)outputId=nextHdr.id
      data = await execute({op:'snapshot'})
    } catch(e) { error=String(e) }
    finally { busy=false }
  }
  async function refreshClock(enabled?:boolean) {
    if(!native||busy)return
    busy=true;error=''
    try{
      clock=enabled===undefined?await timeStatus():await setTimeObserver(enabled)
      data=await execute({op:'snapshot'})
    }catch(e){error=String(e)}
    finally{busy=false}
  }
  async function refreshHdrOutputs(){
    if(!native||busy)return
    busy=true;error=''
    try{
      hdr=await hdrStatus()
      outputs=await windowsDisplays()
      if(hdr.active&&hdr.id)outputId=hdr.id
      else if(!outputs.some(o=>o.id===outputId))outputId=''
    }catch(e){error=String(e)}
    finally{busy=false}
  }
  async function refreshHdr(enabled?:boolean){
    if(!native||busy)return
    busy=true;error=''
    try{
      hdr=enabled===undefined?await hdrStatus():await setHdrObserver(enabled,enabled?outputId:null)
      data=await execute({op:'snapshot'})
    }catch(e){error=String(e)}
    finally{busy=false}
  }
  onMount(() => { if(native) void refreshObserver() })
</script>
<CivilRulePreview ruleContext={rulePreviewContext} devices={devices} supported={native}/>

<section class="panel lab-panel" aria-label="自动化测试">
  <div class="panel-heading"><div><h2>自动化测试</h2></div><span class="tag">模拟</span></div>
  {#if !native}
    <p class="hint">自动化测试需要桌面程序。</p>
  {:else}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#if !data}
      <button disabled={busy} onclick={() => run({op:'snapshot'})}>{busy ? '正在读取…' : '重新读取'}</button>
    {:else}
      <fieldset disabled={busy}>
        <legend class="sr">虚拟设备管理</legend>
        <div class="lab-devices">
          {#each devices as d (d.id)}
            <article class="lab-device" aria-label={d.id}>
              <strong>{displayLabel(d.id)}</strong><small>{faultNames[d.fault]}</small>
              <dl><div><dt>输入</dt><dd>{sourceName(d.state.source)}</dd></div><div><dt>背光</dt><dd>{d.state.backlight}%</dd></div><div><dt>音量</dt><dd>{d.state.volume}%</dd></div><div><dt>写入次数</dt><dd>{d.writes}</dd></div></dl>
            </article>
          {/each}
        </div>
        <h3>规则编辑</h3>
        {#if data.storageWarning}<p class="error" role="alert">规则读取失败：{data.storageWarning}。保存将覆盖原文件。</p>{/if}
        <div class="lab-reset"><button onclick={exportRules}>导出规则</button><label>导入规则<input type="file" accept=".json,application/json" onchange={chooseImport}/></label></div>
        {#if importDocument !== null}
          <div class="lab-reset"><span>使用文件中的规则替换当前全部规则？不会执行任何动作。</span><button onclick={()=>{const document=importDocument;importDocument=null;if(document!==null)void run({op:'import_rules',document})}}>确认导入</button><button onclick={()=>importDocument=null}>取消导入</button></div>
        {/if}
        <p class="hint">同一参数按优先级执行。</p>
        <form class="lab-form" onsubmit={e=>{e.preventDefault();save()}}>
          <label>规则 ID<input required maxlength="64" pattern="[A-Za-z0-9_\-]+" bind:value={draft.id}/></label>
          <label>目标设备<select value={draft.target} onchange={e=>chooseTarget(e.currentTarget.value)}>{#each devices as d}<option value={d.id}>{displayLabel(d.id)}</option>{/each}</select></label>
          <label>优先级<input type="number" required min="-2147483648" max="2147483647" step="1" bind:value={draft.priority}/></label>
          <label class="lab-check"><input class="toggle" type="checkbox" bind:checked={draft.enabled}/> 启用规则</label>
          <label>触发类型<select value={draft.trigger.kind} onchange={e=>draft.trigger=defaultTrigger(e.currentTarget.value as Trigger['kind'])}><option value="hdr">HDR</option><option value="foreground_app">前台应用</option><option value="minute">时间</option></select></label>
          {#if draft.trigger.kind === 'hdr'}
            <label>HDR 条件<select value={String(draft.trigger.value)} onchange={e=>draft.trigger={kind:'hdr',value:e.currentTarget.value==='true'}}><option value="true">开启</option><option value="false">关闭</option></select></label>
          {:else if draft.trigger.kind === 'foreground_app'}
            <label>应用名称<input required maxlength="128" bind:value={draft.trigger.value}/></label>
          {:else}
            <label>每日时间<input required type="time" step="60" value={formatMinute(draft.trigger.value)} oninput={e=>{const v=parseMinute(e.currentTarget.value);if(v!==null)draft.trigger={kind:'minute',value:v}}}/></label>
          {/if}
          <label>操作<select value={draft.action.kind} onchange={e=>{const kind=e.currentTarget.value as Action['kind'];draft.action={kind,value:kind==='source'?29:65}}}><option value="backlight">亮度</option><option value="volume">音量</option><option value="source">信号源</option></select></label>
          {#if draft.action.kind === 'source'}
            <label>输入源<select bind:value={draft.action.value}>{#each allowedInputs as source}<option value={source}>{sourceName(source)}</option>{/each}</select></label>
          {:else}
            <label>参数值<input required type="number" min={draft.action.kind==='volume'?0:1} max="100" step="1" bind:value={draft.action.value}/></label>
          {/if}
          <button class="primary" type="submit">保存规则</button>
        </form>
        {#each data.rules as rule (rule.id)}
          <div class="lab-rule"><div><strong>{rule.id}</strong><small>{rule.target} · {triggerText(rule.trigger)} → {actionText(rule.action)} · P{rule.priority} · {rule.enabled?'启用':'停用'}</small></div><button onclick={()=>edit(rule)} aria-label={'编辑规则 '+rule.id}>编辑</button><button onclick={()=>run({op:'delete_rule',id:rule.id})} aria-label={'删除规则 '+rule.id}>删除</button></div>
        {:else}<p class="hint">无规则</p>{/each}

        <h3>前台应用监听</h3>
        <div class="lab-reset"><button disabled={!observer?.supported} onclick={()=>refreshObserver(!observer?.active)}>{observer?.active?'停止前台监听':'启用前台监听'}</button><button onclick={()=>refreshObserver()}>刷新状态和日志</button></div>
        {#if observer}
          <p class="hint">监听：{observer.active?'运行中':'未开启'} · 当前应用：{observer.latest??'未知'} · 变化 {observer.changes} 次 · 已分发 {observer.dispatched} 次 · 丢弃 {observer.dropped} 次</p>
          {#if observer.error}<p class="error" role="alert">{observer.error}</p>{/if}
        {/if}
        <h3>时间触发</h3>
        <p class="hint">Windows 本地时间</p>
        <div class="lab-reset"><button disabled={!clock?.supported} onclick={()=>refreshClock(!clock?.active)}>{clock?.active?'停止时间触发':'启用时间触发'}</button><button onclick={()=>refreshClock()}>刷新时间状态</button></div>
        {#if clock}
          <p class="hint">{clock.active?'运行中':'已停止'} · 最近读取：{clock.minute===null?'未知':formatMinute(clock.minute)} · 检查 {clock.ticks} 次 · 匹配操作 {clock.matched} 条 · 丢弃 {clock.dropped} 次</p>
          {#if clock.error}<p class="error" role="alert">{clock.error}</p>{/if}
        {/if}
        <h3>HDR 状态监听</h3>
        <p class="hint">只在模拟显示器上试用，不改变实际设置。</p>
        <div class="lab-reset">
          <button onclick={refreshHdrOutputs} disabled={hdr?.active}>读取显示输出</button>
          <button onclick={()=>refreshHdr()}>刷新 HDR 状态</button>
        </div>
        {#if !hdr?.active}
          <label class="lab-filter">监听输出<select bind:value={outputId}>
            <option value="">请选择</option>
            {#each outputs as output (output.id)}
              <option value={output.id}>{outputLabel(output, outputs)}</option>
            {/each}
          </select></label>
        {/if}
        <div class="lab-reset"><button disabled={!hdr?.supported||(!hdr?.active&&!outputId)} onclick={()=>refreshHdr(!hdr?.active)}>{hdr?.active?'停止 HDR 监听':'启用 HDR 监听'}</button></div>
        {#if hdr}
          <p class="hint">{hdr.active?'运行中':'已停止'} · {hdr.name??'未选择'} · {hdrModes[hdr.mode??'unknown']} · 采样 {hdr.samples} 次 · 变化 {hdr.edges} 次 · 匹配 {hdr.matched} 条 · 丢弃 {hdr.dropped} 次</p>
          {#if hdr.error}<p class="error" role="alert">{hdr.error}</p>{/if}
        {/if}
        <h3>事件与故障</h3>
        <form class="lab-form" onsubmit={e=>{e.preventDefault();void run({op:'set_fault',target:faultTarget,fault})}}>
          <label>故障目标<select bind:value={faultTarget}>{#each devices as d}<option value={d.id}>{displayLabel(d.id)}</option>{/each}</select></label>
          <label>故障类型<select bind:value={fault}>{#each faults as [value,label]}<option {value}>{label}</option>{/each}</select></label>
          <button type="submit">设置故障</button>
        </form>
        <form class="lab-form" onsubmit={e=>{e.preventDefault();void run({op:'dispatch',event:{...event}})}}>
          <label>模拟事件<select value={event.kind} onchange={e=>event=defaultTrigger(e.currentTarget.value as Trigger['kind'])}><option value="hdr">HDR</option><option value="foreground_app">前台应用</option><option value="minute">时间</option></select></label>
          {#if event.kind==='hdr'}
            <label>事件状态<select value={String(event.value)} onchange={e=>event={kind:'hdr',value:e.currentTarget.value==='true'}}><option value="true">开启</option><option value="false">关闭</option></select></label>
          {:else if event.kind==='foreground_app'}
            <label>事件应用<input required maxlength="128" bind:value={event.value}/></label>
          {:else}
            <label>事件时间<input required type="time" step="60" value={formatMinute(event.value)} oninput={e=>{const v=parseMinute(e.currentTarget.value);if(v!==null)event={kind:'minute',value:v}}}/></label>
          {/if}
          <button class="primary" type="submit">触发事件</button>
        </form>
        {#if data.matched !== null}<p role="status" class="hint">匹配操作：{data.matched} 条。</p>{/if}
        <div class="panel-heading lab-log-heading"><div><h3>操作日志</h3><p>最近 128 条，仅本次运行</p></div><button onclick={()=>run({op:'clear_journal'})}>清空日志</button></div>
        <label class="lab-filter">筛选设备<select bind:value={filter} onchange={()=>logPage=0}><option value="all">全部</option>{#each devices as d}<option value={d.id}>{displayLabel(d.id)}</option>{/each}</select></label>
        <div class="lab-journal">
          {#each visibleEntries as entry (entry.sequence)}
            <div class="lab-entry"><span>#{entry.sequence} · {displayLabel(entry.target)}<small>{entry.rule} · {actionText(entry.action)}</small></span><span class:failed={entry.status!=='confirmed'} class="lab-status">{statusNames[entry.status]}{entry.detail ? ' · '+entry.detail : ''}</span></div>
          {:else}<p class="hint">暂无操作日志。</p>{/each}
        </div>
        {#if pageCount>1}
          <div class="lab-reset" aria-label="日志分页"><button disabled={currentPage===0} onclick={()=>logPage=currentPage-1}>上一页</button><span>{currentPage+1} / {pageCount} · {entries.length} 条</span><button disabled={currentPage+1>=pageCount} onclick={()=>logPage=currentPage+1}>下一页</button></div>
        {/if}
        <div class="lab-reset">
          {#if confirmReset}
            <span>清除全部模拟规则、状态和日志？</span><button onclick={()=>{confirmReset=false;void run({op:'reset'})}}>确认重置</button><button onclick={()=>confirmReset=false}>取消</button>
          {:else}<button onclick={()=>confirmReset=true}>重置测试</button>{/if}
        </div>
      </fieldset>
    {/if}
  {/if}
</section>

<style>
  fieldset { border:0; padding:0; margin:0; min-width:0; }
  h3 { font-size:14px; margin:24px 0 10px; font-weight:600; }
  small { color:var(--muted); font-size:11px; display:block; overflow-wrap:anywhere; margin-top:4px; }
  .lab-devices { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:10px; }
  .lab-device { padding:14px; border:1px solid var(--rim); border-radius:12px; background:var(--material-strong); min-width:0; }
  dl { display:grid; grid-template-columns:1fr 1fr; gap:12px; margin:12px 0 0; }
  dt { font-size:11px; }
  dd { margin-top:4px; font-weight:600; }
  .lab-form { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:10px; margin:12px 0; align-items:end; }
  .lab-form label { display:grid; gap:6px; font-size:12px; min-width:0; }
  .lab-form input:not([type=checkbox]), .lab-form select { width:100%; min-width:0; }
  .lab-form .lab-check { display:flex; align-items:center; gap:8px; min-height:36px; }
  .lab-form button { justify-self:start; }
  .lab-rule, .lab-entry { display:flex; gap:8px; align-items:center; border-top:1px solid var(--rim); padding:10px 0; }
  .lab-rule>div, .lab-entry>span:first-child { flex:1; min-width:0; overflow-wrap:anywhere; }
  .lab-log-heading { margin-top:20px; margin-bottom:10px; }
  .lab-log-heading h3 { margin:0; }
  .lab-filter { display:flex; align-items:center; gap:10px; font-size:12px; }
  .lab-journal { max-height:320px; overflow-y:auto; margin-top:10px; }
  .lab-status { font-size:12px; color:var(--good); text-align:right; max-width:45%; min-width:0; overflow-wrap:anywhere; }
  .lab-entry>span:first-child { min-width:0; }
  .lab-rule>button { flex-shrink:0; }
  @media(max-width:480px){.lab-entry{display:grid;grid-template-columns:minmax(0,1fr);gap:4px}.lab-status{max-width:100%;text-align:left}.lab-rule{flex-wrap:wrap}.lab-rule>div{flex-basis:100%}}
  .lab-status.failed { color:var(--danger); }
  .lab-reset { margin-top:16px; display:flex; gap:8px; align-items:center; flex-wrap:wrap; min-width:0; }
  .lab-reset>label { display:grid; gap:6px; min-width:0; max-width:100%; }
  .lab-reset input[type=file] { width:100%; min-width:0; max-width:100%; }
  .lab-reset>span { min-width:0; max-width:100%; overflow-wrap:anywhere; }
  .lab-filter { min-width:0; flex-wrap:wrap; }
  .lab-filter select { min-width:0; }
  .lab-device dl { grid-template-columns:repeat(2,minmax(0,1fr)); }
  .lab-device dl>div { min-width:0; overflow-wrap:anywhere; }
  @media(max-width:560px) { .lab-devices,.lab-form { grid-template-columns:1fr; } }
</style>
