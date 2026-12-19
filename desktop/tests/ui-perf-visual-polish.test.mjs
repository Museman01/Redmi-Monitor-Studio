import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'

test('AgentConnection is lazy-loaded and monitor preview uses CSS variables', async () => {
  const app = await readFile(new URL('../src/App.svelte', import.meta.url), 'utf8')
  assert.doesNotMatch(app, /import AgentConnection from/)
  assert.match(app, /import\('\.\/AgentConnection\.svelte'\)/)
  assert.match(app, /--screen-level:/)
  assert.match(app, /data-hdr=\{device\.hdr \? 'on' : 'off'\}/)
})

test('preferences persistence caches last verified serialized value', async () => {
  const pref = await readFile(new URL('../src/preferences.ts', import.meta.url), 'utf8')
  assert.match(pref, /let lastVerifiedRaw: string \| null = null/)
  assert.match(pref, /previous===lastVerifiedRaw/)
})

test('CSS containment, thin scrollbars, high-contrast support, and single-blur budget hold', async () => {
  const appCss = await readFile(new URL('../src/app.css', import.meta.url), 'utf8')
  const glassCss = await readFile(new URL('../src/glass.css', import.meta.url), 'utf8')
  assert.match(appCss, /\.panel, \.control-row \{ contain: layout style; \}/)
  assert.match(appCss, /scrollbar-width: thin/)
  assert.match(appCss, /@media \(forced-colors: active\)/)
  assert.match(glassCss, /\.monitor-screen \{ opacity: var\(--screen-level, 1\); \}/)
  const activeBlurs = [...glassCss.matchAll(/\{[^}]*backdrop-filter:\s*blur\(/g)]
  assert.equal(activeBlurs.length, 1, 'Liquid Utility budget allows at most one active backdrop-filter')
})

test('usability shortcuts, quick mute, undo feedback, and accessible hints exist', async () => {
  const app = await readFile(new URL('../src/App.svelte', import.meta.url), 'utf8')
  assert.match(app, /aria-label="常用亮度"/)
  assert.match(app, /aria-pressed=\{device\.muted\}/)
  assert.match(app, /function undoPicture\(\)/)
  assert.match(app, /function stepRange\(/)
  assert.match(app, /请先点击上方“允许切换”解锁信号源切换/)
  assert.match(app, /title="开启：离线模拟演示；关闭：连接真实显示器"/)
})
