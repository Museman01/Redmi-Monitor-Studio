<script lang="ts">
  import { tick } from 'svelte'
  import { native, diagnose, sourceName, initial, previewInputs, displayName, shortcutEnabled, setWindowShortcut, discoverAdb, closeSession, authorizeSource, vendorProbe, syncWindowMemory, connectionEpoch, pictureEvidence } from './device'
  import { applyControl, canControlSource } from './control'
  import { loadRememberedMonitor, rememberedMonitor, saveRememberedMonitor } from './rememberedMonitor'
  import type { RememberedMonitor } from './rememberedMonitor'
  import type { LiveConnection, Input, Discovery, VendorProbe, PictureEvidence, CacheValue } from './device'
  import { builtins, picture, presetName, loadPreferences, savePreferences, parsePreferences } from './preferences'
  import type { Theme, Effects, Preset, Preferences } from './preferences'
  // Optional pages are loaded only when visited; Vite caches the chunks.

  const pages = [
    ['overview', '概览', 'M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z'],
    ['display', '显示', 'M3 4h18v13H3z M12 17v4 M8 21h8'],
    ['game', '游戏', 'M6 7h12c3 0 5 9 3 10-2 2-4-3-6-3H9c-2 0-4 5-6 3-2-1 0-10 3-10z M7 9v4 M5 11h4 M16 10h.01 M19 12h.01'],
    ['audio', '音频', 'M3 9h4l5-4v14l-5-4H3z M16 9a4 4 0 0 1 0 6 M19 6a8 8 0 0 1 0 12'],
    ['system', '系统', 'M5 4h14v16H5z M8 8h8 M8 12h8 M8 16h4'],
    ['automation', '自动化', 'M13 2 4 13h7l-1 9 10-12h-8z'],
    ['settings', '设置', 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z M12 2v3 M12 19v3 M2 12h3 M19 12h3 M5 5l2 2 M17 17l2 2 M5 19l2-2 M17 7l2-2']
  ] as const
  type Page = typeof pages[number][0]
  let page = $state<Page>('overview')
  let demo = $state(!native)
  const liveSections = [
    ['signal-source', '信号源', pages[1][2]],
    ['brightness-volume', '亮度与音量', pages[3][2]],
    ['picture-record', '画质记录', pages[0][2]]
  ] as const
  async function jumpToLiveSection(id: typeof liveSections[number][0]) {
    page = 'overview'
    await tick()
    const heading = document.getElementById(id)
    heading?.focus({ preventScroll: true })
    heading?.scrollIntoView({ block: 'start' })
  }
  function openSimulation() {
    invalidate()
    demo = true
    page = 'overview'
  }
  let labOpened = $state(false)
  const loaded = loadPreferences()
  let theme = $state<Theme>(loaded.value.theme)
  let effects = $state<Effects>(loaded.value.effects)
  let device = $state(loaded.value.device)
  let customPresets = $state.raw<Preset[]>(loaded.value.presets)
  let localWarning = $state(loaded.warning)
  let presetError = $state('')
  let presetDraft = $state('')
  let backupMessage = $state('')
  let shortcut = $state(false)
  let shortcutBusy = $state(false)
  let shortcutMessage = $state('')
  $effect(() => {
    if (native && page === 'settings') void shortcutEnabled().then(value => shortcut = value).catch(() => {})
  })
  async function toggleShortcut() {
    if (!native || shortcutBusy) return
    shortcutBusy = true
    shortcutMessage = ''
    try { shortcut = await setWindowShortcut(!shortcut) }
    catch (e) { shortcutMessage = '快捷键注册失败：' + String(e) }
    finally { shortcutBusy = false }
  }
  const allPresets = $derived([...builtins, ...customPresets])
  const selectedPreset = $derived(allPresets.find(p =>
    Object.entries(p.picture).every(([key, value]) => device[key as keyof typeof device] === value)
  )?.name ?? '自定义')

  function snapshot(): Preferences {
    return { version: 2, theme, effects, device: { ...device }, presets: customPresets.map(p => ({ name: p.name, picture: { ...p.picture } })) }
  }
  // Track small scalar state and the immutable preset array, but build the
  // snapshot only once input settles. Identical saves are skipped.
  let lastSaved = JSON.stringify(loaded.value)
  function flushPreferences() {
    try {
      const data = JSON.stringify(snapshot())
      if(data === lastSaved)return
      savePreferences(data)
      lastSaved = data
    } catch { localWarning = '本地配置无法保存；可导出备份。' }
  }
  $effect(() => {
    // Synchronous reads register dependencies; no deep preset copy here.
    void theme; void effects; void Object.values(device); void customPresets
    const timer = window.setTimeout(flushPreferences, 180)
    return () => window.clearTimeout(timer)
  })
  let visible = $state(document.visibilityState !== 'hidden')
  $effect(() => {
    const hidden = () => {
      visible=document.visibilityState!=='hidden'
      if(!visible)flushPreferences()
      if(native){
        void syncWindowMemory().catch(()=>{})
        if(visible)void reconcileConnection()
      }
    }
    if(native)void syncWindowMemory().catch(()=>{})
    window.addEventListener('pagehide', flushPreferences)
    document.addEventListener('visibilitychange', hidden)
    const networkChanged=()=>{if(native)void reconcileConnection(true)}
    window.addEventListener('online',networkChanged)
    window.addEventListener('offline',networkChanged)
    return () => {
      window.removeEventListener('pagehide', flushPreferences)
      document.removeEventListener('visibilitychange', hidden)
      window.removeEventListener('online',networkChanged)
      window.removeEventListener('offline',networkChanged)
    }
  })
  let address = $state('')
  let savedMonitor = $state<RememberedMonitor | null>(native ? loadRememberedMonitor() : null)
  let rememberedNotice = $state('')
  let discovered = $state<Discovery|null>(null)
  let retryConnection = $state(false)
  let busy = $state(false)
  let connection = $state<LiveConnection | null>(null)
  let controlAuthorized=$state(false)
  let vendor=$state<VendorProbe|null>(null)
  let evidence=$state<PictureEvidence|null>(null)
  const pictureLabels:Record<string,string>={picture_backlight:'背光',xiaomi_picture_backlight:'背光（小米记录）',picture_brightness:'亮度',picture_contrast:'对比度',picture_saturation:'饱和度',picture_sharpness:'锐度',picture_hue:'色调',picture_red_gain:'红色增益',picture_green_gain:'绿色增益',picture_blue_gain:'蓝色增益',picture_content_adaptive:'内容自适应'}
  function cachedValue(v:CacheValue):string{return v.status==='present'?String(v.value):v.status==='missing'?'无记录':'格式异常'}
  async function capturePicture(){
    if(!connection?.capabilities.pictureEvidence||busy)return
    busy=true;error='';evidence=null
    try{evidence=await pictureEvidence(connection.session)}
    catch(e){invalidate();error=String(e)}
    finally{busy=false}
  }
  function exportPicture(){
    if(!evidence)return
    const url=URL.createObjectURL(new Blob([JSON.stringify(evidence,null,2)],{type:'application/json'}))
    const a=document.createElement('a');a.href=url;a.download='redmi-picture-evidence.json';a.click()
    setTimeout(()=>URL.revokeObjectURL(url),1000)
  }
  const report = $derived(connection?.report ?? null)
  const attachedName = $derived(displayName(connection?.capabilities.model))
  const saveCandidate = $derived(connection ? rememberedMonitor(address, connection.capabilities.model) : null)
  const alreadyRemembered = $derived(saveCandidate !== null &&
    saveCandidate.address === savedMonitor?.address &&
    saveCandidate.model.toLowerCase() === savedMonitor.model.toLowerCase())
  const lastSource = $derived(report?.source && 'value' in report.source ? sourceName(report.source.value) : null)
  let message = $state('')
  let requestedSource = $state<Input>('DP')
  let error = $state('')
  const activeTitle = $derived(demo || page === 'settings' ? (pages.find(p => p[0] === page)?.[1] ?? '概览') : '显示器')
  const labels: Record<string, string> = {
    model: '设备型号', fingerprint: '固件标识', android: 'Android 版本', kernel: '内核',
    size: '逻辑分辨率', density: '显示密度', graphics_4kui: '4K UI 属性',
    source: '最后记录的信号源', audio_pcm: '音频 PCM'
  }

  function preset(name: string) {
    const match = allPresets.find(p => p.name === name)
    if (match) Object.assign(device, match.picture)
  }
  function addPreset() {
    presetError = ''
    try {
      const name = presetName(presetDraft)
      if (customPresets.some(p => p.name === name)) throw new Error('该预设名称已存在')
      if (customPresets.length >= 20) throw new Error('最多保存 20 个自定义预设')
      customPresets = [...customPresets, { name, picture: picture(device) }]
      presetDraft = ''
    } catch (e) { presetError = e instanceof Error ? e.message : String(e) }
  }
  function deletePreset(name: string) {
    customPresets = customPresets.filter(p => p.name !== name)
    presetError = ''
  }
  function exportBackup() {
    const url = URL.createObjectURL(new Blob([JSON.stringify(snapshot(), null, 2)], {type:'application/json'}))
    const a = document.createElement('a')
    a.href = url
    a.download = 'monitor-studio-settings.json'
    a.click()
    setTimeout(() => URL.revokeObjectURL(url), 1000)
    backupMessage = '配置备份已生成。'
  }
  async function importBackup(event: Event) {
    const el = event.currentTarget as HTMLInputElement
    const file = el.files?.[0]
    el.value = ''
    if (!file) return
    try {
      if (file.size > 65536) throw new Error('配置文件过大')
      const next = parsePreferences(await file.text())
      theme = next.theme
      effects = next.effects
      device = next.device
      customPresets = next.presets
      localWarning = ''
      backupMessage = '配置已恢复。'
    } catch (e) {
      backupMessage = '导入失败：' + (e instanceof Error ? e.message : String(e)) + '；原有设置未改变。'
    }
  }

  async function reconcileConnection(networkChanged=false){
    const current=connection
    if(!current||busy)return
    try{
      const epoch=await connectionEpoch()
      if(!busy&&connection?.session===current.session&&(networkChanged||epoch!==current.epoch)){
        invalidate()
        error='连接状态已变化，请重新连接。'
      }
    }catch{/* Native operations independently validate the epoch. */}
  }
  function invalidate(close=true) {
    const previous=connection
    connection = null
    controlAuthorized=false;vendor=null;evidence=null
    if(native&&previous&&close)void closeSession(previous.session).catch(()=>{})
    message = ''
    error = ''
  }

  async function discoverDevices() {
    if(!native || busy)return
    busy=true;error='';discovered=null
    try {discovered=await discoverAdb()}
    catch(e){error=String(e)}
    finally{busy=false}
  }
  async function disconnectDevice() {
    if(!connection || busy)return
    const session=connection.session
    busy=true
    try {await closeSession(session);connection=null;controlAuthorized=false;vendor=null;evidence=null;message='';error=''}
    catch(e){invalidate();error=String(e)}
    finally{busy=false}
  }
  function rememberConnectedMonitor() {
    if (!native || busy || !saveCandidate) return
    try {
      saveRememberedMonitor(saveCandidate)
      savedMonitor = saveCandidate
      rememberedNotice = '已记住此显示器。'
    } catch { rememberedNotice = '无法保存，请重试。' }
  }
  function forgetMonitor() {
    if (busy || !savedMonitor) return
    try {
      saveRememberedMonitor(null)
      savedMonitor = null
      rememberedNotice = '已忘记显示器。'
    } catch { rememberedNotice = '无法删除记录，请重试。' }
  }
  async function readDevice(saved?: RememberedMonitor) {
    if (!native || busy || !address.trim()) return
    const previous = connection
    invalidate(false)
    rememberedNotice = ''
    busy = true
    try {
      if (previous) await closeSession(previous.session)
      const next = await diagnose(address,retryConnection)
      if (saved && rememberedMonitor(address, next.capabilities.model)?.model.toLowerCase() !== saved.model.toLowerCase()) {
        await closeSession(next.session)
        error = '此地址的设备型号已变化。请确认显示器地址后手动连接。'
        return
      }
      connection = next
      const allowed=connection.capabilities.sourceControl.inputs
      if(allowed.length&&!allowed.includes(requestedSource))requestedSource=allowed[0]
    }
    catch (e) { error = String(e) }
    finally { busy = false }
  }

  async function reconnectRememberedMonitor() {
    if (!savedMonitor || busy) return
    const saved = savedMonitor
    address = saved.address
    await readDevice(saved)
  }

  async function toggleControl(){
    if(!connection||busy)return
    busy=true;error=''
    try{controlAuthorized=await authorizeSource(connection.session,!controlAuthorized)}
    catch(e){invalidate();error=String(e)}
    finally{busy=false}
  }
  async function probeVendor(){
    if(!connection?.capabilities.platformProbe||busy)return
    busy=true;error='';vendor=null
    try{vendor=await vendorProbe(connection.session)}
    catch(e){invalidate();error=String(e)}
    finally{busy=false}
  }
  async function applySource() {
    if (demo || busy || !controlAuthorized || !canControlSource(connection, requestedSource)) return
    const current = connection
    busy = true
    message = ''
    error = ''
    try {
      evidence=null
      const id = await applyControl({ transport: 'adb', connection: current, source: requestedSource, authorized: controlAuthorized })
      current.report = { ...current.report, source: { value: String(id) } }
      message = '已切换到 '+sourceName(id)+'。'
    } catch (e) {
      invalidate()
      error = String(e) + '。请重新连接。'
    } finally { busy = false }
  }
</script>

{#snippet icon(path: string)}
  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d={path}/>
  </svg>
{/snippet}

{#snippet monitor()}
  <svg class="monitor-art" viewBox="0 0 260 160" aria-hidden="true">
    <defs>
      <linearGradient id="wallpaper" x1="0" y1="0" x2="1" y2="1">
        <stop stop-color="#15243f"/><stop offset=".55" stop-color="#2e527c"/><stop offset="1" stop-color="#9bbdca"/>
      </linearGradient>
    </defs>
    <rect x="10" y="8" width="240" height="136" rx="5" fill="#222832"/>
    <rect x="14" y="12" width="232" height="127" rx="2" fill="url(#wallpaper)"/>
    <path d="M14 114 Q88 24 149 76 T246 36 L246 139 H14Z" fill="#a8cbd4" opacity=".28"/>
    <path d="M14 136 Q99 67 159 102 T246 75 V139 H14Z" fill="#c9e2df" opacity=".25"/>
    <path d="M130 144v9 M105 156h50" stroke="#59616c" stroke-width="5" stroke-linecap="round"/>
    <circle cx="239" cy="142" r="1.3" fill="#85cfa7"/>
  </svg>
{/snippet}

<div class="shell" data-theme={theme} data-effects={effects} data-visible={visible}>
  <aside class="rail">
    <div class="brand"><span class="mark">{@render icon(pages[1][2])}</span><div><strong>Monitor Studio</strong><small>显示器管理</small></div></div>
    <nav aria-label="主导航">
      {#if demo}
        {#each pages as [key, label, path]}
          <button class:active={page === key} aria-label={label} title={label} aria-current={page === key ? 'page' : undefined} onclick={() => page = key}>
            {@render icon(path)}<span>{label}</span>
          </button>
        {/each}
      {:else}
        <button class:active={page!=='settings'} aria-label="显示器" aria-current={page!=='settings'?'page':undefined} onclick={()=>page='overview'}>{@render icon(pages[1][2])}<span>显示器</span></button>
        {#each liveSections as [id, label, path]}
          <button onclick={() => jumpToLiveSection(id)} title={label} aria-label={label}>{@render icon(path)}<span>{label}</span></button>
        {/each}
        <button onclick={openSimulation} disabled={busy} title="功能演示" aria-label="功能演示">{@render icon(pages[2][2])}<span>功能演示</span></button>
        <button class:active={page==='settings'} aria-label="设置" aria-current={page==='settings'?'page':undefined} onclick={()=>page='settings'}>{@render icon(pages[6][2])}<span>设置</span></button>
      {/if}
    </nav>
    <div class="rail-footer"><span class="dot" class:live={!demo && report !== null}></span>{demo ? '模拟模式' : report ? '已连接' : '未连接'}<small>v0.1.0</small></div>
  </aside>

  <main>
    <header class="toolbar">
      <span class="breadcrumb">Monitor Studio <span>/</span> {activeTitle}</span>
      <div class="toolbar-right">
        <button class="quiet" onclick={() => theme = theme === 'dark' ? 'light' : 'dark'} aria-label="切换深浅色">
          {@render icon('M12 3a9 9 0 1 0 9 9A7 7 0 0 1 12 3z')}
        </button>
        <label class="mode-switch"><input class="toggle" type="checkbox" bind:checked={demo} onchange={()=>{invalidate();page='overview'}} disabled={busy}/> 模拟模式</label>
      </div>
    </header>

    <section class="content">
      <div class="page-heading"><h1>{activeTitle}</h1></div>

      {#if !demo && page !== 'settings'}
        {#await import('./DisplayStatus.svelte')}
          <p class="hint">正在读取显示器…</p>
        {:then module}
          <module.default auto={true}/>
        {:catch}
          <p class="error" role="alert">无法显示电脑连接的显示器。</p>
        {/await}
        <section class="panel">
          <div class="panel-heading"><div><h2>{connection ? attachedName : '连接显示器'}</h2></div></div>
          {#if savedMonitor}
            <div class="control-row">
              <div style="min-width:0;flex:1;overflow-wrap:anywhere"><strong>{displayName(savedMonitor.model)}</strong><p class="hint">{savedMonitor.address}</p></div>
              <div class="connect-row">
                <button disabled={busy} onclick={reconnectRememberedMonitor}>一键重连</button>
                <button disabled={busy} onclick={forgetMonitor}>忘记此显示器</button>
              </div>
            </div>
          {/if}
          <div class="control-row"><span>通过网络连接</span><button disabled={!native||busy} onclick={discoverDevices}>发现设备</button></div>
          {#if discovered}
            {#if discovered.warning}<p class="hint">{discovered.warning}</p>{/if}
            {#each discovered.candidates as c (c.address)}
              <div class="control-row"><div style="min-width:0;flex:1;overflow-wrap:anywhere"><strong>{displayName(c.model)}</strong><p class="hint">{c.address}</p></div><button disabled={busy} onclick={()=>{address=c.address;invalidate()}}>选择</button></div>
            {:else}<p class="hint">未发现设备，请输入 IP 地址。</p>{/each}
          {/if}
          <form class="connect" onsubmit={(event) => { event.preventDefault(); void readDevice() }}>
            <label for="address">显示器 IP 地址</label>
            <div class="connect-row"><input id="address" placeholder="192.168.2.100:5555" bind:value={address} oninput={()=>invalidate()} disabled={busy}/><button class="primary" type="submit" disabled={!native || busy || !address.trim()}>{busy ? '正在连接…' : connection?'重新连接':'连接'}</button></div>
          </form>
          <details class="extra"><summary>连接选项</summary><label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={retryConnection} disabled={busy||!native}/> 连接失败时重试</label></details>
          {#if connection}
            <div class="connect-row" style="margin-top:12px">
              <button disabled={busy} onclick={disconnectDevice}>断开连接</button>
              {#if saveCandidate && !alreadyRemembered}<button disabled={busy} onclick={rememberConnectedMonitor}>记住此显示器</button>{/if}
            </div>
          {/if}
          {#if rememberedNotice}<p class="hint" role="status">{rememberedNotice}</p>{/if}
          {#if !native}<p class="hint">连接设备需要桌面程序。</p>{/if}
          {#if error}<p class="error" role="alert">{error}</p>{/if}
          {#if report}
            <details class="extra" aria-label="诊断详情">
              <summary>诊断详情</summary>
              <dl class="diagnostics">{#each Object.entries(report) as [key, result]}<div><dt>{labels[key] ?? key}</dt><dd>{'value' in result ? result.value || '未返回数据' : result.error}</dd></div>{/each}</dl>
              {#if connection?.capabilities.platformProbe}
                <button disabled={busy} onclick={probeVendor}>读取硬件信息</button>
              {/if}
              {#if vendor}<dl class="diagnostics"><div><dt>硬件平台</dt><dd>{vendor.hardware?.value||vendor.hardware?.error||'未知'}</dd></div><div><dt>板级平台</dt><dd>{vendor.board?.value||vendor.board?.error||'未知'}</dd></div><div><dt>mitv.service</dt><dd>{vendor.mitv_service?.error?'未知':vendor.mitv_service?.present?'已找到':'未找到'}</dd></div></dl>{/if}
            </details>
          {/if}
        </section>
        <section class="panel" aria-labelledby="signal-source">
          <div class="panel-heading"><div><h2 id="signal-source" class="live-heading" tabindex="-1">信号源</h2>{#if lastSource}<p>上次读取：{lastSource}</p>{/if}</div></div>
          {#if connection?.capabilities.sourceControl.status==='available'}
            <div class="control-row"><span>允许切换信号源</span><button disabled={busy} onclick={toggleControl}>{controlAuthorized?'撤销权限':'允许切换'}</button></div>
            <form class="connect" onsubmit={(event) => { event.preventDefault(); void applySource() }}>
              <label for="live-source">目标输入源</label>
              <div class="connect-row">
                <select id="live-source" bind:value={requestedSource} disabled={busy}>{#each connection.capabilities.sourceControl.inputs as input}<option value={input}>{input}</option>{/each}</select>
                <button class="primary" type="submit" disabled={busy||!controlAuthorized||!canControlSource(connection, requestedSource)}>{busy ? '正在执行…' : '切换信号源'}</button>
              </div>
            </form>
            {#if message}<p class="hint" role="status">{message}</p>{/if}
            <p class="hint">切换后当前画面可能中断。</p>
          {:else}
            <p class="hint">{!connection?'连接显示器后可查看可用的输入。':connection.capabilities.sourceControl.status==='identity_required'?'无法确认显示器身份，不能切换信号源。':connection.capabilities.sourceControl.status==='source_unavailable'?'暂时读不到信号源。':'这台显示器暂不支持切换信号源。'}</p>
          {/if}
        </section>
        <section class="panel" aria-labelledby="picture-record">
          <div class="panel-heading">
            <div><h2 id="picture-record" class="live-heading" tabindex="-1">画质记录</h2></div>
            <button onclick={capturePicture} disabled={busy||!connection?.capabilities.pictureEvidence}>读取画质记录</button>
          </div>
          <p class="hint">{!connection?'连接显示器后可读取支持的画质记录。':connection.capabilities.pictureEvidence?'查看显示器上次保存的画质设置，不会更改画面。':'这台显示器不提供可读取的画质记录。'}</p>
          {#if connection?.capabilities.pictureEvidence}
            {#if evidence}
              <dl class="diagnostics">
                <div><dt>最后保存的信号源</dt><dd>{cachedValue(evidence.source)}</dd></div>
                <div><dt>画面模式</dt><dd>{cachedValue(evidence.pictureMode)}</dd></div>
                <div><dt>采集前后记录</dt><dd>{evidence.context==='stable_cache'?'一致':'未知'}</dd></div>
                {#each Object.entries(evidence.values) as [key,value] (key)}
                  <div><dt>{pictureLabels[key]??key}</dt><dd>{cachedValue(value)}</dd></div>
                {/each}
              </dl>
              <p class="hint">有效记录 {evidence.presentCount} 项 · 格式异常 {evidence.invalidCount} 项</p>
              <button onclick={exportPicture}>导出画质记录</button>
            {/if}
          {/if}
        </section>
        <div id="brightness-volume" class="live-heading" tabindex="-1" role="group" aria-label="亮度与音量">
        {#await import('./BleDiagnostic.svelte')}
          <p class="hint">正在加载…</p>
        {:then module}
          <module.default disabled={busy}/>
        {:catch}
          <p class="error" role="alert">加载失败，请重新打开页面。</p>
        {/await}
        </div>
      {:else if page === 'overview'}
        <section class="panel hero">
          <div class="hero-info">
            <span class="eyebrow">模拟模式</span>
            <h2>模拟显示器</h2>
            <p>{device.input} · {device.mode}</p>
            <div class="hero-actions">
              <button onclick={() => page = 'display'}>显示设置</button>
            </div>
          </div>
          {@render monitor()}
        </section>
        <h2 class="section-title">基本设置</h2>
        <section class="panel controls">
          <div class="control-row"><span>{@render icon('M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z M12 2v2 M12 20v2 M2 12h2 M20 12h2 M5 5l2 2 M17 17l2 2 M5 19l2-2 M17 7l2-2')}<label for="brightness">背光亮度</label></span><input id="brightness" style:--progress={(device.brightness - 1) / 99 * 100 + '%'} type="range" min="1" max="100" bind:value={device.brightness} /><output for="brightness">{device.brightness}%</output></div>
          <div class="control-row"><span>{@render icon(pages[3][2])}<label for="volume">扬声器音量</label></span><input id="volume" style:--progress={device.volume + '%'} type="range" min="0" max="100" bind:value={device.volume}/><output for="volume">{device.volume}%</output></div>
          <div class="control-row"><span>{@render icon(pages[1][2])}<label for="source">信号源</label></span><select id="source" bind:value={device.input}>{#each previewInputs as input}<option value={input}>{input}</option>{/each}</select></div>
        </section>
        <div class="tiles">
          <button onclick={() => page = 'display'}><span>HDR</span><strong>{device.hdr ? '开启' : '关闭'}</strong><small>画质</small></button>
          <button onclick={() => page = 'display'}><span>MiniLED</span><strong>{device.dimming}</strong><small>分区控光</small></button>
          <button onclick={() => page = 'game'}><span>VRR</span><strong>{device.vrr ? '开启' : '关闭'}</strong><small>可变刷新率</small></button>
        </div>
        <h2 class="section-title">画质预设</h2>
        <div class="preset-list">{#each allPresets as p}<button class:selected={selectedPreset === p.name} onclick={() => preset(p.name)}>{p.name}</button>{/each}</div>
      {:else if page === 'display'}
        <section class="panel controls">
          <div class="panel-heading"><div><h2>图像</h2></div></div>
          <div class="control-row"><label for="display-brightness">背光亮度</label><input id="display-brightness" style:--progress={(device.brightness - 1) / 99 * 100 + '%'} type="range" min="1" max="100" bind:value={device.brightness}/><output>{device.brightness}%</output></div>
          <div class="control-row"><label for="gamut">色域</label><select id="gamut" bind:value={device.gamut}><option>sRGB</option><option>DCI-P3</option><option>原生</option></select></div>
          <div class="control-row"><label for="temp">色温</label><select id="temp" bind:value={device.temperature}><option>标准</option><option>暖色</option><option>冷色</option></select></div>
          <label class="control-row"><span>HDR</span><input type="checkbox" class="toggle" bind:checked={device.hdr}/></label>
          <div class="control-row"><label for="dimming">MiniLED 分区控光</label><select id="dimming" bind:value={device.dimming}><option>关闭</option><option>低</option><option>中</option><option>高</option></select></div>
        </section>
        <section class="panel"><div class="panel-heading"><div><h2>输入源</h2></div></div><div class="preset-list">{#each previewInputs as input}<button class:selected={device.input === input} onclick={() => device.input = input}>{input}</button>{/each}</div></section>
      {:else if page === 'game'}
        <section class="panel controls">
          <div class="panel-heading"><div><h2>刷新率与游戏设置</h2></div></div>
          <div class="control-row"><label for="refresh">分辨率与刷新率</label><select id="refresh" bind:value={device.mode}><option>4K · 160 Hz</option><option>FHD · 320 Hz</option></select></div>
          <label class="control-row"><span>VRR / FreeSync</span><input type="checkbox" class="toggle" bind:checked={device.vrr}/></label>
          <label class="control-row"><span>游戏准星</span><input type="checkbox" class="toggle" bind:checked={device.crosshair}/></label>
          <label class="control-row"><span>暗部增强</span><input type="checkbox" class="toggle" bind:checked={device.nightVision}/></label>
        </section>
      {:else if page === 'audio'}
        <section class="panel controls">
          <div class="panel-heading"><div><h2>扬声器</h2></div></div>
          <div class="control-row"><label for="audio-volume">音量</label><input id="audio-volume" style:--progress={device.volume + '%'} type="range" min="0" max="100" bind:value={device.volume}/><output>{device.volume}%</output></div>
          <label class="control-row"><span>静音</span><input type="checkbox" class="toggle" bind:checked={device.muted}/></label>
        </section>
      {:else if page === 'system'}
        {#await import('./DisplayStatus.svelte')}
          <p class="hint">正在加载…</p>
        {:then module}
          <module.default/>
        {:catch}
          <p class="error" role="alert">加载失败，请重新打开页面。</p>
        {/await}
      {:else if page === 'automation'}
        <section class="panel"><div class="panel-heading"><div><h2>画质预设</h2></div></div><div class="preset-list">{#each allPresets as p}<button class:selected={selectedPreset === p.name} onclick={() => preset(p.name)}>{p.name}</button>{/each}</div><p class="hint">当前：{selectedPreset}</p>
          <form class="connect" onsubmit={event => { event.preventDefault(); addPreset() }}>
            <label for="preset-name">保存当前画质为自定义预设</label>
            <div class="connect-row"><input id="preset-name" maxlength="24" placeholder="例如：夜间办公" bind:value={presetDraft}/><button type="submit" disabled={!presetDraft.trim()}>保存预设</button></div>
          </form>
          {#if presetError}<p class="error" role="alert">{presetError}</p>{/if}
          {#each customPresets as p (p.name)}
            <div class="control-row"><span>{p.name}</span><button aria-label={'删除预设 '+p.name} onclick={() => deletePreset(p.name)}>删除</button></div>
          {/each}
        </section>
        <details class="panel extra" ontoggle={e=>{if(e.currentTarget.open)labOpened=true}}>
          <summary>试用自动化规则</summary>
          {#if labOpened}
            {#await import('./OfflineLab.svelte')}
              <p class="hint">正在加载…</p>
            {:then module}
              <module.default/>
            {:catch}
              <p class="error" role="alert">加载失败，请重新打开页面。</p>
            {/await}
          {/if}
        </details>
      {:else}
        <section class="panel controls"><div class="panel-heading"><div><h2>外观</h2></div></div><div class="control-row"><label for="theme">主题</label><select id="theme" bind:value={theme}><option value="system">跟随系统</option><option value="light">浅色</option><option value="dark">深色</option></select></div><div class="control-row"><label for="effects">视觉效果</label><select id="effects" bind:value={effects}><option value="glass">透明与动画（默认）</option><option value="lite">关闭模糊与动画</option></select></div>{#if demo}<div class="control-row"><span>重置模拟设置</span><button onclick={() => { device = { ...initial } }}>重置</button></div>{/if}</section>
        <section class="panel">
          <div class="panel-heading"><div><h2>本地配置</h2></div></div>
          <button onclick={exportBackup}>导出配置</button>
          <div class="connect"><label for="backup-file">导入配置</label><input id="backup-file" type="file" accept=".json,application/json" onchange={importBackup}/></div>
          {#if localWarning}<p class="hint" role="status">{localWarning}</p>{/if}
          {#if backupMessage}<p class="hint" role="status">{backupMessage}</p>{/if}
        </section>
        <section class="panel">
          <div class="panel-heading"><div><h2>托盘与快捷键</h2></div></div>
          <div class="control-row"><span>Ctrl + Shift + M 打开窗口</span><button disabled={!native || shortcutBusy} onclick={toggleShortcut}>{shortcut ? '关闭快捷键' : '启用快捷键'}</button></div>
          <p class="hint">{native ? '仅本次运行有效。' : '浏览器预览不支持托盘与全局快捷键。'}</p>
          {#if shortcutMessage}<p class="error" role="alert">{shortcutMessage}</p>{/if}
        </section>
      {/if}
    </section>
  </main>
</div>

<style>
  .extra summary{cursor:pointer;font-weight:600}
  .extra:not(.panel){margin-top:12px}
  .extra[open]>summary{margin-bottom:12px}

  .live-heading { scroll-margin-top: 16px; }
</style>
