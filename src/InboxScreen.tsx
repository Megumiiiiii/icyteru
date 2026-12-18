/// <reference types="vite/client" />
import { useEffect, useMemo, useState } from 'react'
import './inbox.css'

export type InboxSource = 'routine' | 'telegram' | 'discord'

export interface InboxItem {
  session_id: string
  job_id: string
  job_name: string
  delivered_at: number // unix seconds
  preview: string
  unread: boolean
  running: boolean
  source?: InboxSource
}

type InboxFilter = 'all' | InboxSource

function relativeTime(seconds: number, now: number) {
  if (!seconds) return ''
  const minutes = Math.floor((now / 1000 - seconds) / 60)
  if (minutes < 1) return 'just now'
  if (minutes < 60) return `${minutes}m ago`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return `${hours}h ago`
  const days = Math.floor(hours / 24)
  return days === 1 ? 'yesterday' : `${days} days ago`
}

function sourceBadgeLabel(source: InboxSource): string {
  if (source === 'telegram') return 'Telegram'
  if (source === 'discord') return 'Discord'
  return 'Routine'
}

export function InboxScreen({
  items,
  loading,
  error,
  onRefresh,
  onOpenItem,
  onMarkRead,
  onBack,
}: {
  items: InboxItem[]
  loading: boolean
  error: string
  onRefresh: () => void
  onOpenItem: (item: InboxItem) => void
  onMarkRead: (sessionId: string, read: boolean, source: InboxSource) => void
  onBack: () => void
}) {
  const [now, setNow] = useState(Date.now)
  const [filter, setFilter] = useState<InboxFilter>('all')
  const [showRead, setShowRead] = useState(false)

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60000)
    return () => window.clearInterval(timer)
  }, [])

  const scopedItems = useMemo(
    () => (showRead ? items : items.filter(item => item.unread)),
    [items, showRead]
  )

  const counts = useMemo(() => {
    let routine = 0
    let telegram = 0
    let discord = 0
    for (const item of scopedItems) {
      const src = item.source || 'routine'
      if (src === 'telegram') telegram += 1
      else if (src === 'discord') discord += 1
      else routine += 1
    }
    return { all: scopedItems.length, routine, telegram, discord }
  }, [scopedItems])

  const visibleItems = useMemo(() => {
    if (filter === 'all') return scopedItems
    return scopedItems.filter(item => (item.source || 'routine') === filter)
  }, [scopedItems, filter])

  const unread = visibleItems.filter(item => item.unread).length
  const readCount = items.length - items.filter(item => item.unread).length

  return (
    <section className="inbox-screen" aria-label="Inbox">
      <header className="inbox-bar">
        <button type="button" onClick={onBack}>← Back</button>
        <span className="inbox-count" role="status">{unread} unread</span>
        {readCount > 0 && (
          <button
            type="button"
            className={showRead ? 'inbox-show-read on' : 'inbox-show-read'}
            onClick={() => setShowRead(v => !v)}
          >
            {showRead ? 'Hide read' : `Show read (${readCount})`}
          </button>
        )}
        <button type="button" disabled={loading} onClick={onRefresh}>
          {loading ? 'Refreshing…' : 'Refresh'}
        </button>
      </header>
      <div className="inbox-scroll" aria-busy={loading}>
        <div className="inbox-content">
          <h1>Inbox</h1>
          <p className="inbox-subtitle">Unread routine deliveries, Telegram, and Discord updates for this agent.</p>
          <div className="inbox-tabs" role="tablist" aria-label="Inbox source filter">
            {(
              [
                ['all', `All (${counts.all})`],
                ['routine', `Routines (${counts.routine})`],
                ['telegram', `Telegram (${counts.telegram})`],
                ['discord', `Discord (${counts.discord})`],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                role="tab"
                aria-selected={filter === key}
                className={filter === key ? 'inbox-tab on' : 'inbox-tab'}
                onClick={() => setFilter(key)}
              >
                {label}
              </button>
            ))}
          </div>
          {error && <p className="inbox-error" role="alert">{error}</p>}
          {!visibleItems.length && !error && (
            <div className="inbox-empty" role="status">
              {loading
                ? 'Loading inbox…'
                : showRead
                  ? (filter === 'all' ? 'No inbox items yet.' : `No ${filter === 'routine' ? 'routine' : sourceBadgeLabel(filter)} items yet.`)
                  : 'All caught up — no unread items.'}
            </div>
          )}
          {visibleItems.map(item => {
            const source: InboxSource = item.source || 'routine'
            const name = item.job_name || item.job_id || item.session_id
            const action = item.unread ? 'Mark as read' : 'Mark as unread'
            return (
              <article className="inbox-card" key={`${source}:${item.session_id}`}>
                <button type="button" className="inbox-open" onClick={() => onOpenItem(item)}>
                  <span className="inbox-row">
                    <span className={`inbox-dot${item.unread ? ' unread' : ''}${item.running ? ' running' : ''}`}
                      role="img" aria-label={`${item.unread ? 'Unread' : 'Read'}${item.running ? ', running' : ''}`} />
                    <strong title={name}>{name}</strong>
                    <span className={`inbox-source ${source}`}>{sourceBadgeLabel(source)}</span>
                    <time title={item.delivered_at ? new Date(item.delivered_at * 1000).toLocaleString() : ''}>
                      {relativeTime(item.delivered_at, now)}
                    </time>
                  </span>
                  <span className="inbox-preview">{item.preview || 'No output preview'}</span>
                </button>
                <button type="button" className="inbox-mark" title={action} aria-label={`${action}: ${name}`}
                  onClick={event => {
                    event.stopPropagation()
                    onMarkRead(item.session_id, item.unread, source)
                  }}>
                  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor"
                    strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                    {item.unread ? <path d="M3 9 12 3l9 6v11H3Zm0 0 9 6 9-6" /> : (
                      <path d="M3 5h18v14H3Zm0 1 9 7 9-7" />
                    )}
                  </svg>
                </button>
              </article>
            )
          })}
        </div>
      </div>
    </section>
  )
}
