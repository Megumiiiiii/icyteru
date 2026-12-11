import { isTerminalSubagentStatus, type SubagentProgress, type ToolCall, type TranscriptMessage } from '../../shared/protocol'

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

export function extractTurnSubagents(turnTools: ToolCall[], liveSubagents: SubagentProgress[] = []): SubagentRecord[] {
  const records: SubagentRecord[] = []

  for (const tool of turnTools) {
    if (!isDelegateTool(tool)) continue
    const args = tryJson(tool.argsText) ?? {}
    const res = tryJson(tool.resultText)
    const rawTasks = Array.isArray(args.tasks) ? args.tasks : null
    const rawResults = res && Array.isArray(res.results) ? res.results : null
    const toolRunning = tool.status === 'running'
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
    } else {
      const r = res ?? {}
      const goal = String(args.goal || args.task || args.prompt || r.goal || 'Delegated task').trim()
      const context = String(args.context || '').trim()
      const status = String(r.status || (toolRunning ? 'running' : 'completed'))
      const running = toolRunning || !isTerminalSubagentStatus(status)
      const summary = String(
        r.summary || r.result || r.output || r.error || (!res && tool.resultText ? tool.resultText : '')
      ).trim()
      const childSessionId = String(r.child_session_id || r.session_id || '').trim()
      records.push({
        id: childSessionId || tool.id,
        goal,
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
    }
  }

  // Merge live SubagentProgress data onto matching records (or append unmatched live children)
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
    } else {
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
