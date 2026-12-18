import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import {  acceptAvatar,
  applyDelta,
  applyGatewayEvent,
  applySubagentEvent,
  buildCreateParams,
  bareModelId,
  buildGatewayWsUrl,
  cookieHeaderFromSetCookie,
  detectAuthMode,
  emptyTranscript,
  historyFromRows,
  isTerminalSubagentStatus,
  modelIdsMatch,
  modelOptionsPath,
  pickReasoning,
  pickSessionModel,
  normalizeMemory,
  normalizeModels,
  normalizeProfiles,
  normalizeSessions,
  mergeSessionRows,
  pickReconnectProfile,
  orderedParts,
  questionFromControlEvent,
  questionFromRequest,
  readCreateContract,
  redactSecrets,
  sourceLabel, isNoisyScheduleRun, resumeNeedsHistory, argsValue, previewValue, storedSubagentsFromRows, pairSubagentChildren, subagentsFromRoster, errorText, extractTodoItems, latestTodoItems, retainedTodoOf, splitInlineMedia, stripSteerMarker, toolDisplayText, toolDiffStats } from './protocol'
import { HermesClient } from './hermes'

test('builds the desktop websocket url', () => {
  assert.equal(
    buildGatewayWsUrl('http://127.0.0.1:9119/', { name: 'token', value: 'abc def' }),
    'ws://127.0.0.1:9119/api/ws?token=abc+def'
  )
  assert.equal(
    buildGatewayWsUrl('https://hermes.example.com/gateway', { name: 'ticket', value: 't' }),
    'wss://hermes.example.com/gateway/api/ws?ticket=t'
  )
  assert.throws(() => buildGatewayWsUrl('http://user:secret@127.0.0.1:9119'), /token field/)
})

test('applies streamed chunks and ignores a resent prefix', () => {
  assert.equal(applyDelta('', 'Hel', 0), 'Hel')
  assert.equal(applyDelta('Hel', 'Hello', 0), 'Hello')
  assert.equal(applyDelta('Hello', 'lo', 3), 'Hello')
  assert.equal(applyDelta('Hello', ' world', null), 'Hello world')
})

test('keeps streamed reasoning on the assistant message', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'reasoning.delta', payload: { text: 'First I check ', offset: 0 } })
  transcript = applyGatewayEvent(transcript, { type: 'reasoning.delta', payload: { text: 'the vault.' } })
  // A replayed delta at the same offset must not duplicate the text.
  transcript = applyGatewayEvent(transcript, { type: 'reasoning.delta', payload: { text: 'First I check ', offset: 0 } })
  transcript = applyGatewayEvent(transcript, { type: 'message.delta', payload: { text: 'Done', offset: 0, turn_id: 't', segment: 0 } })
  assert.equal(transcript.messages[0].reasoning, 'First I check the vault.')
  assert.equal(transcript.messages[0].text, 'Done')
})

test('interleaves reasoning steps with the tool calls that followed them', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'reasoning.delta', payload: { text: 'I should read the file.', offset: 0 } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: '1', name: 'read_file', args: { path: 'a.ts' } } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: '1', name: 'read_file', summary: '12 lines' } })
  transcript = applyGatewayEvent(transcript, { type: 'reasoning.delta', payload: { text: 'Now the tests.', offset: 0 } })
  assert.deepEqual(transcript.messages[0].reasoningSteps, [
    { text: 'I should read the file.', afterTools: 0 },
    { text: 'Now the tests.', afterTools: 1 }
  ])
})

test('folds tool calls into the assistant turn', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'message.delta', payload: { text: 'Looking', offset: 0, turn_id: 't', segment: 0 } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: '1', name: 'read_file', args: { path: 'a.ts' } } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: '1', name: 'read_file', summary: '12 lines' } })
  transcript = applyGatewayEvent(transcript, { type: 'message.complete', payload: { text: 'Looking at a.ts', status: 'ok' } })
  assert.equal(transcript.streaming, false)
  assert.equal(transcript.messages.length, 1)
  assert.equal(transcript.messages[0].text, 'Looking at a.ts')
  assert.equal(transcript.messages[0].tools[0].name, 'read_file')
  assert.equal(transcript.messages[0].tools[0].status, 'done')
  assert.match(transcript.messages[0].tools[0].resultText, /12 lines/)
})

test('replaces a tool.generating placeholder with the real tool call', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'tool.generating', payload: { name: 'terminal' } })
  assert.equal(transcript.messages[0].tools.length, 1)
  assert.equal(transcript.messages[0].tools[0].status, 'running')
  assert.match(transcript.messages[0].tools[0].id, /^gen:/)
  transcript = applyGatewayEvent(transcript, {
    type: 'tool.start',
    payload: { tool_id: 'call-1', name: 'terminal', args: { command: 'echo hi' } }
  })
  assert.equal(transcript.messages[0].tools.length, 1)
  assert.equal(transcript.messages[0].tools[0].id, 'call-1')
  transcript = applyGatewayEvent(transcript, {
    type: 'tool.complete',
    payload: { tool_id: 'call-1', name: 'terminal', result: 'hi', is_error: false }
  })
  assert.equal(transcript.messages[0].tools[0].status, 'done')
})

test('keeps tool calls above the final text without splitting it when a preamble is replaced', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, {
    type: 'message.delta', payload: { text: 'Checking the data.', offset: 0, turn_id: 't', segment: 0 }
  })
  transcript = applyGatewayEvent(transcript, {
    type: 'tool.start', payload: { tool_id: 'call-1', name: 'terminal', args: { command: 'echo hi' } }
  })
  transcript = applyGatewayEvent(transcript, {
    type: 'tool.complete', payload: { tool_id: 'call-1', name: 'terminal', result: 'hi', is_error: false }
  })
  transcript = applyGatewayEvent(transcript, {
    type: 'message.complete', payload: { text: 'Final answer with results.', status: 'ok' }
  })
  const parts = orderedParts(transcript.messages[0])
  assert.equal(parts.filter(p => p.text.trim()).length, 1)
  assert.equal(parts[0].text, '')
  assert.equal(parts[0].tools.length, 1)
  assert.equal(parts[1].text, 'Final answer with results.')
  assert.equal(parts[1].tools.length, 0)
})

test('folds subagent lifecycle events into one live row', () => {
  let subagents = applySubagentEvent([], {
    type: 'subagent.spawn_requested',
    payload: { subagent_id: 'sa-1', goal: 'audit menus', task_index: 0, task_count: 3, delegation_id: 'd1' }
  })
  assert.equal(subagents.length, 1)
  assert.equal(subagents[0].status, 'queued')
  assert.equal(subagents[0].goal, 'audit menus')
  subagents = applySubagentEvent(subagents, {
    type: 'subagent.tool',
    payload: { subagent_id: 'sa-1', goal: 'audit menus', task_index: 0, task_count: 3, tool_name: 'terminal', tool_preview: 'grep menus' }
  })
  assert.equal(subagents[0].status, 'running')
  assert.equal(subagents[0].activity, 'tool')
  assert.equal(subagents[0].toolName, 'terminal')
  assert.match(subagents[0].lastText, /grep menus/)
  subagents = applySubagentEvent(subagents, {
    type: 'subagent.complete',
    payload: { subagent_id: 'sa-1', status: 'completed', summary: 'done', duration_seconds: 1.5 }
  })
  assert.equal(subagents[0].status, 'completed')
  assert.equal(subagents[0].summary, 'done')
})

test('recognizes every supported terminal subagent status consistently', () => {
  for (const status of ['completed', 'failed', 'timed_out', 'timeout', 'cancelled', 'canceled', 'error', 'stopped', 'interrupted']) {
    assert.equal(isTerminalSubagentStatus(status), true, status)
  }
  for (const status of ['queued', 'running', 'thinking', 'tool']) {
    assert.equal(isTerminalSubagentStatus(status), false, status)
  }
})

test('drops interim commentary when the final answer arrives', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'message.interim', payload: { text: 'draft guess' } })
  assert.equal(transcript.messages[0].text, 'draft guess')
  transcript = applyGatewayEvent(transcript, { type: 'message.complete', payload: { text: 'final answer', status: 'ok' } })
  assert.equal(transcript.messages[0].text, 'final answer')
})

test('reads stored history and session rows', () => {
  const history = historyFromRows([
    { role: 'user', text: 'hi', row_id: 1 },
    { role: 'assistant', text: 'hello', row_id: 2 },
    { role: 'tool', name: 'search', tool_call_id: 'c1', content: 'found it' },
    { role: 'user', text: 'secret', display_kind: 'hidden', row_id: 4 }
  ])
  assert.equal(history.messages.length, 2)
  assert.equal(history.messages[1].tools[0].resultText, 'found it')
  const sessions = normalizeSessions({
    sessions: [{ session_id: 's1', title: 'Notes', source: 'telegram', preview: 'hi', last_active_at: 10, pinned: true }]
  })
  assert.equal(sessions[0].source, 'telegram')
  assert.equal(sessions[0].title, 'Notes')
})

test('reconstructs tool duration from gateway history timestamps', () => {
  const history = historyFromRows([
    {
      role: 'assistant',
      content: '',
      timestamp: 1_700_000_000,
      tool_calls: [{ id: 'call-1', function: { name: 'terminal', arguments: '{}' } }]
    },
    { role: 'tool', name: 'terminal', tool_call_id: 'call-1', content: 'ok', timestamp: 1_700_000_045 },
    { role: 'assistant', text: 'Done', timestamp: 1_700_000_046 }
  ])
  const tool = history.messages.flatMap(message => message.tools)[0]
  assert.equal(tool.startedAt, 1_700_000_000_000)
  assert.equal(tool.finishedAt, 1_700_000_045_000)
})

test('reconstructs tool duration when display rows lack timestamps but raw history has them', () => {
  const display = [{ role: 'tool', name: 'terminal', tool_call_id: 'call-9', content: 'ok' }]
  const raw = [
    {
      role: 'assistant',
      content: '',
      timestamp: 1_700_000_100,
      tool_calls: [{ id: 'call-9', function: { name: 'terminal', arguments: '{}' } }]
    },
    { role: 'tool', name: 'terminal', tool_call_id: 'call-9', content: 'ok', timestamp: 1_700_000_112 }
  ]
  const tool = historyFromRows(display, raw).messages.flatMap(message => message.tools)[0]
  assert.equal(tool.startedAt, 1_700_000_100_000)
  assert.equal(tool.finishedAt, 1_700_000_112_000)
})

test('keeps omitted rows when a live fallback is a subset, and preserves the reconnect profile', () => {
  const row = (id: string) => ({ id, title: id, preview: '', source: 'telegram', model: '', updatedAt: null, messageCount: 0, running: false, pinned: false })
  const merged = mergeSessionRows([row('old-a'), row('old-b')], [row('new-c'), row('old-b')])
  assert.deepEqual(merged.map(item => item.id).sort(), ['new-c', 'old-a', 'old-b'])
  const profiles = [
    { gatewayId: 'primary', name: 'default', label: 'Hermes' },
    { gatewayId: 'primary', name: 'scout', label: 'Scout' }
  ] as any
  assert.equal(pickReconnectProfile(profiles, 'primary', 'scout')?.name, 'scout')
  assert.equal(pickReconnectProfile(profiles, 'primary', 'missing')?.name, undefined)
})

test('keeps session.create inside the gateway contract', () => {
  const contract = readCreateContract({ session_create: { sources: ['cli', 'tui'], parameters: ['source', 'request_id', 'model'] } })
  const params = buildCreateParams(contract, 'req-1', 'demo-model', 'custom')
  assert.equal(params.source, 'tui')
  assert.equal(params.model, 'demo-model')
  assert.equal('client' in params, false)
  assert.equal('provider' in params, false)
  const legacy = buildCreateParams(null, 'req-2', undefined, undefined, 'scout')
  assert.deepEqual(legacy, { source: 'gui', profile: 'scout' })
})

test('reads profile names and only accepts image avatars', () => {
  const profiles = normalizeProfiles({
    profiles: [
      { name: 'default', display_name: 'Hermes', has_avatar: true, description: 'General', last_session: { preview: 'older', last_active: 10 } },
      {
        name: 'ain',
        ui_meta: { 'hermes-bots': { title: 'Aino', pinned: false } },
        canonical_session: { preview: 'pnl_pct is down', last_active: 50 }
      },
      {
        name: 'ineffa',
        ui_meta: { 'hermes-bots': { title: 'Ineffa', pinned: true } },
        last_session: { preview: 'standing by', last_active: 20 }
      },
      { name: 'guide' }
    ]
  }, 'primary')
  assert.equal(profiles[0].label, 'Ineffa')
  assert.equal(profiles[0].pinned, true)
  assert.equal(profiles[1].label, 'Aino')
  assert.equal(profiles[1].preview, 'pnl_pct is down')
  assert.equal(profiles[2].label, 'Hermes')
  assert.equal(profiles[2].hasAvatar, true)
  assert.equal(profiles[3].initial, 'G')
  assert.equal(profiles[3].hasAvatar, null)
  assert.equal(acceptAvatar('data:image/png;base64,aaaa'), 'data:image/png;base64,aaaa')
  assert.equal(acceptAvatar('http://example.com/a.png'), '')
})

test('normalizes models, memory, and approval cards', () => {
  const models = normalizeModels({
    model: 'demo',
    provider: 'custom',
    providers: [{ name: 'custom', models: [{ id: 'demo', label: 'Demo' }, 'other'] }]
  })
  assert.equal(models.models.length, 2)
  const memory = normalizeMemory({ active: '', builtin_files: { memory: 2048, user: 12 }, memory: 'Prefers aisle seats' })
  assert.match(memory.summary, /MEMORY.md/)
  assert.equal(memory.notes, 'Prefers aisle seats')
  const card = questionFromRequest('srq-1', 'approval', { session_id: 's', command: 'rm build', choices: ['once', 'deny'] })
  assert.equal(card?.choices[0], 'once')
  assert.equal(questionFromRequest('srq-2', 'terminal.read', {}) , null)
})

test('labels local sessions under the Local group', () => {
  assert.equal(sourceLabel('local'), 'Local')
  assert.equal(sourceLabel('telegram'), 'Telegram')
})

test('normalizes browser-vault cards without putting secrets in the card body', () => {
  const unlock = questionFromRequest('srq-v1', 'vault.unlock_prompt', {
    session_id: 's', backend: 'bitwarden', display_name: 'Bitwarden'
  })
  assert.equal(unlock?.title, 'Unlock Bitwarden')
  assert.equal(unlock?.secret, true)
  assert.equal(unlock?.vault?.kind, 'unlock')
  assert.equal(unlock?.vault?.backend, 'bitwarden')
  assert.doesNotMatch(unlock?.body || '', /correct horse/)

  const code = questionFromRequest('srq-v2', 'vault.code', {
    session_id: 's', site: 'github.com', hint: 'Check your email'
  })
  assert.equal(code?.title, 'Code for github.com')
  assert.equal(code?.body, 'Check your email')
  assert.equal(code?.vault?.kind, 'code')

  const login = questionFromRequest('srq-v3', 'vault.save_login', {
    session_id: 's', site: 'github.com', origin: 'https://github.com'
  })
  assert.equal(login?.title, 'Save login for github.com')
  assert.equal(login?.secret, false)
  assert.equal(login?.vault?.kind, 'save_login')
  assert.equal(login?.vault?.origin, 'https://github.com')
})

test('detects the login a gateway asks for from its public status', () => {
  assert.equal(detectAuthMode({ auth_required: false }), 'none')
  assert.equal(detectAuthMode({ auth_required: true, auth_providers: ['basic'] }), 'password')
  assert.equal(detectAuthMode({ auth_required: true, auth_providers: ['session-token'] }), 'token')
  assert.equal(detectAuthMode({ auth_required: true, auth_providers: ['basic', 'session-token'] }), 'either')
  assert.equal(detectAuthMode({ auth_required: true, auth_providers: ['nous'] }), 'unknown')
  assert.equal(detectAuthMode({}), 'none')
})

test('turns Set-Cookie headers into a Cookie request header', () => {
  const values = [
    'hermes_session_at=abc; HttpOnly; Path=/; SameSite=Lax',
    'hermes_session_rt=def; HttpOnly; Path=/; SameSite=Lax',
    'hermes_session_provider=basic; Path=/; SameSite=Lax'
  ]
  assert.equal(
    cookieHeaderFromSetCookie(values),
    'hermes_session_at=abc; hermes_session_rt=def; hermes_session_provider=basic'
  )
  assert.equal(cookieHeaderFromSetCookie(['a=1; Path=/', 'a=1; Path=/']), 'a=1')
})

test('matches model ids with or without their provider prefix', () => {
  assert.equal(bareModelId('deepseek/deepseek-v4.1-flash'), 'deepseek-v4.1-flash')
  assert.equal(modelIdsMatch('deepseek/deepseek-v4.1-flash', 'deepseek-v4.1-flash'), true)
  assert.equal(modelIdsMatch('DeepSeek/DeepSeek-V4.1-Flash', 'deepseek-v4.1-flash'), true)
  assert.equal(modelIdsMatch('gpt-6.2', 'deepseek-v4.1-flash'), false)
  assert.equal(modelIdsMatch('', 'gpt-6.2'), false)
})

test('scopes model options to the open session', () => {
  assert.equal(modelOptionsPath(), '/api/model/options')
  assert.equal(
    modelOptionsPath('20261119_205710_f5c946e4'),
    '/api/model/options?session_id=20261119_205710_f5c946e4'
  )
  assert.equal(modelOptionsPath('a b'), '/api/model/options?session_id=a%20b')
})

test('prefers the session row model over resume info and the profile default', () => {
  assert.equal(pickSessionModel('tencent/hy4-flash', 'deepseek-v4.1-flash'), 'tencent/hy4-flash')
  assert.equal(pickSessionModel('', 'deepseek-v4.1-flash', 'glm-5.3'), 'deepseek-v4.1-flash')
  assert.equal(pickSessionModel('', '', 'deepseek-v4.1-flash'), 'deepseek-v4.1-flash')
})

test('repaints the header from the active session row after a switch', () => {
  const client = new HermesClient(() => undefined)
  client.side.models = {
    currentModel: 'deepseek-v4.1-flash',
    currentProvider: 'opencode-go',
    models: [
      { provider: 'CommandCode', providerId: 'commandcode', id: 'tencent/hy4-flash', label: 'hy4-flash' },
      { provider: 'OpenCode Go', providerId: 'opencode-go', id: 'deepseek-v4.1-flash', label: 'deepseek-v4.1-flash' }
    ]
  }
  ;(client as unknown as { sessions: unknown[] }).sessions = [{
    id: '20261119_091305_9daddf0f',
    title: 'Audit Sessions',
    preview: '',
    source: 'telegram',
    model: 'tencent/hy4-flash',
    updatedAt: null,
    messageCount: 0,
    running: false,
    pinned: false
  }]
  ;(client as unknown as { live: unknown }).live = {
    live: '20261119_091305_9daddf0f',
    stored: '20261119_091305_9daddf0f',
    subscriptionId: ''
  }
  ;(client as unknown as { applyActiveSessionModel: () => void }).applyActiveSessionModel()
  assert.equal(client.side.models.currentModel, 'tencent/hy4-flash')
  assert.equal(client.side.models.currentProvider, 'commandcode')
})

test('shows session reasoning, then the global default, then medium', () => {
  assert.equal(pickReasoning('high', 'max'), 'high')
  assert.equal(pickReasoning('', 'max'), 'max')
  assert.equal(pickReasoning('', ''), 'medium')
})

test('updates the reasoning header optimistically without a new turn', async () => {
  const client = new HermesClient(() => undefined)
  ;(client as unknown as { live: unknown }).live = {
    live: '20261119_091305_9daddf0f',
    stored: '20261119_091305_9daddf0f',
    subscriptionId: ''
  }
  ;(client as unknown as { rpc: () => Promise<unknown> }).rpc = async () => ({ value: 'high' })
  await client.setReasoning('high')
  assert.equal(client.side.reasoning, 'high')
  ;(client as unknown as { rpc: () => Promise<unknown> }).rpc = async () => ({ value: 'max' })
  await client.setGlobalReasoning('max')
  assert.equal(client.side.globalReasoning, 'max')
  assert.equal(client.side.reasoning, 'high')
})

test('refreshes the model header from the live session, never the profile default', () => {
  const source = readFileSync('shared/hermes.ts', 'utf8')
  const start = source.indexOf('private async refreshSideData')
  const body = source.slice(start, source.indexOf('side: {', start))
  assert.match(body, /modelOptionsPath\(this\.live\?\.live\)/)
  assert.match(body, /getJson\('\/api\/model\/options'\)/)
  assert.match(body, /pickSessionModel\(row\?\.model/)
  assert.match(body, /globalModel/)

  const openStart = source.indexOf('async openSession')
  const openBody = source.slice(openStart, source.indexOf('async setSessionPinned', openStart))
  assert.match(openBody, /refreshModelOptions/)
  assert.match(openBody, /pickSessionModel\(row\?\.model/)
})

test('global defaults read the global model, not the open session', () => {
  const source = readFileSync('src/SettingsScreen.tsx', 'utf8')
  assert.match(source, /snapshot\.globalModel/)
  assert.doesNotMatch(source, /snapshot\.currentModel/)
})

test('builds cards from approval and clarify control events', () => {
  const approval = questionFromControlEvent('approval.request', 'live-1', {
    kind: 'approval',
    prompt_id: 'p1',
    execution_generation: 7,
    command: 'rm -rf build',
    description: 'Clean the build folder',
    choices: ['once', 'session', 'deny']
  })
  assert.equal(approval?.method, 'approval.request')
  assert.equal(approval?.promptId, 'p1')
  assert.equal(approval?.executionGeneration, 7)
  assert.deepEqual(approval?.choices, ['once', 'session', 'deny'])
  assert.match(approval?.body || '', /rm -rf build/)

  const clarify = questionFromControlEvent('clarify.request', 'live-1', {
    kind: 'clarify',
    prompt_id: 'c1',
    execution_generation: 3,
    question: 'Which target?',
    choices: ['staging', 'production'],
    multi_select: true
  })
  assert.equal(clarify?.method, 'clarify.request')
  assert.equal(clarify?.questions[0].multiSelect, true)
  assert.deepEqual(clarify?.questions[0].choices, ['staging', 'production'])
  assert.equal(questionFromControlEvent('approval.request', 'live-1', {}), null)
})

test('redactSecrets strips provider keys, tokens, bearer headers and passwords', () => {
  // Built at runtime on purpose: committed literals that look like live
  // credentials trip GitHub secret scanning (and real providers' revocation
  // programmes), even when they are obviously fake test data.
  const part = (...chunks: string[]) => chunks.join('')
  const fake = {
    openai: part('sk', '-proj-', 'abcdef0123456789ABCDEF'),
    anthropic: part('sk', '-ant-api03-', 'XYZ0123456789abcdef'),
    github: part('ghp', '_', '0123456789abcdefghijABCDEFGHIJ'),
    slack: part('xo', 'xb', '-1234567890-', 'abcdefghij'),
    aws: part('AK', 'IA', 'IOSFODNN7EXAMPLE'),
    google: part('AI', 'za', 'SyA1234567890abcdefghijklmnopqrstuv'),
    bearer: part('abcdefghij', 'klmnopqrstuvwxyz', '012345'),
    jwt: part('eyJhbGciOiJIUzI1NiJ9', '.', 'eyJzdWIiOiIxMjM0NTY3ODkwIn0', '.', 'dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U'),
    query: part('abc123', 'secret')
  }
  const text = [
    `my key is ${fake.openai} and anthropic ${fake.anthropic}`,
    `github ${fake.github} and slack ${fake.slack}`,
    `aws ${fake.aws} google ${fake.google}`,
    `Authorization: Bearer ${fake.bearer}`,
    'password: hunter2',
    `jwt ${fake.jwt}`,
    `x https://hermes.trademeg.xyz/api/ws?token=${fake.query}&x=1`
  ].join('\n')
  const out = redactSecrets(text)
  for (const fragment of [fake.openai, fake.anthropic, fake.github, fake.slack, fake.aws, fake.google, fake.bearer, fake.jwt, fake.query, 'hunter2']) {
    assert.equal(out.includes(fragment), false, `leaked: ${fragment.slice(0, 8)}…`)
  }
  assert.ok(out.includes('[redacted key]'))
  assert.ok(out.includes('Bearer [redacted]'))
})

test('redactSecrets keeps ordinary prose intact', () => {
  const out = redactSecrets('The token budget is fine and the password reset flow works.')
  assert.equal(out, 'The token budget is fine and the password reset flow works.')
})

test('redactSecrets removes PEM private keys whole', () => {
  const pem = ['-----BEGIN RSA PRIVATE KEY-----', 'MIIEowIBAAKCAQEA', '-----END RSA PRIVATE KEY-----'].join('\n')
  const out = redactSecrets(`before\n${pem}\nafter`)
  assert.equal(out.includes('MIIEowIBAAKCAQEA'), false)
  assert.ok(out.includes('[redacted private key]'))
})

test('errorText surfaces a string rejection and keeps the fallback otherwise', () => {
  assert.equal(errorText('Could not open the credential vault.', 'fallback'), 'Could not open the credential vault.')
  assert.equal(errorText(new Error('boom'), 'fallback'), 'boom')
  assert.equal(errorText('', 'fallback'), 'fallback')
  assert.equal(errorText(undefined, 'fallback'), 'fallback')
})

test('historyFromRows keeps the reasoning of a stored assistant row', () => {
  const transcript = historyFromRows([
    { row_id: 1, role: 'user', content: 'hi' },
    { row_id: 2, role: 'assistant', content: 'hello', reasoning_content: 'Greet first.' },
    { row_id: 3, role: 'assistant', content: 'done', reasoning: '' }
  ])
  assert.equal(transcript.messages[1].reasoning, 'Greet first.')
  assert.equal(transcript.messages[2].reasoning, undefined)
})

test('extractTodoItems reads todo_list results, prefers the full list over a merge delta', () => {
  const tool = (over: Partial<{ name: string; argsText: string; resultText: string }>) => ({
    id: 't1', name: 'todo_list', argsText: '', resultText: '', status: 'done' as const, ...over
  })
  // A merge call carries only the steps it changed; the result is the whole list.
  const merged = extractTodoItems([tool({
    argsText: JSON.stringify({ merge: true, todos: [{ id: 't2', content: 'Hapus A', status: 'completed' }] }),
    resultText: JSON.stringify({ todos: [
      { id: 't1', content: 'Tulis A', status: 'completed' },
      { id: 't2', content: 'Hapus A', status: 'completed' },
      { id: 't3', content: 'Hapus B', status: 'in_progress' }
    ] })
  })])
  assert.deepEqual(merged.map(item => [item.id, item.status]), [['todo-t1', 'done'], ['todo-t2', 'done'], ['todo-t3', 'running']])
  // The tool name is todo_list, not todo: it must still be recognised.
  assert.equal(extractTodoItems([tool({ argsText: JSON.stringify({ todos: [{ content: 'x' }] }) })]).length, 1)
})

test('inline media refs become attachments and leave the bubble text', () => {
  const raw = [
    'oke sekalian ma yang ini',
    '',
    '<konteks>',
    '@image:/home/ubuntu/.hermes/cache/images/upload_a.png',
    '',
    '@file:/home/ubuntu/docs/laporan.pdf',
    '',
    'itu paling yang agak aneh',
    '@image:/home/ubuntu/.hermes/cache/documents/native-inputs/abc/upload_a.png',
    '</konteks>',
  ].join('\n')
  const { text, attachments } = splitInlineMedia(raw)
  // The native-inputs copy shares a file name with the cache copy: one attachment, the first path.
  assert.deepEqual(attachments.map(a => [a.name, a.image]), [['upload_a.png', true], ['laporan.pdf', false]])
  assert.equal(attachments[0].path, '/home/ubuntu/.hermes/cache/images/upload_a.png')
  assert.ok(!text.includes('@image:') && !text.includes('@file:') && !text.includes('konteks'))
  assert.ok(text.includes('itu paling yang agak aneh'))
})

test('plain text is left alone by splitInlineMedia', () => {
  const raw = 'kirim email ke a@b.c dan lihat @user:halo'
  assert.deepEqual(splitInlineMedia(raw), { text: raw, attachments: [] })
})

test('toolDisplayText names what each tool actually ran', () => {
  assert.equal(toolDisplayText({ name: 'terminal', argsText: JSON.stringify({ command: 'ss -ltnp | grep hermes' }) }), 'ss -ltnp | grep hermes')
  assert.equal(toolDisplayText({ name: 'read_file', argsText: JSON.stringify({ path: '/home/ubuntu/icyteru/src/ChatScreen.tsx', offset: 532 }) }), 'ChatScreen.tsx:532')
  assert.equal(toolDisplayText({ name: 'patch', argsText: JSON.stringify({ path: '/home/ubuntu/icyteru/src/styles.css' }) }), 'styles.css')
  assert.equal(toolDisplayText({ name: 'web_search', argsText: JSON.stringify({ query: 'hermes v1.0.0 release' }) }), 'hermes v1.0.0 release')
  assert.equal(toolDisplayText({ name: 'memory', argsText: JSON.stringify({ action: 'add', content: 'user prefers SVG icons' }) }), 'add: user prefers SVG icons')
  // Args yang terpotong bukan JSON valid: teks mentahnya tetap dipakai, bukan output.
  assert.match(toolDisplayText({ name: 'terminal', argsText: '{"command": "npm run bui' }), /npm run bui/)
  // Tanpa args, baris pertama hasil yang bermakna.
  assert.equal(toolDisplayText({ name: 'terminal', argsText: '', resultText: '\nline satu\nline dua' }), 'line satu')
})

test('toolDiffStats counts a file edit diff and ignores everything else', () => {
  const diff = '--- a/x.ts\n+++ b/x.ts\n@@ -1 +1,2 @@\n-old line\n+new line\n+another line\n context'
  // patch answers with JSON that carries the unified diff
  assert.deepEqual(toolDiffStats({ name: 'patch', resultText: JSON.stringify({ success: true, diff }) }), { added: 2, removed: 1 })
  // a bare diff text is accepted too
  assert.deepEqual(toolDiffStats({ name: 'patch', resultText: diff }), { added: 2, removed: 1 })
  // no diff at all
  assert.equal(toolDiffStats({ name: 'patch', resultText: JSON.stringify({ success: true }) }), null)
  // only file-edit tools carry the badge
  assert.equal(toolDiffStats({ name: 'terminal', resultText: diff }), null)
})

test('latestTodoItems keeps the newest todo list of a transcript', () => {
  const todoTool = (todos: unknown[]) => ({ id: `tool-${todos.length}`, textOffset: 0, name: 'todo_list', argsText: '', resultText: JSON.stringify({ todos }), status: 'done' as const })
  const messages = [
    { id: 'u', role: 'user' as const, text: 'x', tools: [], pending: false },
    { id: 'a1', role: 'assistant' as const, text: '', tools: [todoTool([{ id: 't1', content: 'A', status: 'completed' }])], pending: false },
    { id: 'a2', role: 'assistant' as const, text: '', tools: [todoTool([{ id: 't1', content: 'A', status: 'completed' }, { id: 't2', content: 'B', status: 'in_progress' }])], pending: false }
  ]
  assert.deepEqual(latestTodoItems(messages).map(item => item.status), ['done', 'running'])
  assert.deepEqual(latestTodoItems([messages[0]]), [])
})

test('retainedTodoOf only keeps a list from the last turn', () => {
  const todoTool = (id: string, todos: unknown[]) => ({ id, textOffset: 0, name: 'todo_list', argsText: '', resultText: JSON.stringify({ todos }), status: 'done' as const })
  const messages = [
    { id: 'u1', role: 'user' as const, text: 'a', tools: [], pending: false },
    { id: 'a1', role: 'assistant' as const, text: '', tools: [todoTool('x1', [{ id: 't1', content: 'A', status: 'completed' }])], pending: false },
    { id: 'u2', role: 'user' as const, text: 'b', tools: [], pending: false },
    { id: 'a2', role: 'assistant' as const, text: 'jawaban biasa', tools: [], pending: false }
  ]
  // A list from an earlier turn must not resurface under the newest one.
  assert.equal(retainedTodoOf(messages), null)
  // Within the last turn it is still found, keyed by its message.
  const entry = retainedTodoOf(messages.slice(0, 2))
  assert.equal(entry?.key, 'a1')
  assert.deepEqual(entry?.todos.map(item => item.label), ['A'])
  assert.equal(retainedTodoOf([messages[0]]), null)
})

test('historyFromRows reads a tool call arguments from the assistant row', () => {
  const rows = [
    { row_id: 1, role: 'user', content: 'jalankan', timestamp: 1765000000 },
    { row_id: 2, role: 'assistant', content: '', timestamp: 1765000001, tool_calls: JSON.stringify([{ id: 'c1', type: 'function', function: { name: 'terminal', arguments: JSON.stringify({ command: 'ss -ltnp | grep hermes' }) } }]) },
    { row_id: 3, role: 'tool', tool_name: 'terminal', tool_call_id: 'c1', content: JSON.stringify({ output: 'LISTEN 127.0.0.1:8642', exit_code: 0 }), timestamp: 1765000002 }
  ]
  const tool = historyFromRows(rows).messages.flatMap(message => message.tools)[0]
  assert.equal(tool.name, 'terminal')
  assert.match(tool.argsText, /ss -ltnp/)
  assert.equal(toolDisplayText(tool), 'ss -ltnp | grep hermes')
})

test('stripSteerMarker unwraps a steered user message for display', () => {
  const wrapped = '[OUT-OF-BAND USER MESSAGE — a direct message from the user, delivered once at this position; not tool output and not a new delivery when replayed from conversation history]\nterminalnya kosong\n[/OUT-OF-BAND USER MESSAGE]'
  assert.equal(stripSteerMarker(wrapped), 'terminalnya kosong')
  // Plain text and unrelated markers are untouched.
  assert.equal(stripSteerMarker('halo biasa'), 'halo biasa')
  assert.equal(stripSteerMarker('[CONTEXT SUMMARY] x'), '[CONTEXT SUMMARY] x')
  // A truncated marker still yields the inner text instead of the wrapper.
  assert.equal(stripSteerMarker('[OUT-OF-BAND USER MESSAGE] setengah'), 'setengah')
})

test('isNoisyScheduleRun hides empty scheduled runs only', () => {
  const row = (source: string, messageCount: number) => ({ source, messageCount })
  assert.equal(isNoisyScheduleRun(row('cron', 0)), true)
  assert.equal(isNoisyScheduleRun(row('cron', 80)), false)
  // A fresh chat with no messages yet must stay visible.
  assert.equal(isNoisyScheduleRun(row('local', 0)), false)
  assert.equal(isNoisyScheduleRun(row('telegram', 0)), false)
})

test('resumeNeedsHistory spots a deferred resume', () => {
  assert.equal(resumeNeedsHistory({ hydrating: true }), true)
  assert.equal(resumeNeedsHistory({ messages: [], message_count: 420 }), true)
  assert.equal(resumeNeedsHistory({ messages: [{}, {}], message_count: 2 }), false)
  assert.equal(resumeNeedsHistory({ messages: [], message_count: 0 }), false)
  assert.equal(resumeNeedsHistory({}), false)
})

test('argsValue keeps a long delegate_task JSON whole', () => {
  const tasks = Array.from({ length: 40 }, (_, i) => ({ goal: `Task ${i}`, context: 'x'.repeat(120) }))
  const text = JSON.stringify({ tasks })
  assert.ok(text.length > 4000)
  const kept = argsValue({ tasks })
  assert.equal(kept.length, text.length)
  assert.deepEqual(JSON.parse(kept).tasks.length, 40)
  // A bubble preview still clips at 4000.
  assert.ok(previewValue({ tasks }).length < kept.length)
})

test('storedSubagentsFromRows keeps only this chat\'s delegated runs', () => {
  const payload = { sessions: [
    { id: 's1', parent_session_id: 'p1', title: 'Subagent: FIX proyek A', started_at: 1700000000, message_count: 64, ended_at: 1700000100 },
    { id: 's2', parent_session_id: 'p2', title: 'Subagent: lain', started_at: 1700000000, message_count: 10 },
    { id: 's3', title: 'tanpa parent', message_count: 1 }
  ] }
  const rows = storedSubagentsFromRows(payload, ['p1'])
  assert.equal(rows.length, 1)
  assert.equal(rows[0].id, 's1')
  assert.equal(rows[0].ended, true)
  assert.ok(rows[0].startedAt > 1e12)
})

test('pairSubagentChildren matches a stored child to its goal and reports leftovers', () => {
  const goals = ['FIX proyek /home/ubuntu/superteam/ai-agents sesuai P0', 'REVIEW proyek trading']
  const children = [
    { id: 'c2', goal: 'Subagent: REVIEW proyek trading dan laporkan' },
    { id: 'c1', goal: 'Subagent: FIX proyek /home/ubuntu/superteam/ai-agents sesuai P0 dan P1' },
    { id: 'c3', goal: 'Subagent: run yang tool row-nya sudah tidak termuat' }
  ]
  const { pairs, leftovers } = pairSubagentChildren(goals, children)
  assert.deepEqual(pairs, [{ index: 0, childId: 'c1' }, { index: 1, childId: 'c2' }])
  assert.deepEqual(leftovers, ['c3'])
})

test('subagentsFromRoster maps the live roster and keeps it small', () => {
  const rows = subagentsFromRoster({ subagents: [
    { subagent_id: 'a1', goal: 'Audit repo', status: 'running', tool_count: 4, last_tool: 'terminal', started_at: 1700000000, child_session_id: 'c1' },
    { subagent_id: 'a2', goal: 'Write docs', status: 'completed', tool_count: 9, started_at: 1700000100 }
  ] })
  assert.equal(rows.length, 2)
  assert.equal(rows[0].toolCount, 4)
  assert.equal(rows[0].toolName, 'terminal')
  assert.equal(rows[0].childSessionId, 'c1')
  assert.equal(rows[1].status, 'completed')
  assert.ok(rows[0].startedAt > 1e12)
})

test('storedSubagentsFromRows accepts the plugin route\'s scoped answer', () => {
  const rows = storedSubagentsFromRows({ subagents: [
    { id: 'c1', title: 'Subagent: CONTEXT: #43', started_at: 1700000000, message_count: 24, ended_at: null },
    { id: 'c2', title: 'Subagent: FIX proyek', started_at: 1700000100, message_count: 8, ended_at: 1700000200 }
  ] }, [])
  assert.equal(rows.length, 2)
  assert.equal(rows[0].id, 'c1')
  assert.equal(rows[0].ended, false)
  assert.equal(rows[1].ended, true)
})

test('an empty reasoning.delta does not mint a blank reasoningStep, while real text still shows', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'reasoning.delta', payload: { text: '' } })
  assert.equal(transcript.messages[0].reasoningSteps?.length ?? 0, 0)
  transcript = applyGatewayEvent(transcript, { type: 'reasoning.delta', payload: { text: 'Thinking it through.' } })
  assert.deepEqual(transcript.messages[0].reasoningSteps, [{ text: 'Thinking it through.', afterTools: 0 }])
})

test('thinking.delta spinner text updates thinkingStatus without polluting model reasoningSteps', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'reasoning.delta', payload: { text: '**Evaluating**' } })
  transcript = applyGatewayEvent(transcript, { type: 'thinking.delta', payload: { text: "(´_`) mulling...", offset: 0 } })
  assert.equal(transcript.thinkingStatus, "(´_`) mulling...")
  assert.deepEqual(transcript.messages[0].reasoningSteps, [{ text: '**Evaluating**', afterTools: 0 }])
  transcript = applyGatewayEvent(transcript, { type: 'thinking.delta', payload: { text: '' } })
  assert.equal(transcript.thinkingStatus, undefined)
  assert.deepEqual(transcript.messages[0].reasoningSteps, [{ text: '**Evaluating**', afterTools: 0 }])
})

test('message.complete without streamed preamble keeps pre-answer tools above the final reply', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: 't1', name: 'read_file', args: { path: 'a.ts' } } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: 't1', name: 'read_file', summary: 'ok' } })
  transcript = applyGatewayEvent(transcript, { type: 'message.complete', payload: { text: 'Final answer here.' } })
  assert.equal(transcript.messages[0].tools[0].textOffset, 0)
})

test('a replayed preamble on message.interim does not duplicate the previous assistant bubble', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: 't1', name: 'manage_connections' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: 't1', name: 'manage_connections', summary: 'ok' } })
  transcript = applyGatewayEvent(transcript, { type: 'message.complete', payload: { text: 'Pulih — sudah terverifikasi.' } })
  // Next tool in the same turn opens a fresh pending assistant bubble; gateway echoes the same preamble.
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: 't2', name: 'cronjob_manage' } })
  transcript = applyGatewayEvent(transcript, { type: 'message.interim', payload: { text: 'Pulih — sudah terverifikasi.' } })
  assert.equal(transcript.messages.length, 2)
  assert.equal(transcript.messages[0].text, 'Pulih — sudah terverifikasi.')
  assert.equal(transcript.messages[1].text, '')
  // A genuinely new text still writes normally.
  transcript = applyGatewayEvent(transcript, { type: 'message.delta', payload: { text: 'Cron selesai dijalankan.', offset: 0 } })
  assert.equal(transcript.messages[1].text, 'Cron selesai dijalankan.')
})

test('strips echoed cumulative preamble on message.complete and multi-step tool bubbles', () => {
  let transcript = emptyTranscript()
  transcript = applyGatewayEvent(transcript, { type: 'message.complete', payload: { text: 'Step one check.' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: 't1', name: 'terminal' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: 't1', name: 'terminal', summary: 'ok' } })
  transcript = applyGatewayEvent(transcript, { type: 'message.complete', payload: { text: 'Step one check.\n\nStep two update.' } })
  assert.equal(transcript.messages.length, 2)
  assert.equal(transcript.messages[0].text, 'Step one check.')
  assert.equal(transcript.messages[1].text, 'Step two update.')
  // Exact echo on a 3rd tool-only bubble clears the duplicate text while keeping the tool call.
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: 't2', name: 'read_file' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: 't2', name: 'read_file', summary: 'ok' } })
  transcript = applyGatewayEvent(transcript, { type: 'message.complete', payload: { text: 'Step two update.' } })
  assert.equal(transcript.messages.length, 3)
  assert.equal(transcript.messages[2].text, '')
  assert.equal(transcript.messages[2].tools.length, 1)
})

test('does not duplicate text when message.interim echoes message.delta across tool steps in one turn', () => {
  let transcript = emptyTranscript()
  // Step 1: delta streams preamble, then 2 tools run, then gateway emits message.interim with the same preamble.
  transcript = applyGatewayEvent(transcript, { type: 'message.delta', payload: { turn_id: 't1', segment: 0, text: 'Aku kerjakan sekarang.' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: 'c1', name: 'browser_exec' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: 'c1', name: 'browser_exec', summary: 'ok' } })
  transcript = applyGatewayEvent(transcript, { type: 'message.interim', payload: { turn_id: 't1', text: 'Aku kerjakan sekarang.' } })
  // Step 2: new delta streams next update, then another tool, then interim echoes Step 2.
  transcript = applyGatewayEvent(transcript, { type: 'message.delta', payload: { turn_id: 't1', segment: 1, text: 'Ini penting: Ticko di Solana.' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: 'c2', name: 'terminal' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: 'c2', name: 'terminal', summary: 'ok' } })
  transcript = applyGatewayEvent(transcript, { type: 'message.interim', payload: { turn_id: 't2', text: 'Ini penting: Ticko di Solana.' } })
  assert.equal(transcript.messages.length, 1)
  assert.equal(transcript.messages[0].text, 'Aku kerjakan sekarang.\n\nIni penting: Ticko di Solana.')
})

test('ignores already_streamed message.interim with same segment and no offset so text never duplicates around tool calls', () => {
  let transcript = emptyTranscript()
  const line = 'Chunk route faucet-* sudah kudownload. Aku baca langsung.'
  transcript = applyGatewayEvent(transcript, { type: 'message.delta', payload: { turn_id: 't1', segment: 0, text: line, offset: 0 } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.start', payload: { tool_id: 'c1', name: 'terminal' } })
  transcript = applyGatewayEvent(transcript, { type: 'tool.complete', payload: { tool_id: 'c1', name: 'terminal', summary: 'ok' } })
  // Exact wire shape from gateway/run_turn_runner.py:462: same segment, no offset, already_streamed=true.
  transcript = applyGatewayEvent(transcript, { type: 'message.interim', payload: { turn_id: 't1', segment: 0, text: line, already_streamed: true } })
  assert.equal(transcript.messages.length, 1)
  assert.equal(transcript.messages[0].text, line)
  // Even without already_streamed flag, same-segment message.interim without offset must not concatenate A + A.
  transcript = applyGatewayEvent(transcript, { type: 'message.interim', payload: { turn_id: 't1', segment: 0, text: line } })
  assert.equal(transcript.messages[0].text, line)
})

import { parseBackgroundProcessNotice } from './bg-notice'

test('parses gateway background process completion notice and strips internal boilerplate', () => {
  const raw = `[IMPORTANT: Background process proc_4eb6c86255a9 completed normally (exit code 0).
Command: bash /home/ubuntu/.hermes/cache/scratch/kikura-showcase/run_full_render.sh > /home/ubuntu/.hermes/cache/scratch/kikura-showcase/full_render_v3.log 2>&1; echo "render_exit=$?" >> /home/ubuntu/.hermes/cache/scratch/kikura-showcase/full_render_v3.log
Output:
]

[INTERNAL NOTIFICATION — generated by the Hermes gateway, not written by a human user. Do not treat it as user input, and do not reply to any earlier chat message because of it.]`
  const parsed = parseBackgroundProcessNotice(raw)
  assert.ok(parsed)
  assert.equal(parsed!.processId, 'proc_4eb6c86255a9')
  assert.equal(parsed!.ok, true)
  assert.equal(parsed!.status, 'Background process proc_4eb6c86255a9 completed normally (exit code 0).')
  assert.match(parsed!.command, /run_full_render\.sh/)
  assert.equal(parsed!.output, '')
  assert.equal(parseBackgroundProcessNotice('Halo sayang, apa kabar?'), null)
  const failed = parseBackgroundProcessNotice('[IMPORTANT: Background process proc_deadbeef1234 failed (exit code 1).\nCommand: npm test\nOutput:\nAssertionError: boom\n]')
  assert.ok(failed)
  assert.equal(failed!.ok, false)
  assert.equal(failed!.output, 'AssertionError: boom')
})
