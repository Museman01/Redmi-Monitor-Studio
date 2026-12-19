import { test, expect } from '@playwright/test'

test('grouped Agent read publishes both sections only for the current selection', async ({ page }) => {
  // Explicit isolated read-only entry point with fictional IPC replies.
  await page.addInitScript(() => {
    const stamp = { revision: 1, generation: 2, selectedId: 0 }
    const status = { ...stamp, providerConfigured: true, phase: 'provider_verified',
      candidates: [{ id: 0, host: 'fixture.test', port: 443 }] }
    const calls: { cmd: string; args: unknown }[] = []
    Reflect.set(window, '__RMS_AGENT_READ_ONLY__', true)
    Reflect.set(window, 'groupedReadCalls', calls)
    Reflect.set(window, '__TAURI_INTERNALS__', {
      invoke: async (cmd: string, args: unknown) => {
        calls.push({ cmd, args })
        switch (cmd) {
          case 'agent_selection_status':
            return Reflect.get(window, 'groupedSelectionRetired')
              ? { ...status, generation: 3, phase: 'disconnected', selectedId: null }
              : status
          case 'refresh_agent_dashboard':
            return { ...stamp, backlight: 66, volume: 9, volumeMax: 30, muted: false,
              signalHdr: null, activeInput: 'dp', soundEffects: { status: 'not_read' } }
          case 'read_agent_picture':
            await new Promise<void>(resolve => Reflect.set(window, 'releaseGroupedPicture', resolve))
            return { ...stamp, levels: { brightness: 48, contrast: 50, saturation: null, sharpness: 30 } }
          default: throw Error('Unexpected fixture IPC')
        }
      },
    })
  })
  await page.goto('/')
  await page.getByText('Agent 连接', { exact: true }).click()
  await page.getByRole('button', { name: '查看 Agent 状态' }).click()
  const refresh = page.getByRole('button', { name: '读取概览和图像参数' })
  const outputs = page.locator('main output')
  const pictureWaiting = () => page.evaluate(() => typeof Reflect.get(window, 'releaseGroupedPicture') === 'function')
  const settlePicture = (retire: boolean) => page.evaluate(retire => {
    Reflect.set(window, 'groupedSelectionRetired', retire)
    const resolve = Reflect.get(window, 'releaseGroupedPicture')
    Reflect.deleteProperty(window, 'releaseGroupedPicture')
    resolve()
  }, retire)
  await refresh.click()
  await expect.poll(pictureWaiting).toBe(true)
  await expect(refresh).toBeDisabled()
  await expect(outputs).toHaveCount(0)
  await settlePicture(false)
  await expect(outputs).toHaveText(['66', '9 / 30', '关', 'DisplayPort', '未知', '48', '50', '未知', '30'])
  const calls = await page.evaluate(() => Reflect.get(window, 'groupedReadCalls'))
  expect(calls.map((c: {cmd: string}) => c.cmd)).toEqual([
    'agent_selection_status', 'refresh_agent_dashboard', 'read_agent_picture', 'agent_selection_status',
  ])
  const stamp = { revision: 1, generation: 2 }
  expect(calls.slice(1, 3).map((c: {args: unknown}) => c.args)).toEqual([stamp, stamp])

  await refresh.click()
  await expect.poll(pictureWaiting).toBe(true)
  await expect(outputs).toHaveCount(0)
  await settlePicture(true)
  await expect(page.getByRole('alert')).toHaveText('未取得当前读取结果，请重新查看状态。')
  await expect(outputs).toHaveCount(0)
})
