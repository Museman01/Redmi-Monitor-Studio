<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { formatReading, replayFixture, scenarios } from './fixturePreview'
  import type { FixtureReport, Scenario } from './fixturePreview'

  let { native }: { native: boolean } = $props()
  const names: Record<Scenario, string> = { normal: '正常', partial: '部分数据缺失', disconnected: '刷新中断开' }
  let scenario = $state<Scenario>('normal')
  let report = $state.raw<FixtureReport | null>(null)
  let busy = $state(false)
  let error = $state(false)

  async function replay() {
    if (!native || busy) return
    busy = true
    report = null
    error = false
    try { report = await replayFixture(invoke<FixtureReport>, scenario) }
    catch { error = true }
    finally { busy = false }
  }
</script>

<section class="panel" aria-label="虚构场景回放">
  <p class="hint">仅展示 Rust 核心内置的虚构读数。不会读取设备或系统状态，不会应用设置。</p>
  {#if native}
    <div class="control-row">
      <label for="fixture-scenario">内置场景</label>
      <select id="fixture-scenario" bind:value={scenario} disabled={busy}
        onchange={() => { report = null; error = false }}>
        {#each scenarios as name}
          <option value={name}>{names[name]}</option>
        {/each}
      </select>
    </div>
    <button type="button" onclick={replay} disabled={busy}>回放场景</button>
    {#if busy}<p role="status">正在回放…</p>{/if}
    {#if error}<p class="error" role="alert">无法回放此虚构场景。</p>{/if}
  {:else}
    <p class="hint">浏览器预览无法运行 Rust 核心。此处不显示替代数据。</p>
  {/if}
</section>

{#if report}
  <p class="hint" role="status">{names[report.scenario]}：{report.frames.length} 个虚构步骤</p>
  {#each report.frames as frame (frame.revision)}
    <section class="panel">
      <div class="panel-heading"><div><h2>模拟步骤 · {frame.revision}</h2></div></div>
      {#if frame.current}
        <div class="control-row"><span>信号源</span><output>{formatReading(frame.current.source)}</output></div>
        <div class="control-row"><span>背光</span><output>{formatReading(frame.current.backlight)}</output></div>
        <div class="control-row"><span>音量（原始档位）</span><output>{formatReading(frame.current.volumeNative)}</output></div>
        <div class="control-row"><span>HDR</span><output>{formatReading(frame.current.hdr)}</output></div>
        <div class="control-row"><span>画质模式</span><output>{frame.current.pictureMode.mode ?? frame.current.pictureMode.status}</output></div>
        <div class="control-row"><span>音效数据</span><output>{frame.current.audioStatus}</output></div>
        <div class="control-row"><span>准星可用性</span><output>{frame.current.crosshairGate}</output></div>
      {:else}
        <p>模拟连接已断开；已丢弃断开前发起的过期结果。</p>
      {/if}
      {#if frame.tray.status === 'connected'}
        <div class="control-row"><span>模拟托盘：背光 / 音量</span><output>{frame.tray.backlight ?? '未知'} / {frame.tray.volumePercent === null ? '未知' : `${frame.tray.volumePercent}%`}</output></div>
      {:else}
        <p class="hint">模拟托盘：连接提示</p>
      {/if}
    </section>
  {/each}
{/if}
