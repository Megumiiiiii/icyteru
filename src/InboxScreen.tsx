/// <reference types="vite/client" />
import { useEffect, useState } from 'react'
import './inbox.css'

export interface InboxItem {
  session_id: string
  job_id: string
  job_name: string
  delivered_at: number // unix seconds
  preview: string
  unread: boolean
  running: boolean
}

function relativeTime(seconds: number, now: number) {
  const minutes = Math.floor((now / 1000 - seconds) / 60)
  if (minutes < 1) return 'just now'
  if (minutes < 60) return `${minutes}m ago`
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return `${hours}h ago`
  const days = Math.floor(hours / 24)
  return days === 1 ? 'yesterday' : `${days} days ago`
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
  onMarkRead: (sessionId: string, read: boolean) => void
  onBack: () => void
}) {
  const [now, setNow] = useState(Date.now)
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60000)
    return () => window.clearInterval(timer)
  }, [])
  const unread = items.filter(item => item.unread).length

  return (
    <section className="inbox-screen" aria-label="Inbox">
      <header className="inbox-bar">
        <button type="button" onClick={onBack}>← Back</button>
        <span className="inbox-count" role="status">{unread} unread</span>
        <button type="button" disabled={loading} onClick={onRefresh}>
          {loading ? 'Refreshing…' : 'Refresh'}
        </button>
      </header>
      <div className="inbox-scroll" aria-busy={loading}>
        <div className="inbox-content">
          <h1>Inbox</h1>
          <p className="inbox-subtitle">This Inbox shows results that this agent's routines send here.</p>
          {error && <p className="inbox-error" role="alert">{error}</p>}
          {!items.length && !error && (
            <div className="inbox-empty" role="status">
              {loading ? 'Loading inbox…' : 'No routine results yet.'}
            </div>
          )}
          {items.map(item => {
            const name = item.job_name || item.job_id
            const action = item.unread ? 'Mark as read' : 'Mark as unread'
            return (
              <article className="inbox-card" key={item.session_id}>
                <button type="button" className="inbox-open" onClick={() => onOpenItem(item)}>
                  <span className="inbox-row">
                    <span className={`inbox-dot${item.unread ? ' unread' : ''}${item.running ? ' running' : ''}`}
                      role="img" aria-label={`${item.unread ? 'Unread' : 'Read'}${item.running ? ', running' : ''}`} />
                    <strong title={name}>{name}</strong>
                    <time title={new Date(item.delivered_at * 1000).toLocaleString()}>
                      {relativeTime(item.delivered_at, now)}
                    </time>
                  </span>
                  <span className="inbox-preview">{item.preview || 'No output preview'}</span>
                </button>
                <button type="button" className="inbox-mark" title={action} aria-label={`${action}: ${name}`}
                  onClick={event => {
                    event.stopPropagation()
                    onMarkRead(item.session_id, item.unread)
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
