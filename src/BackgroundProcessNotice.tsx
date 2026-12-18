import { useEffect, useState } from 'react'
import { createPortal } from 'react-dom'
import type { ParsedBackgroundProcessNotice } from '../shared/bg-notice'

function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState(false)
  async function copy() {
    try {
      await navigator.clipboard.writeText(text)
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1800)
    } catch {
      // Ignore clipboard permission errors.
    }
  }
  return (
    <button type="button" className="bg-notice-copy" onClick={() => void copy()}>
      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <rect x="9" y="9" width="13" height="13" rx="2" />
        <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
      </svg>
      <span>{copied ? 'Copied' : 'Copy'}</span>
    </button>
  )
}

export function BackgroundProcessNotice({ notice }: { notice: ParsedBackgroundProcessNotice }) {
  const [open, setOpen] = useState(false)

  useEffect(() => {
    if (!open) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        setOpen(false)
      }
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [open])

  return (
    <>
      <button
        type="button"
        className={notice.ok ? 'bg-notice-pill ok' : 'bg-notice-pill err'}
        onClick={() => setOpen(true)}
        title={notice.status}
      >
        <span className="bg-notice-icon" aria-hidden="true">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <rect x="2" y="4" width="20" height="16" rx="3" />
            <path d="M7 10l3 2.5L7 15" />
            <path d="M13 15h4" />
          </svg>
        </span>
        <span className="bg-notice-label">Background process</span>
        <span className="bg-notice-summary">{notice.shortStatus}</span>
      </button>

      {open && createPortal(
        <div
          className="bg-notice-backdrop"
          role="dialog"
          aria-modal="true"
          aria-label="Background process"
          onClick={() => setOpen(false)}
        >
          <div className="bg-notice-modal" onClick={event => event.stopPropagation()}>
            <header className="bg-notice-modal-head">
              <button
                type="button"
                className="bg-notice-close"
                aria-label="Close"
                onClick={() => setOpen(false)}
              >
                ×
              </button>
              <h3>Background process</h3>
              <span className="bg-notice-head-spacer" aria-hidden="true" />
            </header>

            <section className="bg-notice-section">
              <div className="bg-notice-section-head">
                <span>Status</span>
                <CopyButton text={notice.status} />
              </div>
              <pre className="bg-notice-box">{notice.status}</pre>
            </section>

            {notice.command && (
              <section className="bg-notice-section">
                <div className="bg-notice-section-head">
                  <span>Command</span>
                  <CopyButton text={notice.command} />
                </div>
                <pre className="bg-notice-box">{notice.command}</pre>
              </section>
            )}

            <section className="bg-notice-section">
              <div className="bg-notice-section-head">
                <span>Output</span>
                {notice.output && <CopyButton text={notice.output} />}
              </div>
              <pre className={notice.output ? 'bg-notice-box' : 'bg-notice-box empty'}>
                {notice.output || '(no output)'}
              </pre>
            </section>
          </div>
        </div>,
        document.body
      )}
    </>
  )
}
