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

export type WorkspaceTab = 'screen' | 'terminal' | 'browser'

const NOVNC_KEY = 'icyteru-workspace-novnc'
const TTYD_KEY = 'icyteru-workspace-ttyd'
const BROWSER_KEY = 'icyteru-workspace-browser'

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
  const [novncDraft, setNovncDraft] = useState(novncUrl)
  const [ttydUrl, setTtydUrl] = useState(() => readStored(TTYD_KEY, settings.terminalUrl))
  const [ttydDraft, setTtydDraft] = useState(ttydUrl)
  const [browserUrl, setBrowserUrl] = useState(() => readStored(BROWSER_KEY, 'https://example.com'))
  const [browserDraft, setBrowserDraft] = useState(browserUrl)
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
      setNovncDraft(settings.screenUrl)
    }
    if (!ttydUrl && settings.terminalUrl) {
      setTtydUrl(settings.terminalUrl)
      setTtydDraft(settings.terminalUrl)
    }
  }, [settings, novncUrl, ttydUrl])

  const externalLink = (url: string): string => withWorkspaceAccess(url, settings.username, settings.password, settings.accessToken)

  const recentTools = snapshot.transcript.messages
    .flatMap(message => message.tools)
    .slice(-12)
    .reverse()

  function applyNovnc(event: FormEvent) {
    event.preventDefault()
    const next = normalizeWorkspaceUrl(novncDraft)
    setNovncUrl(next)
    setNovncDraft(next)
    saveStored(NOVNC_KEY, next)
    setReloadKey(k => k + 1)
  }

  function applyTtyd(event: FormEvent) {
    event.preventDefault()
    const next = normalizeWorkspaceUrl(ttydDraft)
    setTtydUrl(next)
    setTtydDraft(next)
    saveStored(TTYD_KEY, next)
    setReloadKey(k => k + 1)
  }

  function applyBrowser(event: FormEvent) {
    event.preventDefault()
    const next = normalizeUrl(browserDraft) || 'https://example.com'
    setBrowserUrl(next)
    setBrowserDraft(next)
    saveStored(BROWSER_KEY, next)
    setReloadKey(k => k + 1)
  }

  if (tab === 'screen') {
    return (
      <div className="workspace-pane">
        <form className="workspace-bar" onSubmit={applyNovnc}>
          <input
            className="workspace-url"
            value={novncDraft}
            onChange={event => setNovncDraft(event.target.value)}
            placeholder="http://VPS-IP:6080/vnc.html?autoconnect=true"
            spellCheck={false}
          />
          <button className="ghost tiny" type="submit">Connect</button>
          {novncUrl && (
            <a
              className="ghost tiny"
              href={externalLink(withVncSocketPath(novncUrl))}
              title="Open in your browser (a frame cannot answer the sign-in prompt)"
            >
              Open ↗
            </a>
          )}
          {novncUrl && (
            <>
              <button className="ghost tiny" type="button" onClick={() => setReloadKey(k => k + 1)} title="Reload">↻</button>
              <button
                className="ghost tiny"
                type="button"
                onClick={() => { setNovncUrl(''); setNovncDraft(''); saveStored(NOVNC_KEY, '') }}
                title="Disconnect"
              >
                ×
              </button>
            </>
          )}
        </form>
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
            <strong>Bot screen (noVNC)</strong>
            <p className="hint">Paste your VPS noVNC URL above to stream the agent&apos;s live display right here.</p>
            <code>Xvfb :99 -screen 0 1280x800x24 &amp; x11vnc -display :99 -nopw -forever -shared &amp; websockify --web=/usr/share/novnc 6080 localhost:5900</code>
          </div>
        )}
      </div>
    )
  }

  if (tab === 'terminal') {
    return (
      <div className="workspace-pane">
        <form className="workspace-bar" onSubmit={applyTtyd}>
          <input
            className="workspace-url"
            value={ttydDraft}
            onChange={event => setTtydDraft(event.target.value)}
            placeholder="http://VPS-IP:7681"
            spellCheck={false}
          />
          <button className="ghost tiny" type="submit">Connect</button>
          {ttydUrl && (
            <a
              className="ghost tiny"
              href={externalLink(ttydUrl)}
              title="Open in your browser (a frame cannot answer the sign-in prompt)"
            >
              Open ↗
            </a>
          )}
          {ttydUrl && (
            <>
              <button className="ghost tiny" type="button" onClick={() => setReloadKey(k => k + 1)} title="Reload">↻</button>
              <button
                className="ghost tiny"
                type="button"
                onClick={() => { setTtydUrl(''); setTtydDraft(''); saveStored(TTYD_KEY, '') }}
                title="Disconnect"
              >
                ×
              </button>
            </>
          )}
        </form>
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
            <strong>Terminal (ttyd)</strong>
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

  return (
    <div className="workspace-pane">
      <form className="workspace-bar" onSubmit={applyBrowser}>
        <button className="ghost tiny" type="button" onClick={() => setReloadKey(k => k + 1)} title="Reload">↻</button>
        <input
          className="workspace-url"
          value={browserDraft}
          onChange={event => setBrowserDraft(event.target.value)}
          placeholder="https://example.com"
          spellCheck={false}
        />
        <button className="solid tiny" type="button" onClick={() => onGiveToAgent(browserUrl)}>
          Give to {snapshot.profileName}
        </button>
      </form>
      <iframe
        key={`browser-${reloadKey}`}
        className="workspace-frame"
        src={browserUrl}
        title="Browser"
      />
    </div>
  )
}
