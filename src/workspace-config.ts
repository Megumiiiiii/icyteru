/**
 * Workspace connection settings (ttyd terminal + noVNC screen), mirroring how the
 * gateway card works: one place to paste URL, username and password, saved on this
 * computer, and every workspace tab reuses it.
 *
 * Basic auth cannot be set as a header on an <iframe>, so the credentials go into
 * the URL authority. That is the only mechanism the embedded WebView honours, and
 * it is why the fields are stored together with the URL instead of a token.
 */

export interface WorkspaceSettings {
  terminalUrl: string
  screenUrl: string
  username: string
  password: string
}

const KEY = 'icyteru-workspace-settings'

export const EMPTY_WORKSPACE: WorkspaceSettings = {
  terminalUrl: '',
  screenUrl: '',
  username: '',
  password: ''
}

export function loadWorkspaceSettings(): WorkspaceSettings {
  try {
    const raw = localStorage.getItem(KEY)
    if (!raw) return { ...EMPTY_WORKSPACE }
    const parsed = JSON.parse(raw) as Partial<WorkspaceSettings>
    return {
      terminalUrl: typeof parsed.terminalUrl === 'string' ? parsed.terminalUrl : '',
      screenUrl: typeof parsed.screenUrl === 'string' ? parsed.screenUrl : '',
      username: typeof parsed.username === 'string' ? parsed.username : '',
      password: typeof parsed.password === 'string' ? parsed.password : ''
    }
  } catch {
    return { ...EMPTY_WORKSPACE }
  }
}

export function saveWorkspaceSettings(settings: WorkspaceSettings): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(settings))
  } catch {
    // Private mode / quota: the session still works with what is in memory.
  }
}

export function normalizeWorkspaceUrl(raw: string): string {
  const trimmed = raw.trim()
  if (!trimmed) return ''
  if (/^https?:\/\//i.test(trimmed)) return trimmed
  return `https://${trimmed}`
}

/** Put the saved credentials into a URL the WebView will authenticate with. */
export function withWorkspaceCredentials(url: string, username: string, password: string): string {
  const target = normalizeWorkspaceUrl(url)
  if (!target || !username.trim()) return target
  try {
    const parsed = new URL(target)
    if (parsed.username) return target
    parsed.username = username.trim()
    parsed.password = password
    return parsed.toString()
  } catch {
    return target
  }
}

/** noVNC needs its socket path when it is mounted under a prefix. */
export function withVncSocketPath(url: string): string {
  const target = normalizeWorkspaceUrl(url)
  if (!target) return target
  try {
    const parsed = new URL(target)
    if (!/\/$/.test(parsed.pathname) && !parsed.pathname.endsWith('.html')) return target
    const prefix = parsed.pathname.replace(/[^/]*$/, '')
    const params = new URLSearchParams(parsed.search)
    // A previously saved value may hold an encoded slash (%2F); decode and rebuild.
    const existing = params.get('path')
    const socketPath = existing
      ? existing.replace(/^\/+/, '')
      : `${prefix.replace(/^\//, '')}websockify`
    // noVNC reads `path` verbatim and appends it to the socket URL, so the slashes
    // must stay literal — URLSearchParams would send %2F and break the handshake.
    params.delete('path')
    if (!params.has('autoconnect')) params.set('autoconnect', 'true')
    const rest = params.toString()
    parsed.search = `?${rest ? `${rest}&` : ''}path=${socketPath}`
    return parsed.toString()
  } catch {
    return target
  }
}
