export type Input = 'hdmi1' | 'hdmi2' | 'dp' | 'usb_c'
export type Kind = 'backlight' | 'volume' | 'input'
export type Scenario = 'apply' | 'ignore' | 'lose_readback' | 'reject'
export type Target = { kind: 'backlight' | 'volume'; value: number } | { kind: 'input'; value: Input }

export const inputLabel: Record<Input, string> = { hdmi1: 'HDMI 1', hdmi2: 'HDMI 2', dp: 'DisplayPort', usb_c: 'USB-C' }

function object(raw: unknown): Record<string, unknown> | null {
  return raw !== null && typeof raw === 'object' && !Array.isArray(raw) ? raw as Record<string, unknown> : null
}
function observedText(raw: unknown, kind: Kind): string | null {
  const reading = object(raw)
  if (!reading || reading.kind !== kind) return null
  const v = reading.value
  if (kind === 'input') {
    return v === 'desktop' ? '安卓桌面' : typeof v === 'string' && Object.hasOwn(inputLabel, v) ? inputLabel[v as Input] : null
  }
  const min = kind === 'backlight' ? 1 : 0
  const max = kind === 'backlight' ? 100 : 60
  return typeof v === 'number' && Number.isInteger(v) && v >= min && v <= max ? String(v) : null
}

export function decodeReplay(raw: unknown, expected: Target): string | null {
  const report = object(raw), echo = object(report?.target), verdict = object(report?.outcome)
  const baseline = observedText(report?.baseline, expected.kind)
  if (!verdict || !baseline || echo?.kind !== expected.kind || echo?.value !== expected.value) return null
  if (verdict.status === 'unknown' || verdict.status === 'rejected') {
    if (report?.readback !== null || Object.hasOwn(verdict, 'observed')) return null
    return verdict.status === 'unknown' ? '没有取得独立回读，无法确认。' : '虚拟设备拒绝了请求。'
  }
  if (verdict.status !== 'confirmed' && verdict.status !== 'mismatch') return null
  const readback = object(report?.readback), reading = object(verdict.observed)
  const value = reading?.value, observed = observedText(reading, expected.kind)
  const key = expected.kind === 'input' ? 'activeInput' : expected.kind
  if (!observed || !readback || readback[key] !== value) return null
  const exact = value === expected.value && (expected.kind !== 'volume' || readback.muted === false)
  if (exact !== (verdict.status === 'confirmed')) return null
  return exact ? '独立回读已确认：' + observed : '独立回读不匹配：' + observed
}
