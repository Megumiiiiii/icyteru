import { useEffect, useMemo, useState } from 'react'
import type { AgentProfile, MemwikiData, MemwikiDay, MemwikiRecent, MemwikiTerm, MemwikiTitle } from '../../shared/protocol'
import { Markdown } from '../Markdown'
import './wiki.css'

type Chapter = 'titles' | 'terms' | 'days' | 'recent' | 'memory'

const CHAPTERS: Array<{ id: Chapter; roman: string; label: string }> = [
  { id: 'titles', roman: 'I', label: 'Subjects' },
  { id: 'terms', roman: 'II', label: 'Terms' },
  { id: 'days', roman: 'III', label: 'Daily' },
  { id: 'recent', roman: 'IV', label: 'Recent' },
  { id: 'memory', roman: 'V', label: 'Memory' },
]

function formatEpoch(sec: number): string {
  if (!sec || !Number.isFinite(sec)) return '—'
  const ms = sec < 1e12 ? sec * 1000 : sec
  const d = new Date(ms)
  if (Number.isNaN(d.getTime())) return '—'
  return d.toLocaleString(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' })
}

function formatClock(sec: number): string {
  if (!sec || !Number.isFinite(sec)) return ''
  const ms = sec < 1e12 ? sec * 1000 : sec
  const d = new Date(ms)
  if (Number.isNaN(d.getTime())) return ''
  return d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })
}

export function MemoryWikiScreen({
  activeProfile,
  profiles,
  onOpenSession,
  onClose,
}: {
  activeProfile: string
  profiles: AgentProfile[]
  onOpenSession: (sessionId: string, profileName: string) => Promise<void> | void
  onClose: () => void
}) {
  const [profile, setProfile] = useState(activeProfile || 'default')
  const [chapter, setChapter] = useState<Chapter>('titles')
  const [query, setQuery] = useState('')
  const [loading, setLoading] = useState(true)
  const [openingSid, setOpeningSid] = useState<string | null>(null)
  const [error, setError] = useState('')
  const [data, setData] = useState<MemwikiData | null>(null)

  async function jumpToSession(sid: string) {
    if (!sid || openingSid) return
    setOpeningSid(sid)
    try {
      await onOpenSession(sid, profile)
    } finally {
      setOpeningSid(null)
    }
  }

  const [selectedTitle, setSelectedTitle] = useState<MemwikiTitle | null>(null)
  const [selectedTerm, setSelectedTerm] = useState<MemwikiTerm | null>(null)
  const [selectedDay, setSelectedDay] = useState<MemwikiDay | null>(null)
  const [selectedRecent, setSelectedRecent] = useState<MemwikiRecent | null>(null)
  const [selectedMemoryKey, setSelectedMemoryKey] = useState<string>('MEMORY.md')

  async function loadWiki(targetProfile: string) {
    setLoading(true)
    setError('')
    try {
      const next = await window.icyteru.getMemwiki(targetProfile)
      setData(next)
      setSelectedTitle(next.titles[0] ?? null)
      setSelectedTerm(next.terms[0] ?? null)
      setSelectedDay(next.days[0] ?? null)
      setSelectedRecent(next.recent[0] ?? null)
      const memKeys = Object.keys(next.memory)
      setSelectedMemoryKey(memKeys.includes('MEMORY.md') ? 'MEMORY.md' : (memKeys[0] ?? 'MEMORY.md'))
    } catch (err) {
      setData(null)
      setError(err instanceof Error ? err.message : 'Could not load Memory Wiki.')
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    void loadWiki(profile)
  }, [profile])

  const q = query.trim().toLowerCase()

  const filteredTitles = useMemo(
    () => (data?.titles ?? []).filter(t => !q || t.title.toLowerCase().includes(q)),
    [data, q]
  )
  const filteredTerms = useMemo(
    () => (data?.terms ?? []).filter(t =>
      !q || t.term.toLowerCase().includes(q) || t.msgs.some(m => (m.t + ' ' + m.x).toLowerCase().includes(q))
    ),
    [data, q]
  )
  const filteredDays = useMemo(
    () => (data?.days ?? []).filter(d =>
      !q || d.date.includes(q) || d.sessions.some(s => s.toLowerCase().includes(q)) || d.items.some(i => (i.t + ' ' + i.x).toLowerCase().includes(q))
    ),
    [data, q]
  )
  const filteredRecent = useMemo(
    () => (data?.recent ?? []).filter(r => !q || (r.title + ' ' + r.model + ' ' + r.source).toLowerCase().includes(q)),
    [data, q]
  )
  const memoryKeys = useMemo(() => {
    const keys = Object.keys(data?.memory ?? {})
    return keys.length ? keys : ['MEMORY.md', 'USER.md']
  }, [data])

  const uniqueProfileNames = useMemo(() => {
    const set = new Set<string>(['default'])
    if (activeProfile) set.add(activeProfile)
    for (const p of profiles) if (p.name) set.add(p.name)
    return Array.from(set)
  }, [activeProfile, profiles])

  const chapterMeta = CHAPTERS.find(c => c.id === chapter) ?? CHAPTERS[0]

  return (
    <main className="wiki-stage" aria-label="Memory Wiki Book">
      <div className="book-shell">
        {/* Bookmark ribbon tabs along the top edge of the book */}
        <nav className="book-ribbons" aria-label="Book chapters">
          {CHAPTERS.map(ch => (
            <button
              key={ch.id}
              type="button"
              className={`book-ribbon${chapter === ch.id ? ' active' : ''}`}
              onClick={() => setChapter(ch.id)}
            >
              <span className="book-ribbon-roman">{ch.roman}</span>
              <span>{ch.label}</span>
            </button>
          ))}
          <div className="book-ribbons-spacer" />
          <button
            type="button"
            className="book-tool-btn"
            onClick={() => void loadWiki(profile)}
            disabled={loading}
            title="Refresh wiki"
          >
            {loading ? 'Refreshing…' : '↻ Refresh'}
          </button>
          <button
            type="button"
            className="book-tool-btn close"
            onClick={onClose}
            title="Close Memory Wiki"
          >
            ✕ Close
          </button>
        </nav>

        {/* Hardcover binding frame + open two-page spread */}
        <div className="book-cover">
          <div className="book-spread">
            {/* LEFT PAGE — Table of Contents / Index */}
            <section className="book-page book-page-left" aria-label="Index page">
              <header className="book-page-head">
                <div className="book-heading-row">
                  <span className="book-eyebrow">MEMWIKI · CH. {chapterMeta.roman}</span>
                  {data?.generated && (
                    <span className="book-updated" title={`Generated ${data.generated}`}>
                      {data.generated.replace('T', ' ')}
                    </span>
                  )}
                </div>
                <h1 className="book-title">{chapterMeta.label}</h1>
                {uniqueProfileNames.length > 1 && (
                  <div className="book-profiles">
                    {uniqueProfileNames.map(name => (
                      <button
                        key={name}
                        type="button"
                        className={`book-profile-pill${profile === name ? ' active' : ''}`}
                        onClick={() => setProfile(name)}
                      >
                        {name}
                      </button>
                    ))}
                  </div>
                )}
                {data && (
                  <div className="book-stats">
                    <span><strong>{data.stats.sessions}</strong> sessions</span>
                    <span>·</span>
                    <span><strong>{data.stats.messages}</strong> msgs</span>
                    <span>·</span>
                    <span><strong>{data.stats.days}</strong> days</span>
                    <span>·</span>
                    <span>{data.window_days}d window</span>
                  </div>
                )}
                {chapter !== 'memory' && (
                  <div className="book-search-wrap">
                    <input
                      className="book-search"
                      type="search"
                      value={query}
                      onChange={e => setQuery(e.target.value)}
                      placeholder={`Search ${chapterMeta.label.toLowerCase()}…`}
                      aria-label={`Search ${chapterMeta.label.toLowerCase()}`}
                    />
                  </div>
                )}
              </header>

              <div className="book-page-body">
                {loading && <p className="book-empty">Opening ledger for <strong>{profile}</strong>…</p>}
                {!loading && error && (
                  <div className="book-empty error">
                    <p>{error}</p>
                    <p className="book-empty-sub">Pastikan `memwiki` sudah dijalankan untuk profil <code>{profile}</code>.</p>
                  </div>
                )}

                {!loading && !error && data && chapter === 'titles' && (
                  <ul className="book-index-list">
                    {filteredTitles.length === 0 && <li className="book-empty">No matching subjects.</li>}
                    {filteredTitles.map(item => {
                      const active = selectedTitle?.title === item.title
                      return (
                        <li key={item.title}>
                          <button
                            type="button"
                            className={`book-index-row${active ? ' active' : ''}`}
                            onClick={() => setSelectedTitle(item)}
                          >
                            <span className="book-index-main">{item.title}</span>
                            <span className="book-index-meta">
                              {item.sessions}s · {item.msgs}m
                            </span>
                          </button>
                        </li>
                      )
                    })}
                  </ul>
                )}

                {!loading && !error && data && chapter === 'terms' && (
                  <>
                    <div className="book-chips">
                      {filteredTerms.slice(0, 24).map(t => (
                        <button
                          key={t.term}
                          type="button"
                          className={`book-chip${selectedTerm?.term === t.term ? ' active' : ''}`}
                          onClick={() => setSelectedTerm(t)}
                        >
                          {t.term}
                          <small>{t.hits}</small>
                        </button>
                      ))}
                    </div>
                    <ul className="book-index-list">
                      {filteredTerms.length === 0 && <li className="book-empty">No matching terms.</li>}
                      {filteredTerms.map(t => (
                        <li key={t.term}>
                          <button
                            type="button"
                            className={`book-index-row${selectedTerm?.term === t.term ? ' active' : ''}`}
                            onClick={() => setSelectedTerm(t)}
                          >
                            <span className="book-index-main">#{t.term}</span>
                            <span className="book-index-meta">{t.hits} hits · {t.sessions}s</span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  </>
                )}

                {!loading && !error && data && chapter === 'days' && (
                  <ul className="book-index-list">
                    {filteredDays.length === 0 && <li className="book-empty">No matching daily logs.</li>}
                    {filteredDays.map(d => (
                      <li key={d.date}>
                        <button
                          type="button"
                          className={`book-index-row${selectedDay?.date === d.date ? ' active' : ''}`}
                          onClick={() => setSelectedDay(d)}
                        >
                          <span className="book-index-main">{d.date}</span>
                          <span className="book-index-meta">{d.count} msgs · {d.sessions.length}s</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}

                {!loading && !error && data && chapter === 'recent' && (
                  <ul className="book-index-list">
                    {filteredRecent.length === 0 && <li className="book-empty">No recent sessions.</li>}
                    {filteredRecent.map(r => (
                      <li key={r.id}>
                        <button
                          type="button"
                          className={`book-index-row${selectedRecent?.id === r.id ? ' active' : ''}`}
                          onClick={() => setSelectedRecent(r)}
                        >
                          <span className="book-index-main">{r.title || '(untitled)'}</span>
                          <span className="book-index-meta">{r.source} · {r.msgs}m</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}

                {!loading && !error && data && chapter === 'memory' && (
                  <ul className="book-index-list">
                    {memoryKeys.map(key => {
                      const content = data.memory[key] || ''
                      const lines = content ? content.split('\n').length : 0
                      return (
                        <li key={key}>
                          <button
                            type="button"
                            className={`book-index-row${selectedMemoryKey === key ? ' active' : ''}`}
                            onClick={() => setSelectedMemoryKey(key)}
                          >
                            <span className="book-index-main">{key}</span>
                            <span className="book-index-meta">{lines} lines</span>
                          </button>
                        </li>
                      )
                    })}
                  </ul>
                )}
              </div>

              <footer className="book-folio">
                <span>{profile}</span>
                <span>p. I</span>
              </footer>
            </section>

            {/* CENTER SPINE CREASE */}
            <div className="book-spine" aria-hidden="true" />

            {/* RIGHT PAGE — Reading / Detail Page */}
            <section className="book-page book-page-right" aria-label="Reading page">
              <div className="book-page-body book-reading">
                {!loading && !error && data && chapter === 'titles' && (
                  selectedTitle ? (
                    <article className="book-article">
                      <span className="book-eyebrow">SUBJECT ENTRY</span>
                      <h2 className="book-article-title">{selectedTitle.title}</h2>
                      <div className="book-ornament" aria-hidden="true">— ✦ —</div>
                      <div className="book-detail-pills">
                        <span className="book-pill">{selectedTitle.sessions} session{selectedTitle.sessions === 1 ? '' : 's'}</span>
                        <span className="book-pill">{selectedTitle.msgs} messages</span>
                        <span className="book-pill">Last: {formatEpoch(selectedTitle.last)}</span>
                      </div>
                      <h3 className="book-subhead">Linked Sessions</h3>
                      <div className="book-entry-stack">
                        {selectedTitle.ids.map(sid => (
                          <div className="book-entry-card" key={sid}>
                            <code className="book-sid">{sid}</code>
                            <button
                              type="button"
                              className="book-jump-btn"
                              disabled={Boolean(openingSid)}
                              onClick={() => void jumpToSession(sid)}
                            >
                              {openingSid === sid ? 'Opening…' : 'Open in chat →'}
                            </button>
                          </div>
                        ))}
                      </div>
                    </article>
                  ) : <p className="book-empty">Select a subject on the left page.</p>
                )}

                {!loading && !error && data && chapter === 'terms' && (
                  selectedTerm ? (
                    <article className="book-article">
                      <span className="book-eyebrow">INDEX TERM</span>
                      <h2 className="book-article-title">#{selectedTerm.term}</h2>
                      <div className="book-ornament" aria-hidden="true">— ✦ —</div>
                      <div className="book-detail-pills">
                        <span className="book-pill">{selectedTerm.hits} hits</span>
                        <span className="book-pill">{selectedTerm.sessions} sessions</span>
                      </div>
                      <div className="book-entry-stack">
                        {selectedTerm.msgs.map((m, idx) => (
                          <div className="book-excerpt-card" key={`${m.sid}-${idx}`}>
                            <div className="book-excerpt-head">
                              <strong>{m.t || '(untitled)'}</strong>
                              <button
                                type="button"
                                className="book-jump-btn"
                                disabled={Boolean(openingSid)}
                                onClick={() => void jumpToSession(m.sid)}
                              >
                                {openingSid === m.sid ? 'Opening…' : 'Open →'}
                              </button>
                            </div>
                            <p className="book-excerpt-text">{m.x}</p>
                          </div>
                        ))}
                      </div>
                    </article>
                  ) : <p className="book-empty">Pick a keyword on the left page.</p>
                )}

                {!loading && !error && data && chapter === 'days' && (
                  selectedDay ? (
                    <article className="book-article">
                      <span className="book-eyebrow">DAILY CHRONICLE</span>
                      <h2 className="book-article-title">{selectedDay.date}</h2>
                      <div className="book-ornament" aria-hidden="true">— ✦ —</div>
                      <div className="book-detail-pills">
                        <span className="book-pill">{selectedDay.count} messages</span>
                        <span className="book-pill">{selectedDay.sessions.length} sessions</span>
                      </div>
                      <div className="book-day-sessions">
                        {selectedDay.sessions.map(s => (
                          <span className="book-tag" key={s}>{s}</span>
                        ))}
                      </div>
                      <div className="book-entry-stack">
                        {selectedDay.items.map((item, idx) => (
                          <div className="book-excerpt-card" key={`${item.sid}-${idx}`}>
                            <div className="book-excerpt-head">
                              <span>
                                <strong>{item.t || '(untitled)'}</strong>
                                {item.ts ? <small className="book-time"> · {formatClock(item.ts)}</small> : null}
                              </span>
                              <button
                                type="button"
                                className="book-jump-btn"
                                disabled={Boolean(openingSid)}
                                onClick={() => void jumpToSession(item.sid)}
                              >
                                {openingSid === item.sid ? 'Opening…' : 'Open →'}
                              </button>
                            </div>
                            <p className="book-excerpt-text">{item.x}</p>
                          </div>
                        ))}
                      </div>
                    </article>
                  ) : <p className="book-empty">Choose a date on the left page.</p>
                )}

                {!loading && !error && data && chapter === 'recent' && (
                  selectedRecent ? (
                    <article className="book-article">
                      <span className="book-eyebrow">RECENT SESSION</span>
                      <h2 className="book-article-title">{selectedRecent.title || '(untitled)'}</h2>
                      <div className="book-ornament" aria-hidden="true">— ✦ —</div>
                      <div className="book-detail-pills">
                        <span className="book-pill">{selectedRecent.source}</span>
                        <span className="book-pill">{selectedRecent.msgs} messages</span>
                        {selectedRecent.model && <span className="book-pill">{selectedRecent.model}</span>}
                      </div>
                      <dl className="book-meta-grid">
                        <div>
                          <dt>Started</dt>
                          <dd>{formatEpoch(selectedRecent.start)}</dd>
                        </div>
                        <div>
                          <dt>Last active</dt>
                          <dd>{formatEpoch(selectedRecent.last)}</dd>
                        </div>
                        <div>
                          <dt>Session ID</dt>
                          <dd><code>{selectedRecent.id}</code></dd>
                        </div>
                      </dl>
                      <button
                        type="button"
                        className="book-jump-btn primary"
                        disabled={Boolean(openingSid)}
                        onClick={() => void jumpToSession(selectedRecent.id)}
                      >
                        {openingSid === selectedRecent.id ? 'Opening session…' : 'Open this session in chat →'}
                      </button>
                    </article>
                  ) : <p className="book-empty">Pick a session on the left page.</p>
                )}

                {!loading && !error && data && chapter === 'memory' && (
                  <article className="book-article">
                    <span className="book-eyebrow">PERSISTENT MEMORY</span>
                    <h2 className="book-article-title">{selectedMemoryKey}</h2>
                    <div className="book-ornament" aria-hidden="true">— ✦ —</div>
                    {data.memory[selectedMemoryKey]?.trim() ? (
                      <div className="book-markdown">
                        <Markdown text={data.memory[selectedMemoryKey]} />
                      </div>
                    ) : (
                      <p className="book-empty">This memory sheet is currently empty.</p>
                    )}
                  </article>
                )}

                {loading && <p className="book-empty">Turning pages…</p>}
              </div>

              <footer className="book-folio">
                <span>Memory Wiki</span>
                <span>p. II</span>
              </footer>
            </section>
          </div>
        </div>
      </div>
    </main>
  )
}
