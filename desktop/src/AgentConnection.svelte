<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { onDestroy } from 'svelte'
  import { decodeSoundEffects, type SoundEffects } from './agentSoundEffects'
  import AgentControlReplay from './AgentControlReplay.svelte'

  import { acceptsAgentSelectionStatus, parseAgentSelectionStatus,
    type AgentSelectionAction, type AgentSelectionStatus } from './agentSelectionStatus'

  let { supported, showReplay = true }: { supported: boolean; showReplay?: boolean } = $props()
  let selection = $state<AgentSelectionStatus | null>(null)
  // Keep the last accepted snapshot even if a failed refresh hides it.
  let watermark: AgentSelectionStatus | null = null
  const inputs = { desktop: '安卓桌面', hdmi1: 'HDMI 1', hdmi2: 'HDMI 2', dp: 'DisplayPort', usb_c: 'USB-C' } as const
  type ActiveInput = keyof typeof inputs
  type AgentObservation = {
    backlight: number | null; volume: number | null; volumeMax: number | null
    muted: boolean | null; signalHdr: boolean | null; activeInput: ActiveInput | null; soundEffects: SoundEffects
  }
  let observation = $state<AgentObservation | null>(null)
  type PictureLevels = { brightness: number | null; contrast: number | null; saturation: number | null; sharpness: number | null }
  let picture = $state<PictureLevels | null>(null)
  let chosen = $state('')
  let busy = $state(false)
  let error = $state('')
  let ticket = 0
  const selected = $derived(selection?.candidates.find(row => row.id === selection?.selectedId))
  const label = $derived(selection?.phase === 'provider_verified' ? '提供程序已验证（上次状态）'
    : selection?.phase === 'pending' ? '等待已授权的提供程序验证'
    : selection?.phase === 'failed' ? '验证失败，未建立连接' : '未连接')

  onDestroy(() => { ++ticket })
  async function act(action: AgentSelectionAction) {
    if (!supported || busy) return
    const request = ++ticket
    const snapshot = selection
    const id = snapshot?.candidates.find(row => String(row.id) === chosen)?.id
    if (action !== 'status' && (!snapshot || (action === 'select' && id === undefined))) return
    busy = true
    observation = null
    picture = null
    error = ''
    try {
      const raw = action === 'status' ? await invoke<unknown>('agent_selection_status') :
        await invoke<unknown>(action === 'select' ? 'select_agent_candidate' : 'cancel_agent_selection', {
          revision: snapshot!.revision, generation: snapshot!.generation, ...(action === 'select' ? { id } : {})
        })
      if (request !== ticket) return
      const returned = parseAgentSelectionStatus(raw)
      if (!returned || !acceptsAgentSelectionStatus(action, watermark, returned, id)) {
        selection = null; chosen = ''; error = '选择已变更或状态无效，请重新查看。'; return
      }
      watermark = returned
      selection = returned
      chosen = returned.selectedId === null ? '' : String(returned.selectedId)
    } catch {
      if (request !== ticket) return
      selection = null; chosen = ''; error = '无法读取或选择 Agent 连接，请重新查看。'
    } finally { if (request === ticket) busy = false }
  }
  function readNumber(value: unknown, min: number): value is number | null {
    return value === null || typeof value === 'number' && Number.isInteger(value) && value >= min && value <= 100
  }
  function readBool(value: unknown): value is boolean | null {
    return value === null || typeof value === 'boolean'
  }
  function isActiveInput(value: unknown): value is ActiveInput | null {
    return value === null || typeof value === 'string' && Object.hasOwn(inputs, value)
  }
  function decodeRead(raw: unknown, expected: AgentSelectionStatus): AgentObservation | null {
    if (!raw || typeof raw !== 'object') return null
    const v = raw as Record<string, unknown>
    const soundEffects = decodeSoundEffects(v.soundEffects)
    if (!soundEffects) return null
    if (v.revision !== expected.revision || v.generation !== expected.generation || v.selectedId !== expected.selectedId
      || !readNumber(v.backlight, 1) || !readNumber(v.volume, 0) || !readNumber(v.volumeMax, 1)
      || !readBool(v.muted) || !readBool(v.signalHdr) || !isActiveInput(v.activeInput)
      || (v.volume !== null && v.volumeMax !== null && v.volume > v.volumeMax)) return null
    return {backlight: v.backlight, volume: v.volume, volumeMax: v.volumeMax, muted: v.muted, signalHdr: v.signalHdr, activeInput: v.activeInput, soundEffects}
  }
  function decodePicture(raw: unknown, expected: AgentSelectionStatus): PictureLevels | null {
    if (!raw || typeof raw !== 'object') return null
    const v = raw as Record<string, unknown>
    if (v.revision !== expected.revision || v.generation !== expected.generation || v.selectedId !== expected.selectedId
      || !v.levels || typeof v.levels !== 'object') return null
    const levels = v.levels as Record<string, unknown>
    const {brightness, contrast, saturation, sharpness} = levels
    if (!readNumber(brightness, 0) || !readNumber(contrast, 0) || !readNumber(saturation, 0) || !readNumber(sharpness, 0)) return null
    return {brightness, contrast, saturation, sharpness}
  }
  async function operate(kind: 'connect' | 'read' | 'picture' | 'all') {
    const snapshot = selection
    if (!supported || busy || !snapshot || snapshot.selectedId === null
      || snapshot.phase !== (kind === 'connect' ? 'pending' : 'provider_verified')) return
    const request = ++ticket
    busy = true
    if (kind !== 'picture') observation = null
    if (kind !== 'read') picture = null
    error = ''
    const stamp = {revision: snapshot.revision, generation: snapshot.generation}
    try {
      if (kind === 'connect') {
        const updated = parseAgentSelectionStatus(await invoke<unknown>('connect_selected_agent', stamp))
        if (request !== ticket) return
        if (!updated || !acceptsAgentSelectionStatus('status', snapshot, updated)
          || updated.phase !== 'provider_verified' || updated.revision !== snapshot.revision
          || updated.generation !== snapshot.generation || updated.selectedId !== snapshot.selectedId) {
          throw Error('selection changed')
        }
        watermark = updated
        selection = updated
      } else {
        let value: AgentObservation | null = null
        let levels: PictureLevels | null = null
        if (kind !== 'picture') {
          value = decodeRead(await invoke<unknown>('refresh_agent_dashboard', stamp), snapshot)
          if (request !== ticket) return
          if (!value) throw Error('invalid observation')
        }
        if (kind !== 'read') {
          levels = decodePicture(await invoke<unknown>('read_agent_picture', stamp), snapshot)
          if (request !== ticket) return
          if (!levels) throw Error('invalid picture')
        }
        const current = parseAgentSelectionStatus(await invoke<unknown>('agent_selection_status'))
        if (request !== ticket) return
        if (!current || !acceptsAgentSelectionStatus('status', snapshot, current)
          || current.revision !== snapshot.revision || current.generation !== snapshot.generation
          || current.phase !== 'provider_verified' || current.selectedId !== snapshot.selectedId) throw Error('selection changed')
        // Publish the grouped read only after both replies and the final
        // ownership check agree. The reads themselves are sequential.
        if (kind !== 'picture') observation = value
        if (kind !== 'read') picture = levels
      }
    } catch {
      if (request !== ticket) return
      selection = null
      observation = null
      picture = null
      chosen = ''
      error = kind === 'connect' ? '未能连接，请重新查看状态。' : '未取得当前读取结果，请重新查看状态。'
    } finally { if (request === ticket) busy = false }
  }
  function switchLabel(value: boolean | null) { return value === null ? '未知' : value ? '开' : '关' }
</script>

<details class="extra">
  <summary>Agent 连接</summary>
  <p class="hint">只显示由连接提供程序登记的目标，不使用上面的 ADB 地址。这里不授权显示器控制。</p>
  {#if !supported}
    <p role="status">当前环境不支持 Agent 连接。</p>
  {:else}
    <button disabled={busy} onclick={() => act('status')}>查看 Agent 状态</button>
    {#if selection}
      <p role="status">{label}{selected ? ' · ' + selected.host + ':' + selected.port : ''}{selection.providerConfigured ? '' : '：尚未配置 Agent 连接提供程序。'}</p>
      {#if selection.providerConfigured && selection.candidates.length}
        <label for="agent-candidate">已登记目标</label>
        <select id="agent-candidate" bind:value={chosen} disabled={busy}>
          <option value="">请选择目标</option>
          {#each selection.candidates as candidate (candidate.id)}
            <option value={String(candidate.id)}>{candidate.host}:{candidate.port}</option>
          {/each}
        </select>
        <button disabled={busy || chosen === ''} onclick={() => act('select')}>选择 Agent 目标</button>
        {#if selection.phase === 'pending'}<button disabled={busy} onclick={() => operate('connect')}>连接所选 Agent</button>{/if}
        {#if selection.phase === 'provider_verified'}
          <button disabled={busy} onclick={() => operate('all')}>读取概览和图像参数</button>
          <button disabled={busy} onclick={() => operate('read')}>读取 Agent 状态</button>
          <button disabled={busy} onclick={() => operate('picture')}>读取图像参数</button>
        {/if}
        {#if selection.selectedId !== null}<button disabled={busy} onclick={() => act('cancel')}>取消 Agent 选择</button>{/if}
      {/if}
    {/if}
    {#if observation}
      <p class="hint">以下仅为本次读取；不是设备写入许可。</p>
      <div class="control-row"><span>背光</span><output>{observation.backlight ?? '未知'}</output></div>
      <div class="control-row"><span>音量（原始档位）</span><output>{observation.volume ?? '未知'} / {observation.volumeMax ?? '未知'}</output></div>
      <div class="control-row"><span>静音</span><output>{switchLabel(observation.muted)}</output></div>
      <div class="control-row"><span>当前输入</span><output>{observation.activeInput === null ? '未知' : inputs[observation.activeInput]}</output></div>
      <div class="control-row"><span>信号 HDR</span><output>{switchLabel(observation.signalHdr)}</output></div>
      {#if observation.soundEffects.status === 'observed'}
        <details class="extra">
          <summary>音效参数</summary>
          <div class="control-row"><span>音效模式编号</span><output>{observation.soundEffects.modeId ?? '未知'}</output></div>
          <div class="control-row"><span>音频输出编号</span><output>{observation.soundEffects.outputId ?? '未知'}</output></div>
          <div class="control-row"><span>环绕 / 对白增强 / 低音增强</span><output>{observation.soundEffects.dap.map(value => value ?? '未知').join(' / ')}</output></div>
          <div class="control-row"><span>五段均衡器（低频到高频）</span><output>{observation.soundEffects.eq.map(value => value ?? '未知').join(' / ')}</output></div>
        </details>
      {:else if observation.soundEffects.status !== 'not_read'}
        <p class="hint">{observation.soundEffects.status === 'unsupported' ? 'Agent 未声明支持音效读取。' : '本次未取得有效的音效参数。'}</p>
      {/if}
    {/if}
    {#if picture}
      <p class="hint">图像亮度与背光是不同的设置。未返回的参数显示为未知。</p>
      <div class="control-row"><span>图像亮度</span><output>{picture.brightness ?? '未知'}</output></div>
      <div class="control-row"><span>对比度</span><output>{picture.contrast ?? '未知'}</output></div>
      <div class="control-row"><span>饱和度</span><output>{picture.saturation ?? '未知'}</output></div>
      <div class="control-row"><span>锐度</span><output>{picture.sharpness ?? '未知'}</output></div>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  {/if}
</details>
{#if showReplay}<AgentControlReplay {supported} />{/if}
