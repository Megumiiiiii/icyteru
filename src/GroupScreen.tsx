import { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react'
import type { Snapshot } from '../shared/snapshot'
import { Avatar } from './Avatar'
import './groups.css'

const MESSAGE_KINDS = new Set(['message', 'message.user', 'message.member'])
const NOTICE_KINDS: Record<string, string> = {
  'room.members_changed': 'Members changed',
  'room.assignment': 'A task was assigned in this group',
  'room.routed': 'Message routed',
  'room.continued': 'Discussion continued',
  'room.stop_requested': 'Stop requested'
}

function timeLabel(ms: number): string {
  if (!ms) return ''
  try {
    return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  } catch {
    return ''
  }
}

export function GroupScreen({ snapshot, onBack }: { snapshot: Snapshot; onBack: () => void }) {
  const group = snapshot.activeGroup
  const [draft, setDraft] = useState('')
  const [error, setError] = useState('')
  const [confirmDisband, setConfirmDisband] = useState(false)
  const scrollRef = useRef<HTMLDivElement | null>(null)
  const members = group?.members || []

  const profileMap = useMemo(() => {
    const map = new Map<string, { avatar: string; label: string }>()
    for (const profile of snapshot.profiles) map.set(profile.name, { avatar: profile.avatar, label: profile.label })
    return map
  }, [snapshot.profiles])

  useEffect(() => {
    setDraft('')
    setError('')
    setConfirmDisband(false)
  }, [group?.id])

  useEffect(() => {
    const node = scrollRef.current
    if (node) node.scrollTop = node.scrollHeight
  }, [group?.events.length, group?.id])

  if (!group) return null

  const busy = Boolean(snapshot.groupSending)
  const working = group.working || group.running

  function memberMeta(member: { profile: string; label: string; handle: string }) {
    const known = profileMap.get(member.profile)
    return {
      label: known?.label || member.label || member.profile || member.handle,
      avatar: known?.avatar || ''
    }
  }

  function initialFor(text: string): string {
    return (text.trim().slice(0, 1) || 'H').toUpperCase()
  }

  async function send() {
    const text = draft.trim()
    if (!text || !group || busy) return
    if (!window.icyteru.sendGroupMessage) {
      setError('Group messages need a newer Hermes gateway.')
      return
    }
    setError('')
    try {
      await window.icyteru.sendGroupMessage(text)
      setDraft('')
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Message did not send.')
    }
  }

  async function disband() {
    if (!group) return
    if (!confirmDisband) {
      setConfirmDisband(true)
      window.setTimeout(() => setConfirmDisband(false), 3500)
      return
    }
    if (!window.icyteru.disbandGroup) return
    setError('')
    try {
      await window.icyteru.disbandGroup(group.id)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not disband this group.')
    }
  }

  function onComposerKey(event: ReactKeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      void send()
    }
  }

  const avatarStack = members.slice(0, 4).map(member => {
    const meta = memberMeta(member)
    return (
      <span className="group-head-avatar" key={member.memberId} title={meta.label}>
        <Avatar label={meta.label} initial={initialFor(meta.label)} src={meta.avatar} size={22} />
      </span>
    )
  })

  return (
    <section className="group-screen" aria-label={group.name}>
      <header className="group-bar">
        <button type="button" className="group-back" onClick={onBack}>
          <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M15 18l-6-6 6-6" />
          </svg>
          <span>Back</span>
        </button>
        <div className="group-title">
          <h1>{group.name}</h1>
          <p className="group-sub">
            {members.length} agents
            {working ? <span className="group-working"> · Working…</span> : null}
          </p>
        </div>
        <div className="group-bar-right">
          <div className="group-head-avatars" aria-label="Members">{avatarStack}</div>
          <button
            type="button"
            className={confirmDisband ? 'group-disband confirm' : 'group-disband'}
            title="Disband group"
            onClick={() => void disband()}
          >
            {confirmDisband ? 'Confirm disband' : 'Disband'}
          </button>
        </div>
      </header>

      <div className="group-scroll" ref={scrollRef} aria-busy={group.loading}>
        <div className="group-thread">
          {group.loading && group.events.length === 0 && <p className="group-empty">Loading group…</p>}
          {!group.loading && group.events.length === 0 && (
            <p className="group-empty">No messages yet. Say something to start the conversation.</p>
          )}
          {group.events.map(event => {
            if (MESSAGE_KINDS.has(event.kind)) {
              const text = event.text.trim()
              if (!text) return null
              const mine = event.kind === 'message.user' || event.actorKind === 'user'
              const known = profileMap.get(event.actorId)
              const name = mine ? 'You' : (known?.label || event.actorName || event.actorId || 'Hermes')
              const avatar = mine ? '' : (known?.avatar || '')
              return (
                <article className={mine ? 'group-msg user' : 'group-msg member'} key={event.id}>
                  {!mine && (
                    <span className="group-msg-avatar">
                      <Avatar label={name} initial={initialFor(name)} src={avatar} size={26} />
                    </span>
                  )}
                  <div className="group-msg-body">
                    <div className="group-msg-meta">
                      <strong>{name}</strong>
                      <time>{timeLabel(event.createdAt)}</time>
                    </div>
                    <div className="group-msg-text">{text}</div>
                  </div>
                </article>
              )
            }
            const notice = NOTICE_KINDS[event.kind]
            if (!notice && !event.text.trim()) return null
            return (
              <p className="group-notice" key={event.id}>
                {event.text.trim() || notice}
              </p>
            )
          })}
          {working && <p className="group-typing" role="status">Agents are replying…</p>}
        </div>
      </div>

      {(error || group.error) && <p className="group-error" role="alert">{error || group.error}</p>}

      <footer className="group-composer">
        <textarea
          value={draft}
          onChange={event => setDraft(event.target.value)}
          onKeyDown={onComposerKey}
          placeholder={`Message ${group.name}`}
          aria-label="Group message"
          rows={1}
          disabled={busy}
        />
        <button type="button" className="solid" onClick={() => void send()} disabled={busy || !draft.trim()}>
          {busy ? 'Sending…' : 'Send'}
        </button>
      </footer>
    </section>
  )
}
