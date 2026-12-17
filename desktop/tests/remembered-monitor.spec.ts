import { expect, test } from '@playwright/test'

const KEY = 'redmi-monitor-studio.remembered-monitor.v1'

test('remembers only an explicitly connected local monitor and reconnects read-only', async ({ page }) => {
  await page.addInitScript(() => {
    const calls: Array<{ command: string; args: unknown }> = []
    Reflect.set(window, 'isTauri', true)
    Reflect.set(window, 'rememberedMonitorCalls', calls)
    Reflect.set(window, '__TAURI_INTERNALS__', {
      invoke: async (command: string, args: unknown) => {
        calls.push({ command, args })
        if (command === 'windows_displays') return []
        if (command === 'connection_epoch') return '0'
        if (command === 'authorize_source') return true
        if (command === 'diagnose') {
          const model = sessionStorage.getItem('fixtureModel') ?? 'MiTV-MFFU1'
          return {
            session: 7, epoch: '0', bound: true, canSwitch: true,
            capabilities: { schema: 1, model, profile: '2025', platformProbe: true, pictureEvidence: false,
              sourceControl: { status: 'available', inputs: ['DP'] }, pictureWrite: false },
            report: { model: { value: model }, fingerprint: { value: 'not-to-be-saved' }, source: { value: '29' } }
          }
        }
        return undefined
      }
    })
  })

  await page.goto('/')
  await expect(page.getByRole('button', { name: '一键重连' })).toHaveCount(0)
  await page.getByLabel('显示器 IP 地址').fill('192.168.0.42')
  await page.getByRole('button', { name: '连接', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'REDMI G Pro 27U' })).toBeVisible()
  expect(await page.evaluate(key => localStorage.getItem(key), KEY)).toBeNull()
  await page.getByRole('button', { name: '记住此显示器' }).click()
  expect(await page.evaluate(key => JSON.parse(localStorage.getItem(key) ?? 'null'), KEY)).toEqual({
    address: '192.168.0.42:5555', model: 'MiTV-MFFU1'
  })

  await page.reload()
  const reconnect = page.getByRole('button', { name: '一键重连' })
  await expect(reconnect).toBeVisible()
  const actions = () => page.evaluate(() => (Reflect.get(window, 'rememberedMonitorCalls') as Array<{ command: string; args: unknown }>)
    .filter(({ command }) => /^(diagnose|authorize_source|switch_source|apply_ble)$/.test(command)))
  expect(await actions()).toEqual([])
  await reconnect.click()
  await expect(page.getByRole('heading', { name: 'REDMI G Pro 27U' })).toBeVisible()
  await expect(page.getByRole('button', { name: '切换信号源', exact: true })).toBeDisabled()
  expect(await actions()).toEqual([{ command: 'diagnose', args: { address: '192.168.0.42:5555', retry: false } }])

  await page.evaluate(() => sessionStorage.setItem('fixtureModel', 'Different display'))
  await reconnect.click()
  await expect(page.getByRole('alert')).toContainText('此地址的设备型号已变化')
  await expect(page.getByRole('button', { name: '切换信号源', exact: true })).toHaveCount(0)
  expect(await page.evaluate(key => JSON.parse(localStorage.getItem(key) ?? 'null')?.model, KEY)).toBe('MiTV-MFFU1')
  await page.getByRole('button', { name: '忘记此显示器' }).click()
  await page.reload()
  await expect(reconnect).toHaveCount(0)
  expect(await actions()).toEqual([])
})

test('rejects nonlocal and malformed remembered endpoints', async ({ page }) => {
  await page.goto('/')
  const result = await page.evaluate(async () => {
    const path = '/src/rememberedMonitor.ts'
    const { localMonitorAddress, rememberedMonitor } = await import(path) as typeof import('../src/rememberedMonitor')
    return {
      valid: ['10.0.0.7', '172.31.0.12:6666', '192.168.2.25:5555', '169.254.3.7'].map(localMonitorAddress),
      rejected: ['8.8.8.8', '127.0.0.1', '172.32.0.1', '192.168.2.256', '192.168.2.5:0',
        '192.168.2.5:65536', '192.168.2.5;exit', 'example.org', '::1'].map(localMonitorAddress),
      badModel: rememberedMonitor('192.168.2.25', 'unknown')
    }
  })
  expect(result.valid).toEqual(['10.0.0.7:5555', '172.31.0.12:6666', '192.168.2.25:5555', '169.254.3.7:5555'])
  expect(result.rejected.every(value => value === null)).toBe(true)
  expect(result.badModel).toBeNull()
})

