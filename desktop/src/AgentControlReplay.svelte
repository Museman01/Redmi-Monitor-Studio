<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { onDestroy } from 'svelte'

  import { decodeReplay, inputLabel, type Input, type Kind, type Scenario, type Target } from './agentControlReplay'

  let { supported }: { supported: boolean } = $props()
  let kind = $state<Kind>('backlight')
  let scenario = $state<Scenario>('apply')
  let backlight = $state<number | undefined>(48)
  let volume = $state<number | undefined>(30)
  let input = $state<Input>('hdmi1')
  let result = $state('')
  let busy = $state(false)
  let generation = 0
  const target = $derived.by((): Target | null => {
    if (kind === 'input') return Object.hasOwn(inputLabel, input) && input !== 'dp' ? {kind, value: input} : null
    const value = kind === 'backlight' ? backlight : volume
    const valid = typeof value === 'number' && Number.isInteger(value)
      && (kind === 'backlight' ? value >= 1 && value <= 100 && value !== 26 : value >= 0 && value <= 60)
    return valid ? {kind, value: value as number} : null
  })

  onDestroy(() => { ++generation })
  async function replay() {
    if (!supported || busy || target === null) return
    const expected = target
    const request = ++generation
    busy = true
    result = ''
    try {
      const raw = await invoke<unknown>('replay_agent_controls', { target: expected, scenario })
      if (request !== generation) return
      const message = decodeReplay(raw, expected)
      if (message === null) throw Error('invalid simulation result')
      result = message
    } catch {
      if (request === generation) result = '未能完成离线演练。'
    } finally { if (request === generation) busy = false }
  }
</script>

{#if supported}
<details class="extra">
  <summary>Agent 控制离线演练</summary>
  <p class="hint">仅用虚拟设备，不连接或修改任何显示器。每次从背光 26、音量 15/60（静音）和 DisplayPort 开始。</p>
  <fieldset disabled={busy} onchange={() => { result = '' }}>
    <label>控制项
      <select bind:value={kind}>
        <option value="backlight">背光</option>
        <option value="volume">音量</option>
        <option value="input">切换输入</option>
      </select>
    </label>
    {#if kind === 'input'}
      <label>目标输入
        <select bind:value={input}>
          <option value="hdmi1">HDMI 1</option>
          <option value="hdmi2">HDMI 2</option>
          <option value="usb_c">USB-C</option>
        </select>
      </label>
    {:else if kind === 'backlight'}
      <label>目标背光 <input type="number" min="1" max="100" step="1" bind:value={backlight} /></label>
    {:else}
      <label>目标音量 <input type="number" min="0" max="60" step="1" bind:value={volume} /></label>
    {/if}
    <label>虚拟设备行为
      <select bind:value={scenario}>
        <option value="apply">执行并回读</option>
        <option value="ignore">应答成功但未改变</option>
        <option value="lose_readback">无法取得回读</option>
        <option value="reject">拒绝请求</option>
      </select>
    </label>
    <button disabled={target === null} onclick={replay}>{busy ? '正在演练…' : '运行离线演练'}</button>
  </fieldset>
  {#if result}<p role="status">{result}</p>{/if}
</details>
{/if}
