export type PreferenceDraft = {
  appearance: 'system' | 'light' | 'dark'
  closeBehavior: 'closeWindow' | 'quitApp'
  restoreOnConnect: boolean
  autostartDesired: boolean | null
}

export type PreferencesRecord = {
  status: 'missing' | 'present'
  revision: string | null
  token: string
  draft: PreferenceDraft
}

type Invoke = (command: 'load_desktop_preferences' | 'save_desktop_preferences', args?: {
  token: string
  draft: PreferenceDraft
}) => Promise<unknown>

function counter(value: unknown): value is string {
  return typeof value === 'string' && /^[1-9][0-9]{0,19}$/.test(value)
}

function record(value: unknown): PreferencesRecord {
  if (!value || typeof value !== 'object') throw new Error('invalid-response')
  const result = value as Partial<PreferencesRecord>
  const draft = result.draft
  if (
    !counter(result.token) ||
    !(result.status === 'missing' && result.revision === null ||
      result.status === 'present' && counter(result.revision)) ||
    !draft || !['system', 'light', 'dark'].includes(draft.appearance) ||
    !['closeWindow', 'quitApp'].includes(draft.closeBehavior) ||
    typeof draft.restoreOnConnect !== 'boolean' ||
    !(draft.autostartDesired === null || typeof draft.autostartDesired === 'boolean')
  ) throw new Error('invalid-response')

  return {
    token: result.token,
    status: result.status,
    revision: result.revision,
    draft: {
      appearance: draft.appearance,
      closeBehavior: draft.closeBehavior,
      restoreOnConnect: draft.restoreOnConnect,
      autostartDesired: draft.autostartDesired,
    },
  }
}

export async function loadDesktopPreferences(invoke: Invoke): Promise<PreferencesRecord> {
  return record(await invoke('load_desktop_preferences'))
}

export async function saveDesktopPreferences(
  invoke: Invoke, token: string, draft: PreferenceDraft,
): Promise<PreferencesRecord> {
  if (!counter(token)) throw new Error('reload-required')
  const result = record(await invoke('save_desktop_preferences', {
    token,
    draft: {
      appearance: draft.appearance,
      closeBehavior: draft.closeBehavior,
      restoreOnConnect: draft.restoreOnConnect,
      autostartDesired: draft.autostartDesired,
    },
  }))
  if (result.status !== 'present' || result.token === token) throw new Error('invalid-response')
  return result
}

export function preferenceError(error: unknown): string {
  switch (error instanceof Error ? error.message : error) {
    case 'busy': return '另一个应用实例正在保存，请稍后重新读取。'
    case 'changed': return '存档已变化，请重新读取。'
    case 'reload-required': return '此编辑已失效，请重新读取。'
    case 'corrupt': return '存档无法解析，原文件未覆盖。'
    case 'unsupported-version': return '此版本无法读取该存档，原文件未覆盖。'
    case 'unsafe-location': return '存档位置不可用，原文件未覆盖。'
    case 'commit-uncertain': return '未能确认保存结果，请重新读取。'
    case 'invalid-draft': return '存档草稿包含无效选项。'
    default: return '无法访问应用偏好存档，请重新读取后再试。'
  }
}
