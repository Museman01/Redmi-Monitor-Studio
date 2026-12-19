type Candidate = { id: number; host: string; port: number }
type Phase = 'disconnected' | 'pending' | 'provider_verified' | 'failed'
export type AgentSelectionStatus = {
  revision: number; generation: number; providerConfigured: boolean
  selectedId: number | null; phase: Phase; candidates: Candidate[]
}
export type AgentSelectionAction = 'status' | 'select' | 'cancel'

function record(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function counter(value: unknown): value is number {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0
}

export function parseAgentSelectionStatus(value: unknown): AgentSelectionStatus | null {
  if (!record(value)) return null
  const { revision, generation, providerConfigured, selectedId, phase, candidates } = value
  if (!counter(revision) || !counter(generation) || typeof providerConfigured !== 'boolean'
    || !(selectedId === null || counter(selectedId))
    || !(phase === 'disconnected' || phase === 'pending' || phase === 'provider_verified' || phase === 'failed')
    || !Array.isArray(candidates) || candidates.length > 64) return null
  const rows: Candidate[] = []
  for (const [id, row] of candidates.entries()) {
    if (!record(row) || row.id !== id || typeof row.host !== 'string' || row.host.length === 0
      || !counter(row.port) || row.port === 0 || row.port > 65535) return null
    rows.push({ id, host: row.host, port: row.port })
  }
  if ((!providerConfigured && rows.length !== 0) || ((phase === 'disconnected') !== (selectedId === null))
    || (selectedId !== null && (!providerConfigured || selectedId >= rows.length))) return null
  return { revision, generation, providerConfigured, selectedId, phase, candidates: rows }
}

export function acceptsAgentSelectionStatus(action: AgentSelectionAction, prior: AgentSelectionStatus | null,
  returned: AgentSelectionStatus, requestedId?: number): boolean {
  if (prior === null) return action === 'status'
  if (returned.revision < prior.revision || returned.generation < prior.generation) return false
  if (returned.revision === prior.revision) {
    if (returned.providerConfigured !== prior.providerConfigured || returned.candidates.length !== prior.candidates.length
      || returned.candidates.some((row, id) => row.host !== prior.candidates[id].host || row.port !== prior.candidates[id].port)) return false
  } else if (returned.generation <= prior.generation) return false
  if (action !== 'status') {
    if (returned.revision !== prior.revision || returned.generation !== prior.generation + 1) return false
    return action === 'select'
      ? returned.phase === 'pending' && returned.selectedId === requestedId
      : returned.phase === 'disconnected' && returned.selectedId === null
  }
  if (returned.generation === prior.generation) {
    if (returned.selectedId !== prior.selectedId) return false
    return returned.phase === prior.phase || (prior.phase === 'pending'
      && (returned.phase === 'failed' || returned.phase === 'provider_verified'))
  }
  return true
}
