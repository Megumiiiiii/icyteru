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
    return (
      <div className="workspace-pane">
        <div className="workspace-bar">
          <span className="workspace-caption">Bot screen</span>
          {novncUrl && (
            <>
              <button className="ghost tiny" type="button" onClick={() => setReloadKey(k => k + 1)} title="Reload">↻</button>
              <button
                className="ghost tiny"
                type="button"
                onClick={() => { setNovncUrl(''); ; saveStored(NOVNC_KEY, '') }}
                title="Disconnect"
              >
                ×
              </button>
            </>
          )}
        </div>
        {novncUrl ? (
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
