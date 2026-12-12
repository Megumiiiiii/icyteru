import { useEffect, useRef, useState } from 'react'
import { toolDisplayText, type Transcript } from '../../shared/protocol'
import { Markdown } from '../Markdown'
import { shortSubagentTitle, type SubagentRecord } from './subagentExtract'
import './subagents.css'

function formatDuration(sec: number, startedAt: number, running: boolean): string {
  const s = running && startedAt
    ? Math.max(0, Math.floor((Date.now() - startedAt) / 1000))
    : Math.max(0, Math.round(sec))
  if (s < 60) return `${s}s`
  const m = Math.floor(s / 60)
  const rem = s % 60
  return rem ? `${m}m ${rem}s` : `${m}m`
}

function statusBadge(rec: SubagentRecord): { label: string; cls: string } {
  if (rec.running) {
    const label = rec.toolName
      ? `Using ${rec.toolName}`
      : rec.activity === 'thinking'
        ? 'Thinking'
        : 'Working'
    return { label, cls: 'running' }
  }
  const st = (rec.status || '').toLowerCase()
  if (/fail|error|timeout|timed_out|cancel|interrupt/.test(st)) {
    return { label: rec.status || 'Failed', cls: 'failed' }
  }
  return { label: 'Completed', cls: 'done' }
}

export function SubagentInspectorScreen({
  subagents,
  initialId,
  onClose,
}: {
  subagents: SubagentRecord[]
  initialId?: string | null
  onClose: () => void
}) {
  const [selectedId, setSelectedId] = useState<string>(() => initialId || subagents[0]?.id || '')
  const [transcript, setTranscript] = useState<Transcript | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [tick, setTick] = useState(0)
  const [loadedToolCounts, setLoadedToolCounts] = useState<Record<string, number>>({})
  const transcriptCacheRef = useRef<Map<string, Transcript>>(new Map())

  function countTranscriptTools(tr: Transcript): number {
    return tr.messages.reduce((sum, m) => sum + m.tools.length, 0)
  }

  function effectiveToolCount(rec: SubagentRecord): number | null {
    const fromTranscript = rec.childSessionId ? loadedToolCounts[rec.childSessionId] : undefined
    const best = Math.max(rec.toolCount || 0, fromTranscript ?? 0)
    if (best > 0) return best
    // While a stored child's transcript hasn't been counted yet, avoid showing a misleading "0 tools".
    if (!rec.running && rec.childSessionId && fromTranscript === undefined) return null
    return 0
  }

  useEffect(() => {
    if (initialId) setSelectedId(initialId)
  }, [initialId])

  useEffect(() => {
    if (!selectedId || !subagents.some(s => s.id === selectedId)) {
      if (subagents[0]) setSelectedId(subagents[0].id)
    }
  }, [subagents, selectedId])

  const selected = subagents.find(s => s.id === selectedId) ?? subagents[0] ?? null

  // Live elapsed timer while any subagent is running
  const anyRunning = subagents.some(s => s.running)
  useEffect(() => {
    if (!anyRunning) return
    const t = window.setInterval(() => setTick(n => n + 1), 1000)
    return () => window.clearInterval(t)
  }, [anyRunning])

  async function loadChildTranscript(childId: string, silent = false) {
    if (!childId) {
      setTranscript(null)
      setError('')
      return
    }
    const cached = transcriptCacheRef.current.get(childId)
    if (cached && !silent) {
      setTranscript(cached)
    }
    if (!silent && !cached) setLoading(true)
    setError('')
    try {
      const tr = await window.icyteru.readSessionTranscript(childId)
      transcriptCacheRef.current.set(childId, tr)
      const count = countTranscriptTools(tr)
      setLoadedToolCounts(prev => prev[childId] === count ? prev : { ...prev, [childId]: count })
      setTranscript(tr)
    } catch (err) {
      if (!silent) setError(err instanceof Error ? err.message : 'Could not load subagent transcript.')
    } finally {
      if (!silent) setLoading(false)
    }
  }

  // Prefetch stored children whose toolCount is 0 so left-list & header counts match their actual work log.
  useEffect(() => {
    let cancelled = false
    const missing = subagents
      .filter(s => s.childSessionId && s.toolCount === 0 && !transcriptCacheRef.current.has(s.childSessionId))
      .map(s => s.childSessionId)
    if (!missing.length) return
    void (async () => {
      for (let i = 0; i < missing.length; i += 4) {
        if (cancelled) return
        const batch = missing.slice(i, i + 4)
        await Promise.all(batch.map(async childId => {
          try {
            const tr = await window.icyteru.readSessionTranscript(childId)
            if (cancelled) return
            transcriptCacheRef.current.set(childId, tr)
            const count = countTranscriptTools(tr)
            setLoadedToolCounts(prev => prev[childId] === count ? prev : { ...prev, [childId]: count })
          } catch {
            // Leave uncounted if child transcript isn't readable yet.
          }
        }))
      }
    })()
    return () => {
      cancelled = true
    }
  }, [subagents])

  useEffect(() => {
    if (!selected?.childSessionId) {
      setTranscript(null)
      setError('')
      return
    }
    void loadChildTranscript(selected.childSessionId, false)
    if (!selected.running) return
    const poll = window.setInterval(() => {
      void loadChildTranscript(selected.childSessionId, true)
    }, 3500)
    return () => window.clearInterval(poll)
  }, [selected?.childSessionId, selected?.running])

  const runningCount = subagents.filter(s => s.running).length
  void tick

  return (
    <main className="subagent-stage" aria-label="Subagent Inspector">
      <header className="subagent-topbar">
        <div className="subagent-topbar-left">
          <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
            <circle cx="9" cy="7" r="4" />
            <path d="M22 21v-2a4 4 0 0 0-3-3.87" />
            <path d="M16 3.13a4 4 0 0 1 0 7.75" />
          </svg>
          <div>
            <h1>Subagents</h1>
            <span>
              {runningCount > 0 ? `${runningCount} active · ` : ''}
              {subagents.length} total in this session
            </span>
          </div>
        </div>
        <div className="subagent-topbar-actions">
          {selected?.childSessionId && (
            <button
              type="button"
              className="ghost tiny"
              disabled={loading}
              onClick={() => void loadChildTranscript(selected.childSessionId, false)}
            >
              {loading ? 'Refreshing…' : '↻ Refresh'}
            </button>
          )}
          <button type="button" className="ghost tiny" onClick={onClose}>
            ✕ Back to chat
          </button>
        </div>
      </header>

      <div className="subagent-layout">
        {/* LEFT LIST */}
        <aside className="subagent-list-pane" aria-label="Subagent list">
          {subagents.length === 0 ? (
            <p className="subagent-empty">No subagents in this session yet.</p>
          ) : (
            <ul className="subagent-list">
              {subagents.map(rec => {
                const badge = statusBadge(rec)
                const active = selected?.id === rec.id
                const tools = effectiveToolCount(rec)
                return (
                  <li key={rec.id}>
                    <button
                      type="button"
                      className={`subagent-list-row${active ? ' active' : ''}`}
                      onClick={() => setSelectedId(rec.id)}
                    >
                      <div className="subagent-row-top">
                        <span className={`subagent-dot ${badge.cls}`} aria-hidden="true" />
                        <span className="subagent-row-goal">{shortSubagentTitle(rec.goal, 96)}</span>
                      </div>
                      <div className="subagent-row-meta">
                        <span className={`subagent-pill ${badge.cls}`}>{badge.label}</span>
                        {tools !== null && <span>{tools} {tools === 1 ? 'tool' : 'tools'}</span>}
                        {(rec.durationSeconds > 0 || (rec.running && rec.startedAt > 0)) && (
                          <span>· {formatDuration(rec.durationSeconds, rec.startedAt, rec.running)}</span>
                        )}
                      </div>
                    </button>
                  </li>
                )
              })}
            </ul>
          )}
        </aside>

        {/* RIGHT DETAIL */}
        <section className="subagent-detail-pane" aria-label="Subagent details">
          {!selected ? (
            <p className="subagent-empty">Select a subagent to inspect its instructions and full work log.</p>
          ) : (
            <>
              <div className="subagent-detail-head">
                <div className="subagent-detail-badges">
                  <span className={`subagent-pill ${statusBadge(selected).cls}`}>{statusBadge(selected).label}</span>
                  {selected.model && <span className="subagent-pill muted">{selected.model}</span>}
                  {(() => {
                    const tools = effectiveToolCount(selected)
                    return tools !== null
                      ? <span className="subagent-pill muted">{tools} {tools === 1 ? 'tool call' : 'tool calls'}</span>
                      : null
                  })()}
                  {(selected.durationSeconds > 0 || (selected.running && selected.startedAt > 0)) && (
                    <span className="subagent-pill muted">
                      {formatDuration(selected.durationSeconds, selected.startedAt, selected.running)}
                    </span>
                  )}
                  {(selected.inputTokens > 0 || selected.outputTokens > 0) && (
                    <span className="subagent-pill muted">
                      {Math.round((selected.inputTokens + selected.outputTokens) / 1000)}k tok
                    </span>
                  )}
                </div>
                <h2 className="subagent-detail-title">{shortSubagentTitle(selected.goal, 120)}</h2>
                {selected.toolsets.length > 0 && (
                  <div className="subagent-toolsets">
                    {selected.toolsets.map(ts => <span key={ts} className="subagent-tag">{ts}</span>)}
                  </div>
                )}
              </div>

              {/* MAIN AGENT INSTRUCTIONS */}
              <div className="subagent-section">
                <h3>Main Agent Instructions</h3>
                <details className="subagent-instruction-box" open={selected.goal.length < 400}>
                  <summary className="subagent-instruction-summary">
                    {selected.goal.length >= 400 ? 'Show full task prompt & instructions' : 'Task prompt'}
                  </summary>
                  <div className="subagent-instruction-goal">
                    <Markdown text={selected.goal} />
                  </div>
                  {selected.context && (
                    <div className="subagent-instruction-ctx">
                      <Markdown text={selected.context} />
                    </div>
                  )}
                </details>
              </div>

              {/* LIVE ACTIVITY / LAST STATUS */}
              {selected.running && selected.lastText && (
                <div className="subagent-section">
                  <h3>Live Activity</h3>
                  <div className="subagent-live-box">
                    <span className="subagent-dot running" aria-hidden="true" />
                    <span>{selected.lastText}</span>
                  </div>
                </div>
              )}

              {/* FULL CHILD TRANSCRIPT (WORK LOG) */}
              {selected.childSessionId && (
                <div className="subagent-section">
                  <h3>Full Work Log</h3>
                  {loading && !transcript && <p className="subagent-muted">Loading subagent transcript…</p>}
                  {error && <p className="subagent-error">{error}</p>}
                  {transcript && transcript.messages.length > 0 && (
                    <div className="subagent-transcript">
                      {transcript.messages.map(msg => (
                        <div className={`subagent-msg ${msg.role}`} key={msg.id}>
                          <div className="subagent-msg-role">
                            {msg.role === 'user' ? 'Task Prompt' : 'Subagent'}
                          </div>
                          {msg.reasoning && (
                            <details className="subagent-thought">
                              <summary>Thought</summary>
                              <div className="subagent-thought-body">
                                <Markdown text={msg.reasoning} />
                              </div>
                            </details>
                          )}
                          {msg.tools.length > 0 && (
                            <div className="subagent-tools-list">
                              {msg.tools.map(t => (
                                <details className="subagent-tool-row" key={t.id}>
                                  <summary>
                                    <span className="subagent-tool-name">{toolDisplayText(t)}</span>
                                    <span className={`subagent-tool-state ${t.status}`}>{t.status}</span>
                                  </summary>
                                  <div className="subagent-tool-body">
                                    {t.argsText && (
                                      <pre className="subagent-code">{t.argsText}</pre>
                                    )}
                                    {t.resultText && (
                                      <pre className="subagent-code result">{t.resultText}</pre>
                                    )}
                                  </div>
                                </details>
                              ))}
                            </div>
                          )}
                          {msg.text.trim() && (
                            <div className="subagent-msg-text">
                              <Markdown text={msg.text} />
                            </div>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                  {transcript && transcript.messages.length === 0 && !loading && (
                    <p className="subagent-muted">Subagent has not persisted messages yet.</p>
                  )}
                </div>
              )}

              {/* FINAL SUMMARY / OUTPUT */}
              {selected.summary && (
                <div className="subagent-section">
                  <h3>Final Result</h3>
                  <div className="subagent-result-box">
                    <Markdown text={selected.summary} />
                  </div>
                </div>
              )}
            </>
          )}
        </section>
      </div>
    </main>
  )
}
