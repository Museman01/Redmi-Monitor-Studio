type Context = { revision: number; target: string; epoch: number; mutating: boolean }
type Stamp = { revision: number; generation: number; sequence: number }
export type CivilInput = { date: string; time: string; offset: string; resolution: 'resolved' | 'nonexistent' | 'unresolved_fold' }
export type PreviewView = { message: string; ids?: string[] }
type Reply = Stamp & {
  status?: string; target?: string; minute?: unknown; executed?: boolean; matchingRuleIds?: unknown; requiresRebaseline?: boolean
}
export type PreviewRequest = (request: Record<string, unknown>) => Promise<Reply>

const stale = '规则或模拟目标已变更，请重新预览。'
const earlier = '时间早于已接受的样本。请重新设定基线，再预览。'

export function civilResolution(input: CivilInput): Record<string, unknown> | null {
  if (input.resolution !== 'resolved') return { kind: input.resolution }
  const date = /^(\d{4})-(\d{2})-(\d{2})$/.exec(input.date)
  const time = /^(\d{2}):(\d{2})$/.exec(input.time)
  const offset = /^([+-])(\d{2}):(\d{2})$/.exec(input.offset.trim())
  if (!date || !time || !offset) return null
  const [, y, m, d] = date.map(Number)
  const [, hour, minute] = time.map(Number)
  const oh = Number(offset[2]), om = Number(offset[3])
  if (y < 1 || m < 1 || m > 12 || d < 1 || hour > 23 || minute > 59 || oh > 23 || om > 59) return null
  const leap = y % 4 === 0 && (y % 100 !== 0 || y % 400 === 0)
  if (d > [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][m - 1]) return null
  return { kind: 'resolved', year: y, month: m, day: d, hour, minute, utc_offset_minutes: (oh * 60 + om) * (offset[1] === '-' ? -1 : 1) }
}

export function createCivilRulePreview(request: PreviewRequest, context: () => Context | null) {
  let ticket = 0
  const stamp = (r: Reply, expected: Stamp) =>
    r.revision === expected.revision && r.generation === expected.generation && r.sequence === expected.sequence

  async function run(mode: 'baseline' | 'tick' | 'resume' | 'refresh', input: CivilInput): Promise<PreviewView | null> {
    const id = ++ticket
    const supplied = context()
    const start = supplied ? { ...supplied } : null
    if (!start || !Number.isSafeInteger(start.revision) || start.revision < 0 || !start.target)
      return { message: '当前版本或模拟目标不支持此预览。' }
    if (start.mutating) return null
    const stillCurrent = () => {
      const latest = context()
      return id === ticket && latest?.target === start.target && latest.revision === start.revision &&
        latest.epoch === start.epoch && !latest.mutating
    }
    const checked = () => stillCurrent() ? { message: stale } : null
    const resolution = mode === 'refresh' ? null : civilResolution(input)
    if (mode !== 'refresh' && !resolution) return { message: '请输入有效日期、时间和 UTC 偏移，例如 +08:00。' }
    if (mode === 'baseline' && resolution?.kind !== 'resolved') return { message: '基线必须是已确定 UTC 偏移的实际时刻。' }

    let duplicate = false
    try {
      const status = await request({ kind: 'status' })
      if (!stillCurrent()) return null
      if (status.revision !== start.revision) return checked()
      if (!Number.isSafeInteger(status.generation) || status.generation < 0 ||
          !Number.isSafeInteger(status.sequence) || status.sequence < 0)
        return { message: '当前客户端不支持定时规则预览。' }
      let expected: Stamp = { revision: start.revision, generation: status.generation, sequence: status.sequence }
      if (mode === 'baseline') {
        if (expected.generation >= Number.MAX_SAFE_INTEGER) return { message: '无法再建立新的时间基线。' }
        expected = { revision: start.revision, generation: expected.generation + 1, sequence: 0 }
        const reset = await request({ kind: 'rebaseline', revision: expected.revision, generation: expected.generation })
        if (!stillCurrent()) return null
        if (!stamp(reset, expected) || reset.status !== 'rebaselined') return checked()
      } else {
        if (status.requiresRebaseline) return { message: earlier }
        if (status.generation === 0 || status.sequence === 0) return { message: '请先设定时间基线。' }
      }
      if (mode !== 'refresh') {
        if (expected.sequence >= Number.MAX_SAFE_INTEGER) return { message: '请重新设定时间基线。' }
        expected = { ...expected, sequence: expected.sequence + 1 }
        const observed = await request({ kind: 'observe', ...expected, event: mode === 'resume' ? 'resume' : 'tick', resolution })
        if (!stillCurrent()) return null
        if (!stamp(observed, expected)) return checked()
        if (mode === 'baseline') {
          return observed.status === 'baseline'
            ? { message: '已设定基线。可输入稍后的时刻，或预览模拟唤醒。' }
            : checked()
        }
        if (observed.status === 'baseline') return { message: '请先设定时间基线。' }
        duplicate = observed.status === 'duplicate'
        if (observed.status !== 'current' && !duplicate) return checked()
        // Only the native command knows whether this duplicate retained the
        // exact admitted occurrence, including after a panel remount.
      }
      const result = await request({
        kind: mode === 'refresh' ? 'refresh' : 'inspect', ...expected, target: start.target
      })
      if (!stillCurrent()) return null
      if (!stamp(result, expected) || result.target !== start.target || result.status !== 'preview' ||
          result.executed !== false || typeof result.minute !== 'number' ||
          !Number.isInteger(result.minute) || result.minute < 0 || result.minute >= 1440 || !Array.isArray(result.matchingRuleIds) ||
          !result.matchingRuleIds.every(id => typeof id === 'string')) return checked()
      const final = await request({ kind: 'status' })
      if (!stillCurrent()) return null
      if (!stamp(final, expected) || final.requiresRebaseline) return checked()
      const ids = result.matchingRuleIds as string[]
      const minute = result.minute
      const label = [Math.floor(minute / 60), minute % 60].map(n => String(n).padStart(2, '0')).join(':')
      return { message: label + (ids.length ? ' 匹配的规则（未执行）' : ' 没有规则匹配（未执行）。'), ids }
    } catch (error) {
      if (!stillCurrent()) return null
      const detail = String(error)
      if (/EarlierInstant|Backward UTC/.test(detail)) return { message: earlier }
      if (/Unresolved/.test(detail) && input.resolution === 'nonexistent') return { message: '这个时刻因夏令时跳时而不存在。' }
      if (/Unresolved/.test(detail)) return { message: '这个时刻重复出现，请明确选择它的 UTC 偏移。' }
      if (/InvalidCivilMinute/.test(detail)) return { message: '日期、时间或 UTC 偏移无效。' }
      if (/Stale/.test(detail)) return { message: stale }
      if (duplicate && /No current|current edit revision/.test(detail))
        return { message: '这个重复时刻没有可显示的预览。若是回拨后第二次出现，请确认 UTC 偏移。' }
      if (/No current|current edit revision/.test(detail))
        return { message: '没有可刷新的同一分钟预览。请重新提交预览时刻。' }
      return { message: '暂时无法预览，请确认客户端支持且没有正在保存规则。' }
    }
  }
  return { run, invalidate() { ++ticket } }
}
