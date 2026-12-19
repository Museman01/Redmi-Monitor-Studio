<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { onDestroy } from 'svelte'

  type Candidate = {id: number; host: string; port: number}
  type Status = {
    revision: number; generation: number; providerConfigured: boolean
    selectedId: number | null; phase: 'disconnected' | 'pending' | 'provider_verified' | 'failed'
    candidates: Candidate[]
  }
  let { supported }: { supported: boolean } = $props()
  let selection = $state<Status | null>(null)
  let chosen = $state('')
  let busy = $state(false)
  let error = $state('')
  let ticket = 0
  const selected = $derived(selection?.candidates.find(row => row.id === selection?.selectedId))
  const label = $derived(selection?.phase === 'provider_verified' ? '提供程序已验证（上次状态）'
    : selection?.phase === 'pending' ? '等待已授权的提供程序验证'
    : selection?.phase === 'failed' ? '验证失败，未建立连接' : '未连接')

  onDestroy(() => { ++ticket })
  async function act(action: 'status' | 'select' | 'cancel') {
    if (!supported || busy) return
    const request = ++ticket
    const snapshot = selection
    const id = snapshot?.candidates.find(row => String(row.id) === chosen)?.id
    if (action !== 'status' && (!snapshot || (action === 'select' && id === undefined))) return
    busy = true
    error = ''
    try {
      const returned = action === 'status' ? await invoke<Status>('agent_selection_status') :
        await invoke<Status>(action === 'select' ? 'select_agent_candidate' : 'cancel_agent_selection', {
          revision: snapshot!.revision, generation: snapshot!.generation, ...(action === 'select' ? { id } : {})
        })
      if (request !== ticket) return
      if (snapshot && (returned.revision < snapshot.revision || returned.generation < snapshot.generation ||
          (action !== 'status' && (returned.revision !== snapshot.revision || returned.generation <= snapshot.generation || (action === 'select' && returned.selectedId !== id) ||
            (action === 'cancel' && returned.selectedId !== null))))) {
        selection = null; chosen = ''; error = '选择已变更，请重新查看。'; return
      }
      selection = returned
      chosen = returned.selectedId === null ? '' : String(returned.selectedId)
    } catch {
      if (request !== ticket) return
      selection = null; chosen = ''; error = '无法读取或选择 Agent 连接，请重新查看。'
    } finally { if (request === ticket) busy = false }
  }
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
        {#if selection.selectedId !== null}<button disabled={busy} onclick={() => act('cancel')}>取消 Agent 选择</button>{/if}
      {/if}
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  {/if}
</details>
