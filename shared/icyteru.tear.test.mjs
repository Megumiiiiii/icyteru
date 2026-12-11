import assert from 'node:assert/strict'
import { gen, property } from '@anomaly/tear/pbt'
import { propTest } from '@anomaly/tear/pbt/node'
import {
  applyGatewayEvent,
  cloneTranscript,
  historyFromRows,
  orderedParts,
  redactSecrets,
  splitInlineMedia,
} from '../dist/shared/protocol.js'
import { HermesClient } from '../dist/shared/hermes.js'

// ── 1. Stateful WS Event Sequence Property Test on applyGatewayEvent ─────────
const wsEventGen = gen.oneOf(
  gen.record({
    type: gen.constant('message.delta'),
    payload: gen.record({
      text: gen.string({ maxLength: 24 }),
      segment: gen.int({ min: 0, max: 2 }),
    }),
  }),
  gen.record({
    type: gen.constant('message.interim'),
    payload: gen.record({
      text: gen.string({ maxLength: 24 }),
    }),
  }),
  gen.record({
    type: gen.constantFrom('reasoning.delta', 'thinking.delta', 'reasoning.complete'),
    payload: gen.record({
      text: gen.string({ maxLength: 24 }),
    }),
  }),
  gen.record({
    type: gen.constant('tool.generating'),
    payload: gen.record({
      name: gen.constantFrom('terminal', 'read_file', 'patch', 'todo'),
    }),
  }),
  gen.record({
    type: gen.constant('tool.start'),
    payload: gen.record({
      id: gen.constantFrom('t1', 't2', 't3', 't4'),
      name: gen.constantFrom('terminal', 'read_file', 'patch', 'todo'),
      args: gen.constantFrom('{"command":"ls"}', '{"todos":[{"id":"1","content":"step","status":"in_progress"}]}', ''),
    }),
  }),
  gen.record({
    type: gen.constant('tool.complete'),
    payload: gen.record({
      id: gen.constantFrom('t1', 't2', 't3', 't4'),
      name: gen.constantFrom('terminal', 'read_file', 'patch', 'todo'),
      result: gen.string({ maxLength: 20 }),
    }),
  }),
  gen.record({
    type: gen.constant('message.complete'),
    payload: gen.record({
      text: gen.string({ maxLength: 32 }),
    }),
  }),
  gen.record({
    type: gen.constant('error'),
    payload: gen.record({
      message: gen.constantFrom('timeout', 'rate_limit', ''),
    }),
  }),
)

propTest(
  'applyGatewayEvent preserves orderedParts, tool integrity, and terminal invariants across any WS sequence',
  { maxRuns: 300 },
  property(gen.array(wsEventGen, { minLength: 1, maxLength: 25 }), (events, cx) => {
    let transcript = {
      messages: [{ id: 'u1', role: 'user', text: 'hello', tools: [], pending: false }],
      streaming: true,
    }

    for (const ev of events) {
      const before = cloneTranscript(transcript)
      transcript = applyGatewayEvent(transcript, ev)

      assert.equal(transcript.messages[0]?.role, 'user')
      assert.equal(transcript.messages[0]?.text, 'hello')

      for (const msg of transcript.messages) {
        const parts = orderedParts(msg)
        const joinedText = parts.map(p => p.text).join('')
        const joinedTools = parts.flatMap(p => p.tools)
        assert.equal(joinedText, msg.text, 'orderedParts must preserve exact message.text')
        assert.equal(joinedTools.length, msg.tools.length, 'orderedParts must preserve every tool call')
      }

      if (ev.type === 'message.complete') {
        cx.collect('completed')
        assert.equal(transcript.streaming, false, 'streaming must be false after message.complete')
        const last = transcript.messages[transcript.messages.length - 1]
        assert.equal(last.pending, false, 'last assistant must not be pending after message.complete')
        for (const t of last.tools) {
          assert.equal(t.status, 'done', `tool ${t.id} still running after message.complete`)
        }
      }

      assert.equal(before.messages[0]?.text, 'hello')
    }
  }),
)

// ── 2. Stateful Interleaving: Live Streaming WS + REST refreshTranscriptFromRows ─
const simActionGen = gen.oneOf(
  gen.record({ op: gen.constant('ws_preamble'), text: gen.constantFrom('Checking status...', 'Running build...', 'Step 1 done.') }),
  gen.record({ op: gen.constant('ws_tool_start'), id: gen.constantFrom('t1', 't2', 't3'), name: gen.constantFrom('terminal', 'patch') }),
  gen.record({ op: gen.constant('ws_tool_done'), id: gen.constantFrom('t1', 't2', 't3') }),
  gen.record({ op: gen.constant('ws_reasoning'), text: gen.constantFrom('Thinking about step 1', 'Checking logs') }),
  gen.record({ op: gen.constant('rest_refresh'), dbStepCount: gen.int({ min: 1, max: 3 }) }),
)

propTest(
  'HermesClient refreshTranscriptFromRows never duplicates preamble text or drops user history during live streaming',
  { maxRuns: 250 },
  property(gen.array(simActionGen, { minLength: 2, maxLength: 16 }), async (actions) => {
    const c = new HermesClient(() => {})
    c.live = { live: 's1', stored: 's1' }
    c.transcript = {
      messages: [
        { id: 'u0', role: 'user', text: 'older msg', tools: [], pending: false },
        { id: 'a0', role: 'assistant', text: 'older reply', tools: [], pending: false },
        { id: 'u1', role: 'user', text: 'current prompt', tools: [], pending: false },
      ],
      streaming: true,
    }

    const dbAssistantRows = []
    let rowId = 10
    let ts = 1000
    let preambleSeq = 0

    for (const act of actions) {
      if (act.op === 'ws_preamble') {
        preambleSeq += 1
        const text = `${act.text} (#${preambleSeq})`
        c.transcript = applyGatewayEvent(c.transcript, {
          type: 'message.delta',
          payload: { text, segment: 0 },
        })
        dbAssistantRows.push({ row_id: rowId++, role: 'assistant', content: text, timestamp: ts += 10 })
      } else if (act.op === 'ws_tool_start') {
        c.transcript = applyGatewayEvent(c.transcript, {
          type: 'tool.start',
          payload: { id: act.id, name: act.name, args: '{}' },
        })
      } else if (act.op === 'ws_tool_done') {
        c.transcript = applyGatewayEvent(c.transcript, {
          type: 'tool.complete',
          payload: { id: act.id, name: 'terminal', result: 'ok' },
        })
        dbAssistantRows.push({
          row_id: rowId++,
          role: 'assistant',
          content: '',
          tool_calls: [{ id: act.id, function: { name: 'terminal', arguments: '{}' } }],
          timestamp: ts += 10,
        })
        dbAssistantRows.push({
          row_id: rowId++,
          role: 'tool',
          tool_call_id: act.id,
          name: 'terminal',
          content: 'ok',
          timestamp: ts += 10,
        })
      } else if (act.op === 'ws_reasoning') {
        c.transcript = applyGatewayEvent(c.transcript, {
          type: 'reasoning.delta',
          payload: { text: act.text },
        })
      } else if (act.op === 'rest_refresh') {
        const rows = [
          { row_id: 3, role: 'user', content: 'current prompt', timestamp: 300 },
          ...dbAssistantRows.slice(0, act.dbStepCount * 2),
        ]
        const newestFirst = [...rows].reverse()
        c.getJson = async () => newestFirst
        await c.refreshTranscriptFromRows()
      }

      assert.equal(c.transcript.messages[0]?.text, 'older msg', 'older user message lost')
      assert.equal(c.transcript.messages[1]?.text, 'older reply', 'older assistant message lost')
      assert.equal(c.transcript.messages[2]?.text, 'current prompt', 'current user prompt lost')

      const tailTexts = c.transcript.messages
        .slice(3)
        .filter(m => m.role === 'assistant' && m.text.trim().length > 0)
        .map(m => m.text.trim())
      const uniqueTexts = new Set(tailTexts)
      assert.equal(
        tailTexts.length,
        uniqueTexts.size,
        `Duplicate assistant text detected in live turn: ${JSON.stringify(tailTexts)}`,
      )
    }
  }),
)

// ── 3. Secret Redaction & Inline Media Property Tests ────────────────────────
propTest(
  'redactSecrets never leaves raw sk- tokens in output',
  { maxRuns: 200 },
  property(
    gen.string({ maxLength: 30 }),
    gen.string({ minLength: 24, maxLength: 40, charset: 'alphanumeric' }),
    gen.string({ maxLength: 30 }),
    (prefix, secretBody, suffix) => {
      const token = `sk-${secretBody}`
      const out = redactSecrets(`${prefix} ${token} ${suffix}`)
      assert.equal(out.includes(token), false, `Secret token leaked: ${token}`)
    },
  ),
)

propTest(
  'splitInlineMedia never crashes on arbitrary strings and always returns valid structure',
  { maxRuns: 200 },
  property(gen.string({ maxLength: 120 }), (input) => {
    const res = splitInlineMedia(input)
    assert.equal(typeof res.text, 'string')
    assert.equal(Array.isArray(res.attachments), true)
  }),
)

propTest(
  'historyFromRows never loses user messages regardless of tool interleaving',
  { maxRuns: 150 },
  property(
    gen.array(gen.string({ minLength: 1, maxLength: 20 }), { minLength: 1, maxLength: 6 }),
    (prompts) => {
      const rows = []
      let id = 1
      for (const p of prompts) {
        rows.push({ row_id: id++, role: 'user', content: p, timestamp: id * 1000 })
        rows.push({
          row_id: id++,
          role: 'assistant',
          content: '',
          tool_calls: [{ id: `tc-${id}`, function: { name: 'terminal', arguments: '{"command":"echo hi"}' } }],
          timestamp: id * 1000,
        })
        rows.push({ row_id: id++, role: 'tool', tool_call_id: `tc-${id - 1}`, name: 'terminal', content: 'hi', timestamp: id * 1000 })
        rows.push({ row_id: id++, role: 'assistant', content: `reply:${p}`, timestamp: id * 1000 })
      }
      const tr = historyFromRows(rows)
      const userTexts = tr.messages.filter(m => m.role === 'user').map(m => m.text)
      assert.deepEqual(userTexts, prompts.map(p => p.trim()))
    },
  ),
)
