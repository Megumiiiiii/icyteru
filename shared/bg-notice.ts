export interface ParsedBackgroundProcessNotice {
  processId: string
  status: string
  shortStatus: string
  command: string
  output: string
  ok: boolean
}

const INTERNAL_NOTE_RE = /\n*\[\s*INTERNAL NOTIFICATION\s*[—–-][\s\S]*$/i

/**
 * Detect and parse Hermes gateway background-process completion / heartbeat
 * notifications so they render as a compact system card instead of a user bubble.
 */
export function parseBackgroundProcessNotice(raw: string): ParsedBackgroundProcessNotice | null {
  const text = (raw || '').trim()
  if (!text) return null
  const headMatch = text.match(/^\[(?:IMPORTANT:\s*)?(Background process\s+[^\n]+)/i)
  if (!headMatch) return null

  // Strip the trailing `[INTERNAL NOTIFICATION — ...]` boilerplate first.
  const withoutInternal = text.replace(INTERNAL_NOTE_RE, '').trim()
  // Remove leading `[IMPORTANT:` / `[` and the matching trailing `]` if present.
  let body = withoutInternal.replace(/^\[(?:IMPORTANT:\s*)?/i, '').trim()
  if (body.endsWith(']')) body = body.slice(0, -1).trim()

  const lines = body.split(/\r?\n/)
  const statusLine = (lines[0] || '').trim()
  if (!/^Background process\b/i.test(statusLine)) return null

  const idMatch = statusLine.match(/Background process\s+(`?)([A-Za-z0-9._-]+)\1/i)
  const processId = idMatch ? idMatch[2] : ''

  let command = ''
  let output = ''
  let section: 'status' | 'command' | 'output' = 'status'
  const cmdLines: string[] = []
  const outLines: string[] = []

  for (let i = 1; i < lines.length; i += 1) {
    const line = lines[i]
    if (section !== 'output' && /^Command:\s*/i.test(line)) {
      section = 'command'
      const first = line.replace(/^Command:\s*/i, '')
      if (first) cmdLines.push(first)
      continue
    }
    if (/^Output:\s*/i.test(line)) {
      section = 'output'
      const first = line.replace(/^Output:\s*/i, '')
      if (first) outLines.push(first)
      continue
    }
    if (section === 'command') cmdLines.push(line)
    else if (section === 'output') outLines.push(line)
  }

  command = cmdLines.join('\n').trim()
  output = outLines.join('\n').trim()

  const exitMatch = statusLine.match(/exit(?:\s+code)?\s+(-?\d+)/i)
  const exitCode = exitMatch ? Number(exitMatch[1]) : null
  const failed = (exitCode !== null && exitCode !== 0)
    || /\b(failed|error|crashed|killed|timed?\s*out|terminated)\b/i.test(statusLine)

  const summaryTail = statusLine
    .replace(/^Background process\s+`?[A-Za-z0-9._-]+`?\s*/i, '')
    .replace(/\.$/, '')
    .trim()
  const shortStatus = processId
    ? `${processId} ${summaryTail || (failed ? 'failed' : 'completed')}`
    : statusLine

  return {
    processId,
    status: statusLine,
    shortStatus,
    command,
    output,
    ok: !failed
  }
}
