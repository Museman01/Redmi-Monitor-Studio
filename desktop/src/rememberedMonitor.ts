export type RememberedMonitor = { address: string; model: string }

export const rememberedMonitorKey = 'redmi-monitor-studio.remembered-monitor.v1'

export function localMonitorAddress(value: unknown): string | null {
  if (typeof value !== 'string') return null
  const match = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})(?::(\d{1,5}))?$/.exec(value.trim())
  if (!match) return null
  const [a, b, c, d] = match.slice(1, 5).map(Number)
  if ([a, b, c, d].some(part => part > 255)) return null
  if (!(a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 169 && b === 254 && c >= 1 && c <= 254))) return null
  const port = match[5] === undefined ? 5555 : Number(match[5])
  if (port < 1 || port > 65535) return null
  return `${a}.${b}.${c}.${d}:${port}`
}

export function rememberedMonitor(address: unknown, model: unknown): RememberedMonitor | null {
  const normalized = localMonitorAddress(address)
  if (!normalized || typeof model !== 'string') return null
  const name = model.trim()
  if (!name || name.length > 100 || /[\x00-\x1f\x7f]/.test(name) || /^(unknown|null|undefined|n\/a)$/i.test(name)) return null
  return { address: normalized, model: name }
}

export function loadRememberedMonitor(): RememberedMonitor | null {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(rememberedMonitorKey) ?? 'null')
    if (!value || typeof value !== 'object' || !('address' in value) || !('model' in value)) return null
    return rememberedMonitor(value.address, value.model)
  } catch { return null }
}

export function saveRememberedMonitor(value: RememberedMonitor | null): void {
  if (value === null) localStorage.removeItem(rememberedMonitorKey)
  else {
    const normalized = rememberedMonitor(value.address, value.model)
    if (!normalized) throw new Error('Invalid saved monitor')
    localStorage.setItem(rememberedMonitorKey, JSON.stringify(normalized))
  }
}
