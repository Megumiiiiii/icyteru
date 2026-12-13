import { isTerminalSubagentStatus, pairSubagentChildren, type StoredSubagentRow, type SubagentProgress, type ToolCall, type TranscriptMessage } from '../../shared/protocol'

export interface SubagentRecord {
  id: string
  goal: string
  context: string
  status: string
  running: boolean
  activity: string
  toolName: string
  toolCount: number
  toolsets: string[]
  model: string
  childSessionId: string
  summary: string
  lastText: string
  durationSeconds: number
  startedAt: number
  inputTokens: number
  outputTokens: number
  apiCalls: number
  sourceToolId?: string
}

function tryJson(text: string): Record<string, unknown> | null {
  const trimmed = (text || '').trim()
  if (!trimmed || (trimmed[0] !== '{' && trimmed[0] !== '[')) return null
  try {
    const parsed = JSON.parse(trimmed) as unknown
    return parsed && typeof parsed === 'object' && !Array.isArray(parsed)
      ? (parsed as Record<string, unknown>)
      : null
  } catch {
    return null
  }
}

function asRec(val: unknown): Record<string, unknown> {
  return val && typeof val === 'object' && !Array.isArray(val) ? (val as Record<string, unknown>) : {}
}

function stringList(val: unknown): string[] {
  return Array.isArray(val) ? val.map(v => String(v)).filter(Boolean) : []
}

function isDelegateTool(tool: ToolCall): boolean {
  return /delegate/i.test(tool.name || '')
}

function normalizeGoalKey(goal: string): string {
  return goal.trim().toLowerCase().slice(0, 80)
}

function extractGoalsFromTruncated(text: string): string[] {
  const out: string[] = []
  const re = /"(?:goal|task|prompt)"\s*:\s*"((?:\\.|[^"\\])*)"/g
  let m: RegExpExecArray | null
  while ((m = re.exec(text)) !== null) {
    try {
      const val = JSON.parse(`"${m[1]}"`) as string
      if (val.trim()) out.push(val.trim())
    } catch {
      if (m[1].trim()) out.push(m[1].trim())
    }
  }
  return out
}

export function shortSubagentTitle(goal: string, maxLen = 110): string {
  const oneLine = (goal || 'Delegated task').replace(/\s+/g, ' ').trim()
  if (oneLine.length <= maxLen) return oneLine
  return `${oneLine.slice(0, maxLen - 1).trimEnd()}…`
}

export function extractTurnSubagents(turnTools: ToolCall[], liveSubagents: SubagentProgress[] = []): SubagentRecord[] {
  const records: SubagentRecord[] = []
  const hasLive = liveSubagents.length > 0

  for (const tool of turnTools) {
    if (!isDelegateTool(tool)) continue
    const toolRunning = tool.status === 'running'
    // While live SubagentProgress rows exist for a running delegate_task, use the
    // authoritative live rows directly instead of emitting truncated placeholders.
    if (toolRunning && hasLive) continue

    const args = tryJson(tool.argsText) ?? {}
    const res = tryJson(tool.resultText)
    // A refused dispatch (unexpanded template marker, policy) answers with an error and no
    // children: the tool row shows the failure, and no phantom subagent may be minted from
    // its request — otherwise a retry doubles every task in the card.
    const refusedDispatch = Boolean(res && typeof res.error === 'string' && res.error
      && !res.results && !res.child_session_id && !res.session_id)
    if (refusedDispatch) continue
    const rawTasks = Array.isArray(args.tasks) ? args.tasks : null
    const rawResults = res && Array.isArray(res.results) ? res.results : null
    const fallbackDuration = tool.startedAt && tool.finishedAt
      ? Math.max(0, Math.round((tool.finishedAt - tool.startedAt) / 1000))
      : 0

    if (rawTasks && rawTasks.length > 0) {
      rawTasks.forEach((rawTask, idx) => {
        const t = asRec(rawTask)
        const r = rawResults && rawResults[idx] ? asRec(rawResults[idx]) : {}
        const goal = String(t.goal || t.task || t.prompt || r.goal || `Subagent #${idx + 1}`).trim()
        const context = String(t.context || args.context || '').trim()
        const status = String(r.status || (toolRunning ? 'running' : 'completed'))
        const running = toolRunning || !isTerminalSubagentStatus(status)
        const summary = String(r.summary || r.result || r.output || r.error || '').trim()
        const childSessionId = String(r.child_session_id || r.session_id || '').trim()
        records.push({
          id: childSessionId || `${tool.id}:${idx}`,
          goal,
          context,
          status,
          running,
          activity: running ? 'progress' : 'complete',
          toolName: '',
          toolCount: Number(r.tool_count ?? r.tools_used ?? 0) || 0,
          toolsets: stringList(t.toolsets ?? args.toolsets),
          model: String(r.model || t.model || args.model || '').trim(),
          childSessionId,
          summary,
          lastText: '',
          durationSeconds: Number(r.duration_seconds ?? 0) || fallbackDuration,
          startedAt: tool.startedAt || 0,
          inputTokens: Number(r.input_tokens ?? 0) || 0,
          outputTokens: Number(r.output_tokens ?? 0) || 0,
          apiCalls: Number(r.api_calls ?? 0) || 0,
          sourceToolId: tool.id,
        })
      })
    } else if (rawResults && rawResults.length > 0) {
      const recoveredGoals = extractGoalsFromTruncated(tool.argsText || '')
      rawResults.forEach((rawRes, idx) => {
        const r = asRec(rawRes)
        const goal = String(r.goal || recoveredGoals[idx] || `Subagent #${idx + 1}`).trim()
        const status = String(r.status || (toolRunning ? 'running' : 'completed'))
        const running = toolRunning || !isTerminalSubagentStatus(status)
        const summary = String(r.summary || r.result || r.output || r.error || '').trim()
        const childSessionId = String(r.child_session_id || r.session_id || '').trim()
        records.push({
          id: childSessionId || `${tool.id}:${idx}`,
          goal,
          context: '',
          status,
          running,
          activity: running ? 'progress' : 'complete',
          toolName: '',
          toolCount: Number(r.tool_count ?? r.tools_used ?? 0) || 0,
          toolsets: stringList(args.toolsets),
          model: String(r.model || args.model || '').trim(),
          childSessionId,
          summary,
          lastText: '',
          durationSeconds: Number(r.duration_seconds ?? 0) || fallbackDuration,
          startedAt: tool.startedAt || 0,
          inputTokens: Number(r.input_tokens ?? 0) || 0,
          outputTokens: Number(r.output_tokens ?? 0) || 0,
          apiCalls: Number(r.api_calls ?? 0) || 0,
          sourceToolId: tool.id,
        })
      })
    } else {
      const r = res ?? {}
      const recoveredGoals = extractGoalsFromTruncated(tool.argsText || '')
      // The dispatch answer carries the authoritative task list (``goals``), which survives
      // any clipping of the request; a truncated request then still names every child.
      const resultGoals = Array.isArray(r.goals)
        ? r.goals.map(goal => String(goal || '').trim()).filter(Boolean)
        : []
      // A refusal (unexpanded template marker, policy) has no goal and no child: it is an
      // error on the tool row, not a subagent, so it must not become a "Delegated task" card.
      const goals = resultGoals.length
        ? resultGoals
        : recoveredGoals.length
          ? recoveredGoals
          : [String(args.goal || args.task || args.prompt || r.goal || '').trim()]
      const context = String(args.context || '').trim()
      const status = String(r.status || (toolRunning ? 'running' : 'completed'))
      const running = toolRunning || !isTerminalSubagentStatus(status)
      const summary = String(
        r.summary || r.result || r.output || r.error || (!res && tool.resultText ? tool.resultText : '')
      ).trim()
      const childSessionId = String(r.child_session_id || r.session_id || '').trim()
      // Skip empty placeholder rows that have neither goal nor summary nor childSessionId
      if (!goals.some(Boolean) && !summary && !childSessionId) continue
      goals.forEach((goalText, index) => {
        records.push({
          id: childSessionId || (goals.length > 1 ? `${tool.id}:${index}` : tool.id),
          goal: goalText || 'Delegated task',
          context,
          status,
          running,
          activity: running ? 'progress' : 'complete',
          toolName: '',
          toolCount: Number(r.tool_count ?? r.tools_used ?? 0) || 0,
          toolsets: stringList(args.toolsets),
          model: String(r.model || args.model || '').trim(),
          childSessionId,
          summary,
          lastText: '',
          durationSeconds: Number(r.duration_seconds ?? 0) || fallbackDuration,
          startedAt: tool.startedAt || 0,
          inputTokens: Number(r.input_tokens ?? 0) || 0,
          outputTokens: Number(r.output_tokens ?? 0) || 0,
          apiCalls: Number(r.api_calls ?? 0) || 0,
          sourceToolId: tool.id,
        })
      })
    }
  }

  // Merge live SubagentProgress data onto matching records; only append unmatched live
  // children onto a turn that actually owns a running delegate_task (never bleed them
  // onto unrelated turns that are just running normal tools).
  const hasRunningDelegate = turnTools.some(t => isDelegateTool(t) && t.status === 'running')
  for (const live of liveSubagents) {
    const liveRunning = !isTerminalSubagentStatus(live.status)
    const liveKey = normalizeGoalKey(live.goal)
    const match = records.find(rec =>
      (live.childSessionId && rec.childSessionId === live.childSessionId)
      || (liveKey && normalizeGoalKey(rec.goal) === liveKey)
    )
    if (match) {
      match.status = live.status || match.status
      match.running = liveRunning
      match.activity = live.activity || match.activity
      match.toolName = live.toolName || match.toolName
      match.toolCount = Math.max(match.toolCount, live.toolCount || 0)
      if (live.toolsets.length) match.toolsets = live.toolsets
      if (live.model) match.model = live.model
      if (live.childSessionId) match.childSessionId = live.childSessionId
      if (live.summary) match.summary = live.summary
      if (live.lastText) match.lastText = live.lastText
      if (live.durationSeconds) match.durationSeconds = live.durationSeconds
      if (live.startedAt) match.startedAt = live.startedAt
      if (live.inputTokens) match.inputTokens = live.inputTokens
      if (live.outputTokens) match.outputTokens = live.outputTokens
      if (live.apiCalls) match.apiCalls = live.apiCalls
    } else if (hasRunningDelegate) {
      records.push({
        id: live.childSessionId || live.id,
        goal: live.goal || 'Subagent',
        context: '',
        status: live.status || 'running',
        running: liveRunning,
        activity: live.activity || 'progress',
        toolName: live.toolName || '',
        toolCount: live.toolCount || 0,
        toolsets: live.toolsets || [],
        model: live.model || '',
        childSessionId: live.childSessionId || '',
        summary: live.summary || '',
        lastText: live.lastText || '',
        durationSeconds: live.durationSeconds || 0,
        startedAt: live.startedAt || 0,
        inputTokens: live.inputTokens || 0,
        outputTokens: live.outputTokens || 0,
        apiCalls: live.apiCalls || 0,
      })
    }
  }

  return records
}

export function extractSessionSubagents(
  messages: TranscriptMessage[],
  liveSubagents: SubagentProgress[]
): SubagentRecord[] {
  const allTools = messages.flatMap(m => m.tools)
  const list = extractTurnSubagents(allTools, liveSubagents)
  // Running first, then newest first
  return [...list].sort((a, b) => {
    if (a.running !== b.running) return a.running ? -1 : 1
    return (b.startedAt || 0) - (a.startedAt || 0)
  })
}

/** Merge the chat's stored delegated children into the records built from tool rows.

 * Live rows keep everything the stream reported; this fills the gaps a reload leaves:
 * a record whose result carried no child id gets the stored session (so its full work log
 * can be read), and a run whose tool row fell outside the loaded transcript is appended
 * instead of disappearing from the list. */
export function mergeStoredSubagents(records: SubagentRecord[], stored: StoredSubagentRow[]): SubagentRecord[] {
  if (!stored.length) return records
  const children = stored.map(row => ({ id: row.id, goal: row.goal }))
  const { pairs, leftovers } = pairSubagentChildren(records.map(record => record.goal), children)
  // A delegated child is titled after the first line of its prompt ("Subagent: CONTEXT: #43"),
  // which often has nothing to do with the task goal, so goal matching leaves both sides
  // unpaired. Zip what is left in start order: one dispatch creates its children together.
  const pairedIndexes = new Set(pairs.map(pair => pair.index))
  const pairedChildren = new Set(pairs.map(pair => pair.childId))
  const openRecords = records
    .map((record, index) => ({ record, index }))
    .filter(entry => !pairedIndexes.has(entry.index) && !entry.record.childSessionId)
  const openChildren = stored.filter(row => !pairedChildren.has(row.id)).sort((a, b) => a.startedAt - b.startedAt)
  const orderPairs: Array<{ index: number; childId: string }> = []
  if (openRecords.length && openChildren.length && openRecords.length >= openChildren.length) {
    openChildren.forEach((row, position) => orderPairs.push({ index: openRecords[position].index, childId: row.id }))
  }
  const merged = records.map(record => ({ ...record }))
  for (const pair of [...pairs, ...orderPairs]) {
    const record = merged[pair.index]
    if (!record || record.childSessionId) continue
    const row = stored.find(item => item.id === pair.childId)
    record.childSessionId = pair.childId
    record.id = pair.childId
    if (row) {
      if (!record.startedAt) record.startedAt = row.startedAt
      if (row.toolCount) record.toolCount = Math.max(record.toolCount, row.toolCount)
    }
  }
  const have = new Set(merged.map(record => record.childSessionId).filter(Boolean))
  for (const childId of leftovers) {
    if (have.has(childId)) continue
    if (orderPairs.some(pair => pair.childId === childId)) continue
    if (have.has(childId)) continue
    const row = stored.find(item => item.id === childId)
    if (!row) continue
    merged.push({
      id: childId,
      goal: row.goal.replace(/^Subagent:\s*/i, '').trim() || 'Delegated task',
      context: '',
      // Stored rows say nothing about liveness (a background child often ends without
      // stamping ended_at): the gateway's live roster is the only source that can say
      // "running", and a phantom run here hides the whole card and shows "Working" forever.
      status: 'completed',
      running: false,
      activity: 'complete',
      toolName: '',
      toolCount: row.toolCount || 0,
      toolsets: [],
      model: '',
      childSessionId: childId,
      summary: '',
      lastText: '',
      durationSeconds: 0,
      startedAt: row.startedAt,
      inputTokens: 0,
      outputTokens: 0,
      apiCalls: 0,
    })
  }
  return merged.sort((a, b) => {
    if (a.running !== b.running) return a.running ? -1 : 1
    return (b.startedAt || 0) - (a.startedAt || 0)
  })
}
