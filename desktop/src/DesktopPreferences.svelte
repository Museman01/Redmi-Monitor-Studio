<script lang="ts">
  import { invoke } from '@tauri-apps/api/core'
  import { loadDesktopPreferences, preferenceError, saveDesktopPreferences } from './desktopPreferences'
  import type { PreferenceDraft } from './desktopPreferences'

  let { native }: { native: boolean } = $props()
  let token = $state<string | null>(null)
  let draft = $state<PreferenceDraft | null>(null)
  let busy = $state(false)
  let message = $state('')
  let error = $state('')

  async function readArchive() {
    if (!native || busy) return
    busy = true
    token = null
    message = ''
    error = ''
    try {
      const archive = await loadDesktopPreferences(invoke)
      token = archive.token
      draft = archive.draft
      message = archive.status === 'missing'
        ? '还没有存档，已载入默认草稿。'
        : `已读取版本 ${archive.revision}，未应用设置。`
    } catch (e) {
      // Keep an unsaved draft visible for reference but never let it overwrite
      // a file after a failed reread.
      error = preferenceError(e)
    } finally { busy = false }
  }

  async function saveArchive() {
    if (!native || busy || !token || !draft) return
    const current = token
    busy = true
    token = null
    message = ''
    error = ''
    try {
      const archive = await saveDesktopPreferences(invoke, current, draft)
      token = archive.token
      draft = archive.draft
      message = `存档已保存（版本 ${archive.revision}），未应用设置。`
    } catch (e) {
      error = preferenceError(e)
    } finally { busy = false }
  }
</script>

<section class="panel" aria-labelledby="desktop-preferences-title">
  <div class="panel-heading"><div><h2 id="desktop-preferences-title">应用偏好存档</h2></div></div>
  <p class="hint">只保存下面四项偏好。读取会把存档载入草稿，不会改变当前主题、窗口行为、开机启动或显示器设置。</p>
  {#if native}
    <button type="button" onclick={readArchive} disabled={busy}>读取存档</button>
    {#if draft}
      <div class="control-row">
        <label for="archive-theme">主题偏好</label>
        <select id="archive-theme" bind:value={draft.appearance} disabled={busy || !token}>
          <option value="system">跟随系统</option><option value="light">浅色</option><option value="dark">深色</option>
        </select>
      </div>
      <div class="control-row">
        <label for="archive-close">关闭行为偏好</label>
        <select id="archive-close" bind:value={draft.closeBehavior} disabled={busy || !token}>
          <option value="closeWindow">仅关闭窗口</option><option value="quitApp">退出应用</option>
        </select>
      </div>
      <div class="control-row">
        <label for="archive-restore">连接时恢复偏好</label>
        <select id="archive-restore" bind:value={draft.restoreOnConnect} disabled={busy || !token}>
          <option value={true}>启用</option><option value={false}>关闭</option>
        </select>
      </div>
      <div class="control-row">
        <label for="archive-autostart">开机启动意愿</label>
        <select id="archive-autostart" bind:value={draft.autostartDesired} disabled={busy || !token}>
          <option value={null}>未设定</option><option value={true}>希望启用</option><option value={false}>希望关闭</option>
        </select>
      </div>
      <button type="button" onclick={saveArchive} disabled={busy || !token}>保存存档</button>
    {/if}
    {#if busy}<p role="status">正在访问存档…</p>{/if}
    {#if message}<p class="hint" role="status">{message}</p>{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  {:else}
    <p class="hint">此存档只在桌面应用可用。</p>
  {/if}
</section>
