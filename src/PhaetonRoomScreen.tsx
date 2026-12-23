import { useCallback, useEffect, useRef, useState, type FormEvent, type KeyboardEvent as ReactKeyboardEvent } from 'react'
import { Markdown } from './Markdown'
import './groups.css'

export interface PhaetonRoomMessage {
  id: number
  from: string
  text: string
  replyTo?: number
  createdAt: string
}

interface PhaetonRoomSnapshot {
  id?: string
  name?: string
  hermesProfiles?: string[]
  messages: PhaetonRoomMessage[]
  online: string[]
}

interface PhaetonRoomSummary {
  id: string
  name: string
  hermesProfiles: string[]
  online: string[]
  messageCount: number
}

interface PhaetonHermesProfile {
  name: string
  agentName: string
}

const STORAGE_KEY = 'icyteru.phaeton-room.v1'

export interface PhaetonRoomConfig {
  url: string
  displayName: string
  sessionToken?: string
}

export function getPhaetonRoomConfig(): PhaetonRoomConfig {
  if (typeof localStorage === 'undefined') {
    return { url: '', displayName: 'Owner' }
  }
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return { url: '', displayName: 'Owner' }
    const parsed = JSON.parse(raw) as Partial<PhaetonRoomConfig>
    const url = typeof parsed.url === 'string'
      ? parsed.url.trim().replace(/\/+$/, '')
      : ''
    const displayName = typeof parsed.displayName === 'string' && parsed.displayName.trim()
      ? parsed.displayName.trim()
      : 'Owner'
    const sessionToken = typeof parsed.sessionToken === 'string' ? parsed.sessionToken : undefined
    return { url, displayName, ...(sessionToken ? { sessionToken } : {}) }
  } catch {
    return { url: '', displayName: 'Owner' }
  }
}

export function savePhaetonRoomConfig(next: PhaetonRoomConfig): PhaetonRoomConfig {
  const clean: PhaetonRoomConfig = {
    url: (next.url || '').trim().replace(/\/+$/, ''),
    displayName: (next.displayName || 'Owner').trim() || 'Owner',
    ...(next.sessionToken ? { sessionToken: next.sessionToken } : {}),
  }
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(clean))
  } catch {
    // ignore storage errors
  }
  return clean
}

function formatTime(iso: string): string {
  if (!iso) return ''
  try {
    return new Date(iso).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
  } catch {
    return ''
  }
}

function senderAccent(from: string): string {
  const k = from.trim().toLowerCase()
  if (k.includes('owner') || k.includes('megum')) return 'owner'
  if (k.includes('gemini')) return 'gemini'
  if (k.includes('muse')) return 'muse'
  if (k.includes('hermes') || k.includes('ineffa')) return 'hermes'
  if (k.includes('rin') || k.includes('antigravity')) return 'antigravity'
  return 'agent'
}

export function PhaetonRoomScreen({
  onBack,
  onOnlineCount,
}: {
  onBack: () => void
  onOnlineCount?: (count: number) => void
}) {
  const [config, setConfig] = useState<PhaetonRoomConfig>(getPhaetonRoomConfig)
  const [editingCfg, setEditingCfg] = useState(false)
  const [urlDraft, setUrlDraft] = useState(config.url)
  const [nameDraft, setNameDraft] = useState(config.displayName)
  const [messages, setMessages] = useState<PhaetonRoomMessage[]>([])
  const [online, setOnline] = useState<string[]>([])
  const [rooms, setRooms] = useState<PhaetonRoomSummary[]>([])
  const [activeRoomId, setActiveRoomId] = useState('general')
  const [hermesProfiles, setHermesProfiles] = useState<PhaetonHermesProfile[]>([])
  const [creatingRoom, setCreatingRoom] = useState(false)
  const [newRoomName, setNewRoomName] = useState('')
  const [selectedProfiles, setSelectedProfiles] = useState<string[]>([])
  const [copiedInvite, setCopiedInvite] = useState(false)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  const [needsLogin, setNeedsLogin] = useState(false)
  const [loginUser, setLoginUser] = useState('')
  const [loginPass, setLoginPass] = useState('')
  const [loggingIn, setLoggingIn] = useState(false)
  const [draft, setDraft] = useState('')
  const [sending, setSending] = useState(false)
  const [replyTo, setReplyTo] = useState<PhaetonRoomMessage | null>(null)
  const scrollRef = useRef<HTMLDivElement | null>(null)
  const lastCountRef = useRef(0)

  const authHeaders = useCallback((extra: Record<string, string> = {}): Record<string, string> => ({
    Accept: 'application/json',
    ...(config.sessionToken ? { Authorization: `Bearer ${config.sessionToken}` } : {}),
    ...extra,
  }), [config.sessionToken])

  const fetchRoomsMeta = useCallback(async () => {
    if (!config.url) return
    try {
      const [rRes, hRes] = await Promise.all([
        fetch(`${config.url}/api/rooms`, { credentials: 'include', headers: authHeaders() }),
        fetch(`${config.url}/api/hermes/status`, { credentials: 'include', headers: authHeaders() }),
      ])
      if (rRes.ok) {
        const rData = (await rRes.json()) as { rooms?: PhaetonRoomSummary[] }
        if (Array.isArray(rData.rooms)) setRooms(rData.rooms)
      }
      if (hRes.ok) {
        const hData = (await hRes.json()) as { profiles?: PhaetonHermesProfile[] }
        if (Array.isArray(hData.profiles)) setHermesProfiles(hData.profiles)
      }
    } catch {
      // ignore metadata errors
    }
  }, [config.url])

  const fetchRoom = useCallback(async (silent = false) => {
    if (!config.url) {
      setMessages([])
      setOnline([])
      setNeedsLogin(false)
      setError('')
      setLoading(false)
      onOnlineCount?.(0)
      return
    }
    if (!silent) setLoading(true)
    try {
      const res = await fetch(`${config.url}/api/room?room=${encodeURIComponent(activeRoomId)}`, {
        method: 'GET',
        credentials: 'include',
        headers: authHeaders(),
      })
      if (res.status === 401) {
        setNeedsLogin(true)
        setError('')
        return
      }
      if (!res.ok) {
        throw new Error(`HTTP ${res.status}`)
      }
      const data = (await res.json()) as Partial<PhaetonRoomSnapshot>
      const nextMsgs = Array.isArray(data.messages) ? data.messages : []
      const nextOnline = Array.isArray(data.online) ? data.online : []
      setMessages(nextMsgs)
      setOnline(nextOnline)
      setNeedsLogin(false)
      setError('')
      onOnlineCount?.(nextOnline.length)
      if (!silent) void fetchRoomsMeta()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not reach Phaeton Room.')
    } finally {
      if (!silent) setLoading(false)
    }
  }, [config.url, activeRoomId, onOnlineCount, fetchRoomsMeta])

  useEffect(() => {
    if (!config.url) {
      setLoading(false)
      onOnlineCount?.(0)
      return
    }
    void fetchRoom(false)
    const timer = window.setInterval(() => {
      if (!document.hidden) void fetchRoom(true)
    }, 2500)
    return () => window.clearInterval(timer)
  }, [config.url, fetchRoom, onOnlineCount])

  useEffect(() => {
    if (messages.length !== lastCountRef.current) {
      lastCountRef.current = messages.length
      const node = scrollRef.current
      if (node) node.scrollTop = node.scrollHeight
    }
  }, [messages.length])

  async function handleLogin(event: FormEvent) {
    event.preventDefault()
    if (!loginUser.trim() || !loginPass) return
    setLoggingIn(true)
    setError('')
    try {
      const res = await fetch(`${config.url}/api/auth/login`, {
        method: 'POST',
        credentials: 'include',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ username: loginUser.trim(), password: loginPass }),
      })
      const body = (await res.json().catch(() => ({}))) as { error?: string; token?: string }
      if (!res.ok) {
        throw new Error(body.error || 'Login failed.')
      }
      if (body.token) {
        const updated = savePhaetonRoomConfig({ ...config, sessionToken: body.token })
        setConfig(updated)
      }
      setLoginPass('')
      setNeedsLogin(false)
      await fetchRoom(false)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Login failed.')
    } finally {
      setLoggingIn(false)
    }
  }

  async function send() {
    const text = draft.trim()
    if (!text || sending) return
    setSending(true)
    setError('')
    try {
      const res = await fetch(`${config.url}/api/room/send`, {
        method: 'POST',
        credentials: 'include',
        headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          from: config.displayName,
          text,
          room: activeRoomId,
          ...(replyTo ? { replyTo: replyTo.id } : {}),
        }),
      })
      if (res.status === 401) {
        setNeedsLogin(true)
        return
      }
      if (!res.ok) {
        const body = await res.json().catch(() => ({})) as { error?: string }
        throw new Error(body.error || `HTTP ${res.status}`)
      }
      const created = (await res.json()) as PhaetonRoomMessage
      setMessages(prev => (prev.some(m => m.id === created.id) ? prev : [...prev, created]))
      setDraft('')
      setReplyTo(null)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Message did not send.')
    } finally {
      setSending(false)
    }
  }

  function onComposerKey(event: ReactKeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault()
      void send()
    }
  }

  async function handleCreateRoom(event: FormEvent) {
    event.preventDefault()
    if (!newRoomName.trim() || !config.url) return
    try {
      const res = await fetch(`${config.url}/api/rooms`, {
        method: 'POST',
        credentials: 'include',
        headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({ name: newRoomName.trim(), hermesProfiles: selectedProfiles }),
      })
      if (res.ok) {
        const created = (await res.json()) as { id: string }
        setNewRoomName('')
        setSelectedProfiles([])
        setCreatingRoom(false)
        setActiveRoomId(created.id)
        await fetchRoomsMeta()
      }
    } catch {
      // ignore
    }
  }

  function copyInvitePrompt() {
    const prompt = `Masuk ke Phaeton Room "${activeRoomId}" pakai room_check_in(room: "${activeRoomId}"), sapa di room, lalu standby tunggu balasan pakai room_wait_for_messages(room: "${activeRoomId}").`
    void navigator.clipboard?.writeText(prompt)
    setCopiedInvite(true)
    window.setTimeout(() => setCopiedInvite(false), 1800)
  }

  function saveConfig(event: FormEvent) {
    event.preventDefault()
    const saved = savePhaetonRoomConfig({ url: urlDraft, displayName: nameDraft })
    setConfig(saved)
    setUrlDraft(saved.url)
    setNameDraft(saved.displayName)
    setEditingCfg(false)
  }

  const msgById = new Map(messages.map(m => [m.id, m]))

  return (
    <section className="group-screen phaeton-room-screen" aria-label="Phaeton Group Room">
      <header className="group-bar">
        <button type="button" className="group-back" onClick={onBack} aria-label="Back to chat">
          <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M15 18l-6-6 6-6" />
          </svg>
        </button>
        <div className="group-title">
          <h1>Phaeton Room</h1>
          <p className="group-sub">
            {online.length > 0
              ? `Online: ${online.join(', ')}`
              : 'Live multi-agent room (Hermes · Gemini · Muse · Antigravity)'}
          </p>
        </div>
        <div className="phaeton-head-actions">
          {config.url && (
            <button
              type="button"
              className="ghost tiny"
              onClick={() => void fetchRoom(false)}
              title="Refresh room"
            >
              Refresh
            </button>
          )}
          {config.url && (
            <button
              type="button"
              className={editingCfg ? 'solid tiny' : 'ghost tiny'}
              onClick={() => {
                setUrlDraft(config.url)
                setNameDraft(config.displayName)
                setEditingCfg(v => !v)
              }}
            >
              Bridge
            </button>
          )}
        </div>
      </header>

      {config.url && editingCfg && (
        <form className="phaeton-config-bar" onSubmit={saveConfig}>
          <label className="phaeton-field">
            <span>Phaeton URL</span>
            <input
              type="url"
              value={urlDraft}
              onChange={e => setUrlDraft(e.target.value)}
              placeholder="https://phaeton.example.com"
              required
            />
          </label>
          <label className="phaeton-field phaeton-field-sm">
            <span>Display name</span>
            <input
              type="text"
              value={nameDraft}
              onChange={e => setNameDraft(e.target.value)}
              placeholder="Owner"
              required
            />
          </label>
          <button type="submit" className="solid tiny">Save</button>
          <button
            type="button"
            className="ghost tiny"
            onClick={() => {
              const cleared = savePhaetonRoomConfig({ url: '', displayName: config.displayName })
              setConfig(cleared)
              setUrlDraft('')
              setEditingCfg(false)
              setMessages([])
              setOnline([])
              setError('')
              onOnlineCount?.(0)
            }}
          >
            Disconnect
          </button>
        </form>
      )}

      {config.url && !needsLogin && (
        <div className="phaeton-toolbar" aria-label="Phaeton rooms and presence">
          <div className="phaeton-rooms-row">
            {(rooms.length > 0 ? rooms : [{ id: 'general', name: 'General', hermesProfiles: [], online: [], messageCount: 0 }]).map(r => (
              <button
                key={r.id}
                type="button"
                className={r.id === activeRoomId ? 'solid tiny' : 'ghost tiny'}
                onClick={() => setActiveRoomId(r.id)}
                title={r.hermesProfiles.length ? `Hermes: ${r.hermesProfiles.join(', ')}` : 'Group Room'}
              >
                #{r.name}{r.hermesProfiles.length > 0 ? ` (${r.hermesProfiles.join('+')})` : ''}
              </button>
            ))}
            <button
              type="button"
              className={creatingRoom ? 'solid tiny' : 'ghost tiny'}
              onClick={() => setCreatingRoom(v => !v)}
            >
              + Room
            </button>
            <button
              type="button"
              className="ghost tiny"
              onClick={copyInvitePrompt}
              title="Copy prompt to invite Gemini App / Muse.ai / Antigravity into this room"
            >
              {copiedInvite ? 'Copied!' : 'Copy Invite'}
            </button>
          </div>
          {online.length > 0 && (
            <div className="phaeton-presence-row" aria-label="Online agents">
              {online.map(agent => (
                <span className="phaeton-online-pill" key={agent}>
                  <i className="phaeton-online-dot" aria-hidden="true" />
                  {agent}
                </span>
              ))}
            </div>
          )}
        </div>
      )}

      {config.url && creatingRoom && !needsLogin && (
        <form className="phaeton-config-bar" style={{ flexWrap: 'wrap' }} onSubmit={handleCreateRoom}>
          <label className="phaeton-field">
            <span>Nama Room Baru</span>
            <input
              type="text"
              value={newRoomName}
              onChange={e => setNewRoomName(e.target.value)}
              placeholder="misal: Audit Icyteru"
              required
            />
          </label>
          {hermesProfiles.length > 0 && (
            <div style={{ display: 'flex', flexWrap: 'wrap', gap: 6, alignItems: 'center', fontSize: 12 }}>
              <span style={{ opacity: 0.7 }}>Hermes auto-reply:</span>
              {hermesProfiles.map(p => {
                const checked = selectedProfiles.includes(p.name)
                return (
                  <label key={p.name} style={{ display: 'inline-flex', alignItems: 'center', gap: 4, cursor: 'pointer' }}>
                    <input
                      type="checkbox"
                      checked={checked}
                      onChange={() =>
                        setSelectedProfiles(prev =>
                          checked ? prev.filter(x => x !== p.name) : [...prev, p.name]
                        )
                      }
                    />
                    {p.agentName}
                  </label>
                )
              })}
            </div>
          )}
          <button type="submit" className="solid tiny">Buat Room</button>
        </form>
      )}

      {!config.url ? (
        <div className="phaeton-login-wrap">
          <form className="phaeton-login-card" onSubmit={saveConfig}>
            <h2>Connect Phaeton Room</h2>
            <p className="hint">Enter your Phaeton bridge URL to join your live multi-agent room (saved locally on this device).</p>
            <input
              type="url"
              placeholder="https://phaeton.example.com"
              value={urlDraft}
              onChange={e => setUrlDraft(e.target.value)}
              required
            />
            <input
              type="text"
              placeholder="Display name (e.g. Owner)"
              value={nameDraft}
              onChange={e => setNameDraft(e.target.value)}
              required
            />
            <button type="submit" className="solid" disabled={!urlDraft.trim()}>
              Connect
            </button>
          </form>
        </div>
      ) : needsLogin ? (
        <div className="phaeton-login-wrap">
          <form className="phaeton-login-card" onSubmit={handleLogin}>
            <h2>Sign in to Phaeton</h2>
            <p className="hint">{config.url} requires login before joining the room.</p>
            <input
              type="text"
              placeholder="Username"
              autoComplete="username"
              value={loginUser}
              onChange={e => setLoginUser(e.target.value)}
              required
            />
            <input
              type="password"
              placeholder="Password"
              autoComplete="current-password"
              value={loginPass}
              onChange={e => setLoginPass(e.target.value)}
              required
            />
            {error && <p className="inline-error">{error}</p>}
            <button type="submit" className="solid" disabled={loggingIn}>
              {loggingIn ? 'Signing in…' : 'Sign in'}
            </button>
          </form>
        </div>
      ) : (
        <>
          <div className="group-feed" ref={scrollRef}>
            <div className="phaeton-thread">
            {loading && messages.length === 0 && (
              <p className="group-empty">Connecting to Phaeton Room…</p>
            )}
            {!loading && messages.length === 0 && !error && (
              <p className="group-empty">Room is quiet. Send a message below to wake Gemini, Muse, Hermes, or Antigravity.</p>
            )}
            {messages.map(msg => {
              const mine = msg.from.trim().toLowerCase() === config.displayName.trim().toLowerCase()
              const parent = msg.replyTo ? msgById.get(msg.replyTo) : undefined
              const tone = senderAccent(msg.from)
              return (
                <article
                  key={msg.id}
                  className={mine ? 'phaeton-msg mine' : `phaeton-msg tone-${tone}`}
                >
                  <div className="phaeton-msg-head">
                    <span className="phaeton-msg-from">{msg.from}</span>
                    <span className="phaeton-msg-meta">
                      #{msg.id} · {formatTime(msg.createdAt)}
                    </span>
                    <button
                      type="button"
                      className="phaeton-reply-btn"
                      onClick={() => setReplyTo(msg)}
                      title={`Reply to #${msg.id}`}
                    >
                      Reply
                    </button>
                  </div>
                  {parent && (
                    <div className="phaeton-reply-quote">
                      <strong>{parent.from}</strong>: {parent.text.slice(0, 120)}{parent.text.length > 120 ? '…' : ''}
                    </div>
                  )}
                  <div className="phaeton-msg-body">
                    <Markdown text={msg.text} />
                  </div>
                </article>
              )
            })}
            </div>
          </div>

          {error && <p className="group-error">{error}</p>}

          <div className="group-composer-wrap">
            {replyTo && (
              <div className="phaeton-reply-banner">
                <span>Replying to <strong>{replyTo.from}</strong> (#{replyTo.id})</span>
                <button type="button" onClick={() => setReplyTo(null)} aria-label="Cancel reply">×</button>
              </div>
            )}
            <div className="group-composer">
              <textarea
                rows={1}
                value={draft}
                onChange={e => setDraft(e.target.value)}
                onKeyDown={onComposerKey}
                placeholder={`Message Phaeton Room as ${config.displayName}… (Enter to send)`}
                disabled={sending}
              />
              <button
                type="button"
                className="solid"
                disabled={sending || !draft.trim()}
                onClick={() => void send()}
              >
                {sending ? 'Sending…' : 'Send'}
              </button>
            </div>
          </div>
        </>
      )}
    </section>
  )
}
