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
  /** Prefer this over browser credentials: an embedded frame cannot answer a prompt. */
  accessToken: string
}

const KEY = 'icyteru-workspace-settings'

export const EMPTY_WORKSPACE: WorkspaceSettings = {
  terminalUrl: '',
  screenUrl: '',
  username: '',
  password: '',
  accessToken: ''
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
      password: typeof parsed.password === 'string' ? parsed.password : '',
      accessToken: typeof parsed.accessToken === 'string' ? parsed.accessToken : ''
    }
  } catch {
    return { ...EMPTY_WORKSPACE }
  }
}

/**
 * Pull the copy kept in the app config dir (desktop) into localStorage.
 *
 * localStorage lives inside the WebView profile and is lost on a fresh install or
 * when a canary build sits beside the release, which made the user retype the
 * endpoints after every update. The file wins when it exists.
 */
export async function hydrateWorkspaceSettings(): Promise<boolean> {
  const bridge = typeof window !== 'undefined' ? window.icyteru : undefined
  if (!bridge?.workspaceLoad) return false
  try {
    const raw = await bridge.workspaceLoad()
    if (!raw.trim()) return false
    const parsed = JSON.parse(raw) as Partial<WorkspaceSettings>
    const next: WorkspaceSettings = {
      terminalUrl: typeof parsed.terminalUrl === 'string' ? parsed.terminalUrl : '',
      screenUrl: typeof parsed.screenUrl === 'string' ? parsed.screenUrl : '',
      username: '',
      password: '',
      accessToken: typeof parsed.accessToken === 'string' ? parsed.accessToken : ''
    }
    localStorage.setItem(KEY, JSON.stringify(next))
    return true
  } catch {
    return false
  }
}

export function saveWorkspaceSettings(settings: WorkspaceSettings): void {
  try {
    localStorage.setItem(KEY, JSON.stringify(settings))
  } catch {
    // Private mode / quota: the session still works with what is in memory.
  }
  const bridge = typeof window !== 'undefined' ? window.icyteru : undefined
  void bridge?.workspaceSave?.(JSON.stringify(settings))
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
    // Scale the remote desktop down to the pane instead of clipping it: a 1440×900
    // bot screen inside a narrow panel used to show only the top-left corner.
    if (!params.has('resize')) params.set('resize', 'scale')
    const rest = params.toString()
    parsed.search = `?${rest ? `${rest}&` : ''}path=${socketPath}`
    return parsed.toString()
  } catch {
    return target
  }
}

/**
 * Authenticate an embedded frame. A token in `?k=` is preferred: Chromium ignores
 * credentials embedded in a subframe URL, so that path renders a blank 401 page.
 */
export function withWorkspaceAccess(
  url: string,
  username: string,
  password: string,
  accessToken: string
): string {
  const target = normalizeWorkspaceUrl(url)
  if (!target) return target
  const token = accessToken.trim()
  if (!token) return withWorkspaceCredentials(target, username, password)
  try {
    const parsed = new URL(target)
    // Rebuild by hand: URLSearchParams would re-encode an existing noVNC `path`
    // (vnc/websockify -> vnc%2Fwebsockify) and break the socket URL.
    // Drop any pre-existing `k` (a saved URL may carry an empty one); nginx reads the
    // FIRST occurrence, so a leftover `?k=&k=real` authenticated as empty and 401'd.
    const kept = parsed.search
      .replace(/^\?/, '')
      .split('&')
      .filter(part => part && !/^k=/.test(part))
    kept.push(`k=${encodeURIComponent(token)}`)
    return `${parsed.origin}${parsed.pathname}?${kept.join('&')}`
  } catch {
    return target
  }
}

