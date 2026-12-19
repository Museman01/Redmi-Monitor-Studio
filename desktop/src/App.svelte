<script lang="ts">
  import { offlinePreview, native, diagnose, sourceName, initial, previewInputs, displayName, shortcutEnabled, setWindowShortcut, discoverAdb, closeSession, authorizeSource, vendorProbe, syncWindowMemory, connectionEpoch, pictureEvidence } from './device'
  import { applyControl, canControlSource } from './control'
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
    ['settings', '设置', 'M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z M12 2v3 M12 19v3 M2 12h3 M19 12h3 M5 5l2 2 M17 17l2 2 M5 19l2-2 M17 7l2-2'],
    ['fixture', '虚构回放', 'M4 4h16v16H4z M10 8l6 4-6 4z']
  ] as const
  type Page = typeof pages[number][0]
  let page = $state<Page>('overview')
  let demo = $state(!native)
  let labOpened = $state(false)
  let lanOpened = $state(false)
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
    const onKeydown = (event: KeyboardEvent) => {
      if (event.isComposing) return
      const target = event.target as HTMLElement | null
      const editable = target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.tagName === 'SELECT' || target.isContentEditable)
      if (event.key === 'Escape') {
        if (feedbackMessage) clearFeedback()
        if (backupMessage) backupMessage = ''
        if (presetError) presetError = ''
        return
      }
      if (!editable && (event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key >= '1' && event.key <= '7') {
        const targetPage = pages[Number(event.key) - 1]?.[0]
        if (targetPage) {
          event.preventDefault()
          page = targetPage
        }
      }
    }
    window.addEventListener('keydown', onKeydown)
    window.addEventListener('online',networkChanged)
    window.addEventListener('offline',networkChanged)
    return () => {
      window.removeEventListener('keydown', onKeydown)
      window.removeEventListener('pagehide', flushPreferences)
      document.removeEventListener('visibilitychange', hidden)
      window.removeEventListener('online',networkChanged)
      window.removeEventListener('offline',networkChanged)
      clearFeedback()
    }
  })
  let address = $state('')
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
  let message = $state('')
  let requestedSource = $state<Input>('DP')
  let error = $state('')
  const activeTitle = $derived(demo || page === 'settings' || page === 'fixture' ? (pages.find(p => p[0] === page)?.[1] ?? '概览') : '显示器')
  const labels: Record<string, string> = {
    model: '设备型号', fingerprint: '固件标识', android: 'Android 版本', kernel: '内核',
    size: '逻辑分辨率', density: '显示密度', graphics_4kui: '4K UI 属性',
    source: '最后记录的信号源', audio_pcm: '音频 PCM'
  }

  const brightnessPresets: readonly [string, number][] = [['夜间', 25], ['办公', 45], ['日间', 75]]
  let previousPicture = $state<ReturnType<typeof picture> | null>(null)
  let feedbackMessage = $state('')
  let feedbackTimer: number | undefined
  function clearFeedback() {
    feedbackMessage = ''
    if (feedbackTimer !== undefined) { window.clearTimeout(feedbackTimer); feedbackTimer = undefined }
  }
  function setFeedback(text: string) {
    feedbackMessage = text
    if (feedbackTimer !== undefined) window.clearTimeout(feedbackTimer)
    feedbackTimer = window.setTimeout(() => { feedbackMessage = ''; feedbackTimer = undefined }, 6000)
  }
  function preset(name: string) {
    const match = allPresets.find(p => p.name === name)
    if (!match) return
    previousPicture = picture(device)
    Object.assign(device, match.picture)
    setFeedback('已应用“' + name + '”预设。')
  }
  function undoPicture() {
    if (!previousPicture) return
    Object.assign(device, previousPicture)
    previousPicture = null
    setFeedback('已撤销上一次画质变更。')
  }
  function resetDemo() {
    previousPicture = picture(device)
    device = { ...initial }
    setFeedback('已重置模拟设置。')
  }
  function stepRange(event: KeyboardEvent, current: number, min: number, max: number, apply: (v: number) => void) {
    if (!event.shiftKey) return
    if (event.key === 'ArrowRight' || event.key === 'ArrowUp') {
      event.preventDefault()
      apply(Math.min(max, current + 10))
    } else if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') {
      event.preventDefault()
      apply(Math.max(min, current - 10))
    }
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
  function invalidate() {
    const previous=connection
    connection = null
    controlAuthorized=false;vendor=null;evidence=null
    if(native&&previous)void closeSession(previous.session).catch(()=>{})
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
  async function readDevice() {
    if (!native || busy || !address.trim()) return
    invalidate()
    busy = true
    try {
      connection = await diagnose(address,retryConnection)
      const allowed=connection.capabilities.sourceControl.inputs
      if(allowed.length&&!allowed.includes(requestedSource))requestedSource=allowed[0]
    }
    catch (e) { error = String(e) }
    finally { busy = false }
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
      message = '设备记录为 '+sourceName(id)+'，实际画面待确认。'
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
  <svg class="monitor-art" viewBox="0 0 260 160" aria-hidden="true" style="--screen-level: {(0.52 + device.brightness * 0.0048).toFixed(3)}" data-hdr={device.hdr ? 'on' : 'off'}>
    <defs>
      <linearGradient id="wallpaper" x1="0" y1="0" x2="1" y2="1">
        <stop stop-color="#15243f"/><stop offset=".55" stop-color="#2e527c"/><stop offset="1" stop-color="#9bbdca"/>
      </linearGradient>
    </defs>
    <rect class="monitor-bezel" x="10" y="8" width="240" height="136" rx="5" fill="#222832"/>
    <rect class="monitor-screen" x="14" y="12" width="232" height="127" rx="2" fill="url(#wallpaper)"/>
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
        <button class:active={page!=='settings' && page!=='fixture'} aria-label="显示器" title="显示器" aria-current={page!=='settings' && page!=='fixture'?'page':undefined} onclick={()=>page='overview'}>{@render icon(pages[1][2])}<span>显示器</span></button>
        <button class:active={page==='settings'} aria-label="设置" title="设置" aria-current={page==='settings'?'page':undefined} onclick={()=>page='settings'}>{@render icon(pages[6][2])}<span>设置</span></button>
        <button class:active={page==='fixture'} aria-label="虚构回放" title="虚构回放" aria-current={page==='fixture'?'page':undefined} onclick={()=>page='fixture'}>{@render icon(pages[7][2])}<span>虚构回放</span></button>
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
        {#if offlinePreview}
          <span role="status">离线预览 · 不连接设备</span>
        {:else}
          <label class="mode-switch" title="开启：离线模拟演示；关闭：连接真实显示器"><input class="toggle" type="checkbox" bind:checked={demo} onchange={()=>{invalidate();page='overview';lanOpened=false}} disabled={busy}/> 模拟模式</label>
        {/if}
      </div>
    </header>

    <section class="content">
      <div class="page-heading"><h1>{activeTitle}</h1></div>

      {#if page === 'fixture'}
        {#await import('./FixturePreview.svelte')}
          <p class="hint">正在加载…</p>
        {:then module}
          <module.default {native}/>
        {:catch}
          <p class="error" role="alert">无法加载虚构回放。</p>
        {/await}
      {:else if !demo && page !== 'settings'}
        {#await import('./DisplayStatus.svelte')}
          <p class="hint">正在读取显示器…</p>
        {:then module}
          <module.default auto={true} allowHdr={true}/>
        {:catch}
          <p class="error" role="alert">无法显示电脑连接的显示器。</p>
        {/await}
        <section class="panel">
          <div class="panel-heading"><div><h2>{connection ? attachedName : '连接显示器'}</h2><p>步骤：确保同局域网 → 点「发现设备」或输入 IP:5555 → 点「连接」</p></div></div>
          <div class="control-row"><span>通过网络连接</span><button disabled={!native||busy} onclick={discoverDevices}>发现设备</button></div>
          {#if discovered}
            {#if discovered.warning}<p class="hint">{discovered.warning}</p>{/if}
            {#each discovered.candidates as c (c.address)}
              <div class="control-row"><div style="min-width:0;flex:1;overflow-wrap:anywhere"><strong>{displayName(c.model)}</strong><p class="hint">{c.address}</p></div><button disabled={busy} onclick={()=>{address=c.address;invalidate()}}>选择</button></div>
            {:else}<p class="hint">未发现设备，请输入 IP 地址。</p>{/each}
          {/if}
          <form class="connect" onsubmit={(event) => { event.preventDefault(); void readDevice() }}>
            <label for="address">显示器 IP 地址</label>
            <div class="connect-row"><input id="address" placeholder="192.168.2.100:5555" bind:value={address} oninput={invalidate} disabled={busy}/><button class="primary" type="submit" disabled={!native || busy || !address.trim()}>{busy ? '正在连接…' : connection?'重新连接':'连接'}</button></div>
          </form>
          {#await import('./AgentConnection.svelte')}
            <p class="hint">正在加载 Agent 模块…</p>
          {:then module}
            <module.default supported={native}/>
          {:catch}
            <p class="error" role="alert">无法加载 Agent 连接模块。</p>
          {/await}
          <details class="extra"><summary>连接选项</summary><label class="mode-switch"><input type="checkbox" class="toggle" bind:checked={retryConnection} disabled={busy||!native}/> 连接失败时重试</label></details>
          {#if connection}<button style="margin-top:12px" disabled={busy} onclick={disconnectDevice}>断开连接</button>{/if}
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
        {#if connection?.capabilities.sourceControl.status==='available'}
          <section class="panel">
            <div class="panel-heading"><div><h2>信号源</h2></div></div>
            <div class="control-row"><span>允许切换信号源</span><button disabled={busy} onclick={toggleControl}>{controlAuthorized?'撤销权限':'允许切换'}</button></div>
            <form class="connect" onsubmit={(event) => { event.preventDefault(); void applySource() }}>
              <label for="live-source">目标输入源</label>
              <div class="connect-row">
                <select id="live-source" bind:value={requestedSource} disabled={busy}>{#each connection.capabilities.sourceControl.inputs as input}<option value={input}>{input}</option>{/each}</select>
                <button class="primary" type="submit" disabled={busy||!controlAuthorized||!canControlSource(connection, requestedSource)}>{busy ? '正在执行…' : '切换信号源'}</button>
              </div>
            </form>
            {#if message}<p class="hint" role="status">{message}</p>{/if}
            {#if !controlAuthorized}<p class="hint">请先点击上方“允许切换”解锁信号源切换。</p>{/if}
            <p class="hint">切换后当前画面可能中断。</p>
          </section>
        {:else if connection}
          <p class="hint">{connection.capabilities.sourceControl.status==='identity_required'?'无法确认显示器身份，不能切换信号源。':connection.capabilities.sourceControl.status==='source_unavailable'?'暂时读不到信号源。':'这台显示器暂不支持切换信号源。'}</p>
        {/if}
        {#if connection?.capabilities.pictureEvidence}
          <details class="panel extra" aria-label="画质记录">
            <summary>画质记录</summary>
            <div class="panel-heading"><div><p>只读</p></div><button onclick={capturePicture} disabled={busy}>读取画质记录</button></div>
            <p class="hint">显示器上次保存的画质设置。</p>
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
          </details>
        {/if}
        {#await import('./BleDiagnostic.svelte')}
          <p class="hint">正在加载…</p>
        {:then module}
          <module.default disabled={busy}/>
        {:catch}
          <p class="error" role="alert">加载失败，请重新打开页面。</p>
        {/await}
              <details class="panel extra" ontoggle={e=>{if(e.currentTarget.open)lanOpened=true}}>
          <summary>显示器自带局域网遥控</summary>
          {#if lanOpened}{#await import('./LanRemote.svelte')}
            <p class="hint">正在加载…</p>
          {:then module}
            <module.default disabled={busy}/>
          {:catch}
            <p class="error" role="alert">无法加载局域网遥控。</p>
          {/await}{/if}
        </details>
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
          <div class="control-row"><span>{@render icon('M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8z M12 2v2 M12 20v2 M2 12h2 M20 12h2 M5 5l2 2 M17 17l2 2 M5 19l2-2 M17 7l2-2')}<label for="brightness">背光亮度</label></span><input id="brightness" style:--progress={(device.brightness - 1) / 99 * 100 + '%'} type="range" min="1" max="100" bind:value={device.brightness} onkeydown={e => stepRange(e, device.brightness, 1, 100, v => device.brightness = v)} title="支持 Shift + 左右键快速 ±10 调节"/><output for="brightness">{device.brightness}%</output></div>
          <div class="quick-steps" role="group" aria-label="常用亮度">{#each brightnessPresets as [label, val]}<button type="button" class="chip" class:selected={device.brightness === val} onclick={() => device.brightness = val}>{label} {val}%</button>{/each}</div>
          <div class="control-row"><span>{@render icon(pages[3][2])}<label for="volume">扬声器音量</label></span><input id="volume" style:--progress={device.volume + '%'} type="range" min="0" max="100" bind:value={device.volume} onkeydown={e => stepRange(e, device.volume, 0, 100, v => device.volume = v)} title="支持 Shift + 左右键快速 ±10 调节"/><output for="volume">{device.volume}%</output><button type="button" class="quiet" aria-label={device.muted ? '取消静音' : '静音'} aria-pressed={device.muted} title={device.muted ? '取消静音' : '静音'} onclick={() => device.muted = !device.muted}>{@render icon(device.muted ? 'M3 9h4l5-4v14l-5-4H3z M16 9l5 6 M21 9l-5 6' : pages[3][2])}</button></div>
          <div class="control-row"><span>{@render icon(pages[1][2])}<label for="source">信号源</label></span><select id="source" bind:value={device.input}>{#each previewInputs as input}<option value={input}>{input}</option>{/each}</select></div>
        </section>
        <div class="tiles">
          <button onclick={() => page = 'display'}><span>HDR</span><strong>{device.hdr ? '开启' : '关闭'}</strong><small>画质</small></button>
          <button onclick={() => page = 'display'}><span>MiniLED</span><strong>{device.dimming}</strong><small>分区控光</small></button>
          <button onclick={() => page = 'game'}><span>VRR</span><strong>{device.vrr ? '开启' : '关闭'}</strong><small>可变刷新率</small></button>
        </div>
        <h2 class="section-title">画质预设</h2>
        <div class="preset-list">{#each allPresets as p}<button class:selected={selectedPreset === p.name} onclick={() => preset(p.name)}>{p.name}</button>{/each}</div>
        {#if feedbackMessage}<p class="hint" role="status">{feedbackMessage}{#if previousPicture} <button type="button" class="link-btn" onclick={undoPicture}>撤销</button>{/if} <button type="button" class="link-btn" aria-label="关闭提示" onclick={clearFeedback}>关闭</button></p>{/if}
      {:else if page === 'display'}
        <section class="panel controls">
          <div class="panel-heading"><div><h2>图像</h2></div></div>
          <div class="control-row"><label for="display-brightness">背光亮度</label><input id="display-brightness" style:--progress={(device.brightness - 1) / 99 * 100 + '%'} type="range" min="1" max="100" bind:value={device.brightness} onkeydown={e => stepRange(e, device.brightness, 1, 100, v => device.brightness = v)} title="支持 Shift + 左右键快速 ±10 调节"/><output>{device.brightness}%</output></div>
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
          <div class="control-row"><label for="audio-volume">音量</label><input id="audio-volume" style:--progress={device.volume + '%'} type="range" min="0" max="100" bind:value={device.volume} onkeydown={e => stepRange(e, device.volume, 0, 100, v => device.volume = v)} title="支持 Shift + 左右键快速 ±10 调节"/><output>{device.volume}%</output></div>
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
        <section class="panel controls"><div class="panel-heading"><div><h2>外观</h2></div></div><div class="control-row"><label for="theme">主题</label><select id="theme" bind:value={theme}><option value="system">跟随系统</option><option value="light">浅色</option><option value="dark">深色</option></select></div><div class="control-row"><label for="effects">视觉效果</label><select id="effects" bind:value={effects}><option value="glass">透明与动画（默认）</option><option value="lite">关闭模糊与动画</option></select></div>{#if demo}<div class="control-row"><span>重置模拟设置</span><button onclick={resetDemo}>重置</button></div>{#if feedbackMessage}<p class="hint" role="status">{feedbackMessage}{#if previousPicture} <button type="button" class="link-btn" onclick={undoPicture}>撤销</button>{/if} <button type="button" class="link-btn" aria-label="关闭提示" onclick={clearFeedback}>关闭</button></p>{/if}{/if}</section>
        <section class="panel">
          <div class="panel-heading"><div><h2>本地配置</h2></div></div>
          <button onclick={exportBackup}>导出配置</button>
          <div class="connect"><label for="backup-file">导入配置</label><input id="backup-file" type="file" accept=".json,application/json" onchange={importBackup}/></div>
          {#if localWarning}<p class="hint" role="status">{localWarning}</p>{/if}
          {#if backupMessage}<p class="hint" role="status">{backupMessage}</p>{/if}
        </section>
        {#await import('./DesktopPreferences.svelte')}
          <p class="hint">正在加载应用偏好存档…</p>
        {:then module}
          <module.default {native}/>
        {:catch}
          <p class="error" role="alert">无法加载应用偏好存档。</p>
        {/await}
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
</style>
