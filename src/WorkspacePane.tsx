import { useEffect, useState, type FormEvent } from 'react'
import type { Snapshot } from '../shared/snapshot'
import {
  loadWorkspaceSettings,
  normalizeWorkspaceUrl,
  withVncSocketPath,
  withWorkspaceAccess,
  withWorkspaceCredentials,
  type WorkspaceSettings
} from './workspace-config'

export type WorkspaceTab = 'screen' | 'terminal'

const NOVNC_KEY = 'icyteru-workspace-novnc'
const TTYD_KEY = 'icyteru-workspace-ttyd'

function readStored(key: string, fallback: string): string {
  try {
    return localStorage.getItem(key) || fallback
  } catch {
    return fallback
  }
}

function saveStored(key: string, value: string): void {
  try {
    if (value) localStorage.setItem(key, value)
    else localStorage.removeItem(key)
  } catch {
    // Ignore storage quota / private mode failures.
  }
}

function normalizeUrl(raw: string): string {
  const trimmed = raw.trim()
  if (!trimmed) return ''
  if (/^https?:\/\//i.test(trimmed)) return trimmed
  return `https://${trimmed}`
}

export function WorkspacePane({
  tab,
  snapshot,
  onGiveToAgent
}: {
  tab: WorkspaceTab
  snapshot: Snapshot
  onGiveToAgent: (url: string) => void
}) {
  const [settings, setSettings] = useState<WorkspaceSettings>(() => loadWorkspaceSettings())
  const [novncUrl, setNovncUrl] = useState(() => readStored(NOVNC_KEY, settings.screenUrl))
  const [ttydUrl, setTtydUrl] = useState(() => readStored(TTYD_KEY, settings.terminalUrl))
  const [reloadKey, setReloadKey] = useState(0)
  const [displayRunning, setDisplayRunning] = useState<boolean | null>(null)
  const [displayBusy, setDisplayBusy] = useState(false)
  const [displayError, setDisplayError] = useState('')
  const [leaseHolder, setLeaseHolder] = useState<string>('agent')
  const [viewerId, setViewerId] = useState<string>('')

  const refreshDisplay = async () => {
    if (!window.icyteru.displayStatus) return
    const status = await window.icyteru.displayStatus().catch(() => null)
    if (!status) return
    setDisplayRunning(Boolean(status.running))
    const lease = (status.lease && typeof status.lease === 'object' ? status.lease : null) as Record<string, unknown> | null
    setLeaseHolder(String(lease?.holder || 'agent'))
    setDisplayError('')
  }

  useEffect(() => {
    if (tab !== 'screen') return
    void refreshDisplay()
    const timer = window.setInterval(() => { void refreshDisplay() }, 8000)
    return () => window.clearInterval(timer)
  }, [tab, snapshot.activeProfile])

  async function handleStartScreen() {
    if (!window.icyteru.displayStart) return
    setDisplayBusy(true)
    setDisplayError('')
    try {
      const res = await window.icyteru.displayStart()
      setDisplayRunning(Boolean(res?.running ?? true))
      setReloadKey(k => k + 1)
    } catch (err) {
      setDisplayError(err instanceof Error ? err.message : 'Could not start screen.')
    } finally {
      setDisplayBusy(false)
    }
  }

  async function handleStopScreen() {
    if (!window.icyteru.displayStop) return
    setDisplayBusy(true)
    setDisplayError('')
    try {
      await window.icyteru.displayStop(true)
      setDisplayRunning(false)
      setLeaseHolder('agent')
    } catch (err) {
      setDisplayError(err instanceof Error ? err.message : 'Could not stop screen.')
    } finally {
      setDisplayBusy(false)
    }
  }

  async function handleToggleControl() {
    if (!window.icyteru.displayLeaseAcquire || !window.icyteru.displayLeaseRelease) return
    setDisplayBusy(true)
    setDisplayError('')
    try {
      if (leaseHolder === 'human') {
        await window.icyteru.displayLeaseRelease(viewerId, true)
        setLeaseHolder('agent')
      } else {
        let vid = viewerId
        if (!vid && window.icyteru.displayObserve) {
          const obs = await window.icyteru.displayObserve().catch(() => null)
          if (obs && typeof obs.viewer_id === 'string') {
            vid = obs.viewer_id
            setViewerId(vid)
          }
        }
        await window.icyteru.displayLeaseAcquire(vid || `icyteru-${Date.now()}`, 'user takeover')
        setLeaseHolder('human')
      }
    } catch (err) {
      setDisplayError(err instanceof Error ? err.message : 'Could not change screen control.')
    } finally {
      setDisplayBusy(false)
    }
  }

  useEffect(() => {
    setSettings(loadWorkspaceSettings())
  }, [tab])

  useEffect(() => {
    const sync = () => setSettings(loadWorkspaceSettings())
    window.addEventListener('icyteru-workspace-settings-changed', sync)
    return () => window.removeEventListener('icyteru-workspace-settings-changed', sync)
  }, [])

  useEffect(() => {
    if (!novncUrl && settings.screenUrl) {
      setNovncUrl(settings.screenUrl)
      
    }
    if (!ttydUrl && settings.terminalUrl) {
      setTtydUrl(settings.terminalUrl)
      
    }
  }, [settings, novncUrl, ttydUrl])

  const externalLink = (url: string): string => withWorkspaceAccess(url, settings.username, settings.password, settings.accessToken)

  const recentTools = snapshot.transcript.messages
    .flatMap(message => message.tools)
    .slice(-12)
    .reverse()




  if (tab === 'screen') {
    const isOff = displayRunning === false
    const humanInControl = leaseHolder === 'human'
    return (
      <div className="workspace-pane">
        <div className="workspace-bar">
          <span className="workspace-caption">Bot screen</span>
          {!isOff && (
            <div className="screen-control-group">
              <span className={`screen-control-badge${humanInControl ? ' is-human' : ''}`}>
                {humanInControl ? 'You are in control' : 'Agent is in control'}
              </span>
              <button
                className={`screen-takeover-btn${humanInControl ? ' is-human' : ''}`}
                type="button"
                disabled={displayBusy}
                onClick={() => void handleToggleControl()}
                title={humanInControl ? 'Return control to agent' : 'Take over keyboard and mouse'}
              >
                <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <rect x="2" y="6" width="20" height="12" rx="2" />
                  <path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M8 14h8" />
                </svg>
                <span>{humanInControl ? 'Hand back' : 'Take over'}</span>
              </button>
            </div>
          )}
          <div className="workspace-bar-actions">
            {novncUrl && !isOff && (
              <>
                <button className="ghost tiny" type="button" onClick={() => setReloadKey(k => k + 1)} title="Reload">↻</button>
                <button
                  className="ghost tiny screen-stop-btn"
                  type="button"
                  disabled={displayBusy}
                  onClick={() => void handleStopScreen()}
                  title="Stop screen"
                >
                  ■
                </button>
                <button
                  className="ghost tiny"
                  type="button"
                  onClick={() => { setNovncUrl(''); saveStored(NOVNC_KEY, '') }}
                  title="Disconnect"
                >
                  ×
                </button>
              </>
            )}
          </div>
        </div>
        {displayError && <p className="workspace-error" role="alert">{displayError}</p>}
        {isOff ? (
          <div className="workspace-empty screen-off-card">
            <strong>Screen is off</strong>
            <p className="hint">Start this agent&rsquo;s desktop to watch what it does and take over when it needs you.</p>
            <button
              className="screen-start-btn"
              type="button"
              disabled={displayBusy}
              onClick={() => void handleStartScreen()}
            >
              <span aria-hidden="true">▶</span>
              <span>{displayBusy ? 'Starting…' : 'Start screen'}</span>
            </button>
          </div>
        ) : novncUrl ? (
          <iframe
            key={`screen-${reloadKey}`}
            className="workspace-frame"
            src={withWorkspaceAccess(withVncSocketPath(novncUrl), settings.username, settings.password, settings.accessToken)}
            title="Bot screen"
            allow="clipboard-read; clipboard-write"
          />
        ) : (
          <div className="workspace-empty">
            <strong>Bot screen</strong>
            <p className="hint">Set the screen URL and access token in Settings → Workspace.</p>
          </div>
        )}
      </div>
    )
  }

  if (tab === 'terminal') {
    return (
      <div className="workspace-pane">
        <div className="workspace-bar">
          <span className="workspace-caption">Terminal</span>
          {ttydUrl && (
            <>
              <button className="ghost tiny" type="button" onClick={() => setReloadKey(k => k + 1)} title="Reload">↻</button>
              <button
                className="ghost tiny"
                type="button"
                onClick={() => { setTtydUrl(''); ; saveStored(TTYD_KEY, '') }}
                title="Disconnect"
              >
                ×
              </button>
            </>
          )}
        </div>
        {ttydUrl ? (
          <iframe
            key={`term-${reloadKey}`}
            className="workspace-frame"
            src={withWorkspaceAccess(ttydUrl, settings.username, settings.password, settings.accessToken)}
            title="Terminal"
            allow="clipboard-read; clipboard-write"
          />
        ) : (
          <div className="workspace-empty">
            <strong>Terminal</strong>
            <p className="hint">Paste your VPS ttyd URL above for an interactive shell, or watch live agent tool activity below.</p>
            <code>ttyd -W -p 7681 bash</code>
            {recentTools.length > 0 && (
              <ul className="workspace-log">
                {recentTools.map((tool, idx) => (
                  <li key={`${tool.id || tool.name}-${idx}`}>
                    <span>{tool.name}</span>
                    <em>{tool.status}</em>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </div>
    )
  }
}
