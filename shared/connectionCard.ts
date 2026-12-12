/** The `manage_connections` card, as the gateway streams it.
 *
 * `connection.request` opens the card and `connection.update` moves its rows; every frame
 * carries the full target snapshot (seq is a monotonic write counter), so the renderer never
 * derives state — it only replaces a row whose seq is newer. The card answers through
 * `connection.respond` with per-target outcomes, or Continue.
 */

export type ConnectionTargetState =
  | 'pending'
  | 'initiated'
  | 'connected'
  | 'skipped'
  | 'failed'
  | 'expired'
  | 'not_connected'

export interface ConnectionTarget {
  name: string
  kind: string
  action: string
  state: ConnectionTargetState
  resolved?: boolean
  detail?: string
  instructions?: string
  connectUrl?: string
  alias?: string
  /** The credentials an install still needs; values are typed by the user and go straight
   *  back through `connection.respond`, never through the transcript. */
  requiredEnv?: ConnectionEnvField[]
}

export interface ConnectionEnvField {
  name: string
  required: boolean
  secret: boolean
  default: string
  prompt?: string
}

export interface ConnectionCard {
  opId: string
  seq: number
  deadlineAt: number
  /** The operation closed; the card only reports it, it answers nothing more. */
  settled?: boolean
  settledBy?: string
  toolCallId?: string
  targets: ConnectionTarget[]
  suggested?: string[]
}

function asRecord(value: unknown): Record<string, unknown> {
  return value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {}
}

function asString(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

function asText(value: unknown): string | undefined {
  const text = asString(value).trim()
  return text ? text : undefined
}

function targetFrom(raw: unknown): ConnectionTarget | null {
  const row = asRecord(raw)
  const name = asString(row.name).trim()
  if (!name) return null
  const env = Array.isArray(row.required_env)
    ? row.required_env.flatMap(entry => {
        const field = asRecord(entry)
        const fieldName = asString(field.name).trim()
        if (!fieldName) return []
        return [{
          name: fieldName,
          required: field.required !== false,
          secret: field.secret !== false,
          default: asString(field.default),
          prompt: asText(field.prompt)
        }]
      })
    : []
  return {
    name,
    kind: asString(row.kind) || 'connector',
    action: asString(row.action) || 'connect',
    state: (asString(row.state) || 'pending') as ConnectionTargetState,
    resolved: typeof row.resolved === 'boolean' ? row.resolved : undefined,
    detail: asText(row.detail),
    instructions: asText(row.instructions),
    connectUrl: asText(row.connect_url),
    alias: asText(row.alias),
    requiredEnv: env.length ? env : undefined
  }
}

/** True when the row still wants the user's hand (a failed row counts as settled). */
export function targetNeedsUser(target: ConnectionTarget): boolean {
  if (target.resolved) return false
  return target.state === 'pending' || target.state === 'initiated' || target.state === 'not_connected'
}

export function connectionCardFromEvent(
  previous: ConnectionCard | null,
  type: string,
  payload: unknown
): ConnectionCard | null {
  if (type !== 'connection.request' && type !== 'connection.update') return previous
  const body = asRecord(payload)
  const opId = asString(body.op_id).trim()
  if (!opId) return previous
  const seq = typeof body.seq === 'number' ? body.seq : 0
  // A frame that is not newer than what the card holds is stale and moves nothing.
  if (previous && previous.opId === opId && seq <= previous.seq) return previous
  const rawTargets = Array.isArray(body.targets) ? body.targets : []
  const targets = rawTargets.flatMap(raw => {
    const target = targetFrom(raw)
    return target ? [target] : []
  })
  const display = asRecord(body.display)
  const suggested = Array.isArray(display.suggested)
    ? display.suggested.flatMap(item => (typeof item === 'string' ? [item] : []))
    : []
  return {
    opId,
    seq,
    deadlineAt: typeof body.deadline_at === 'number' ? body.deadline_at : 0,
    settled: body.settled === true,
    settledBy: asText(body.settled_by),
    toolCallId: asText(body.tool_call_id),
    targets,
    suggested: suggested.length ? suggested : undefined
  }
}
