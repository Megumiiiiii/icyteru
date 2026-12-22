/**
 * Hermes gateway helpers for Icyteru.
 *
 * The WebSocket URL shape matches Hermes Desktop (`buildGatewayWsUrl` in
 * apps/desktop and `buildHermesWebSocketUrl` in apps/shared, MIT, Nous Research).
 * JSON-RPC frames follow the tui_gateway wire used by Desktop and the dashboard:
 * one JSON-RPC 2.0 object per WebSocket text frame. Events are notifications
 * with method "event". Server questions (approval, clarify, …) are requests
 * the client answers with a response that carries the same id.
 */

export interface GatewayAuth {
  name: 'token' | 'ticket'
  value: string
}

/** A file staged by the renderer and sent with the next prompt. */
export interface OutgoingAttachment {
  name: string
  mime: string
  base64: string
}

/**
 * How a gateway asks a client to authenticate. Hermes Desktop and Mobile read
 * the public `/api/status` probe before showing a login form: `auth_required`
 * says whether a gate is engaged, `auth_providers` says which credentials the
 * gate accepts. A loopback gateway (`auth_required: false`) needs none; a gated
 * gateway advertises `basic` for username/password and/or `session-token` for
 * a deployment token. `either` means both are registered and the user may pick.
 */
export type AuthMode = 'none' | 'token' | 'password' | 'either' | 'unknown'

export interface AuthDiscovery {
  ok: boolean
  message: string
  mode: AuthMode
  authRequired: boolean
  providers: string[]
}

export function detectAuthMode(status: unknown): AuthMode {
  const body = asRecord(status)
  const providers = Array.isArray(body.auth_providers)
    ? body.auth_providers.filter((name): name is string => typeof name === 'string' && Boolean(name.trim()))
    : []
  if (body.auth_required !== true) return 'none'
  const password = providers.some(name => name === 'basic' || name === 'password')
  const token = providers.some(name => name === 'session-token' || name === 'token')
  if (password && token) return 'either'
  if (password) return 'password'
  if (token) return 'token'
  return 'unknown'
}

/** Keep only the name=value pair of each Set-Cookie value; attributes are not sent back. */
export function cookieHeaderFromSetCookie(values: string[]): string {
  const pairs = values
    .map(value => value.split(';', 1)[0]?.trim() ?? '')
    .filter(value => value.includes('='))
  return [...new Set(pairs)].join('; ')
}

export function buildGatewayHttpUrl(baseUrl: string, path: string): string {
  const parsed = parseGatewayBase(baseUrl)
  const prefix = parsed.pathname.replace(/\/+$/, '')
  const suffix = path.startsWith('/') ? path : `/${path}`
  return `${parsed.protocol}//${parsed.host}${prefix}${suffix}`
}

export function buildGatewayWsUrl(baseUrl: string, auth?: GatewayAuth, extraParams?: Record<string, string>): string {
  const parsed = parseGatewayBase(baseUrl)
  const wsScheme = parsed.protocol === 'https:' ? 'wss:' : 'ws:'
  const prefix = parsed.pathname.replace(/\/+$/, '')
  const qs = new URLSearchParams(extraParams)
  if (auth?.value) qs.set(auth.name, auth.value)
  const query = qs.toString()
  return `${wsScheme}//${parsed.host}${prefix}/api/ws${query ? `?${query}` : ''}`
}

export function parseGatewayBase(baseUrl: string): URL {
  let parsed: URL
  try {
    parsed = new URL(baseUrl.trim())
  } catch {
    throw new Error('Enter a full gateway URL, such as http://127.0.0.1:9119')
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw new Error('The gateway URL needs to start with http:// or https://')
  }
  if (parsed.username || parsed.password) {
    throw new Error('Put the session token in the token field, not inside the URL.')
  }
  parsed.hash = ''
  parsed.search = ''
  return parsed
}

/**
 * Strip credentials from text that leaves the app (session export, logs).
 *
 * The first version only caught `?token=` query params and the session-token
 * header, so an API key pasted into a chat was exported verbatim while the file
 * still claimed `Redacted: true`. This covers the shapes that actually show up in
 * transcripts: provider keys, GitHub/Slack/Google tokens, JWTs, bearer headers,
 * `password = ...` lines and PEM private keys.
 */
const SECRET_PATTERNS: Array<[RegExp, string]> = [
  [/-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----/g, '[redacted private key]'],
  [/\b(?:sk|rk)-(?:ant-)?[A-Za-z0-9_-]{16,}\b/g, '[redacted key]'],
  [/\b(?:ghp|gho|ghs|ghu|github_pat)_[A-Za-z0-9_]{16,}\b/g, '[redacted token]'],
  [/\bxox[baprs]-[A-Za-z0-9-]{10,}\b/g, '[redacted token]'],
  [/\bAKIA[0-9A-Z]{16}\b/g, '[redacted key]'],
  [/\bAIza[0-9A-Za-z_-]{35}\b/g, '[redacted key]'],
  [/\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b/g, '[redacted jwt]'],
  [/\bbearer\s+[A-Za-z0-9._-]{20,}/gi, 'Bearer [redacted]'],
  [/\b(password|passwd|passphrase|secret|token|api[_-]?key|apikey|private[_-]?key)\b(\s*[:=]\s*)("[^"]*"|'[^']*'|[^\s,;]+)/gi,
    '$1$2[redacted]']
]

export function redactSecrets(text: string): string {
  let out = text
    .replace(/([?&](?:token|ticket|api_key)=)[^&\s]+/gi, '$1…')
    .replace(/(X-Hermes-Session-Token[^\n]{0,40})/gi, 'X-Hermes-Session-Token')
  for (const [pattern, replacement] of SECRET_PATTERNS) out = out.replace(pattern, replacement)
  return out
}

export interface ToolCall {
  textOffset?: number
  id: string
  name: string
  argsText: string
  resultText: string
  status: 'running' | 'done'
  startedAt?: number
  finishedAt?: number
}

export interface TranscriptAttachment {
  name: string
  mime: string
  image: boolean
  dataUrl?: string
}

export interface ReasoningStep {
  text: string
  /** How many tool calls were already on the message when this step arrived, so
   *  the activity group can show reasoning and tools in their real order. */
  afterTools: number
}

export interface ReplyToMeta {
  author: 'assistant' | 'user'
  excerpt: string
  message_id?: string
  row_id?: number
}

export function parseReplyTo(rawDisplayMetadata: unknown): ReplyToMeta | undefined {
  let meta: Record<string, unknown> | null = null
  if (typeof rawDisplayMetadata === 'string' && rawDisplayMetadata.trim()) {
    try {
      const parsed = JSON.parse(rawDisplayMetadata)
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) meta = parsed as Record<string, unknown>
    } catch {
      return undefined
    }
  } else if (rawDisplayMetadata && typeof rawDisplayMetadata === 'object' && !Array.isArray(rawDisplayMetadata)) {
    meta = rawDisplayMetadata as Record<string, unknown>
  }
  const reply = meta?.reply_to
  if (!reply || typeof reply !== 'object' || Array.isArray(reply)) return undefined
  const r = reply as Record<string, unknown>
  const excerpt = typeof r.excerpt === 'string' ? r.excerpt.trim() : ''
  if (!excerpt) return undefined
  const author: 'assistant' | 'user' = r.author === 'user' ? 'user' : 'assistant'
  const out: ReplyToMeta = { author, excerpt }
  if (typeof r.message_id === 'string' && r.message_id.trim()) out.message_id = r.message_id.trim()
  if (typeof r.row_id === 'number' && Number.isFinite(r.row_id)) out.row_id = r.row_id
  return out
}

export interface TranscriptMessage {
  id: string
  role: 'user' | 'assistant'
  text: string
  reasoning?: string
  reasoningSteps?: ReasoningStep[]
  tools: ToolCall[]
  attachments?: TranscriptAttachment[]
  replyTo?: ReplyToMeta
  timestamp?: number
  pending: boolean
  error?: string
}

export interface Transcript {
  messages: TranscriptMessage[]
  streaming: boolean
  /** Live gateway kaomoji/status text from `thinking.delta` (e.g. "(´_`) mulling..."),
   *  kept separate from model `reasoningSteps` so it never pollutes Thought blocks. */
  thinkingStatus?: string
}

export function orderedParts(message: TranscriptMessage) {
  const parts: Array<{text: string; tools: ToolCall[]}> = []
  let cursor = 0
  for (const tool of message.tools) {
    const at = Math.max(cursor, Math.min(message.text.length, tool.textOffset ?? message.text.length))
    if (at > cursor || !parts.length) parts.push({text: message.text.slice(cursor, at), tools: []})
    parts[parts.length - 1].tools.push(tool)
    cursor = at
  }
  if (cursor < message.text.length) parts.push({text: message.text.slice(cursor), tools: []})
  return parts
}

export function emptyTranscript(): Transcript {
  return { messages: [], streaming: false }
}

/** An attachment the gateway inlined into a user message's text. */
export interface InlineMediaRef {
  path: string
  name: string
  image: boolean
}

const INLINE_MEDIA_REF_RE = /(?:^|\n)[ \t]*@(image|file):[ \t]*(\S+)[ \t]*(?=\n|$)/g
const KONTEKS_TAG_RE = /<\/?konteks>/g

/**
 * Pull `@image:<path>` / `@file:<path>` refs out of a user message and render
 * them as attachments instead of raw text. The gateway writes these refs (and
 * sometimes wraps them in `<konteks>…</konteks>`) when a prompt carries media,
 * and the same file can be listed twice (a cache copy and a native-inputs
 * copy), so duplicates by file name are dropped after the first.
 */
export function splitInlineMedia(text: string): { text: string; attachments: InlineMediaRef[] } {
  const attachments: InlineMediaRef[] = []
  const seen = new Set<string>()
  const stripped = text.replace(INLINE_MEDIA_REF_RE, (_match, kind: string, raw: string) => {
    const path = raw.replace(/[)\]};.,]+$/g, '')
    const name = path.split(/[\\/]/).pop() || path
    const key = name.toLowerCase()
    if (path && !seen.has(key)) {
      seen.add(key)
      attachments.push({ path, name, image: kind === 'image' || /\.(png|jpe?g|webp|gif)$/i.test(path) })
    }
    return ''
  })
  const cleaned = stripped.replace(KONTEKS_TAG_RE, '').replace(/\n{3,}/g, '\n\n').trim()
  return { text: cleaned, attachments }
}

export function applyDelta(current: string, text: string | null | undefined, offset?: number | null): string {
  if (text == null) return current
  if (offset == null || offset < 0 || Number.isNaN(offset)) return current + text
  const units = current.length
  if (offset > units) return current + text
  const prefix = current.slice(0, offset)
  const already = current.slice(offset)
  if (already === text || already.startsWith(text)) return current
  if (text.startsWith(already)) return prefix + text
  return prefix + text
}

interface StreamMeta {
  segments: Map<string, string>
  order: string[]
}

const streamMeta = new WeakMap<TranscriptMessage, StreamMeta>()

function metaFor(message: TranscriptMessage): StreamMeta {
  let meta = streamMeta.get(message)
  if (!meta) {
    meta = { segments: new Map(), order: [] }
    streamMeta.set(message, meta)
  }
  return meta
}

function renderSegments(message: TranscriptMessage): void {
  const meta = metaFor(message)
  const out: string[] = []
  for (const key of meta.order) {
    const raw = meta.segments.get(key) ?? ''
    let seg = raw.trim()
    if (!seg) continue
    const prev = out[out.length - 1]
    if (prev) {
      if (seg === prev || prev.endsWith(seg)) continue
      if (seg.startsWith(prev) && /\s/.test(seg.charAt(prev.length))) {
        seg = seg.slice(prev.length).trimStart()
        if (!seg) continue
      }
    }
    out.push(seg)
  }
  message.text = out.join('\n\n')
}

function segmentKey(turnId?: string | null, segment?: number | null): string {
  return `${turnId || 'turn'}:${segment ?? 0}`
}

export function ensureAssistant(transcript: Transcript): TranscriptMessage {
  const last = transcript.messages[transcript.messages.length - 1]
  if (last && last.role === 'assistant' && last.pending) return last
  const created: TranscriptMessage = {
    id: `a-${Date.now()}-${transcript.messages.length}`,
    role: 'assistant',
    text: '',
    tools: [],
    timestamp: Date.now(),
    pending: true
  }
  transcript.messages.push(created)
  transcript.streaming = true
  return created
}

/** The gateway stores a steered message wrapped in its out-of-band marker; the
 *  wrapper is for the model, not for the chat history the user reads. */
export function stripSteerMarker(text: string): string {
  let value = text.trim()
  while (value.startsWith('[OUT-OF-BAND USER MESSAGE')) {
    const close = value.indexOf('[/OUT-OF-BAND USER MESSAGE]')
    const open = value.indexOf(']')
    if (open < 0) break
    const inner = value.slice(open + 1, close < 0 ? undefined : close)
    if (close < 0) {
      value = inner.trim()
      break
    }
    value = (inner + value.slice(close + '[/OUT-OF-BAND USER MESSAGE]'.length)).trim()
  }
  return value
}

export function appendUser(
  transcript: Transcript,
  text: string,
  id: string,
  attachments?: TranscriptAttachment[],
  replyTo?: ReplyToMeta
): Transcript {
  return {
    messages: [
      ...transcript.messages,
      {
        id,
        role: 'user',
        text: stripSteerMarker(text),
        tools: [],
        ...(attachments?.length ? { attachments } : {}),
        ...(replyTo ? { replyTo } : {}),
        timestamp: Date.now(),
        pending: false
      }
    ],
    streaming: true
  }
}

function cloneMessage(message: TranscriptMessage): TranscriptMessage {
  const copy: TranscriptMessage = {
    ...message,
    tools: message.tools.map(tool => ({ ...tool })),
    ...(message.reasoningSteps ? { reasoningSteps: message.reasoningSteps.map(step => ({ ...step })) } : {}),
    ...(message.attachments ? { attachments: message.attachments.map(attachment => ({ ...attachment })) } : {})
  }
  const meta = streamMeta.get(message)
  if (meta) {
    streamMeta.set(copy, {
      segments: new Map(meta.segments),
      order: [...meta.order]
    })
  }
  return copy
}

export function cloneTranscript(transcript: Transcript): Transcript {
  return {
    messages: transcript.messages.map(cloneMessage),
    streaming: transcript.streaming,
    ...(transcript.thinkingStatus ? { thinkingStatus: transcript.thinkingStatus } : {})
  }
}

/** Shallow-copy the transcript array and clone only the active tail assistant
 *  message, preserving object identity for every completed turn. */
function cloneTranscriptTail(transcript: Transcript): Transcript {
  const messages = transcript.messages.slice()
  const lastIndex = messages.length - 1
  if (lastIndex >= 0 && messages[lastIndex].role === 'assistant') {
    messages[lastIndex] = cloneMessage(messages[lastIndex])
  }
  return {
    messages,
    streaming: transcript.streaming,
    ...(transcript.thinkingStatus ? { thinkingStatus: transcript.thinkingStatus } : {})
  }
}

function writeSegment(message: TranscriptMessage, key: string, text: string | null | undefined, offset?: number | null): void {
  if (text == null) return
  const meta = metaFor(message)
  if (!meta.segments.has(key)) {
    const seed = meta.order.length === 0 && message.text ? message.text : ''
    meta.segments.set(key, seed)
    meta.order.push(key)
  }
  meta.segments.set(key, applyDelta(meta.segments.get(key) ?? '', text, offset))
  renderSegments(message)
}

/** Strip an echoed preamble copied from the immediately preceding completed assistant bubble. */
function stripEchoedAssistantPrefix(messages: TranscriptMessage[], current: TranscriptMessage | undefined, text: string): string {
  const trimmed = text.trim()
  if (!trimmed) return text
  const idx = current ? messages.indexOf(current) : messages.length
  const prevIdx = idx > 0 ? idx - 1 : -1
  const prev = prevIdx >= 0 ? messages[prevIdx] : undefined
  if (!prev || prev.role !== 'assistant' || prev.pending) return text
  const prevTrim = prev.text.trim()
  if (!prevTrim) return text
  if (trimmed === prevTrim) return ''
  if (trimmed.startsWith(prevTrim) && /\s/.test(trimmed.charAt(prevTrim.length))) {
    return trimmed.slice(prevTrim.length).trimStart()
  }
  return text
}

export function applyGatewayEvent(transcript: Transcript, event: GatewayEventFrame): Transcript {
  const type = event.type
  const payload = (event.payload ?? {}) as Record<string, unknown>
  if (
    type !== 'message.delta'
    && type !== 'message.interim'
    && type !== 'reasoning.delta'
    && type !== 'thinking.delta'
    && type !== 'reasoning.complete'
    && type !== 'thinking.complete'
    && type !== 'tool.generating'
    && type !== 'tool.start'
    && type !== 'tool.complete'
    && type !== 'tool.progress'
    && type !== 'message.complete'
    && type !== 'error'
  ) {
    return transcript
  }
  const next = cloneTranscriptTail(transcript)
  if (type === 'message.delta' || type === 'message.interim') {
    const incomingText = typeof payload.text === 'string' ? payload.text : null
    const alreadyStreamed = type === 'message.interim' && payload.already_streamed === true
    // Gateway emits `message.interim` with `already_streamed: true` (and the SAME
    // `turn_id` + `segment`, with NO `offset`) right after `message.delta` to seal
    // the segment (`gateway/run_turn_runner.py:462`). Never append it onto the
    // already-streamed segment, or `applyDelta` concatenates `A + A` around the tool!
    const lastMsg = next.messages[next.messages.length - 1]
    const currentPending = lastMsg && lastMsg.role === 'assistant' && lastMsg.pending ? lastMsg : undefined
    if (alreadyStreamed && currentPending && currentPending.text.trim()) {
      next.streaming = true
      return next
    }
    // After a preamble completes (`message.complete` sets pending=false) and the next tool
    // starts a fresh assistant bubble, the gateway can echo that same preamble (verbatim or
    // as a cumulative prefix) via `message.interim` / `message.delta`. Strip it so live
    // bubbles and Spoken Progress never duplicate the previous assistant message.
    const currentIsEmpty = !(currentPending && currentPending.text.trim())
    let effectiveText = incomingText
    if (incomingText && incomingText.trim() && currentIsEmpty) {
      const stripped = stripEchoedAssistantPrefix(next.messages, currentPending, incomingText)
      if (!stripped.trim()) {
        next.streaming = true
        return next
      }
      effectiveText = stripped
    }
    const message = ensureAssistant(next)
    const key = segmentKey(
      typeof payload.turn_id === 'string' ? payload.turn_id : null,
      typeof payload.segment === 'number' ? payload.segment : type === 'message.interim' ? 1000 : 0
    )
    const explicitOffset = numberOrNull(payload.offset)
    if (type === 'message.interim' && explicitOffset == null && effectiveText) {
      // `message.interim` carries the full commentary for its segment, not an append-only
      // delta chunk. If the segment already holds that text (or ends with it), skip;
      // otherwise write at offset 0 so it replaces/extends instead of doing `current + text`.
      const existingSeg = metaFor(message).segments.get(key) ?? ''
      const existingTrim = existingSeg.trim()
      const incomingTrim = effectiveText.trim()
      if (existingTrim && (existingTrim === incomingTrim || existingTrim.endsWith(incomingTrim))) {
        next.streaming = true
        return next
      }
      writeSegment(message, key, effectiveText, 0)
    } else {
      writeSegment(message, key, effectiveText, explicitOffset)
    }
    // Also strip if token-by-token deltas accumulated an echoed prefix from the previous bubble.
    if (message.text.trim()) {
      const deduped = stripEchoedAssistantPrefix(next.messages, message, message.text)
      if (deduped !== message.text) message.text = deduped
    }
    next.streaming = true
    return next
  }
  if (type === 'thinking.delta' || type === 'thinking.complete') {
    // `thinking.delta` carries the gateway's status spinner text (e.g. "(´_`) mulling..."),
    // not the model's reasoning — keep it on `thinkingStatus` for the live status indicator
    // without touching `reasoningSteps`.
    const status = type === 'thinking.complete'
      ? ''
      : typeof (payload.text ?? payload.delta) === 'string'
        ? String(payload.text ?? payload.delta).trim()
        : ''
    next.thinkingStatus = status || undefined
    next.streaming = true
    return next
  }
  if (type === 'reasoning.delta' || type === 'reasoning.complete') {
    // Keep the model's reasoning on the message; the UI decides whether to show
    // it (Settings → Show reasoning) and interleaves it with the tool rows.
    const message = ensureAssistant(next)
    const rawText = payload.text ?? payload.delta ?? payload.reasoning ?? payload.thinking
    const text = typeof rawText === 'string' ? rawText : null
    const offset = numberOrNull(payload.offset)
    const steps = message.reasoningSteps ?? []
    const last = steps[steps.length - 1]
    if (type.endsWith('.complete') && text) {
      if (last && last.afterTools === message.tools.length) {
        last.text = text
      } else {
        steps.push({ text, afterTools: message.tools.length })
        message.reasoningSteps = steps
      }
    } else if (last && last.afterTools === message.tools.length) {
      last.text = applyDelta(last.text, text, offset)
    } else {
      const nextText = applyDelta('', text, offset)
      if (nextText) {
        steps.push({ text: nextText, afterTools: message.tools.length })
        message.reasoningSteps = steps
      }
    }
    message.reasoning = steps.map(step => step.text).filter(Boolean).join('\n\n')
    next.streaming = true
    return next
  }
  if (type === 'tool.generating') {
    const message = ensureAssistant(next)
    const name = String(payload.name || payload.tool || 'tool')
    const existing = [...message.tools].reverse().find(tool =>
      tool.name === name && tool.status === 'running' && tool.id.startsWith('gen:')
    )
    if (!existing) {
      message.tools.push({
        textOffset: message.text.length,
        id: `gen:${name}:${message.tools.length}`,
        name,
        argsText: '',
        resultText: '',
        status: 'running',
        startedAt: Date.now()
      })
    }
    next.streaming = true
    return next
  }
  if (type === 'tool.start') {
    const message = ensureAssistant(next)
    const id = String(payload.tool_id || payload.id || `tool-${message.tools.length}`)
    const name = String(payload.name || payload.tool || 'tool')
    const argsText = previewValue(payload.args ?? payload.args_text ?? payload.preview ?? payload.context)
    let existing = message.tools.find(tool => tool.id === id)
    if (!existing) {
      const placeholder = [...message.tools].reverse().find(tool =>
        tool.name === name && tool.status === 'running' && tool.id.startsWith('gen:')
      )
      if (placeholder) {
        placeholder.id = id
        placeholder.name = name
        if (argsText) placeholder.argsText = argsText
        existing = placeholder
      }
    }
    if (existing) {
      if (argsText) existing.argsText = argsText
      existing.status = 'running'
      if (!existing.startedAt) existing.startedAt = Date.now()
      existing.finishedAt = undefined
    } else {
      message.tools.push({
        textOffset: message.text.length,
        id,
        name,
        argsText,
        resultText: '',
        status: 'running',
        startedAt: Date.now()
      })
    }
    next.streaming = true
    return next
  }
  if (type === 'tool.complete' || type === 'tool.progress') {
    const message = ensureAssistant(next)
    const id = String(payload.tool_id || payload.id || '')
    const name = String(payload.name || 'tool')
    let tool = message.tools.find(item => item.id === id) || message.tools.find(item => item.name === name && item.status === 'running' && !item.id.startsWith('gen:'))
    if (!tool) {
      tool = [...message.tools].reverse().find(item => item.name === name && item.status === 'running' && item.id.startsWith('gen:'))
    }
    if (!tool) {
      tool = {
        textOffset: message.text.length,
        id: id || `tool-${message.tools.length}`,
        name,
        argsText: '',
        resultText: '',
        status: 'running',
        startedAt: Date.now()
      }
      message.tools.push(tool)
    }
    if (type === 'tool.complete') {
      tool.status = 'done'
      tool.name = name || tool.name
      if (!tool.startedAt) tool.startedAt = Date.now()
      tool.finishedAt = Date.now()
      const result = payload.summary ?? payload.result_text ?? payload.result ?? payload.preview
      tool.resultText = previewValue(result)
      if (payload.args) tool.argsText = previewValue(payload.args)
    } else if (typeof payload.message === 'string' && payload.message) {
      tool.resultText = payload.message
    }
    next.streaming = true
    return next
  }
  if (type === 'message.complete') {
    const message = next.messages[next.messages.length - 1]
    const assistant = message && message.role === 'assistant' ? message : ensureAssistant(next)
    const full = payload.text
    const reused = payload.response_reused === true
    if (!reused && typeof full === 'string' && full.trim()) {
      const previous = assistant.text
      const meta = streamMeta.get(assistant)
      if (meta) {
        meta.segments.clear()
        meta.order.length = 0
      }
      const deduped = stripEchoedAssistantPrefix(next.messages, assistant, full)
      assistant.text = deduped
      // A tool-call preamble can be replaced by a different final answer (or no
      // preamble was streamed at all). Its textOffset would otherwise split the
      // final bubble or push pre-answer tools BELOW the final reply; anchor them
      // at 0 (before the final answer) unless the completed text continues what
      // was already streamed.
      const continues = Boolean(previous) && Boolean(deduped) && (deduped.startsWith(previous) || previous.startsWith(deduped))
      if (!continues) {
        for (const tool of assistant.tools) tool.textOffset = 0
      }
    }
    if (typeof payload.error === 'string' && payload.error) assistant.error = payload.error
    else if (payload.status === 'failed' || payload.status === 'error') {
      assistant.error = typeof payload.failure_reason === 'string' ? payload.failure_reason : 'Hermes could not finish this reply.'
    }
    assistant.pending = false
    assistant.timestamp = Date.now()
    next.streaming = false
    next.thinkingStatus = undefined
    for (const tool of assistant.tools) {
      if (tool.status === 'running') {
        tool.status = 'done'
        tool.finishedAt = Date.now()
      }
    }
    return next
  }
  if (type === 'error') {
    const message = ensureAssistant(next)
    message.error = typeof payload.message === 'string' ? payload.message : typeof payload.error === 'string' ? payload.error : 'Hermes reported an error.'
    message.pending = false
    next.streaming = false
    return next
  }
  return next
}

export const TERMINAL_SUBAGENT_STATUSES = [
  'completed',
  'failed',
  'timed_out',
  'timeout',
  'cancelled',
  'canceled',
  'error',
  'stopped',
  'interrupted'
] as const

const terminalSubagentStatuses = new Set<string>(TERMINAL_SUBAGENT_STATUSES)

export function isTerminalSubagentStatus(status: string): boolean {
  return terminalSubagentStatuses.has(status.trim().toLowerCase())
}

export function applySubagentEvent(subagents: SubagentProgress[], event: GatewayEventFrame): SubagentProgress[] {
  if (!event.type.startsWith('subagent.')) return subagents
  const payload = asRecord(event.payload)
  const stringValue = (value: unknown, fallback = ''): string => typeof value === 'string' ? value : fallback
  const numberValue = (value: unknown, fallback: number): number =>
    typeof value === 'number' && Number.isFinite(value) ? value : fallback
  const goal = stringValue(payload.goal)
  const taskIndex = numberValue(payload.task_index, 0)
  const taskCount = numberValue(payload.task_count, 1)
  const delegationId = stringValue(payload.delegation_id)
  const id = stringValue(payload.subagent_id) || `${delegationId || 'root'}:${taskIndex}:${goal}`
  const existing = subagents.find(item => item.id === id)
  const now = Date.now()
  const eventStatus = stringValue(payload.status)
  const status = eventStatus || (
    event.type === 'subagent.complete' ? 'completed'
      : event.type === 'subagent.spawn_requested' ? 'queued'
        : 'running'
  )
  const activity: SubagentActivity = event.type === 'subagent.thinking' ? 'thinking'
    : event.type === 'subagent.tool' ? 'tool'
      : event.type === 'subagent.progress' ? 'progress'
        : event.type === 'subagent.complete' ? 'complete'
          : 'spawn'
  const text = stringValue(payload.text) || (event.type === 'subagent.tool' ? stringValue(payload.tool_preview) : '')
  const next: SubagentProgress = {
    id,
    goal: goal || existing?.goal || 'Subagent',
    status,
    taskIndex: numberValue(payload.task_index, existing?.taskIndex ?? 0),
    taskCount: numberValue(payload.task_count, existing?.taskCount ?? 1),
    parentId: stringValue(payload.parent_id) || existing?.parentId || '',
    childSessionId: stringValue(payload.child_session_id) || existing?.childSessionId || '',
    delegationId: delegationId || existing?.delegationId || '',
    depth: numberValue(payload.depth, existing?.depth ?? 0),
    model: stringValue(payload.model) || existing?.model || '',
    toolCount: numberValue(payload.tool_count, existing?.toolCount ?? 0),
    toolsets: Array.isArray(payload.toolsets) ? payload.toolsets.map(item => String(item)) : existing?.toolsets || [],
    lastText: text || existing?.lastText || '',
    toolName: stringValue(payload.tool_name) || existing?.toolName || '',
    activity,
    startedAt: existing?.startedAt || now,
    updatedAt: now,
    durationSeconds: numberValue(payload.duration_seconds, existing?.durationSeconds ?? 0),
    summary: stringValue(payload.summary) || existing?.summary || '',
    inputTokens: numberValue(payload.input_tokens, existing?.inputTokens ?? 0),
    outputTokens: numberValue(payload.output_tokens, existing?.outputTokens ?? 0),
    apiCalls: numberValue(payload.api_calls, existing?.apiCalls ?? 0)
  }
  return [...subagents.filter(item => item.id !== id), next]
}

function historyTimeMs(value: unknown): number | null {
  const number = typeof value === 'number' ? value : Number(value)
  if (!Number.isFinite(number) || number <= 0) return null
  // The gateway stores Unix seconds; API projections may already use milliseconds.
  return number < 1_000_000_000_000 ? Math.round(number * 1000) : Math.round(number)
}

function historyToolStarts(record: Record<string, unknown>): Map<string, number> {
  const starts = new Map<string, number>()
  const at = historyTimeMs(record.timestamp)
  if (!at || !record.tool_calls) return starts
  let calls: unknown = record.tool_calls
  if (typeof calls === 'string') {
    try { calls = JSON.parse(calls) } catch { return starts }
  }
  if (!Array.isArray(calls)) return starts
  for (const call of calls) {
    if (!call || typeof call !== 'object') continue
    const item = call as Record<string, unknown>
    const id = String(item.id || item.call_id || item.tool_call_id || '')
    if (id) starts.set(id, at)
  }
  return starts
}

export function historyFromRows(rows: unknown, timingRows?: unknown): Transcript {
  const list = Array.isArray(rows) ? rows : []
  const timing = Array.isArray(timingRows) ? timingRows : list
  const messages: TranscriptMessage[] = []
  const toolStarts = new Map<string, number>()
  const toolEnds = new Map<string, number>()
  // A tool row keeps only the result; the call's name and arguments live in the
  // assistant row's `tool_calls`. Without this index a reopened chat showed every
  // tool as output-only. First call wins, so a replayed id keeps its original args.
  const callArgs = new Map<string, { name: string; args: string }>()
  for (const row of list) {
    if (!row || typeof row !== 'object') continue
    let calls: unknown = (row as Record<string, unknown>).tool_calls
    if (typeof calls === 'string') {
      try { calls = JSON.parse(calls) } catch { calls = null }
    }
    if (!Array.isArray(calls)) continue
    for (const call of calls) {
      if (!call || typeof call !== 'object') continue
      const item = call as Record<string, unknown>
      const id = String(item.id || item.call_id || item.tool_call_id || '')
      if (!id || callArgs.has(id)) continue
      const fn = item.function && typeof item.function === 'object' ? item.function as Record<string, unknown> : {}
      const name = typeof fn.name === 'string' ? fn.name : ''
      const raw = fn.arguments
      const args = typeof raw === 'string' ? raw : raw != null ? JSON.stringify(raw) : ''
      callArgs.set(id, { name, args })
    }
  }
  for (const row of timing) {
    if (!row || typeof row !== 'object') continue
    const record = row as Record<string, unknown>
    for (const [id, at] of historyToolStarts(record)) toolStarts.set(id, at)
    const id = String(record.tool_call_id || '')
    const end = historyTimeMs(record.timestamp)
    if (id && end) toolEnds.set(id, end)
  }
  for (const row of list) {
    if (!row || typeof row !== 'object') continue
    const record = row as Record<string, unknown>
    for (const [id, at] of historyToolStarts(record)) toolStarts.set(id, at)
    if (record.display_kind === 'hidden') continue
    const role = String(record.role || '')
    const rawText = messageText(record)
    const text = role === 'user' ? stripSteerMarker(rawText) : rawText
    const toolName = typeof record.name === 'string' ? record.name : typeof record.tool_name === 'string' ? record.tool_name : ''
    const toolId = record.tool_call_id ? String(record.tool_call_id) : ''
    const isTool = role === 'tool' || role === 'function' || Boolean(toolId) || (Boolean(toolName) && role !== 'user' && role !== 'assistant')
    if (isTool) {
      const host = messages[messages.length - 1]
      const assistant = host && host.role === 'assistant'
        ? host
        : (() => {
          const created: TranscriptMessage = { id: `h-${messages.length}`, role: 'assistant', text: '', tools: [], pending: false }
          messages.push(created)
          return created
        })()
      const call = callArgs.get(toolId)
      assistant.tools.push({
        textOffset: assistant.text.length,
        id: toolId || `h-tool-${assistant.tools.length}`,
        name: toolName || call?.name || 'tool',
        argsText: argsValue(record.args ?? record.arguments) || (call?.args ? argsValue(call.args) : ''),
        resultText: text,
        status: 'done',
        ...(toolStarts.has(toolId) ? { startedAt: toolStarts.get(toolId) } : {}),
        ...((toolEnds.get(toolId) ?? historyTimeMs(record.timestamp)) ? { finishedAt: toolEnds.get(toolId) ?? historyTimeMs(record.timestamp)! } : {})
      })
      continue
    }
    if (role === 'user' || role === 'assistant') {
      // A stored assistant row keeps the model's reasoning; without it a reopened
      // chat shows no Thought rows even when Show reasoning is on. The reasoning
      // rows are usually the ones whose content is empty (pure tool-calling
      // steps), so the text check must come after this lookup.
      const storedReasoning = [record.reasoning_content, record.reasoning]
        .find(value => typeof value === 'string' && value.trim()) as string | undefined
      if (!text && role === 'assistant' && !storedReasoning) continue
      const ts = historyTimeMs(record.timestamp ?? record.created_at ?? record.createdAt)
      const replyTo = role === 'user' ? parseReplyTo(record.display_metadata) : undefined
      messages.push({
        id: record.row_id != null ? `row-${record.row_id}` : `h-${messages.length}`,
        role,
        text,
        tools: [],
        pending: false,
        ...(ts ? { timestamp: ts } : {}),
        ...(replyTo ? { replyTo } : {}),
        ...(role === 'assistant' && storedReasoning ? { reasoning: storedReasoning.trim() } : {})
      })
    }
  }
  return { messages, streaming: false }
}

/** The newest todo list in a transcript, for a card that outlives its turn. */
export function latestTodoItems(messages: TranscriptMessage[]) {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    const todos = extractTodoItems(messages[index].tools)
    if (todos.length) return todos
  }
  return []
}

/**
 * The newest todo card of a transcript, kept after its tool rows leave the
 * loaded page (a long session, or a 200-row REST fallback): the list and the id
 * of the message that carried it, so the card survives without duplicating the
 * per-turn card while that turn is still present.
 */
export function retainedTodoOf(messages: TranscriptMessage[]): { key: string; todos: ReturnType<typeof latestTodoItems> } | null {
  // Only the last turn: scanning past its opening user message would carry a
  // todo from an earlier turn under the newest one.
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    if (messages[index].role === 'user') return null
    const todos = extractTodoItems(messages[index].tools)
    if (todos.length) return { key: messages[index].id, todos }
  }
  return null
}

export function messageText(record: Record<string, unknown>): string {
  if (typeof record.text === 'string') return record.text
  const content = record.content
  if (typeof content === 'string') return content
  if (Array.isArray(content)) {
    return content.map(part => {
      if (typeof part === 'string') return part
      if (part && typeof part === 'object') {
        const item = part as Record<string, unknown>
        if (typeof item.text === 'string') return item.text
        if (typeof item.type === 'string' && item.type.includes('image')) return '[image]'
      }
      return ''
    }).filter(Boolean).join('\n')
  }
  return ''
}

export interface SessionRow {
  id: string
  title: string
  preview: string
  source: string
  model: string
  updatedAt: number | null
  messageCount: number
  running: boolean
  pinned: boolean
  /** Delegated runs carry the chat that spawned them; the inspector pairs them by it. */
  parentSessionId?: string
}

export interface SessionInfo {
  id: string
  title: string
  messages: number
  estimatedTokens: number
  contextLimit?: number
  contextPercent?: number
  /** Prompt-cache window (epoch seconds) and its tier, when the gateway reports one. */
  cacheWarmUntil?: number
  cacheTier?: string
  cacheConfidence?: string
  cacheWarmingOff?: boolean
  cacheReadTokens?: number
  cacheWriteTokens?: number
}

export interface MemwikiTitle {
  title: string
  sessions: number
  msgs: number
  last: number
  ids: string[]
}

export interface MemwikiTermMsg {
  t: string
  sid: string
  x: string
}

export interface MemwikiTerm {
  term: string
  sessions: number
  hits: number
  msgs: MemwikiTermMsg[]
}

export interface MemwikiDayItem {
  sid: string
  t: string
  ts: number
  x: string
}

export interface MemwikiDay {
  date: string
  count: number
  sessions: string[]
  items: MemwikiDayItem[]
}

export interface MemwikiRecent {
  id: string
  title: string
  source: string
  model: string
  msgs: number
  start: number
  last: number
}

export interface MemwikiData {
  schema: number
  profile: string
  window_days: number
  generated: string
  stats: {
    sessions: number
    messages: number
    titles: number
    terms: number
    days: number
    scanned?: number
    reused?: number
  }
  titles: MemwikiTitle[]
  terms: MemwikiTerm[]
  days: MemwikiDay[]
  recent: MemwikiRecent[]
  memory: Record<string, string>
}

export interface ProfileInsights {
  profile: string
  days: number
  /** Full `hermes insights` report when the gateway exposes it. */
  report?: Record<string, unknown>
  /** Epoch ms of the oldest recorded session, for the "since we started" span. */
  firstSessionAt?: number
  sessions: number
  messages: number
  tokens?: number
  costUsd?: number
  byModel: Array<{ label: string; count: number }>
  bySource: Array<{ label: string; count: number }>
  rawText?: string
}

export function normalizeSessions(payload: unknown): SessionRow[] {
  const body = asRecord(payload)
  const list = Array.isArray(payload)
    ? payload
    : Array.isArray(body.sessions)
      ? body.sessions
      : Array.isArray(body.rows)
        ? body.rows
        : Array.isArray(body.data)
          ? body.data
          : []
  const rows: SessionRow[] = []
  for (const item of list) {
    if (!item || typeof item !== 'object') continue
    const record = item as Record<string, unknown>
    const id = String(record.session_id || record.id || '')
    if (!id) continue
    const parentSessionId = String(record.parent_session_id || record.parentSessionId || '')
    const updated = numberOrNull(record.last_active_at) ?? numberOrNull(record.last_active) ?? numberOrNull(record.started_at)
    rows.push({
      id,
      title: cleanTitle(record.title) || cleanTitle(record.preview) || 'New chat',
      preview: typeof record.preview === 'string' ? record.preview : typeof record.last_reply === 'string' ? record.last_reply : '',
      source: typeof record.source === 'string' ? record.source : '',
      model: typeof record.model === 'string' ? record.model : '',
      updatedAt: updated,
      messageCount: numberOrNull(record.message_count) ?? numberOrNull(record.messages_count) ?? numberOrNull(record.messageCount) ?? numberOrNull(record.num_messages) ?? 0,
      running: record.running === true,
      pinned: record.pinned === true
    })
  }
  return rows
}

/** Keep rows that a transient live-only fallback omitted; the picker replaces the list fully. */
export function mergeSessionRows(previous: SessionRow[], next: SessionRow[]): SessionRow[] {
  const byId = new Map(previous.map(row => [row.id, row]))
  for (const row of next) byId.set(row.id, row)
  return sortSessions(Array.from(byId.values()))
}

/** A reconnect must land on the profile the user was using, not always `default`. */
export function pickReconnectProfile(profiles: AgentProfile[], gatewayId: string, name: string): AgentProfile | undefined {
  return profiles.find(profile => profile.gatewayId === gatewayId && profile.name === name)
    || profiles.find(profile => profile.name === name)
}

export interface ModelChoice {
  provider: string
  providerId?: string
  id: string
  label: string
}

export interface FallbackModelEntry {
  provider: string
  model: string
  [key: string]: unknown
}

export function normalizeFallbackModels(payload: unknown): FallbackModelEntry[] {
  const body = asRecord(payload)
  const raw = Array.isArray(payload)
    ? payload
    : Array.isArray(body.fallback_providers) && body.fallback_providers.length > 0
      ? body.fallback_providers
      : Array.isArray(body.fallback_model)
        ? body.fallback_model
        : body.fallback_model && typeof body.fallback_model === 'object'
          ? [body.fallback_model]
          : Array.isArray(body.fallback_providers)
            ? body.fallback_providers
            : []
  const rows: FallbackModelEntry[] = []
  for (const item of raw) {
    if (item && typeof item === 'object' && !Array.isArray(item)) {
      const record = item as Record<string, unknown>
      const provider = typeof record.provider === 'string' ? record.provider.trim() : ''
      const model = typeof record.model === 'string' ? record.model.trim() : ''
      if (!provider && !model) continue
      rows.push({ ...record, provider, model })
    } else if (typeof item === 'string' && item.trim()) {
      const trimmed = item.trim()
      const slash = trimmed.indexOf('/')
      rows.push(slash > 0
        ? { provider: trimmed.slice(0, slash), model: trimmed.slice(slash + 1) }
        : { provider: '', model: trimmed })
    }
  }
  return rows
}

/** A native notification the renderer asks the host to show. */
export interface NotificationPayload {
  title: string
  body: string
  sessionId?: string
}

/** Model ids often carry the provider prefix in the current-model field but not in the list. */
/** The model part without the provider prefix, keeping its original casing. */
export function modelShortName(value: string): string {
  const trimmed = value.trim()
  const slash = trimmed.indexOf('/')
  return slash >= 0 ? trimmed.slice(slash + 1) : trimmed
}

export function bareModelId(value: string): string {
  const lower = value.trim().toLowerCase()
  const slash = lower.indexOf('/')
  return slash >= 0 ? lower.slice(slash + 1) : lower
}

export function modelIdsMatch(a: string, b: string): boolean {
  const left = a.trim().toLowerCase()
  const right = b.trim().toLowerCase()
  if (!left || !right) return false
  return left === right || bareModelId(left) === bareModelId(right) || left === bareModelId(right) || bareModelId(left) === right
}

export function modelOptionsPath(sessionId?: string): string {
  const id = (sessionId || '').trim()
  return id ? `/api/model/options?session_id=${encodeURIComponent(id)}` : '/api/model/options'
}

/** The session row's stored model wins over resume info, then the profile fallback. */
export function pickSessionModel(rowModel?: string, infoModel?: string, fallback = ''): string {
  return (rowModel || '').trim() || (infoModel || '').trim() || fallback
}

/** The visible reasoning level: session override, then the profile default, then medium. */
export function pickReasoning(current?: string, global?: string): string {
  return (current || '').trim() || (global || '').trim() || 'medium'
}

export function normalizeModels(payload: unknown): { currentModel: string; currentProvider: string; models: ModelChoice[] } {
  const body = asRecord(payload)
  const models: ModelChoice[] = []
  const providers = Array.isArray(body.providers) ? body.providers : []
  for (const provider of providers) {
    if (!provider || typeof provider !== 'object') continue
    const record = provider as Record<string, unknown>
    const name = String(record.name || record.slug || record.id || record.provider || 'model')
    const listed = record.models || record.available_models || record.curated || []
    if (!Array.isArray(listed)) continue
    for (const model of listed) {
      if (typeof model === 'string') {
        models.push({ provider: name, providerId: String(record.slug || record.id || record.provider || name), id: model, label: model })
      } else if (model && typeof model === 'object') {
        const item = model as Record<string, unknown>
        const id = String(item.id || item.name || item.model || '')
        if (!id) continue
        models.push({ provider: name, providerId: String(record.slug || record.id || record.provider || name), id, label: String(item.label || item.name || id) })
      }
    }
  }
  return {
    currentModel: String(body.model || body.default || ''),
    currentProvider: String(body.provider || ''),
    models
  }
}

export interface SkillRow {
  name: string
  description: string
  category: string
  enabled: boolean
}

export function normalizeSkills(payload: unknown): SkillRow[] {
  const body = asRecord(payload)
  const list = Array.isArray(payload) ? payload : Array.isArray(body.skills) ? body.skills : []
  return list.flatMap(item => {
    if (!item || typeof item !== 'object') return []
    const record = item as Record<string, unknown>
    const name = String(record.name || '')
    if (!name) return []
    return [{
      name,
      description: typeof record.description === 'string' ? record.description : '',
      category: typeof record.category === 'string' ? record.category : '',
      enabled: record.enabled !== false
    }]
  })
}

export interface MemoryView {
  available: boolean
  summary: string
  notes: string
  user: string
  instructions: string
}

export function normalizeMemory(payload: unknown): MemoryView {
  if (!payload || typeof payload !== 'object') {
    return { available: false, summary: '', notes: '', user: '', instructions: '' }
  }
  const record = payload as Record<string, unknown>
  const notes = textField(record, ['memory', 'notes', 'MEMORY.md'])
  const user = textField(record, ['user', 'user_profile', 'USER.md'])
  const instructions = textField(record, ['soul', 'instructions', 'SOUL.md'])
  const active = typeof record.active === 'string' ? record.active : ''
  const files = asRecord(record.builtin_files)
  const parts: string[] = []
  if (active) parts.push(`External memory: ${active}.`)
  else if ('active' in record || 'builtin_files' in record) parts.push('Built-in notes on the Hermes machine.')
  const memorySize = numberOrNull(files.memory)
  const userSize = numberOrNull(files.user)
  if (memorySize != null) parts.push(`MEMORY.md is ${formatBytes(memorySize)}.`)
  if (userSize != null) parts.push(`USER.md is ${formatBytes(userSize)}.`)
  const providers = Array.isArray(record.providers) ? record.providers : []
  const names = providers.flatMap(item => {
    if (!item || typeof item !== 'object') return []
    const name = (item as Record<string, unknown>).name || (item as Record<string, unknown>).id
    return typeof name === 'string' && name ? [name] : []
  })
  if (names.length) parts.push(`Available providers: ${names.join(', ')}.`)
  return {
    available: true,
    summary: parts.join(' '),
    notes,
    user,
    instructions
  }
}

export interface CreateContract {
  sources: string[]
  parameters: string[]
}

export function readCreateContract(describe: unknown): CreateContract | null {
  const body = asRecord(describe)
  const block = asRecord(body.session_create)
  const sources = Array.isArray(block.sources) ? block.sources.filter((item): item is string => typeof item === 'string') : []
  const parameters = Array.isArray(block.parameters) ? block.parameters.filter((item): item is string => typeof item === 'string') : []
  if (!sources.length && !parameters.length) return null
  return { sources, parameters }
}

/** Steps of the latest todo/plan tool call, newest state first.
 *
 *  The tool is `todo_list` on this gateway, and a `merge` call only carries the
 *  steps it changed — so the tool's RESULT (the whole list) is read before its
 *  arguments, and any name mentioning todo/plan/steps is accepted. */
export function extractTodoItems(tools: ToolCall[]): Array<{ id: string; label: string; status: 'done' | 'running' | 'pending' }> {
  const isTodoTool = (name: string) => /todo|plan|steps/i.test(name.trim())
  const listOf = (parsed: Record<string, unknown>) => {
    for (const key of ['todos', 'items', 'steps', 'plan']) {
      if (Array.isArray(parsed[key])) return parsed[key] as unknown[]
    }
    return null
  }
  for (let index = tools.length - 1; index >= 0; index -= 1) {
    const tool = tools[index]
    if (!isTodoTool(tool.name)) continue
    for (const text of [tool.resultText, tool.argsText]) {
      if (!text) continue
      try {
        const rawList = listOf(JSON.parse(text) as Record<string, unknown>)
        if (!rawList || rawList.length === 0) continue
        const mapped = rawList.flatMap((entry, idx) => {
          if (!entry || typeof entry !== 'object') return []
          const rec = entry as Record<string, unknown>
          const label = String(rec.content ?? rec.title ?? rec.text ?? rec.label ?? rec.task ?? '').trim()
          if (!label) return []
          const rawStatus = String(rec.status ?? 'pending').toLowerCase()
          const status: 'done' | 'running' | 'pending' =
            rawStatus === 'completed' || rawStatus === 'done'
              ? 'done'
              : rawStatus === 'in_progress' || rawStatus === 'running' || rawStatus === 'active'
                ? 'running'
                : 'pending'
          return [{ id: `todo-${String(rec.id ?? idx)}`, label, status }]
        })
        if (mapped.length > 0) return mapped
      } catch {
        // partial/non-JSON while streaming
      }
    }
  }
  return []
}

/** A message for anything a call can reject with: Tauri's invoke() rejects with the Rust
 *  string, so `error instanceof Error` alone would hide it behind a generic fallback. */
export function errorText(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message.trim()) return error.message.trim()
  if (typeof error === 'string' && error.trim()) return error.trim()
  return fallback
}

export function buildCreateParams(contract: CreateContract | null, requestId: string, model?: string, provider?: string, profile?: string): Record<string, unknown> {
  const preferred = ['gui', 'tui', 'cli']
  const source = contract
    ? preferred.find(item => contract.sources.includes(item)) || contract.sources[0]
    : 'gui'
  const params: Record<string, unknown> = {}
  const allow = (key: string, value: unknown) => {
    if (!contract || contract.parameters.includes(key)) params[key] = value
  }
  if (source) allow('source', source)
  allow('request_id', requestId)
  allow('client', { name: 'icyteru', version: '0.1.0' })
  if (model) allow('model', model)
  if (provider) allow('provider', provider)
  if (profile) allow('profile', profile)
  if (!contract) {
    const legacy: Record<string, unknown> = { source: 'gui' }
    if (model) legacy.model = model
    if (provider) legacy.provider = provider
    if (profile) legacy.profile = profile
    return legacy
  }
  return params
}

export interface AgentProfile {
  gatewayId: string
  name: string
  label: string
  description: string
  model: string
  avatar: string
  initial: string
  hasAvatar: boolean | null
  preview: string
  lastActive: number | null
  /** True when the gateway reports an active turn / running session for this profile. */
  running?: boolean
  pinned: boolean
  hidden: boolean
  /** The hermes-bots object from profile.yaml, kept so a pin write does not wipe the title. */
  botMeta: Record<string, unknown>
  /** ``_ui_meta_revisions['hermes-bots']``: the CAS token for a title write. */
  metaRevision?: number
}

export function normalizeProfiles(payload: unknown, gatewayId: string): AgentProfile[] {
  const body = asRecord(payload)
  const list = Array.isArray(payload) ? payload : Array.isArray(body.profiles) ? body.profiles : []
  const profiles: AgentProfile[] = []
  for (const item of list) {
    if (!item || typeof item !== 'object') continue
    const record = item as Record<string, unknown>
    const name = String(record.name || '').trim()
    if (!name) continue
    const bots = asRecord(asRecord(record.ui_meta)['hermes-bots'])
    const metaTitle = typeof bots.title === 'string' ? bots.title.trim() : ''
    const display = typeof record.display_name === 'string' ? record.display_name.trim() : ''
    const botTitle = typeof record.bot_title === 'string' ? record.bot_title.trim() : ''
    const label = metaTitle || display || botTitle || (name === 'default' ? 'Hermes' : name)
    const revisions = asRecord(record.ui_meta_revisions)
    const revision = Number(revisions['hermes-bots'])
    const canonical = asRecord(record.canonical_session)
    const last = asRecord(record.last_session)
    const spoken = typeof canonical.preview === 'string' && canonical.preview.trim() ? canonical : last
    const preview = typeof spoken.preview === 'string' ? spoken.preview.trim() : ''
    const lastActive = numberOrNull(spoken.last_active) ?? numberOrNull(last.last_active)
    const running = record.running === true
      || record.busy === true
      || Number(record.active_turns || 0) > 0
      || canonical.running === true
      || last.running === true
      || (Array.isArray(record.sessions) && (record.sessions as Array<Record<string, unknown>>).some(s => s?.running === true))
    profiles.push({
      gatewayId,
      name,
      label,
      description: typeof record.description === 'string' ? record.description.trim() : '',
      model: typeof record.model === 'string' ? record.model : '',
      avatar: '',
      initial: [...label][0]?.toUpperCase() || 'H',
      hasAvatar: typeof record.has_avatar === 'boolean' ? record.has_avatar : null,
      preview,
      lastActive,
      running,
      pinned: bots.pinned === true,
      hidden: bots.hidden === true,
      botMeta: bots,
      ...(Number.isFinite(revision) ? { metaRevision: revision } : {})
    })
  }
  return sortProfiles(profiles)
}

export function sortProfiles(profiles: AgentProfile[]): AgentProfile[] {
  return [...profiles].sort((a, b) => {
    if (a.pinned !== b.pinned) return a.pinned ? -1 : 1
    return (b.lastActive || 0) - (a.lastActive || 0)
  })
}

/** A scheduled run that stored no messages (script-only job) is noise in the list. */
export function isNoisyScheduleRun(session: Pick<SessionRow, 'source' | 'messageCount'>): boolean {
  return session.source === 'cron' && !session.messageCount
}

/** A deferred resume answers before the transcript exists (``messages: []``,
 *  ``hydrating: true``); the client paints the shell and hydrates over REST. */
export function resumeNeedsHistory(ack: Record<string, unknown>): boolean {
  if (ack.hydrating === true) return true
  const messages = ack.messages
  const empty = !Array.isArray(messages) || messages.length === 0
  return empty && Number(ack.message_count ?? 0) > 0
}


/** One delegated child as the store lists it (``source=subagent`` rows). */
export interface StoredSubagentRow {
  id: string
  goal: string
  startedAt: number
  messageCount: number
  toolCount?: number
  ended: boolean
}

function subagentGoalKey(text: string): string {
  return text.toLowerCase().replace(/^subagent:\s*/, '').replace(/\s+/g, ' ').trim()
}

/** Delegated children of one chat, from `/api/sessions?source=subagent` rows. Their title is
 *  ``Subagent: <goal>``, which is what lets a stored run pair with the tool row that spawned it. */
export function storedSubagentsFromRows(payload: unknown, parentIds: string[]): StoredSubagentRow[] {
  const body = asRecord(payload)
  // The plugin route answers ``{subagents: [...]}`` already scoped to one parent; the
  // session listing answers ``{sessions: [...]}`` and has to be filtered here.
  const scoped = Array.isArray(body.subagents) ? body.subagents : null
  const list = Array.isArray(payload) ? payload : scoped ?? (Array.isArray(body.sessions) ? body.sessions : [])
  const parents = new Set(parentIds.filter(Boolean))
  const rows: StoredSubagentRow[] = []
  for (const item of list) {
    const record = asRecord(item)
    const id = String(record.id || record.session_id || '')
    const parent = String(record.parent_session_id || '')
    if (!id || (scoped === null && parents.size > 0 && !parents.has(parent))) continue
    const started = Number(record.started_at ?? 0) || 0
    const toolCount = Number(record.tool_count ?? record.tools_used ?? 0) || 0
    rows.push({
      id,
      goal: String(record.title || ''),
      startedAt: started < 1e12 ? started * 1000 : started,
      messageCount: Number(record.message_count ?? 0) || 0,
      ...(toolCount > 0 ? { toolCount } : {}),
      ended: record.ended_at != null || record.is_active === false,
    })
  }
  return rows
}

/** Pair each live/history record goal with the stored child that carries it, and report the
 *  children nothing matched (a run whose tool row is no longer in the loaded transcript). */
export function pairSubagentChildren(
  goals: string[],
  children: Array<{ id: string; goal: string }>
): { pairs: Array<{ index: number; childId: string }>; leftovers: string[] } {
  const used = new Set<number>()
  const pairs: Array<{ index: number; childId: string }> = []
  goals.forEach((goal, index) => {
    const key = subagentGoalKey(goal).slice(0, 48)
    if (!key) return
    // The stored title is the goal cut at ~70 chars (trailing "…"), so a prefix compare on
    // the shorter side is what pairs them; contains() missed every truncated title.
    const hit = children.findIndex((child, childIndex) => {
      if (used.has(childIndex)) return false
      const childKey = subagentGoalKey(child.goal).replace(/…$/, '').trim()
      if (!childKey) return false
      return childKey.startsWith(key.slice(0, 40)) || key.startsWith(childKey.slice(0, 40))
    })
    if (hit >= 0) {
      used.add(hit)
      pairs.push({ index, childId: children[hit].id })
    }
  })
  const leftovers = children.filter((_, childIndex) => !used.has(childIndex)).map(child => child.id)
  return { pairs, leftovers }
}


/** The gateway's live-child roster as the client's progress rows. Only this can say a child is
 *  running: background children routinely finish without a terminal event reaching a client
 *  that attached later, and a stale "running" row hides the turn's subagent card. */
export function subagentsFromRoster(payload: unknown): SubagentProgress[] {
  const body = asRecord(payload)
  const list = Array.isArray(body.subagents) ? body.subagents : []
  const rows: SubagentProgress[] = []
  for (const item of list) {
    const record = asRecord(item)
    const id = String(record.subagent_id || record.id || '')
    if (!id) continue
    const started = Number(record.started_at ?? 0) || 0
    rows.push({
      id,
      goal: String(record.goal || ''),
      status: String(record.status || 'running'),
      taskIndex: Number(record.task_index ?? 0) || 0,
      taskCount: Number(record.task_count ?? 0) || 0,
      parentId: String(record.parent_id || ''),
      childSessionId: String(record.child_session_id || ''),
      delegationId: String(record.delegation_id || ''),
      depth: Number(record.depth ?? 0) || 0,
      model: String(record.model || ''),
      toolCount: Number(record.tool_count ?? 0) || 0,
      toolsets: Array.isArray(record.toolsets) ? record.toolsets.map(String) : [],
      lastText: String(record.last_text || ''),
      toolName: String(record.last_tool || ''),
      activity: 'progress',
      startedAt: started < 1e12 ? started * 1000 : started,
      updatedAt: 0,
      durationSeconds: Number(record.duration_seconds ?? 0) || 0,
      summary: '',
      inputTokens: 0,
      outputTokens: 0,
      apiCalls: 0,
    })
  }
  return rows
}

export function sortSessions(sessions: SessionRow[]): SessionRow[] {
  return [...sessions].sort((a, b) => {
    if (a.pinned !== b.pinned) return a.pinned ? -1 : 1
    return (b.updatedAt || 0) - (a.updatedAt || 0)
  })
}

export function acceptAvatar(data: unknown): string {
  if (typeof data !== 'string') return ''
  const compact = data.replace(/\s+/g, '')
  if (!/^data:image\/(?:png|jpeg|webp|gif);base64,[a-z0-9+/=]+$/i.test(compact)) return ''
  if (compact.length > 2_800_000) return ''
  return compact
}

export function pickSessionIds(result: unknown): { live: string; stored: string } | null {
  const body = asRecord(result)
  const live = body.session_id || body.id
  if (typeof live !== 'string' || !live) return null
  const stored = typeof body.stored_session_id === 'string' && body.stored_session_id ? body.stored_session_id : live
  return { live, stored }
}

/** Tool arguments are read, not just glanced at: a multi-task delegate_task keeps its
 *  whole ``tasks`` array here (the row still renders its first line), while a bubble preview
 *  stays short. Clipping at 4k cut the JSON mid-array, so history lost every task but one;
 *  20k still cut a three-task dispatch whose context blocks ran long (20,110 chars). */
export function argsValue(value: unknown): string {
  if (value == null) return ''
  const text = typeof value === 'string' ? value.trim() : (() => {
    try { return JSON.stringify(value) } catch { return '' }
  })()
  return text.length <= 60_000 ? text : `${text.slice(0, 60_000)}…`
}

export function previewValue(value: unknown): string {
  if (value == null) return ''
  if (typeof value === 'string') return clip(value)
  try {
    return clip(JSON.stringify(value, null, 2))
  } catch {
    return ''
  }
}

export function formatBytes(size: number): string {
  if (size < 1024) return `${size} B`
  if (size < 1024 * 1024) return `${Math.round(size / 102.4) / 10} KB`
  return `${Math.round(size / (1024 * 102.4)) / 10} MB`
}

/**
 * One line saying what a tool call actually did, for its activity row.
 *
 * Prefers the real argument (the command, the path) over the result: a finished
 * row that swaps to its output hides what ran. `argsText` is a JSON preview and
 * may be clipped, so a parse failure falls back to the raw text.
 */
export function toolDisplayText(tool: { name: string; argsText?: string; resultText?: string }): string {
  const raw = (tool.argsText || '').trim()
  let args: Record<string, unknown> = {}
  if (raw) {
    try {
      const parsed = JSON.parse(raw)
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) args = parsed as Record<string, unknown>
    } catch {
      // Clipped or non-JSON args still read as text below.
    }
  }
  const str = (value: unknown): string => (typeof value === 'string' ? value.replace(/\s+/g, ' ').trim() : '')
  const first = (...keys: string[]): string => {
    for (const key of keys) {
      const value = str(args[key])
      if (value) return value
    }
    return ''
  }
  const name = tool.name.toLowerCase().replace(/[_-]+/g, '')
  const base = (path: string): string => path.split(/[\\/]/).filter(Boolean).pop() || path
  const resultLine = (): string => (tool.resultText || '').trim().split('\n').map(line => line.trim()).find(Boolean) || ''

  if (['terminal', 'bash', 'shell', 'runcommand', 'executecode'].includes(name)) {
    return first('command', 'code') || str(raw) || resultLine()
  }
  if (name === 'readfile') {
    const path = first('path', 'file', 'filepath')
    const offset = Number(args.offset)
    return path ? base(path) + (Number.isFinite(offset) && offset > 0 ? `:${offset}` : '') : ''
  }
  if (['patch', 'writefile', 'editfile'].includes(name)) {
    const path = first('path', 'file', 'filepath')
    return path ? base(path) : ''
  }
  if (['websearch', 'searchfiles', 'sessionsearchrecall'].includes(name)) {
    return first('query', 'pattern')
  }
  if (['webextract', 'browsernavigate'].includes(name)) {
    return first('url', 'query')
  }
  if (name === 'visionanalyze') {
    const image = first('image_url', 'image', 'url')
    return image ? base(image) : ''
  }
  if (name === 'clarify') return first('question', 'prompt')
  if (name === 'memory') {
    const action = first('action')
    const detail = first('content', 'query', 'target')
    return [action, detail].filter(Boolean).join(': ')
  }
  const anyKey = first('command', 'code', 'query', 'path', 'url', 'prompt', 'text', 'content', 'name')
  if (anyKey) return anyKey
  if (raw && !raw.startsWith('{')) return raw
  return resultLine()
}

/** Added/removed line counts of a unified diff. */
export function countDiffLineStats(diff: string): { added: number; removed: number } {
  let added = 0
  let removed = 0
  for (const line of diff.split('\n')) {
    if (line.startsWith('+') && !line.startsWith('+++')) added += 1
    else if (line.startsWith('-') && !line.startsWith('---')) removed += 1
  }
  return { added, removed }
}

/**
 * The +N −M badge of a file-edit row, or null when the tool left no diff.
 *
 * `patch` answers with JSON carrying the unified `diff`; `write_file` may only
 * have the written content, so only text that really looks like a diff counts.
 */
export function toolDiffStats(tool: { name: string; resultText?: string }): { added: number; removed: number } | null {
  const key = tool.name.toLowerCase().replace(/[_-]+/g, '')
  if (!['patch', 'writefile', 'editfile', 'applypatch'].includes(key)) return null
  const raw = (tool.resultText || '').trim()
  if (!raw) return null
  let diff = ''
  try {
    const parsed = JSON.parse(raw)
    if (parsed && typeof parsed === 'object' && typeof (parsed as Record<string, unknown>).diff === 'string') {
      diff = (parsed as Record<string, string>).diff
    }
  } catch {
    // Not JSON: the result itself may be the diff text.
  }
  if (!diff && /^(---|\+\+\+|@@)/m.test(raw)) diff = raw
  if (!diff) return null
  const stats = countDiffLineStats(diff)
  return stats.added || stats.removed ? stats : null
}

export function sourceLabel(source: string): string {
  const key = source.toLowerCase()
  const labels: Record<string, string> = {
    telegram: 'Telegram',
    discord: 'Discord',
    slack: 'Slack',
    whatsapp: 'WhatsApp',
    signal: 'Signal',
    cli: 'Terminal',
    tui: 'Terminal',
    local: 'Local',
    gui: 'Desktop',
    desktop: 'Desktop',
    cron: 'Schedule',
    oneshot: 'Jobs',
    api: 'API',
    acp: 'Editor'
  }
  return labels[key] || (source ? source : 'Chat')
}

/** Build a card from an `approval.request` / `clarify.request` control event. */
export function questionFromControlEvent(type: string, sessionId: string, payload: unknown): PendingQuestion | null {
  const body = asRecord(payload)
  const promptId = typeof body.prompt_id === 'string' ? body.prompt_id : typeof body.request_id === 'string' ? body.request_id : ''
  const generation = typeof body.execution_generation === 'number' ? body.execution_generation : 0
  if (type === 'approval.request' && promptId) {
    const choices = Array.isArray(body.choices) && body.choices.length
      ? body.choices.map(item => String(item))
      : ['once', 'deny']
    return {
      id: promptId,
      method: 'approval.request',
      sessionId,
      title: 'Hermes wants approval',
      body: [body.tool_name, body.command, body.description].filter(item => typeof item === 'string' && item).join('\n'),
      choices,
      secret: false,
      questions: [],
      promptId,
      executionGeneration: generation,
      ...(body.test === true ? { test: true } : {})
    }
  }
  if (type === 'clarify.request' && promptId) {
    const question = typeof body.question === 'string' ? body.question : 'Hermes has a question'
    const choices = Array.isArray(body.choices) ? body.choices.map(item => String(item)) : []
    const multiSelect = body.multi_select === true
    return {
      id: promptId,
      method: 'clarify.request',
      sessionId,
      title: 'Hermes has a question',
      body: question,
      choices: [],
      secret: false,
      questions: [{ id: promptId, question, choices, multiSelect }],
      promptId,
      executionGeneration: generation,
      multiSelect
    }
  }
  return null
}

export function approvalLabel(choice: string): string {
  const labels: Record<string, string> = {
    once: 'Approve once',
    session: 'Approve session',
    always: 'Always allow',
    deny: 'Deny'
  }
  return labels[choice] || choice
}

export interface GatewayEventFrame {
  type: string
  session_id?: string
  payload?: Record<string, unknown>
  seq?: number
  authority_epoch?: number
  execution_generation?: number
}

export type SubagentActivity = 'spawn' | 'thinking' | 'tool' | 'progress' | 'complete'

/** One live (or recently finished) delegated child shown by the composer status card. */
export interface SubagentProgress {
  id: string
  goal: string
  status: string
  taskIndex: number
  taskCount: number
  parentId: string
  childSessionId: string
  delegationId: string
  depth: number
  model: string
  toolCount: number
  toolsets: string[]
  lastText: string
  toolName: string
  activity: SubagentActivity
  startedAt: number
  updatedAt: number
  durationSeconds: number
  summary: string
  inputTokens: number
  outputTokens: number
  apiCalls: number
}

export interface PendingQuestion {
  id: string
  method: string
  sessionId: string
  title: string
  body: string
  choices: string[]
  secret: boolean
  questions: Array<{ id: string; question: string; choices: string[]; multiSelect?: boolean }>
  /** Browser-vault prompt metadata; secrets stay in the input until the answer frame. */
  vault?: {
    kind: 'unlock' | 'code' | 'save_login'
    backend?: string
    displayName?: string
    site?: string
    origin?: string
    hint?: string
  }
  /** Event-backed approval/clarify prompt (gateway control stream). */
  promptId?: string
  executionGeneration?: number
  multiSelect?: boolean
  /** Display-only test prompt; answering clears it locally. */
  test?: boolean
}

/** A blocking clarify owned by any Hermes transport, bridged through the plugin. */
export interface RemoteClarify {
  clarifyId: string
  sessionKey: string
  question: string
  choices: string[]
  multiSelect: boolean
  awaitingText: boolean
}

/** A blocking approval owned by any Hermes transport, bridged through the plugin. */
export interface RemoteApproval {
  sessionKey: string
  requestId: string
  command: string
  description: string
  allowSession: boolean
  allowPermanent: boolean
  smartDenied: boolean
  denyOnly: boolean
}

export function questionFromRequest(id: string, method: string, params: unknown): PendingQuestion | null {
  const body = asRecord(params)
  const sessionId = typeof body.session_id === 'string' ? body.session_id : ''
  if (method === 'approval') {
    const choices = Array.isArray(body.choices) && body.choices.length
      ? body.choices.map(item => String(item))
      : ['once', 'deny']
    return {
      id,
      method,
      sessionId,
      title: 'Hermes wants approval',
      body: [body.tool_name, body.command, body.description].filter(item => typeof item === 'string' && item).join('\n'),
      choices,
      secret: false,
      questions: []
    }
  }
  if (method === 'clarify') {
    const questions = Array.isArray(body.questions) ? body.questions.flatMap(item => {
      if (!item || typeof item !== 'object') return []
      const question = item as Record<string, unknown>
      const qid = String(question.qid || question.id || '')
      if (!qid) return []
      return [{
        id: qid,
        question: String(question.question || 'Hermes has a question'),
        choices: Array.isArray(question.choices) ? question.choices.map(choice => String(choice)) : []
      }]
    }) : (typeof body.question === 'string' ? [{
      id: String(body.prompt_id || body.request_id || id),
      question: String(body.question),
      choices: Array.isArray(body.choices) ? body.choices.map(choice => String(choice)) : []
    }] : [])
    return {
      id,
      method,
      sessionId,
      title: 'Hermes has a question',
      body: questions.map(item => item.question).join('\n'),
      choices: [],
      secret: false,
      questions
    }
  }
  if (method === 'vault.unlock_prompt') {
    const backend = textField(body, ['backend'])
    const displayName = textField(body, ['display_name', 'backend']) || 'your password manager'
    return {
      id,
      method,
      sessionId,
      title: `Unlock ${displayName}`,
      body: 'Enter the master password here. It is sent straight to the vault and never reaches the model.',
      choices: [],
      secret: true,
      questions: [],
      vault: { kind: 'unlock', backend, displayName }
    }
  }
  if (method === 'vault.code') {
    const site = textField(body, ['site']) || 'this site'
    const hint = textField(body, ['hint'])
    return {
      id,
      method,
      sessionId,
      title: `Code for ${site}`,
      body: hint || `Enter the one-time code ${site} sent you. It is sent straight to the vault and never reaches the model.`,
      choices: [],
      secret: true,
      questions: [],
      vault: { kind: 'code', site, hint }
    }
  }
  if (method === 'vault.save_login') {
    const site = textField(body, ['site']) || 'this site'
    const origin = textField(body, ['origin'])
    return {
      id,
      method,
      sessionId,
      title: `Save login for ${site}`,
      body: `Save this login for ${origin || site}? The identifier and password stay in the vault and never reach the model.`,
      choices: [],
      secret: false,
      questions: [],
      vault: { kind: 'save_login', site, origin }
    }
  }
  if (method === 'sudo' || method === 'secret') {
    return {
      id,
      method,
      sessionId,
      title: method === 'sudo' ? 'Hermes needs a password' : 'Hermes needs a secret',
      body: typeof body.command === 'string' ? body.command : 'This stays on your Hermes gateway. Leave it blank to skip.',
      choices: [],
      secret: true,
      questions: []
    }
  }
  return null
}

function textField(record: Record<string, unknown>, keys: string[]): string {
  for (const key of keys) {
    const value = record[key]
    if (typeof value === 'string' && value.trim()) return value
  }
  return ''
}

function cleanTitle(value: unknown): string {
  if (typeof value !== 'string') return ''
  const text = value.replace(/\s+/g, ' ').trim()
  return text.length > 80 ? `${text.slice(0, 77)}…` : text
}

function clip(text: string): string {
  const trimmed = text.trim()
  if (trimmed.length <= 4000) return trimmed
  return `${trimmed.slice(0, 4000)}\n…`
}

function numberOrNull(value: unknown): number | null {
  if (typeof value === 'number' && Number.isFinite(value)) return value
  if (typeof value === 'string' && value && Number.isFinite(Number(value))) return Number(value)
  return null
}

function asRecord(value: unknown): Record<string, unknown> {
  return value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {}
}
