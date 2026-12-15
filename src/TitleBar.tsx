import { useEffect, useState, type MouseEvent } from 'react'

function isTauriDesktop(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export function TitleBar({ subtitle }: { subtitle?: string }) {
  const [maximized, setMaximized] = useState(false)
  const desktop = isTauriDesktop()

  useEffect(() => {
    if (!desktop) return
    let active = true
    let unlisten: (() => void) | null = null

    void import('@tauri-apps/api/window')
      .then(async ({ getCurrentWindow }) => {
        if (!active) return
        const win = getCurrentWindow()
        const sync = async () => {
          try {
            const next = await win.isMaximized()
            if (active) setMaximized(next)
          } catch {
            // ignore
          }
        }
        await sync()
        unlisten = await win.onResized(() => {
          void sync()
        })
      })
      .catch(() => undefined)

    return () => {
      active = false
      unlisten?.()
    }
  }, [desktop])

  if (!desktop) return null

  const withWindow = async (fn: (win: Awaited<ReturnType<typeof import('@tauri-apps/api/window')['getCurrentWindow']>>) => Promise<void> | void) => {
    try {
      const { getCurrentWindow } = await import('@tauri-apps/api/window')
      await fn(getCurrentWindow())
    } catch {
      // ignore
    }
  }

  const handleDragMouseDown = (event: MouseEvent<HTMLElement>) => {
    if (event.button !== 0) return
    if (event.target instanceof Element && event.target.closest('button')) return
    if (event.detail === 2) {
      void withWindow(async win => {
        await win.toggleMaximize()
        setMaximized(await win.isMaximized())
      })
      return
    }
    void withWindow(win => win.startDragging())
  }

  return (
    <header className="titlebar" data-tauri-drag-region onMouseDown={handleDragMouseDown}>
      <div className="titlebar-brand" data-tauri-drag-region>
        <img className="titlebar-icon" src="./favicon.png" alt="" draggable={false} />
        <span className="titlebar-name">Icyteru</span>
        {subtitle && (
          <>
            <span className="titlebar-sep" aria-hidden="true">·</span>
            <span className="titlebar-sub">{subtitle}</span>
          </>
        )}
      </div>
      <div className="titlebar-spacer" data-tauri-drag-region />
      <div className="titlebar-controls" role="group" aria-label="Window controls">
        <button
          type="button"
          className="titlebar-btn"
          aria-label="Minimize"
          title="Minimize"
          onClick={() => void withWindow(win => win.minimize())}
        >
          <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true">
            <path d="M1 5.5h9" stroke="currentColor" strokeWidth="1.2" strokeLinecap="round" />
          </svg>
        </button>
        <button
          type="button"
          className="titlebar-btn"
          aria-label={maximized ? 'Restore' : 'Maximize'}
          title={maximized ? 'Restore' : 'Maximize'}
          onClick={() =>
            void withWindow(async win => {
              await win.toggleMaximize()
              setMaximized(await win.isMaximized())
            })
          }
        >
          {maximized ? (
            <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true">
              <path
                d="M3.2 3.2V1.8c0-.44.36-.8.8-.8h5.2c.44 0 .8.36.8.8V7c0 .44-.36.8-.8.8H7.8"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.15"
              />
              <rect
                x="1.2"
                y="3.2"
                width="6.6"
                height="6.6"
                rx="0.9"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.15"
              />
            </svg>
          ) : (
            <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true">
              <rect
                x="1.5"
                y="1.5"
                width="8"
                height="8"
                rx="1"
                fill="none"
                stroke="currentColor"
                strokeWidth="1.2"
              />
            </svg>
          )}
        </button>
        <button
          type="button"
          className="titlebar-btn titlebar-close"
          aria-label="Close"
          title="Close"
          onClick={() => void withWindow(win => win.close())}
        >
          <svg width="11" height="11" viewBox="0 0 11 11" aria-hidden="true">
            <path d="M2 2l7 7M9 2l-7 7" stroke="currentColor" strokeWidth="1.25" strokeLinecap="round" />
          </svg>
        </button>
      </div>
    </header>
  )
}
