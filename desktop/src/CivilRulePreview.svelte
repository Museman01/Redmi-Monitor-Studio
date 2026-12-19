<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { onDestroy } from 'svelte'
  import { createCivilRulePreview } from './civilRulePreview'
  import type { CivilInput, PreviewRequest, PreviewView } from './civilRulePreview'

  let { ruleContext, devices, supported }: {
    ruleContext: () => { revision?: number; epoch: number; mutating: boolean }; devices: { id: string }[]; supported: boolean
  } = $props()
  let target = $state('')
  let date = $state('')
  let time = $state('')
  let offset = $state('')
  let resolution = $state<CivilInput['resolution']>('resolved')
  let rendered = $state<{ view: PreviewView; epoch: number; revision: number; target: string } | null>(null)
  let busy = $state(false)
  let requestId = 0
  const exactTarget = $derived(devices.some(device => device.id === target) ? target : '')
  const parent = $derived(ruleContext())
  const view = $derived(
    !parent.mutating && rendered?.epoch === parent.epoch && rendered.revision === parent.revision &&
      rendered.target === exactTarget ? rendered.view : null
  )
  const call: PreviewRequest = request => invoke('preview_civil_rule_event', { request })
  const controller = createCivilRulePreview(call, () => {
    const current = ruleContext()
    return supported && current.revision !== undefined
      ? { ...current, revision: current.revision, target: exactTarget } : null
  })
  function invalidate() {
    ++requestId
    controller.invalidate()
    rendered = null
    busy = false
  }
  $effect(() => {
    void exactTarget; void parent; void date; void time; void offset; void resolution
    invalidate()
  })
  onDestroy(invalidate)
  async function run(mode: 'baseline' | 'tick' | 'resume' | 'refresh') {
    const id = ++requestId
    const selected = exactTarget
    const start = ruleContext()
    if (start.mutating || start.revision === undefined) return
    rendered = null
    busy = true
    const result = await controller.run(mode, { date, time, offset, resolution })
    const current = ruleContext()
    if (id !== requestId || selected !== exactTarget || current.mutating ||
        current.revision !== start.revision || current.epoch !== start.epoch) return
    if (result) rendered = { view: result, target: selected, revision: start.revision, epoch: start.epoch }
    busy = false
  }
</script>

<section aria-label="定时规则预览">
  <h3>定时规则预览</h3>
  <p class="hint">手动输入时刻，仅显示匹配规则，不执行、不读取系统时间。</p>
  {#if !supported || parent.revision === undefined}
    <p role="status">当前版本或运行环境不支持此预览。</p>
  {:else}
    <div class="control-row"><label for="civil-preview-target">预览目标</label>
      <select id="civil-preview-target" value={exactTarget} onchange={e => target = e.currentTarget.value}>
        <option value="">请选择模拟显示器</option>
        {#each devices as device, i (device.id)}
          <option value={device.id}>模拟显示器 {i + 1}</option>
        {/each}
      </select>
    </div>
    <div class="control-row"><label for="civil-preview-date">日期</label><input id="civil-preview-date" type="date" bind:value={date}></div>
    <div class="control-row"><label for="civil-preview-time">时间</label><input id="civil-preview-time" type="time" bind:value={time}></div>
    <div class="control-row"><label for="civil-preview-offset">UTC 偏移</label><input id="civil-preview-offset" placeholder="+08:00" maxlength="6" bind:value={offset}></div>
    <div class="control-row"><label for="civil-preview-resolution">时刻类型</label>
      <select id="civil-preview-resolution" bind:value={resolution}>
        <option value="resolved">已确定 UTC 偏移</option>
        <option value="nonexistent">夏令时跳过的时刻</option>
        <option value="unresolved_fold">重复时刻，偏移未知</option>
      </select>
    </div>
    <div class="preset-list">
      <button disabled={busy || parent.mutating || !exactTarget} onclick={() => run('baseline')}>设定时间基线</button>
      <button disabled={busy || parent.mutating || !exactTarget} onclick={() => run('tick')}>预览时刻</button>
      <button disabled={busy || parent.mutating || !exactTarget} onclick={() => run('resume')}>预览模拟唤醒</button>
      <button disabled={busy || parent.mutating || !exactTarget} onclick={() => run('refresh')}>按最新规则刷新上一时刻</button>
    </div>
    {#if parent.mutating}<p role="status">正在保存规则，预览已清除。</p>{:else if busy}<p role="status">正在预览…</p>{/if}
    {#if view}<p role="status">{view.message}</p>{/if}
    {#if view?.ids?.length}<ul>{#each view.ids as id}<li>{id}</li>{/each}</ul>{/if}
  {/if}
</section>
