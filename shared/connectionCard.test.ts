import assert from 'node:assert/strict'
import test from 'node:test'
import { connectionCardFromEvent, targetNeedsUser } from './connectionCard'

const request = {
  op_id: 'op-1',
  seq: 1,
  deadline_at: 1_700_000_300,
  tool_call_id: 'call-9',
  targets: [
    {
      name: 'gmail',
      kind: 'connector',
      action: 'connect',
      state: 'pending',
      detail: 'Belum tersambung',
      connect_url: 'https://example.test/oauth',
      required_env: []
    },
    {
      name: 'linear-mcp',
      kind: 'mcp',
      action: 'install',
      state: 'pending',
      required_env: [{ name: 'LINEAR_KEY', required: true, secret: true, default: '' }]
    }
  ]
}

test('a request frame opens the card with every row and its link', () => {
  const card = connectionCardFromEvent(null, 'connection.request', request)
  assert.ok(card)
  assert.equal(card?.opId, 'op-1')
  assert.equal(card?.toolCallId, 'call-9')
  assert.equal(card?.targets.length, 2)
  assert.equal(card?.targets[0].connectUrl, 'https://example.test/oauth')
  assert.deepEqual(card?.targets[1].requiredEnv?.map(field => field.name), ['LINEAR_KEY'])
  assert.equal(card?.targets[1].requiredEnv?.[0].secret, true)
  assert.equal(targetNeedsUser(card!.targets[0]), true)
})

test('a newer update frame moves a row, a stale one changes nothing', () => {
  const card = connectionCardFromEvent(null, 'connection.request', request)!
  const moved = connectionCardFromEvent(card, 'connection.update', {
    op_id: 'op-1',
    seq: 2,
    targets: [{ name: 'gmail', kind: 'connector', action: 'connect', state: 'connected' }]
  })!
  assert.equal(moved.targets[0].state, 'connected')
  assert.equal(targetNeedsUser(moved.targets[0]), false)

  const stale = connectionCardFromEvent(moved, 'connection.update', {
    op_id: 'op-1',
    seq: 2,
    targets: [{ name: 'gmail', state: 'pending' }]
  })
  assert.equal(stale, moved)
})

test('an unrelated event leaves the card alone', () => {
  const card = connectionCardFromEvent(null, 'connection.request', request)!
  assert.equal(connectionCardFromEvent(card, 'message.complete', { anything: true }), card)
  assert.equal(connectionCardFromEvent(card, 'connection.update', { seq: 9 }), card)
})

test('a settlement frame marks the card closed instead of rewriting a row', () => {
  const card = connectionCardFromEvent(null, 'connection.request', request)!
  const settled = connectionCardFromEvent(card, 'connection.update', {
    op_id: 'op-1',
    seq: 7,
    settled: true,
    settled_by: 'continue',
    targets: [{ name: 'gmail', kind: 'connector', action: 'connect', state: 'connected' }]
  })!
  assert.equal(settled.settled, true)
  assert.equal(settled.settledBy, 'continue')
  assert.equal(settled.targets[0].state, 'connected')
})
