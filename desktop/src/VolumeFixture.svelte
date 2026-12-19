<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { simulateVolume, volumeScenarios, type VolumeReport, type VolumeScenario } from './volumeFixture'

  const names: Record<VolumeScenario, string> = {
    'ack-only': '仅收到模拟回执',
    'matching-readback': '独立模拟读回：一致',
    'mismatched-readback': '独立模拟读回：不一致',
    'wrong-readback-id': '独立模拟读回：响应不匹配',
  }
  const results: Record<VolumeReport['status'], string> = {
    'awaiting-readback': '已收到回执，仍待读回',
    'confirmed': '独立读回已确认音量',
    'mismatched': '独立读回与请求不一致',
    'unverified': '没有匹配的读回，音量未确认',
  }
  let choice = $state<VolumeScenario>('ack-only')
  let busy = $state(false)
  let error = $state(false)
  let report = $state.raw<VolumeReport | null>(null)
  async function run() {
    if (busy) return
    busy = true
    error = false
    report = null
    try { report = await simulateVolume(invoke<unknown>, choice) }
    catch { error = true }
    finally { busy = false }
  }
</script>
<section class="panel" aria-labelledby="fixture-volume-title">
  <div class="panel-heading"><div><h2 id="fixture-volume-title">虚构音量演练</h2></div></div>
  <p class="hint">使用固定的模拟设备和原始音量档位。回执不等于读回，不控制真实设备，也不确认静音状态。</p>
  <div class="control-row">
    <label for="fixture-volume-scenario">音量演练场景</label>
    <select id="fixture-volume-scenario" bind:value={choice} disabled={busy}
      onchange={() => { error = false; report = null }}>
      {#each volumeScenarios as name}
        <option value={name}>{names[name]}</option>
      {/each}
    </select>
  </div>
  <button type="button" onclick={run} disabled={busy}>运行音量模拟</button>
  {#if busy}<p role="status">正在演练…</p>{/if}
  {#if error}<p class="error" role="alert">无法完成此虚构音量演练。</p>{/if}
  {#if report}
    <p role="status">{results[report.status]}</p>
    <div class="control-row"><span>模拟初始音量</span><output>{report.baseline}</output></div>
    <div class="control-row"><span>模拟请求音量</span><output>{report.requested}</output></div>
    <div class="control-row"><span>回执后观测</span><output>{report.afterAck}</output></div>
    <div class="control-row"><span>当前观测</span><output>{report.current ?? '未知'}</output></div>
  {/if}
</section>
