export type SoundEffects =
  | { status: 'not_read' | 'unsupported' | 'rejected' | 'malformed' }
  | { status: 'observed'; modeId: string | null; outputId: string | null; dap: (number | null)[]; eq: (number | null)[] }

function integerId(id: unknown): id is string | null {
  return id === null || typeof id === 'string' && id.length <= 64 && /^-?(0|[1-9]\d*)$/.test(id)
}

function levels(values: unknown, length: number, min: number, max: number): values is (number | null)[] {
  return Array.isArray(values) && values.length === length && Array.from(values).every(
    v => v === null || typeof v === 'number' && Number.isInteger(v) && v >= min && v <= max,
  )
}

export function decodeSoundEffects(value: unknown): SoundEffects | null {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null
  const {status, mode_id, output_id, dap, eq} = value as Record<string, unknown>
  if (status === 'unsupported' || status === 'rejected' || status === 'malformed' || status === 'not_read') {
    return {status}
  }
  if (status !== 'observed' || !integerId(mode_id) || !integerId(output_id)
      || !levels(dap, 3, 0, 10) || !levels(eq, 5, -10, 10)) return null
  return {status, modeId: mode_id, outputId: output_id, dap: [...dap], eq: [...eq]}
}
