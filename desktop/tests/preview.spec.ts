import { test, expect } from '@playwright/test'

test('shared state across pages', async ({ page }) => {
  await page.goto('/')
  await page.locator('#brightness').fill('83')
  await page.getByRole('button', {name:'显示', exact:true}).click()
  await expect(page.locator('#display-brightness')).toHaveValue('83')
  await page.getByRole('checkbox', {name:'HDR', exact:true}).check()
  await page.getByRole('button', {name:'概览', exact:true}).click()
  await expect(page.getByRole('button', {name:'HDR 开启 画质'})).toBeVisible()
})

test('model-specific inputs and reset', async ({ page }) => {
  await page.goto('/')
  await expect(page.locator('#source option')).toHaveCount(3)
  await page.getByLabel('选择型号').selectOption('2026')
  await page.locator('#source').selectOption('USB-C')
  await page.getByLabel('选择型号').selectOption('2025')
  await expect(page.locator('#source')).toHaveValue('DP')
  await expect(page.locator('#source option')).toHaveCount(3)
  await page.getByRole('button', {name:'办公', exact:true}).click()
  await expect(page.locator('#brightness')).toHaveValue('38')
  await page.getByRole('button', {name:'设置', exact:true}).click()
  await page.getByRole('button', {name:'重置', exact:true}).click()
  await page.getByRole('button', {name:'概览', exact:true}).click()
  await expect(page.locator('#brightness')).toHaveValue('65')
})

test('browser never exposes real hardware writes', async ({ page }) => {
  await page.goto('/')
  await page.getByRole('checkbox', {name:'演示模式'}).uncheck()
  await page.getByLabel('显示器 IP 地址').fill('192.0.2.1')
  await expect(page.getByRole('button', {name:'连接并诊断'})).toBeDisabled()
  await expect(page.getByRole('button', {name:'切换信号源'})).toHaveCount(0)
  await page.getByRole('checkbox', {name:'演示模式'}).check()
  await expect(page.locator('#brightness')).toBeVisible()
})

test('compact navigation and themes', async ({ page }) => {
  await page.setViewportSize({width:680, height:640})
  await page.goto('/')
  await page.getByRole('button', {name:'设置', exact:true}).click()
  await page.getByLabel('主题').selectOption('dark')
  await expect(page.locator('.shell')).toHaveAttribute('data-theme','dark')
  await page.getByRole('button', {name:'音频', exact:true}).click()
  await expect(page.locator('#audio-volume')).toBeVisible()
})
