import {
  buildCreateParams,
  buildGatewayHttpUrl,
  buildGatewayWsUrl,
  cookieHeaderFromSetCookie,
  detectAuthMode,
  historyFromRows,
  isTerminalSubagentStatus,
  normalizeMemory,
  normalizeModels,
  normalizeFallbackModels,
  modelIdsMatch,
  modelOptionsPath,
  pickSessionModel,
  normalizeSessions,
  normalizeSkills,
  sortSessions,
  mergeSessionRows,
  pickReconnectProfile,
  parseGatewayBase,
  pickSessionIds,
  resumeNeedsHistory,
  storedSubagentsFromRows,
  subagentsFromRoster,
  readCreateContract,
  questionFromControlEvent,
  redactSecrets,
  acceptAvatar,
  appendUser,
  applyGatewayEvent,
  applySubagentEvent,
  emptyTranscript,
  normalizeProfiles,
  type AgentProfile,
  type AuthDiscovery,
  type AuthMode,
  type CreateContract,
  type FallbackModelEntry,
  type GatewayEventFrame,
  type MemoryView,
  type OutgoingAttachment,
  type PendingQuestion,
  type ReplyToMeta,
  type RemoteApproval,
  type RemoteClarify,
  type SessionRow,
  type SessionInfo,
  type MemwikiData,
  type ProfileInsights,
  type StoredSubagentRow,
  type SubagentProgress,
  type Transcript
} from '../shared/protocol'
import { HermesSocket } from '../shared/gateway-socket'
import type { DesktopPreviewState, GroupDetail, GroupEventView, GroupMemberView, GroupSummary, QueuedMessage } from '../shared/snapshot'
import { connectionCardFromEvent, type ConnectionCard } from './connectionCard'

export interface ProbeResult {
  ok: boolean
  message: string
  version?: string
  wsUrl?: string
  protocols?: string[]
  mode?: AuthMode
}

class GatewayHttpError extends Error {
  constructor(readonly status: number, detail?: unknown) {
    super(typeof detail === 'string' && detail ? detail : `Hermes returned ${status}.`)
    this.name = 'GatewayHttpError'
  }
}

/** Credentials the user can bring to a gateway. Any field may be empty. */
export interface ConnectionCredentials {
  token: string
  username: string
  password: string
  method?: 'password' | 'token'
}

export function emptyCredentials(): ConnectionCredentials {
  return { token: '', username: '', password: '' }
}

const RPC_ERROR_HINTS: Record<string, string> = {
  not_found: 'sesi tidak ada di profil ini',
  profile_mismatch: 'sesi milik profil lain',
  permission_denied: 'tidak punya izin untuk aksi ini',
  invalid_params: 'gateway menolak parameternya',
  session_busy: 'sesi sedang sibuk',
  runtime_draining: 'gateway sedang restart',
  stale_generation: 'turn sudah berganti'
}

/** ``not_found`` alone tells nobody which call failed. Keep the code readable,
 *  add the method, the session and the profile it went to, and never the text. */
export function describeRpcError(method: string, params: Record<string, unknown>, error: unknown): string {
  const raw = (error instanceof Error ? error.message : String(error) || 'request failed').trim()
  const code = Object.keys(RPC_ERROR_HINTS).find(key => raw.toLowerCase().includes(key)) || ''
  const sessionId = typeof params.session_id === 'string' ? params.session_id : ''
  const profile = typeof params.profile === 'string' ? params.profile : ''
  const where = [
    method,
    sessionId && `sesi ${sessionId.length > 16 ? `${sessionId.slice(0, 14)}…` : sessionId}`,
    profile && `profil ${profile}`
  ].filter(Boolean).join(' · ')
  const hint = code ? RPC_ERROR_HINTS[code] : ''
  return hint ? `${raw} — ${hint} (${where})` : `${raw} (${where})`
}

export interface BackgroundProcess {
  id: string
  label: string
  status: 'running' | 'done' | 'failed'
  exitCode?: number | null
  rawStatus?: string
  detail?: string
  pid?: number
  startedAt?: number
}

interface LiveSession {
  live: string
  stored: string
  subscriptionId: string
  /** The profile this session lives in: a session-scoped call must name it, not
   *  whatever profile the UI happens to show now. */
  profile?: string
}

const ACTIVE_SESSION_KEY = 'icyteru.active-session.v1'

interface RememberedSession {
  url: string
  id: string
  profile?: string
}

export interface GatewayRef {
  id: string
  url: string
  token: string
  username: string
  password: string
  cookie: string
  label: string
}

export interface GatewayInput {
  id: string
  url: string
  token: string
  username?: string
  password?: string
}

export class HermesClient {
  private socket: HermesSocket | null = null
  private contract: CreateContract | null = null
  private profileName = 'Hermes'
  private avatar = ''
  private profiles: AgentProfile[] = []
  private gateways: GatewayRef[] = []
  private activeProfile = 'default'
  private activeGatewayId = 'primary'
  private version = ''
  private live: LiveSession | null = null
  /** The Settings toggle; re-applied to every session this client opens. */
  private reasoningVisible = false
  private rowRefreshTimer: number | null = null
  private transcript: Transcript = emptyTranscript()
  private sessions: SessionRow[] = []
  private question: PendingQuestion | null = null
  private connectionCard: ConnectionCard | null = null
  private queued: QueuedMessage[] = []
  private queuePoll: ReturnType<typeof setInterval> | null = null
  private queuePolling = false
  private clarifyPoll: ReturnType<typeof setInterval> | null = null
  private clarifyPolling = false
  private sessionPoll: ReturnType<typeof setInterval> | null = null
  private sessionPolling = false
  private profilePollTick = 0
  private groups: GroupSummary[] = []
  private groupsError = ''
  private activeGroupId = ''
  private activeGroup: GroupDetail | null = null
  private groupSending = false
  private groupPoll: ReturnType<typeof setInterval> | null = null
  private groupSyncing = false
  private desktopPreview: DesktopPreviewState | null = null
  private subagentPoll: ReturnType<typeof setInterval> | null = null
  private subagentPolling = false
  private subagentEmptyPolls = 0
  private remoteClarifies: RemoteClarify[] = []
  private remoteApprovals: RemoteApproval[] = []
  private subagents: SubagentProgress[] = []
  /** Delegated children the store knows for the open chat (survives a reload). */
  private storedSubagents: StoredSubagentRow[] = []
  private executionGeneration = 0
  private turnAdmissionId = ''
  private tokenWindow: Array<{ t: number; chars: number }> = []
  private usageTokensPerSecond: number | null = null
  private revision = 0
  private openEpoch = 0
  private openingEpoch = 0
  private profileEpoch = 0
  private pendingModelConfirmation: { sessionId: string; model: string; provider: string; token: string } | null = null
  private wsUrl = ''
  private protocols: string[] = []
  private baseUrl = ''
  private token = ''
  private username = ''
  private password = ''
  private cookie = ''
  private authMode: AuthMode = 'none'
  private loginProvider = 'basic'
  private readonly browser = typeof window !== 'undefined' && !('__ICYTERU_NATIVE_TRANSPORT__' in globalThis)
  private listStyle: 'picker' | 'plain' = 'picker'
  private reconnecting = false
  private reconnectMerge = false
  private contextLimitCache = 0
  private readonly transcriptCache = new Map<string, { transcript: Transcript; live: string; stored: string; executionGeneration: number; revision: number }>()
  private readonly profileSessionsCache = new Map<string, SessionRow[]>()
  private readonly profileSideCache = new Map<string, typeof HermesClient.prototype.side>()
  private readonly sessionsRefreshInFlight = new Map<string, Promise<void>>()
  lastError = ''

  constructor(private readonly emit: () => void) {}

  get state() {
    return {
      profileName: this.profileName,
      avatar: this.avatar,
      profiles: this.profiles,
      activeProfile: this.activeProfile,
      activeGatewayId: this.activeGatewayId,
      gateways: this.gateways.map(gateway => ({ id: gateway.id, url: gateway.url, label: gateway.label })),
      authMode: this.authMode,
      version: this.version,
      transcript: this.transcript,
      hydratingHistory: Boolean(this.historyHydration) || (this.openingEpoch > 0 && this.openingEpoch === this.openEpoch),
      hasMoreHistory: this.historyHasMore || Boolean(
        this.live && this.transcript.messages.length > 0 && this.sessions.some(
          s => (s.id === this.live?.stored || s.id === this.live?.live)
            && (s.messageCount || 0) > Math.max(this.historyLoadedRows, this.transcript.messages.length)
        )
      ),
      loadingEarlierHistory: this.loadingEarlier,
      sessions: this.sessions,
      question: this.question,
      connectionCard: this.connectionCard,
      remoteClarifies: this.remoteClarifies,
      remoteApprovals: this.remoteApprovals,
      subagents: this.subagents,
      storedSubagents: this.storedSubagents,
      queued: this.queued.filter(entry => entry.sessionId === this.live?.stored),
      groups: this.groups,
      groupsError: this.groupsError,
      activeGroupId: this.activeGroupId,
      activeGroup: this.activeGroup,
      groupSending: this.groupSending,
      desktopPreview: this.desktopPreview,
      connected: Boolean(this.socket?.isOpen),
      activeSessionId: this.live?.stored || '',
      side: this.side
    }
  }

  /** Credentials for host-side work (notification polling); never rendered. */
  get authSnapshot(): { baseUrl: string; token: string; cookie: string } {
    return { baseUrl: this.baseUrl, token: this.token, cookie: this.cookie }
  }

  /** WebViews keep the cookie jar themselves; Electron main needs explicit headers. */
  private authFetch(url: string, init: RequestInit = {}): Promise<Response> {
    return this.browser ? fetch(url, { ...init, credentials: 'include' }) : fetch(url, init)
  }

  /** Read the public gateway probe and work out which login fields to show. */
  async discover(baseUrl: string): Promise<AuthDiscovery> {
    let status: unknown
    try {
      const response = await this.authFetch(buildGatewayHttpUrl(baseUrl, '/api/status'))
      if (!response.ok) {
        return { ok: false, message: `The gateway status check returned ${response.status}.`, mode: 'unknown', authRequired: false, providers: [] }
      }
      status = await response.json()
    } catch (error) {
      return { ok: false, message: error instanceof Error ? error.message : 'Could not reach the gateway.', mode: 'unknown', authRequired: false, providers: [] }
    }
    const body = asRecord(status)
    const mode = detectAuthMode(status)
    const providers = Array.isArray(body.auth_providers)
      ? body.auth_providers.filter((name): name is string => typeof name === 'string')
      : []
    const messages: Record<AuthMode, string> = {
      none: 'This gateway is open. No login is needed.',
      token: 'This gateway asks for a session token.',
      password: 'This gateway asks for a username and password.',
      either: 'This gateway accepts a session token or a username and password.',
      unknown: 'This gateway requires login but did not say how. Try a session token or username and password.'
    }
    return {
      ok: true,
      message: messages[mode],
      mode,
      authRequired: body.auth_required === true,
      providers
    }
  }

  async probe(baseUrl: string, creds: ConnectionCredentials): Promise<ProbeResult> {
    const before = {
      baseUrl: this.baseUrl,
      token: this.token,
      username: this.username,
      password: this.password,
      cookie: this.cookie,
      authMode: this.authMode,
      loginProvider: this.loginProvider
    }
    try {
      const discovery = await this.discover(baseUrl)
      if (!discovery.ok) return { ok: false, message: discovery.message, mode: discovery.mode }
      await this.prepare(baseUrl, creds, discovery.mode, discovery.providers)
      const status = await this.readStatus(baseUrl)
      const mode = this.authMode
      // A probe must never attach its socket to the live transcript or replace the
      // credentials of the gateway that is already connected.
      const dial = await this.openSocket(baseUrl, '', true, false)
      return {
        ok: true,
        message: `Connected to Hermes ${status.version || ''}.`.replace('Hermes .', 'Hermes.').replace('Hermes .', 'Hermes') + ` (${authModeHint(mode)})`,
        version: status.version,
        wsUrl: dial.wsUrl,
        protocols: dial.protocols,
        mode
      }
    } finally {
      this.baseUrl = before.baseUrl
      this.token = before.token
      this.username = before.username
      this.password = before.password
      this.cookie = before.cookie
      this.authMode = before.authMode
      this.loginProvider = before.loginProvider
    }
  }

  private sameGateway(a: string, b: string): boolean {
    return a.replace(/\/+$/, '') === b.replace(/\/+$/, '')
  }

  private rememberedSession(): RememberedSession | null {
    if (typeof localStorage === 'undefined') return null
    try {
      const parsed = JSON.parse(localStorage.getItem(ACTIVE_SESSION_KEY) || '') as Partial<RememberedSession>
      return typeof parsed.url === 'string' && typeof parsed.id === 'string' && parsed.id
        ? {
          url: parsed.url,
          id: parsed.id,
          ...(typeof parsed.profile === 'string' && parsed.profile ? { profile: parsed.profile } : {})
        }
        : null
    } catch {
      return null
    }
  }

  private rememberSession(id: string): void {
    if (!id || !this.baseUrl || typeof localStorage === 'undefined') return
    try {
      localStorage.setItem(ACTIVE_SESSION_KEY, JSON.stringify({
        url: this.baseUrl,
        id,
        ...(this.activeProfile ? { profile: this.activeProfile } : {})
      }))
    } catch {
      // Private mode/quota: reconnect still works in-memory.
    }
  }

  private forgetSession(): void {
    if (typeof localStorage === 'undefined') return
    try { localStorage.removeItem(ACTIVE_SESSION_KEY) } catch { /* ignore */ }
  }

  async connect(baseUrl: string, creds: ConnectionCredentials, extras: GatewayInput[] = []): Promise<void> {
    // A reconnect tears the socket down in connectInner(), so remember the
    // session the user was reading before that happens. Keep it in
    // localStorage too: Android can recreate the WebView while the socket is
    // down, losing the in-memory live id.
    const remembered = this.rememberedSession()
    const sameLive = Boolean(this.live && this.sameGateway(this.baseUrl, baseUrl))
    const sameRemembered = Boolean(!sameLive && remembered && this.sameGateway(remembered.url, baseUrl))
    const sessionToRestore = sameLive
      ? (this.live!.stored || this.live!.live)
      : sameRemembered
        ? remembered!.id
        : ''
    const profileToRestore = sameLive
      ? this.activeProfile
      : sameRemembered && remembered?.profile
        ? remembered.profile
        : this.activeProfile
    const sameGateway = Boolean(this.baseUrl && this.sameGateway(this.baseUrl, baseUrl))
    if (sameGateway) this.cacheActiveTranscript()
    this.reconnecting = true
    this.reconnectMerge = Boolean(sameGateway && this.sessions.length > 0)
    try {
      await this.connectInner(baseUrl, creds, extras, profileToRestore, sameGateway)
      if (sessionToRestore) {
        await this.openSession(sessionToRestore).catch(() => undefined)
      }
    } finally {
      this.reconnecting = false
      this.reconnectMerge = false
    }
  }

  private async connectInner(baseUrl: string, creds: ConnectionCredentials, extras: GatewayInput[] = [], previousProfile = this.activeProfile, preserveView = false): Promise<void> {
    this.disconnect(preserveView)
    const discovery = await this.discover(baseUrl)
    if (!discovery.ok) throw new Error(discovery.message)
    await this.prepare(baseUrl, creds, discovery.mode, discovery.providers)
    const primary = gatewayRef('primary', baseUrl, this.token, this.username, this.password, this.cookie)
    this.gateways = [primary, ...extras.map(extra => gatewayRef(extra.id, extra.url, extra.token, extra.username || '', extra.password || '', ''))]
    this.activeGatewayId = primary.id
    this.baseUrl = primary.url
    const status = await this.readStatus(this.baseUrl)
    this.version = status.version
    const dial = await this.openSocket(this.baseUrl)
    this.wsUrl = dial.wsUrl
    this.protocols = dial.protocols
    this.socket = dial.socket
    await this.afterReady()
    await this.refreshRoster()
    const home = pickReconnectProfile(this.profiles.filter(profile => profile.gatewayId === primary.id), primary.id, previousProfile)
      || this.profiles.find(profile => profile.gatewayId === primary.id && profile.name === 'default')
      || this.profiles.find(profile => profile.gatewayId === primary.id)
      || this.profiles[0]
    if (home) this.applyProfile(home)
    await this.refreshSideData()
    await this.refreshSessions()
    this.startClarifyPolling()
    this.startSessionPolling()
    this.resumeQueuePolling()
  }

  async setExtraGateways(extras: GatewayInput[]): Promise<void> {
    const primary = this.gateways.find(gateway => gateway.id === 'primary')
    if (!primary) return
    this.gateways = [primary, ...extras.map(extra => gatewayRef(extra.id, extra.url, extra.token, extra.username || '', extra.password || '', ''))]
    await this.refreshRoster()
  }

  /**
   * Install the credentials for this connection. A gateway that advertises a
   * password provider gets a POST to /auth/password-login; the Set-Cookie
   * values are replayed on every later REST call and used to mint a WS ticket.
   */
  private async prepare(baseUrl: string, creds: ConnectionCredentials, mode: AuthMode, providers: string[] = []): Promise<void> {
    this.token = (creds.token || '').trim()
    this.username = (creds.username || '').trim()
    this.password = creds.password || ''
    this.cookie = ''
    this.authMode = mode
    this.loginProvider = providers.includes('basic') ? 'basic' : providers.includes('password') ? 'password' : 'basic'
    // The sign-in form lets the user pick one method explicitly. Only that
    // credential is used, so a saved token cannot silently override a password.
    const wanted = creds.method
      || (mode === 'token' ? 'token' : mode === 'password' ? 'password' : '')
      || (this.username && this.password ? 'password' : this.token ? 'token' : '')
    if (wanted === 'password') {
      if (!this.username || !this.password) throw new Error('Enter the username and password for this gateway.')
      await this.passwordLogin(baseUrl)
      return
    }
    if (wanted === 'token') {
      if (!this.token) throw new Error('Enter the session token for this gateway.')
      this.authMode = 'token'
      return
    }
    if (mode === 'password' || mode === 'either' || mode === 'unknown') {
      throw new Error('Choose password or session token for this gateway.')
    }
  }

  private async passwordLogin(baseUrl: string): Promise<void> {
    const response = await this.authFetch(buildGatewayHttpUrl(baseUrl, '/auth/password-login'), {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ provider: this.loginProvider, username: this.username, password: this.password })
    })
    if (!response.ok) {
      if (response.status === 401) throw new Error('Hermes refused that username or password.')
      if (response.status === 429) throw new Error('Too many login attempts. Try again shortly.')
      if (response.status === 404) throw new Error('This gateway does not offer password login.')
      throw new Error(`Hermes rejected the login (${response.status}).`)
    }
    const header = response.headers as Headers & { getSetCookie?: () => string[] }
    // Set-Cookie is a forbidden response header, so a Response built by the Tauri
    // transport shim carries the cookies under x-icyteru-set-cookie instead.
    // Chromium and WebKit still expose getSetCookie(), which answers an empty list
    // here, so an empty result must fall through to the alternate header.
    const nativeCookies = typeof header.getSetCookie === 'function' ? header.getSetCookie() : []
    const values = nativeCookies.length
      ? nativeCookies
      : (header.get('x-icyteru-set-cookie') || header.get('set-cookie') || '').split(/,(?=[^;]+=)/)
    this.cookie = cookieHeaderFromSetCookie(values)
    if (!this.cookie && this.browser) {
      // Browsers and WebViews forbid JS from reading Set-Cookie. The platform
      // cookie jar keeps the session; prove it with an authenticated read.
      const check = await this.authFetch(buildGatewayHttpUrl(baseUrl, '/api/auth/me'))
      if (!check.ok) {
        throw new Error('Hermes signed you in, but this device did not keep the session. Use the Token tab, or allow cookies for this gateway.')
      }
      this.cookie = 'browser-session'
      return
    }
    if (!this.cookie) throw new Error('Hermes signed you in but sent back no session cookie.')
  }

  /** A cookie can expire while the app stays open; one fresh login is enough. */
  private async renewSession(): Promise<boolean> {
    if (!this.username || !this.password || !this.baseUrl) return false
    try {
      await this.passwordLogin(this.baseUrl)
      return true
    } catch {
      return false
    }
  }

  private hasCredential(): boolean {
    return Boolean(this.token || this.cookie)
  }

  async selectProfile(gatewayId: string, name: string): Promise<void> {
    const gateway = this.gateways.find(item => item.id === gatewayId)
    const profile = this.profiles.find(item => item.gatewayId === gatewayId && item.name === name)
    if (!gateway || !profile) throw new Error('That Hermes profile is not on this gateway.')
    if (this.activeGatewayId === gateway.id && this.activeProfile === profile.name && this.socket?.isOpen) {
      return
    }
    this.cacheActiveProfileState()
    if (this.activeGatewayId !== gateway.id || !this.socket?.isOpen) {
      await this.activateGateway(gateway)
    }
    const targetKey = this.profileCacheKey(gateway.id, profile.name)
    const cachedSessions = this.profileSessionsCache.get(targetKey)
    const cachedSide = this.profileSideCache.get(targetKey)
    // Never show the previous profile's rows while the new profile's list is
    // loading, and never let a late response from that previous profile win.
    this.listStyle = 'picker'
    this.applyProfile(profile)
    this.sessions = cachedSessions ? [...cachedSessions] : []
    if (cachedSide) {
      this.side = { ...cachedSide, reasoning: '', tokensPerSecond: null }
    }
    this.emit()
    await this.newChat(false)
    await Promise.all([
      this.refreshSessions(),
      this.refreshSideData()
    ])
  }

  async setPinned(gatewayId: string, name: string, pinned: boolean): Promise<void> {
    const profile = this.profiles.find(item => item.gatewayId === gatewayId && item.name === name)
    if (!profile) return
    if (this.activeGatewayId !== gatewayId || !this.socket?.isOpen) {
      const gateway = this.gateways.find(item => item.id === gatewayId)
      if (!gateway) return
      await this.activateGateway(gateway)
    }
    const meta = { ...profile.botMeta, pinned }
    const result = await this.tryRpc('profiles.configure', { name, ui_meta: { 'hermes-bots': meta } })
    if (!result.ok) throw new Error(result.error || 'Hermes did not save the pin.')
    await this.refreshRoster()
  }

  async setProfileHidden(gatewayId: string, name: string, hidden: boolean): Promise<void> {
    const profile = this.profiles.find(item => item.gatewayId === gatewayId && item.name === name)
    if (!profile) return
    if (hidden && this.profiles.filter(item => !item.hidden).length <= 1) {
      throw new Error('Keep at least one visible agent.')
    }
    if (this.activeGatewayId !== gatewayId || !this.socket?.isOpen) {
      const gateway = this.gateways.find(item => item.id === gatewayId)
      if (!gateway) return
      await this.activateGateway(gateway)
    }
    const meta = { ...profile.botMeta, hidden }
    const result = await this.tryRpc('profiles.configure', { name, ui_meta: { 'hermes-bots': meta } })
    if (!result.ok) throw new Error(result.error || 'Hermes did not save the agent visibility.')
    await this.refreshRoster()
    if (hidden && this.activeGatewayId === gatewayId && this.activeProfile === name) {
      const next = this.profiles.find(item => !item.hidden)
      if (next) await this.selectProfile(next.gatewayId, next.name)
    }
  }

  async createProfile(label: string): Promise<void> {
    const title = label.trim()
    const name = title.toLowerCase().replace(/[^a-z0-9_-]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 64)
    if (!/^[a-z0-9]/.test(name)) throw new Error('Use a name made of letters and numbers, such as scout.')
    const created = await this.tryRpc('profiles.create', { name })
    if (!created.ok) await this.postJson('/api/profiles', { name })
    if (title && title !== name) {
      await this.tryRpc('profiles.configure', { name, ui_meta: { 'hermes-bots': { title } } })
    }
    await this.refreshRoster()
    const profile = this.profiles.find(item => item.name === name && item.gatewayId === this.activeGatewayId)
    if (profile) await this.selectProfile(profile.gatewayId, profile.name)
  }

  disconnect(preserveView = false): void {
    this.openEpoch += 1
    this.openingEpoch = 0
    if (this.queuePoll) clearInterval(this.queuePoll)
    this.queuePoll = null
    this.queuePolling = false
    if (this.clarifyPoll) clearInterval(this.clarifyPoll)
    this.clarifyPoll = null
    this.clarifyPolling = false
    if (this.sessionPoll) clearInterval(this.sessionPoll)
    this.sessionPoll = null
    this.sessionPolling = false
    this.stopGroupPolling()
    this.stopSubagentPolling()
    this.socket?.close()
    this.socket = null
    this.resetTokenRate()
    if (preserveView) {
      // Same-gateway reconnect: keep the visible transcript and caches intact
      // so a brief network drop never blanks the chat or flashes a loading screen.
      if (this.live) this.live = { ...this.live, subscriptionId: '' }
      return
    }
    this.remoteClarifies = []
    this.remoteApprovals = []
    this.subagents = []
    this.storedSubagents = []
    this.live = null
    this.question = null
    this.transcript = emptyTranscript()
    this.activeGroupId = ''
    this.activeGroup = null
    this.transcriptCache.clear()
    this.profileSessionsCache.clear()
    this.profileSideCache.clear()
  }

  private startClarifyPolling(): void {
    if (this.clarifyPoll) return
    void this.refreshRemotePrompts()
    this.clarifyPoll = setInterval(() => {
      void this.refreshRemotePrompts()
    }, 4000)
  }

  /**
   * Poll the live session feed so History activity dots appear and clear for
   * background sessions (Telegram, Discord, other local tabs) without waiting
   * for a turn to finish.
   */
  private startSessionPolling(): void {
    if (this.sessionPoll) return
    this.sessionPoll = setInterval(() => {
      void this.refreshLiveSessions()
    }, 5000)
    ;(this.sessionPoll as unknown as { unref?: () => void }).unref?.()
  }

  private async refreshLiveSessions(): Promise<void> {
    if (this.sessionPolling || this.reconnecting || !this.socket?.isOpen) return
    this.sessionPolling = true
    const profile = this.activeProfile
    const gatewayId = this.activeGatewayId
    const epoch = this.profileEpoch
    try {
      const params = this.listStyle === 'picker' ? { limit: 200, picker: true } : { limit: 200 }
      const listed = await this.listSessions(params)
      if (!listed.ok) return
      if (this.activeProfile !== profile || this.activeGatewayId !== gatewayId || this.profileEpoch !== epoch) return
      const liveRows = sortSessions(normalizeSessions(listed.value))
      const merged = sortSessions(mergeSessionRows(this.sessions, liveRows))
      const next = this.clearUnconfirmedRunning(merged, liveRows)
      let changed = false
      if (!sessionsActivityEqual(this.sessions, next)) {
        this.sessions = next
        this.profileSessionsCache.set(this.profileCacheKey(), [...next])
        changed = true
      }
      // Keep the active profile's running dot in sync with its live sessions.
      const activeHasRunning = next.some(row => row.running)
      for (const p of this.profiles) {
        if (p.gatewayId === gatewayId && p.name === profile && Boolean(p.running) !== activeHasRunning) {
          p.running = activeHasRunning
          changed = true
        }
      }
      // Periodically refresh running state for all other profiles on this gateway so
      // multiple working agents show their green dots in the sidebar simultaneously.
      this.profilePollTick = (this.profilePollTick + 1) % 2
      if (this.profilePollTick === 0 && this.profiles.length > 1 && this.socket?.isOpen) {
        const listedProfiles = await this.socket.request('profiles.list', { include_sessions: true }).catch(() => null)
        if (listedProfiles && this.activeGatewayId === gatewayId && this.profileEpoch === epoch) {
          const freshProfiles = normalizeProfiles(listedProfiles, gatewayId)
          const runningByName = new Map(freshProfiles.map(fp => [fp.name, Boolean(fp.running)]))
          for (const p of this.profiles) {
            if (p.gatewayId !== gatewayId || p.name === profile) continue
            const nextRunning = runningByName.get(p.name)
            if (typeof nextRunning === 'boolean' && Boolean(p.running) !== nextRunning) {
              p.running = nextRunning
              changed = true
            }
          }
        }
      }
      if (changed) this.emit()
    } catch {
      // Transient poll errors never clear the working History list.
    } finally {
      this.sessionPolling = false
    }
  }

  private startSubagentPolling(): void {
    if (this.subagentPoll || !this.live || !this.socket?.isOpen) return
    this.subagentEmptyPolls = 0
    void this.refreshSubagents()
    this.subagentPoll = setInterval(() => {
      void this.refreshSubagents()
    }, 2000)
    const handle = this.subagentPoll as unknown as { unref?: () => void }
    if (typeof handle.unref === 'function') handle.unref()
  }

  private stopSubagentPolling(): void {
    if (this.subagentPoll) clearInterval(this.subagentPoll)
    this.subagentPoll = null
    this.subagentEmptyPolls = 0
  }

  /**
   * `subagent.list` is the source of truth for turns whose route does not
   * publish subagent.* events (for example a Telegram session opened in
   * Icyteru). Poll while a delegated tool is active and fold the rows into the
   * same card state the event path uses.
   */
  private async refreshSubagents(): Promise<void> {
    if (this.subagentPolling || !this.live || !this.socket?.isOpen) return
    this.subagentPolling = true
    const liveId = this.live.live
    try {
      const payload = asRecord(await this.rpc('subagent.list', this.scope({ session_id: liveId })))
      if (this.live?.live !== liveId) return
      const rows = Array.isArray(payload.subagents) ? payload.subagents : []
      const mapped = rows.flatMap(item => {
        const row = asRecord(item)
        const id = typeof row.subagent_id === 'string' ? row.subagent_id : ''
        if (!id) return []
        return [this.subagentFromList(id, row)]
      })
      if (!mapped.length) {
        // The list endpoint contains live children only. Allow one empty poll
        // for the spawn/list registration race; a second consecutive miss is
        // the authoritative completion signal and must remove stale rows.
        this.subagentEmptyPolls += 1
        if (this.subagentEmptyPolls < 2) return
        const changed = this.subagents.length > 0
        this.subagents = []
        this.stopSubagentPolling()
        if (changed) this.emit()
        return
      }
      this.subagentEmptyPolls = 0
      const previousById = new Map(this.subagents.map(item => [item.id, item]))
      const byId = new Map<string, SubagentProgress>()
      for (const item of mapped) {
        const previous = previousById.get(item.id)
        byId.set(item.id, previous
          ? {
            ...previous,
            ...item,
            status: isTerminalSubagentStatus(previous.status) ? previous.status : item.status,
            goal: item.goal || previous.goal,
            taskCount: previous.taskCount || item.taskCount,
            taskIndex: previous.taskIndex || item.taskIndex,
            toolsets: item.toolsets.length ? item.toolsets : previous.toolsets,
            lastText: item.lastText || previous.lastText
          }
          : item)
      }
      this.subagents = [...byId.values()]
      this.emit()
      if (mapped.every(item => isTerminalSubagentStatus(item.status))) {
        this.stopSubagentPolling()
      }
    } catch {
      // Older gateways may not expose subagent.list; event state still works.
      this.stopSubagentPolling()
    } finally {
      this.subagentPolling = false
    }
  }

  private subagentFromList(id: string, row: Record<string, unknown>): SubagentProgress {
    const text = typeof row.last_tool === 'string' ? row.last_tool : ''
    const status = typeof row.status === 'string' && row.status ? row.status : 'running'
    const startedRaw = Number(row.started_at)
    const startedAt = Number.isFinite(startedRaw) && startedRaw > 0
      ? (startedRaw > 1e12 ? startedRaw : startedRaw * 1000)
      : Date.now()
    const toolsets = Array.isArray(row.toolsets) ? row.toolsets.map(item => String(item)) : []
    return {
      id,
      goal: typeof row.goal === 'string' ? row.goal : '',
      status,
      taskIndex: Math.max(0, Number(row.task_index) || 0),
      taskCount: Math.max(1, Number(row.task_count) || 1),
      parentId: typeof row.parent_id === 'string' ? row.parent_id : '',
      childSessionId: typeof row.child_session_id === 'string' ? row.child_session_id : '',
      delegationId: typeof row.delegation_id === 'string' ? row.delegation_id : '',
      depth: Number(row.depth) || 0,
      model: typeof row.model === 'string' ? row.model : '',
      toolCount: Number(row.tool_count) || 0,
      toolsets,
      lastText: text,
      toolName: typeof row.last_tool === 'string' ? row.last_tool : '',
      activity: text ? 'tool' : status === 'queued' ? 'spawn' : 'progress',
      startedAt,
      updatedAt: Date.now(),
      durationSeconds: 0,
      summary: '',
      inputTokens: 0,
      outputTokens: 0,
      apiCalls: 0
    }
  }

  private async refreshRemotePrompts(): Promise<void> {
    if (this.clarifyPolling || !this.socket?.isOpen) return
    this.clarifyPolling = true
    try {
      const [clarifyPayload, approvalPayload] = await Promise.all([
        this.getJson('/api/plugins/icyteru-push/pending-clarify'),
        this.getJson('/api/plugins/icyteru-push/pending-approvals')
      ])
      const clarifyRows = asRecord(clarifyPayload).pending
      const approvalRows = asRecord(approvalPayload).pending
      const nextClarifies: RemoteClarify[] = (Array.isArray(clarifyRows) ? clarifyRows : []).map(item => {
        const row = asRecord(item)
        return {
          clarifyId: String(row.clarify_id || ''),
          sessionKey: String(row.session_key || ''),
          question: String(row.question || ''),
          choices: Array.isArray(row.choices) ? row.choices.map(choice => String(choice)) : [],
          multiSelect: Boolean(row.multi_select),
          awaitingText: Boolean(row.awaiting_text)
        }
      }).filter(item => item.clarifyId && item.question)
      const nextApprovals: RemoteApproval[] = (Array.isArray(approvalRows) ? approvalRows : []).map(item => {
        const row = asRecord(item)
        return {
          sessionKey: String(row.session_key || ''),
          requestId: String(row.request_id || ''),
          command: String(row.command || ''),
          description: String(row.description || ''),
          allowSession: Boolean(row.allow_session),
          allowPermanent: Boolean(row.allow_permanent),
          smartDenied: Boolean(row.smart_denied),
          denyOnly: Boolean(row.card_deny_only)
        }
      }).filter(item => item.sessionKey && item.requestId)
      const before = JSON.stringify([this.remoteClarifies, this.remoteApprovals])
      const after = JSON.stringify([nextClarifies, nextApprovals])
      if (before !== after) {
        this.remoteClarifies = nextClarifies
        this.remoteApprovals = nextApprovals
        this.emit()
      }
    } catch {
      // The bridge routes are absent until the gateway is restarted after the plugin update.
    } finally {
      this.clarifyPolling = false
    }
  }

  /** Answer a manage_connections card: per-row outcomes, or Continue with the live state. */
  async respondConnection(
    opId: string,
    targets: Array<{ name: string; status: 'approved' | 'skipped'; env?: Record<string, string> }>,
    settledBy?: 'continue'
  ): Promise<void> {
    const live = this.live?.live
    if (!live || !opId) return
    await this.rpc('connection.respond', {
      owner: { type: 'session', session_id: live },
      op_id: opId,
      result: { targets, settled_by: settledBy ?? null }
    })
    if (settledBy && this.connectionCard?.opId === opId) {
      // Keep the card on screen, marked settled: dropping it the instant Continue lands looked
      // like a bug, and hid the fact that nothing was actually connected.
      this.connectionCard = { ...this.connectionCard, settled: true, settledBy }
      this.emit()
    }
  }

  /** Re-read an open operation. The gateway reaps it once it settles, and a browser leg can
   *  finish the work without the card hearing an update — so the card asks, and closes itself
   *  when there is nothing left to answer. */
  async refreshConnectionCard(opId: string): Promise<void> {
    const live = this.live?.live
    if (!live || !opId || this.connectionCard?.opId !== opId) return
    const result = await this.rpc('connectors.operation.status', {
      owner: { type: 'session', session_id: live },
      op_id: opId
    }).catch(() => null)
    if (this.connectionCard?.opId !== opId) return
    if (!result) {
      // A reaped op ends an *open* card; a settled one is only reporting its outcome.
      if (!this.connectionCard.settled) {
        this.connectionCard = null
        this.emit()
      }
      return
    }
    const next = connectionCardFromEvent(this.connectionCard, 'connection.update', result)
    if (next !== this.connectionCard) {
      this.connectionCard = next
      this.emit()
    }
  }

  dismissConnectionCard(opId: string): void {
    if (this.connectionCard && this.connectionCard.opId !== opId) return
    this.connectionCard = null
    this.emit()
  }

  async answerRemoteClarify(clarifyId: string, answer: string): Promise<void> {
    await this.postJson('/api/plugins/icyteru-push/answer-clarify', { clarify_id: clarifyId, answer })
    this.remoteClarifies = this.remoteClarifies.filter(item => item.clarifyId !== clarifyId)
    this.emit()
  }

  async answerRemoteApproval(sessionKey: string, requestId: string, choice: string, reason = '', commandDigest = ''): Promise<void> {
    const body: Record<string, unknown> = { session_key: sessionKey, request_id: requestId, choice }
    if (reason.trim()) body.reason = reason.trim()
    if (commandDigest.trim()) body.command_digest = commandDigest.trim()
    await this.postJson('/api/plugins/icyteru-push/answer-approval', body)
    this.remoteApprovals = this.remoteApprovals.filter(item => item.requestId !== requestId || item.sessionKey !== sessionKey)
    this.emit()
  }

  async testApproval(): Promise<{ ok: boolean; session_id: string }> {
    return await this.postJson('/api/plugins/icyteru-push/test-approval', {}) as { ok: boolean; session_id: string }
  }

  /** Register an Android FCM token through the authenticated client, not a raw fetch. */
  async registerPush(token: string, appVersion: string): Promise<void> {
    await this.postJson('/api/plugins/icyteru-push/register', {
      token,
      platform: 'android',
      app_version: appVersion
    })
  }

  /** Remove this device from the gateway's push store before forgetting it. */
  async unregisterPush(token: string): Promise<void> {
    await this.postJson('/api/plugins/icyteru-push/unregister', { token })
  }

  /** Recent gateway notifications for desktop clients (Android uses FCM). */
  async notificationFeed(since: number): Promise<Array<{ at: number; title: string; body: string; session_id: string }>> {
    try {
      const payload = await this.getJson(`/api/plugins/icyteru-push/events?since=${encodeURIComponent(String(since))}`)
      const body = asRecord(payload)
      if (!Array.isArray(body.events)) return []
      return body.events.flatMap(item => {
        const event = asRecord(item)
        const at = Number(event.at)
        if (!Number.isFinite(at)) return []
        return [{
          at,
          title: typeof event.title === 'string' ? event.title : 'Icyteru',
          body: typeof event.body === 'string' ? event.body : '',
          session_id: typeof event.session_id === 'string' ? event.session_id : ''
        }]
      })
    } catch {
      return []
    }
  }

  /** Build the authenticated media URL for a MEDIA: path. */
  mediaUrl(path: string): string {
    return buildGatewayHttpUrl(this.baseUrl, `/api/plugins/icyteru-push/media?path=${encodeURIComponent(path)}`)
  }

  /** Fetch an authenticated MEDIA: file and return it as a data URL. */
  async mediaData(path: string): Promise<string> {
    const base = this.mediaUrl(path)
    // Cache-bust mutable JSON feeds (e.g. house-news.json / house-weather.json) so WebView2
    // and proxies never serve a stale snapshot when the user clicks Refresh.
    const url = path.endsWith('.json') ? `${base}&_=${Date.now()}` : base
    const response = await this.authFetch(url, { headers: this.headers(), cache: 'no-store' })
    if (!response.ok) throw new Error(`Hermes did not send that file (${response.status}).`)
    const blob = await response.blob()
    const bytes = new Uint8Array(await blob.arrayBuffer())
    const NodeBuffer = (globalThis as { Buffer?: { from(data: Uint8Array): { toString(encoding: string): string } } }).Buffer
    let base64: string
    if (NodeBuffer) {
      base64 = NodeBuffer.from(bytes).toString('base64')
    } else {
      const chunks: string[] = []
      for (let i = 0; i < bytes.length; i += 0x8000) {
        chunks.push(String.fromCharCode(...bytes.subarray(i, i + 0x8000)))
      }
      base64 = btoa(chunks.join(''))
    }
    return `data:${blob.type || 'application/octet-stream'};base64,${base64}`
  }

  async listIrodoriVoices(): Promise<Array<{ name: string; path: string }>> {
    if (!this.baseUrl) return []
    try {
      const response = await this.authFetch(buildGatewayHttpUrl(this.baseUrl, '/api/plugins/icyteru-push/irodori-voices'), {
        headers: this.headers(),
      })
      if (!response.ok) return []
      const data = asRecord(await response.json())
      if (!Array.isArray(data.voices)) return []
      return data.voices
        .map(item => asRecord(item))
        .filter(item => typeof item.name === 'string' && typeof item.path === 'string')
        .map(item => ({ name: String(item.name), path: String(item.path) }))
    } catch {
      return []
    }
  }

  async translateSpeech(text: string, target: 'ja' = 'ja'): Promise<string> {
    const clean = text.trim()
    if (!clean || !this.baseUrl) return clean
    try {
      const response = await this.authFetch(buildGatewayHttpUrl(this.baseUrl, '/api/plugins/icyteru-push/translate'), {
        method: 'POST',
        headers: { ...this.headers(), 'Content-Type': 'application/json' },
        body: JSON.stringify({ text: clean, target })
      })
      if (!response.ok) return clean
      const data = asRecord(await response.json())
      return typeof data.text === 'string' && data.text.trim() ? data.text.trim() : clean
    } catch {
      return clean
    }
  }

  /** Synthesize speech through the Hermes gateway's TTS endpoint when available.
   *  Returns a playable data:audio/... URL, or null so the renderer can fall back
   *  to local Web Speech / Edge Natural voices. */
  async synthesizeSpeech(
    text: string,
    options?: { provider?: string; voiceId?: string; speed?: number; language?: 'original' | 'japanese' }
  ): Promise<string | null> {
    const clean = text.trim()
    if (!clean || !this.baseUrl) return null
    const provider = options?.provider?.trim() || undefined
    const voiceId = options?.voiceId?.trim() || undefined
    const language = options?.language === 'japanese' ? 'japanese' : 'original'
    const speed = typeof options?.speed === 'number' && Number.isFinite(options.speed) ? options.speed : undefined
    const routes: Array<{ path: string; body: Record<string, unknown> }> = [
      {
        path: '/api/plugins/icyteru-push/tts',
        body: {
          text: clean,
          profile: this.activeProfile,
          language,
          ...(provider ? { provider } : {}),
          ...(voiceId ? { voice_id: voiceId } : {}),
          ...(speed ? { speed } : {}),
        }
      },
      {
        path: '/api/voice/speak',
        body: {
          text: clean,
          profile: this.activeProfile,
          language,
          ...(provider ? { provider } : {}),
          ...(voiceId ? { voice_id: voiceId } : {}),
          ...(speed ? { speed } : {}),
        }
      },
      { path: '/v1/audio/speech', body: { input: clean, model: 'tts-1', voice: voiceId || 'alloy' } }
    ]
    for (const route of routes) {
      try {
        const response = await this.authFetch(buildGatewayHttpUrl(this.baseUrl, route.path), {
          method: 'POST',
          headers: { ...this.headers(), 'Content-Type': 'application/json' },
          body: JSON.stringify(route.body)
        })
        if (!response.ok) continue
        const ctype = (response.headers.get('content-type') || '').toLowerCase()
        if (ctype.includes('application/json')) {
          const data = asRecord(await response.json())
          if (typeof data.audio_base64 === 'string' && data.audio_base64) {
            const mime = typeof data.mime === 'string' && data.mime ? data.mime : 'audio/mpeg'
            return `data:${mime};base64,${data.audio_base64}`
          }
          if (typeof data.path === 'string' && data.path) {
            return await this.mediaData(data.path)
          }
          continue
        }
        const blob = await response.blob()
        if (!blob.size) continue
        const bytes = new Uint8Array(await blob.arrayBuffer())
        const NodeBuffer = (globalThis as { Buffer?: { from(data: Uint8Array): { toString(encoding: string): string } } }).Buffer
        let base64: string
        if (NodeBuffer) {
          base64 = NodeBuffer.from(bytes).toString('base64')
        } else {
          const chunks: string[] = []
          for (let i = 0; i < bytes.length; i += 0x8000) {
            chunks.push(String.fromCharCode(...bytes.subarray(i, i + 0x8000)))
          }
          base64 = btoa(chunks.join(''))
        }
        return `data:${blob.type || 'audio/mpeg'};base64,${base64}`
      } catch {
        // Try next route
      }
    }
    return null
  }

  async refreshSessions(): Promise<void> {
    const key = `${this.activeGatewayId}:${this.activeProfile}:${this.profileEpoch}`
    const existing = this.sessionsRefreshInFlight.get(key)
    if (existing) return existing
    const task = this.refreshSessionsInner().finally(() => {
      if (this.sessionsRefreshInFlight.get(key) === task) {
        this.sessionsRefreshInFlight.delete(key)
      }
    })
    this.sessionsRefreshInFlight.set(key, task)
    return task
  }

  private async refreshSessionsInner(): Promise<void> {
    const profile = this.activeProfile
    const gatewayId = this.activeGatewayId
    const epoch = this.profileEpoch
    const merge = this.reconnectMerge
    const current = () => this.activeProfile === profile && this.activeGatewayId === gatewayId && this.profileEpoch === epoch
    const previous = this.sessions
    // One-shot jobs (`hermes -z`) are deliberately hidden by the gateway's
    // human session picker, so fetch them in parallel with the picker read.
    const jobsPromise = this.listJobSessions().catch(() => [])
    if (this.listStyle === 'picker') {
      const listed = await this.listSessions({ scope: 'stored', limit: 200, picker: true })
      if (!current()) return
      if (listed.ok) {
        const next = sortSessions(normalizeSessions(listed.value))
        // Paint the first stored page immediately when History was empty so
        // switching profiles feels instant while live/jobs/REST merge in.
        if (next.length || !previous.length) {
          this.sessions = sortSessions(merge ? mergeSessionRows(previous, next) : next)
          if (!previous.length && next.length) {
            this.profileSessionsCache.set(this.profileCacheKey(gatewayId, profile), [...this.sessions])
            this.emit()
          }
        }
        // The stored picker only lists legacy/closed rows. Fetch the live feed,
        // REST fallback, and one-shot jobs together instead of serially.
        const [jobs, live, rest] = await Promise.all([
          jobsPromise,
          this.listSessions({ limit: 200, picker: true }),
          this.listRecentSessions(1000)
        ])
        if (!current()) return
        const liveRows = live.ok ? sortSessions(normalizeSessions(live.value)) : []
        const restRows = rest ? sortSessions(normalizeSessions(rest)) : []
        this.sessions = sortSessions(mergeSessionRows(this.sessions, [...jobs, ...this.missingSessionRows(restRows), ...liveRows]))
        if (live.ok) this.sessions = this.clearUnconfirmedRunning(this.sessions, liveRows, jobs)
        this.profileSessionsCache.set(this.profileCacheKey(gatewayId, profile), [...this.sessions])
        this.applyActiveSessionModel()
        this.emit()
        return
      }
      if (/unsupported|unknown method|invalid params|extra inputs/i.test(listed.error || '')) this.listStyle = 'plain'
    }
    const [jobs, fallback] = await Promise.all([jobsPromise, this.listSessions({ limit: 200 })])
    if (!current()) return
    if (fallback.ok) {
      const next = sortSessions(normalizeSessions(fallback.value))
      // The live-only fallback is a subset after a reconnect; keep rows it omits.
      if (next.length || !previous.length) {
        this.sessions = sortSessions(mergeSessionRows(previous, next))
      }
      this.sessions = sortSessions(mergeSessionRows(this.sessions, jobs))
      this.profileSessionsCache.set(this.profileCacheKey(gatewayId, profile), [...this.sessions])
      this.applyActiveSessionModel()
      this.emit()
      return
    }
    const rest = await this.listRecentSessions(1000)
    if (!current()) return
    if (rest) {
      const next = sortSessions(normalizeSessions(rest))
      this.sessions = sortSessions(merge ? mergeSessionRows(previous, next) : next)
      this.sessions = sortSessions(mergeSessionRows(this.sessions, jobs))
    }
    this.profileSessionsCache.set(this.profileCacheKey(gatewayId, profile), [...this.sessions])
    this.applyActiveSessionModel()
    this.emit()
  }

  /** Jobs are intentionally omitted from the human picker; read them by profile. */
  private async listJobSessions(): Promise<SessionRow[]> {
    const path = this.profileApiPath('/api/sessions?source=oneshot&limit=100&order=recent')
    const payload = await this.getJson(path).catch(() => null)
    return payload ? sortSessions(normalizeSessions(payload)) : []
  }

  /** A row not present in the live page must not keep an old running dot. */
  private clearUnconfirmedRunning(rows: SessionRow[], liveRows: SessionRow[], jobRows: SessionRow[] = []): SessionRow[] {
    const confirmed = new Set(liveRows.map(row => row.id))
    for (const row of jobRows) {
      if (row.running) confirmed.add(row.id)
    }
    return rows.map(row => !confirmed.has(row.id) && row.running && row.source !== 'oneshot' ? { ...row, running: false } : row)
  }

  /** Update the running dot on matching session rows without rebuilding unrelated state. */
  private setSessionRunning(ids: Array<string | undefined>, running: boolean): boolean {
    const targets = new Set(ids.filter((id): id is string => Boolean(id)))
    if (!targets.size) return false
    let changed = false
    this.sessions = this.sessions.map(row => {
      if (!targets.has(row.id) || row.running === running) return row
      changed = true
      return { ...row, running }
    })
    // A background session that just finished has a newer reply in state.db than whatever
    // we cached before leaving it — drop its stale cache entry so switching back loads fresh.
    if (!running) {
      const activeIds = new Set([this.live?.live, this.live?.stored].filter(Boolean))
      for (const id of targets) {
        if (!activeIds.has(id)) {
          this.transcriptCache.delete(this.sessionCacheKey(id))
        }
      }
    }
    return changed
  }

  /** REST-only rows (for example a closed local session the viewer picker omits). */
  private missingSessionRows(rows: SessionRow[]): SessionRow[] {
    const known = new Set(this.sessions.map(row => row.id))
    return rows.filter(row => !known.has(row.id))
  }

  /** Keep the header on the live session's stored model, not the profile default. */
  private applyActiveSessionModel(): void {
    if (!this.live?.live) return
    const row = this.sessions.find(item => item.id === this.live?.live || item.id === this.live?.stored)
    if (!row?.model) return
    const sameModel = modelIdsMatch(this.side.models.currentModel, row.model)
    const provider = (sameModel ? this.side.models.currentProvider : '') || this.providerForModel(row.model)
    this.side.models.currentModel = row.model
    if (provider) this.side.models.currentProvider = provider
  }

  private profileCacheKey(gatewayId = this.activeGatewayId, profile = this.activeProfile): string {
    return `${gatewayId}:${profile}`
  }

  private sessionCacheKey(id: string): string {
    return `${this.activeGatewayId}:${this.activeProfile}:${id}`
  }

  private cacheActiveTranscript(): void {
    if (!this.live?.stored || !this.transcript.messages.length) return
    const entry = {
      transcript: this.transcript,
      live: this.live.live,
      stored: this.live.stored,
      executionGeneration: this.executionGeneration,
      revision: this.revision
    }
    const keys = [this.sessionCacheKey(this.live.stored)]
    if (this.live.live && this.live.live !== this.live.stored) {
      keys.push(this.sessionCacheKey(this.live.live))
    }
    for (const key of keys) {
      this.transcriptCache.delete(key)
      this.transcriptCache.set(key, entry)
    }
    while (this.transcriptCache.size > 32) {
      const oldest = this.transcriptCache.keys().next().value
      if (!oldest) break
      this.transcriptCache.delete(oldest)
    }
  }

  private cacheActiveProfileState(): void {
    this.cacheActiveTranscript()
    const key = this.profileCacheKey()
    if (this.sessions.length) this.profileSessionsCache.set(key, [...this.sessions])
    if (this.side.models.models.length || this.side.skills.length || this.side.memory.available) {
      this.profileSideCache.set(key, { ...this.side })
    }
  }

  async openSession(id: string): Promise<void> {
    this.cacheActiveTranscript()
    this.stopSubagentPolling()
    this.resetTokenRate()
    const epoch = ++this.openEpoch
    // Detach the previous subscription without delaying the new session.resume.
    const previous = this.live
    const previousProfile = this.activeProfile
    if (previous?.subscriptionId) {
      void this.detachSession(previous.live, previous.subscriptionId, previousProfile)
    }
    // Paint a cached session right away while session.resume refreshes live state.
    const cached = this.transcriptCache.get(this.sessionCacheKey(id))
    const rowHint = this.sessions.find(item => item.id === id)
    if (cached) {
      this.live = { live: cached.live, stored: cached.stored, subscriptionId: '', profile: this.activeProfile }
      this.transcript = cached.transcript
      this.executionGeneration = cached.executionGeneration
      this.revision = cached.revision
      this.question = null
      this.subagents = []
      this.openingEpoch = 0
      if (rowHint?.model) {
        const sameModel = modelIdsMatch(this.side.models.currentModel, rowHint.model)
        const provider = (sameModel ? this.side.models.currentProvider : '') || this.providerForModel(rowHint.model)
        this.side.models.currentModel = rowHint.model
        if (provider) this.side.models.currentProvider = provider
      }
      this.emit()
    } else {
      // Switch immediately to the clicked session with a loading state so long
      // histories never leave the UI frozen on the previous conversation.
      this.live = { live: id, stored: id, subscriptionId: '', profile: this.activeProfile }
      this.transcript = emptyTranscript()
      this.executionGeneration = 0
      this.revision = 0
      this.question = null
      this.subagents = []
      this.storedSubagents = []
      this.openingEpoch = epoch
      if (rowHint?.model) {
        const sameModel = modelIdsMatch(this.side.models.currentModel, rowHint.model)
        const provider = (sameModel ? this.side.models.currentProvider : '') || this.providerForModel(rowHint.model)
        this.side.models.currentModel = rowHint.model
        if (provider) this.side.models.currentProvider = provider
      }
      this.emit()
    }
    let resumed: unknown
    // Start the lightweight latest-page REST fetch immediately at click time in parallel
    // with `session.resume({ omit_messages: true })` — matching Hermes Desktop so long
    // historical sessions paint in <150ms without shipping megabytes over WebSocket.
    // Also hydrate immediately when a cached transcript was still mid-run (streaming or
    // running tool call) or behind rowHint.messageCount, so returning to a session that
    // finished in the background never stalls on an old tool-call spinner.
    const restHydrationId = id
    const cachedWasLive = Boolean(
      cached && (
        cached.transcript.streaming
        || cached.transcript.messages.some(m => m.pending || m.tools.some(t => t.status === 'running'))
        || (rowHint?.messageCount && rowHint.messageCount > cached.transcript.messages.length)
      )
    )
    if (!cached || cachedWasLive) {
      this.startHistoryHydration(restHydrationId, epoch, rowHint?.messageCount || 0)
    }
    try {
      resumed = await this.rpc('session.resume', this.scope({ session_id: id, omit_messages: true, defer_history: true }))
    } catch (firstError) {
      if (epoch !== this.openEpoch) return
      const firstMessage = firstError instanceof Error ? firstError.message : String(firstError)
      if (/invalid params|extra inputs/i.test(firstMessage)) {
        try {
          resumed = await this.rpc('session.resume', this.scope({ session_id: id, defer_history: true }))
        } catch {
          try {
            resumed = await this.rpc('session.resume', this.scope({ session_id: id }))
          } catch (err) {
            if (this.openingEpoch === epoch) {
              this.openingEpoch = 0
              this.emit()
            }
            throw err
          }
        }
      } else {
      try {
        resumed = await this.rpc('session.resume', this.scope({ session_id: id }))
      } catch (error) {
        // One-shot/job rows are stored history without a resumable live
        // subscription. Open them read-only from the profile's REST store.
        if (epoch !== this.openEpoch) return
        if (!this.transcript.messages.length) {
          const raw = await this.getJson(`/api/sessions/${encodeURIComponent(id)}/messages?limit=120&order=latest&tool_preview_chars=2048`).catch(() => null)
          if (epoch !== this.openEpoch) return
          const rows = Array.isArray(raw) ? raw : asRecord(raw).messages
          if (!Array.isArray(rows)) {
            if (this.openingEpoch === epoch) {
              this.openingEpoch = 0
              this.emit()
            }
            throw error
          }
          this.transcript = historyFromRows(rows)
        }
        this.live = { live: id, stored: id, subscriptionId: '', profile: this.activeProfile }
        this.question = null
        this.subagents = []
        if (this.openingEpoch === epoch) this.openingEpoch = 0
        this.rememberSession(id)
        this.cacheActiveTranscript()
        this.emit()
        return
      }
      }
    }
    if (epoch !== this.openEpoch) return
    const ids = pickSessionIds(resumed) ?? { live: id, stored: id }
    const body = asRecord(resumed)
    const stored = typeof body.stored_session_id === 'string' && body.stored_session_id
      ? body.stored_session_id
      : id
    this.executionGeneration = typeof body.execution_generation === 'number' ? body.execution_generation : 0
    this.turnAdmissionId = typeof body.turn_admission_id === 'string' && body.turn_admission_id
      ? body.turn_admission_id
      : typeof body.active_admission_id === 'string' && body.active_admission_id
        ? body.active_admission_id
        : ''
    this.revision = typeof body.revision === 'number' ? body.revision : 0
    this.live = {
      live: ids.live,
      stored,
      subscriptionId: typeof body.subscription_id === 'string' ? body.subscription_id : '',
      profile: this.activeProfile
    }
    const displayRows = Array.isArray(body.display_messages) ? body.display_messages : null
    const rawRows = Array.isArray(body.messages) ? body.messages : null
    // The raw rows are the ones that carry reasoning_content and tool_calls per
    // assistant step; display_messages is one collapsed bubble per turn, which is
    // why a restored chat showed the whole reasoning as a single block.
    const messages = rawRows ?? displayRows
    const omitted = body.messages_omitted === true
    const hydrating = omitted || resumeNeedsHistory(body)
    if (messages && messages.length > 0) {
      this.transcript = historyFromRows(messages, rawRows && displayRows ? displayRows : undefined)
    } else if (!hydrating && !this.transcript.messages.length) {
      this.transcript = historyFromRows(messages, rawRows && displayRows ? displayRows : undefined)
    }
    if (typeof body.running === 'boolean') {
      if (body.running) {
        this.transcript = { ...this.transcript, streaming: true }
        this.setSessionRunning([id, stored, ids.live], true)
      } else {
        // If the session already finished while the user was in another chat,
        // clear stale pending/running tool spinners from the cached frame right away.
        const hasStaleRunning = this.transcript.streaming
          || this.transcript.messages.some(m => m.pending || m.tools.some(t => t.status === 'running'))
        if (hasStaleRunning) {
          this.transcript = {
            ...this.transcript,
            streaming: false,
            thinkingStatus: undefined,
            messages: this.transcript.messages.map(m =>
              m.pending || m.tools.some(t => t.status === 'running')
                ? {
                    ...m,
                    pending: false,
                    tools: m.tools.map(t => t.status === 'running' ? { ...t, status: 'done', finishedAt: t.finishedAt ?? Date.now() } : t)
                  }
                : m
            )
          }
        } else {
          this.transcript = { ...this.transcript, streaming: false }
        }
        this.markSessionIdle()
      }
    }
    const info = asRecord(body.info)
    const infoModel = typeof info.model === 'string' && info.model ? info.model : ''
    const infoProvider = typeof info.provider === 'string' && info.provider ? info.provider : ''
    const row = this.sessions.find(item => item.id === id || item.id === stored || item.id === ids.live)
    const chosenModel = pickSessionModel(row?.model, infoModel, this.side.models.currentModel)
    const sameModel = modelIdsMatch(this.side.models.currentModel, chosenModel)
    const chosenProvider = infoProvider || (sameModel ? this.side.models.currentProvider : '')
      || this.providerForModel(chosenModel) || this.side.models.currentProvider
    if (chosenModel) this.side.models.currentModel = chosenModel
    if (chosenProvider) this.side.models.currentProvider = chosenProvider
    const cacheRevisionChanged = Boolean(cached && typeof body.revision === 'number' && body.revision !== cached.revision)
    if (hydrating || cachedWasLive || cacheRevisionChanged) {
      this.startHistoryHydration(stored, epoch, Number(body.message_count || 0))
    } else if (!this.transcript.messages.length) {
      this.startHistoryHydration(stored, epoch, Number(body.message_count || 0))
    }
    this.question = null
    this.subagents = []
    if (this.openingEpoch === epoch) this.openingEpoch = 0
    this.rememberSession(stored)
    this.cacheActiveTranscript()
    void this.refreshStoredSubagents(stored)
    void this.refreshLiveSubagents()
    // Paint the loaded transcript immediately; reasoning and model options
    // hydrate in parallel right afterwards instead of blocking the first frame.
    this.emit()
    const hasRunningDelegate = this.transcript.messages.some(m =>
      m.tools.some(t => t.status === 'running' && /delegate/i.test(t.name))
    )
    if (body.running === true || hasRunningDelegate) {
      this.startSubagentPolling()
    }
    await Promise.all([
      this.readReasoning().catch(() => undefined),
      this.refreshModelOptions().catch(() => undefined)
    ])
    if (epoch !== this.openEpoch) return
    this.emit()
  }

  async setSessionPinned(id: string, pinned: boolean): Promise<void> {
    await this.postJson('/api/plugins/icyteru-push/session-pin', { session_id: id, pinned })
    this.sessions = sortSessions(this.sessions.map(row => row.id === id ? { ...row, pinned } : row))
    this.emit()
    await this.refreshSessions()
  }

  async renameSession(id: string, title: string): Promise<void> {
    const nextTitle = title.trim()
    if (!nextTitle) throw new Error('Enter a name for this session.')
    if (nextTitle.length > 200) throw new Error('Session names can be at most 200 characters.')
    const basePath = this.profileApiPath(`/api/sessions/${encodeURIComponent(id)}`)
    const profile = (this.activeProfile || '').trim()

    const mutationBody = async (): Promise<Record<string, unknown>> => {
      const body: Record<string, unknown> = {
        title: nextTitle,
        ...(profile && profile !== 'default' ? { profile } : {})
      }
      try {
        const snap = asRecord(await this.getJson(`${basePath}/mutation-snapshot`))
        if (snap.exists === false) throw new Error('That session no longer exists.')
        const revision = snap.runtime_revision
        if (typeof revision !== 'number' || !Number.isInteger(revision) || revision < 0) {
          throw new Error('Could not read the current session state. Refresh and try again.')
        }
        body.request_id = `icy-rename-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`
        body.expected_revision = revision
        const generation = snap.runtime_generation
        if (typeof generation !== 'number' || !Number.isSafeInteger(generation) || generation < 0) {
          throw new Error('Could not read the current session generation. Refresh and try again.')
        }
        body.expected_generation = generation
      } catch (err) {
        // Older Hermes gateways predate /mutation-snapshot and return this exact endpoint error.
        if (!(err instanceof GatewayHttpError && err.status === 404 && /no such api endpoint/i.test(err.message))) throw err
      }
      return body
    }

    const body = await mutationBody()
    try {
      await this.patchJson(basePath, body)
      this.sessions = this.sessions.map(row => row.id === id ? { ...row, title: nextTitle } : row)
      this.emit()
      await this.refreshSessions()
    } catch (err) {
      if (err instanceof GatewayHttpError) {
        if (err.status === 404) throw new Error('That session no longer exists.')
        if (err.status === 409 && /session_busy/i.test(err.message)) {
          throw new Error('That session is busy. Wait for the current task to finish, then try again.')
        }
        if (err.status === 409 && /revision_conflict|stale_revision|stale_generation/i.test(err.message)) {
          throw new Error('The session changed while it was being renamed. Refresh and try again.')
        }
        if (err.status === 409 && /mutation_identity_required/i.test(err.message)) {
          throw new Error('Could not establish a safe session state. Refresh and try again.')
        }
        if (err.status === 409) throw new Error('The session could not be renamed right now. Refresh and try again.')
      }
      throw err
    }
  }

  /** The model's effective context window, cached; a stored session has no live stats. */
  private async modelContextLimit(): Promise<number> {
    if (this.contextLimitCache > 0) return this.contextLimitCache
    try {
      const info = asRecord(await this.getJson(this.profileApiPath('/api/model/info')))
      const capabilities = asRecord(info.capabilities)
      const limit = Number(
        info.effective_context_length ?? info.auto_context_length ?? capabilities.context_window
      )
      if (Number.isFinite(limit) && limit > 0) this.contextLimitCache = Math.round(limit)
    } catch {
      // No model info (old gateway, offline): leave the estimate unset instead of guessing.
    }
    return this.contextLimitCache
  }

  /** Read one row's message count and context estimate without opening it. */
  async sessionInfo(id: string): Promise<SessionInfo> {
    const row = this.sessions.find(item => item.id === id)
    let messages = row?.messageCount || 0
    let estimatedTokens = 0
    let contextLimit = 0
    let contextPercent: number | undefined
    let cacheWarmUntil: number | undefined
    let cacheTier: string | undefined
    let cacheConfidence: string | undefined
    let cacheWarmingOff: boolean | undefined
    let cacheReadTokens: number | undefined
    let cacheWriteTokens: number | undefined
    if (this.socket?.isOpen) {
      try {
        const stats = asRecord(await this.rpc('session.stats', this.scope({ session_id: id })))
        const usage = asRecord(stats.usage)
        const used = Number(stats.context_tokens ?? stats.last_prompt_tokens ?? usage.context_used)
        if (Number.isFinite(used) && used > 0) estimatedTokens = Math.round(used)
        const limit = Number(
          stats.context_window ?? stats.context_limit ?? stats.max_context_tokens ?? stats.context_length
          ?? usage.context_window ?? usage.context_limit ?? usage.max_context_tokens ?? usage.context_length
        )
        if (Number.isFinite(limit) && limit > 0) contextLimit = Math.round(limit)
        const pct = Number(stats.context_percent ?? usage.context_percent)
        if (Number.isFinite(pct) && pct >= 0) contextPercent = Math.min(100, Math.round(pct))
        const cacheRead = Number(stats.cache_read_tokens ?? usage.cache_read_tokens)
        if (Number.isFinite(cacheRead) && cacheRead > 0) cacheReadTokens = Math.round(cacheRead)
        const cacheWrite = Number(stats.cache_write_tokens ?? usage.cache_write_tokens)
        if (Number.isFinite(cacheWrite) && cacheWrite > 0) cacheWriteTokens = Math.round(cacheWrite)
      } catch {
        // History mounts have no live agent; the message estimate below still answers.
      }
      try {
        const breakdown = asRecord(await this.rpc('session.context_breakdown', this.scope({ session_id: id })))
        const cache = asRecord(breakdown.prompt_cache)
        const until = Number(cache.guaranteed_until ?? cache.estimated_until)
        if (Number.isFinite(until) && until > 0) cacheWarmUntil = Math.round(until)
        if (typeof cache.tier === 'string' && cache.tier) cacheTier = cache.tier
        if (typeof cache.confidence === 'string' && cache.confidence) cacheConfidence = cache.confidence
        if (cache.warming_off === true) cacheWarmingOff = true
      } catch {
        // A gateway older than v1.0.0 has no context breakdown: no cache row.
      }
    }
    try {
      const raw = await this.getJson(this.profileApiPath(`/api/sessions/${encodeURIComponent(id)}/messages?limit=200&order=oldest`))
      const rows = Array.isArray(raw) ? raw : asRecord(raw).messages
      if (Array.isArray(rows)) {
        messages = Math.max(messages, rows.length)
        if (!estimatedTokens) estimatedTokens = estimateContextTokens(rows)
      }
    } catch {
      // A missing transcript still leaves the session row count.
    }
    if (!contextLimit) contextLimit = await this.modelContextLimit()
    if (contextPercent == null && estimatedTokens > 0 && contextLimit > 0) {
      contextPercent = Math.min(100, Math.round((estimatedTokens / contextLimit) * 100))
    }
    return {
      id,
      title: row?.title || '',
      messages,
      estimatedTokens,
      ...(contextLimit > 0 ? { contextLimit } : {}),
      ...(contextPercent != null ? { contextPercent } : {}),
      ...(cacheWarmUntil != null ? { cacheWarmUntil } : {}),
      ...(cacheTier ? { cacheTier } : {}),
      ...(cacheConfidence ? { cacheConfidence } : {}),
      ...(cacheWarmingOff ? { cacheWarmingOff } : {}),
      ...(cacheReadTokens != null ? { cacheReadTokens } : {}),
      ...(cacheWriteTokens != null ? { cacheWriteTokens } : {})
    }
  }

  /** Export one session's transcript as redacted Markdown. */
  async exportSessionMarkdown(id: string): Promise<{ filename: string; markdown: string }> {
    const row = this.sessions.find(item => item.id === id)
    const entries: Array<{ role: string; text: string; tools: string[] }> = []
    try {
      const raw = await this.getJson(this.profileApiPath(`/api/sessions/${encodeURIComponent(id)}/messages?limit=200&order=oldest`))
      const rows = Array.isArray(raw) ? raw : asRecord(raw).messages
      if (Array.isArray(rows)) {
        for (const item of rows) {
          const rec = asRecord(item)
          const role = typeof rec.role === 'string' ? rec.role : 'assistant'
          const content = typeof rec.content === 'string'
            ? rec.content
            : (typeof rec.text === 'string' ? rec.text : '')
          const tools = Array.isArray(rec.tool_calls)
            ? rec.tool_calls.map(t => String(asRecord(asRecord(t).function).name || asRecord(t).name || '')).filter(Boolean)
            : []
          if (content.trim() || tools.length) entries.push({ role, text: content, tools })
        }
      }
    } catch {
      // Fall back to the active in-memory transcript when exporting the live chat.
    }
    if (!entries.length && (this.live?.stored === id || this.live?.live === id)) {
      for (const message of this.transcript.messages) {
        entries.push({
          role: message.role,
          text: message.text || '',
          tools: message.tools.map(t => t.name)
        })
      }
    }
    if (!entries.length) {
      throw new Error('No messages found in that session yet.')
    }
    const title = row?.title?.trim() || 'Session'
    const lines: string[] = [
      `# ${title}`,
      '',
      `- Session ID: \`${id}\``,
      ...(row?.model ? [`- Model: \`${row.model}\``] : []),
      `- Exported: ${new Date().toISOString()}`,
      '- Redacted: true',
      ''
    ]
    for (const entry of entries) {
      const role = entry.role === 'user' ? 'User' : 'Assistant'
      lines.push(`## ${role}`, '')
      const body = redactSecrets(entry.text).trim()
      if (body) lines.push(body, '')
      for (const tool of entry.tools) {
        lines.push(`- Tool: \`${tool}\``)
      }
      if (entry.tools.length) lines.push('')
    }
    const slug = title
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 48)
    const filename = `${slug || 'session'}-${id.slice(0, 8)}.md`
    return { filename, markdown: lines.join('\n') }
  }

  /** Read any session's transcript over REST without switching the active chat (used by Subagent Inspector). */
  async readSessionTranscript(id: string): Promise<Transcript> {
    if (!id.trim()) return emptyTranscript()
    // A subagent run can hold hundreds of rows (one per thought/tool); page the whole log
    // rather than the first 200, so a finished child reads like the live stream did.
    const pageSize = 200
    const rows: unknown[] = []
    for (let offset = 0; offset < 2000; offset += pageSize) {
      const raw = await this.getJson(this.profileApiPath(
        `/api/sessions/${encodeURIComponent(id)}/messages?limit=${pageSize}&offset=${offset}&order=oldest`
      )).catch(() => null)
      const page = Array.isArray(raw) ? raw : asRecord(raw).messages
      if (!Array.isArray(page) || page.length === 0) break
      rows.push(...page)
      if (page.length < pageSize) break
    }
    return rows.length ? historyFromRows(rows) : emptyTranscript()
  }

  /** Replace the live-child list with the gateway's roster. A background child can finish
   *  without a terminal event reaching a client that attached later; that stale row makes the
   *  inspector show "Working" forever and hides the turn's subagent card. */
  async refreshLiveSubagents(): Promise<void> {
    if (!this.live) return
    const listed = await this.tryRpc('subagent.list', this.scope({ session_id: this.live.live }))
    if (!listed.ok) return
    const next = subagentsFromRoster(listed.value)
    const same = next.length === this.subagents.length && next.every((row, index) => {
      const before = this.subagents[index]
      return before && before.id === row.id && before.status === row.status && before.toolCount === row.toolCount
    })
    if (same) return
    this.subagents = next
    this.emit()
  }

  /** The chat's stored delegated runs, so a reloaded transcript still lists them (and each
   *  one's full work log stays readable) even when its tool row fell outside the page. */
  async refreshStoredSubagents(parentId: string): Promise<void> {
    const parent = (parentId || '').trim()
    if (!parent) {
      this.storedSubagents = []
      return
    }
    // The dashboard listing hides subagent rows (sessions.show_subagents is off), so the
    // plugin serves this chat's children straight from the store. Plugin routes are reached
    // without the /p/ profile prefix; the profile rides as a query param.
    const profile = this.activeProfile && this.activeProfile !== 'default'
      ? `&profile=${encodeURIComponent(this.activeProfile)}`
      : ''
    const raw = await this.getJson(
      `/api/plugins/icyteru-push/subagents?parent=${encodeURIComponent(parent)}${profile}`
    ).catch(() => null)
    const next = storedSubagentsFromRows(raw, [parent, this.live?.live || '', this.live?.stored || ''])
    const same = next.length === this.storedSubagents.length
      && next.every((row, index) => row.id === this.storedSubagents[index]?.id && row.messageCount === this.storedSubagents[index]?.messageCount)
    if (same) return
    this.storedSubagents = next
    this.emit()
  }

  /** Fetch the pre-built offline Memory Wiki JSON for a profile from icyteru-push. */
  async getMemwiki(profileName: string): Promise<MemwikiData> {
    const clean = (profileName || 'default').trim() || 'default'
    // Hermes gateway strips `?profile=` when forwarding to secondary plugin hosts,
    // so pass `wiki_profile` explicitly while routing to the default host where
    // all per-profile wiki-<name>.json cache files live.
    const path = `/api/plugins/icyteru-push/memwiki?profile=default&wiki_profile=${encodeURIComponent(clean)}`
    const raw = await this.getJson(path)
    const rec = asRecord(raw)
    const stats = asRecord(rec.stats)
    const memoryRec = asRecord(rec.memory)
    const memory: Record<string, string> = {}
    for (const [k, v] of Object.entries(memoryRec)) {
      if (typeof v === 'string') memory[k] = v
    }
    return {
      schema: Number(rec.schema ?? 1),
      profile: String(rec.profile ?? (clean || 'default')),
      window_days: Number(rec.window_days ?? 90),
      generated: String(rec.generated ?? ''),
      stats: {
        sessions: Number(stats.sessions ?? 0),
        messages: Number(stats.messages ?? 0),
        titles: Number(stats.titles ?? 0),
        terms: Number(stats.terms ?? 0),
        days: Number(stats.days ?? 0),
        ...(typeof stats.scanned === 'number' ? { scanned: stats.scanned } : {}),
        ...(typeof stats.reused === 'number' ? { reused: stats.reused } : {}),
      },
      titles: Array.isArray(rec.titles) ? (rec.titles as MemwikiData['titles']) : [],
      terms: Array.isArray(rec.terms) ? (rec.terms as MemwikiData['terms']) : [],
      days: Array.isArray(rec.days) ? (rec.days as MemwikiData['days']) : [],
      recent: Array.isArray(rec.recent) ? (rec.recent as MemwikiData['recent']) : [],
      memory,
    }
  }

  /** Aggregate activity insights for one profile over the requested day window. */
  async profileInsights(_gatewayId: string, profileName: string, days: number): Promise<ProfileInsights> {
    const scopeQuery = (path: string) => {
      if (!profileName || profileName === 'default') return path
      const sep = path.includes('?') ? '&' : '?'
      return `${path}${sep}profile=${encodeURIComponent(profileName)}`
    }
    const pluginQuery = (path: string) => {
      const sep = path.includes('?') ? '&' : '?'
      const scope = profileName && profileName !== 'default' ? `&profile=${encodeURIComponent(profileName)}` : ''
      return `${path}${sep}days=${days}${scope}`
    }
    try {
      // The gateway has no /api/insights; the icyteru-push plugin runs the same
      // engine `hermes insights` uses and returns its whole report.
      const raw = await this.getJson(pluginQuery('/api/plugins/icyteru-push/insights'))
      const report = asRecord(raw)
      const overview = asRecord(report.overview)
      // Uptime comes from the profile's oldest session, which the route reports
      // (epoch seconds) so it does not shrink with the selected window.
      const rawFirst = Number(report.first_session_at ?? 0)
      const firstSessionAt = rawFirst > 0 ? (rawFirst < 1e12 ? rawFirst * 1000 : rawFirst) : 0
      if (Object.keys(report).length > 0 && !report.error) {
        const models = (Array.isArray(report.models) ? report.models : []).map(item => {
          const row = asRecord(item)
          return { label: String(row.model ?? 'unknown'), count: Number(row.sessions ?? 0) }
        }).filter(row => row.count > 0)
        const platforms = (Array.isArray(report.platforms) ? report.platforms : []).map(item => {
          const row = asRecord(item)
          return { label: String(row.platform ?? row.source ?? 'unknown'), count: Number(row.sessions ?? row.count ?? 0) }
        }).filter(row => row.count > 0)
        const sessions = Number(overview.total_sessions ?? 0)
        const messages = Number(overview.total_messages ?? 0)
        const tokens = Number(overview.total_tokens ?? 0)
        const cost = Number(overview.actual_cost ?? 0) || Number(overview.estimated_cost ?? 0)
        if (report.empty !== true && (sessions > 0 || messages > 0)) {
          return {
            profile: profileName,
            days,
            sessions,
            messages,
            ...(tokens > 0 ? { tokens } : {}),
            ...(cost > 0 ? { costUsd: cost } : {}),
            byModel: models.sort((a, b) => b.count - a.count),
            bySource: platforms.sort((a, b) => b.count - a.count),
            report,
            ...(firstSessionAt ? { firstSessionAt } : {})
          }
        }
      }
    } catch {
      // Gateway without the plugin route: fall through to the summary API.
    }
    try {
      const raw = await this.getJson(scopeQuery(`/api/insights?days=${days}`))
      if (typeof raw === 'string' && raw.trim()) {
        return {
          profile: profileName,
          days,
          sessions: 0,
          messages: 0,
          byModel: [],
          bySource: [],
          rawText: raw.trim()
        }
      }
      const rec = asRecord(raw)
      const text = typeof rec.report === 'string' ? rec.report : (typeof rec.text === 'string' ? rec.text : '')
      const sessions = Number(rec.sessions ?? rec.total_sessions ?? 0)
      const messages = Number(rec.messages ?? rec.total_messages ?? 0)
      const tokens = Number(rec.tokens ?? rec.total_tokens ?? 0)
      const costUsd = Number(rec.cost_usd ?? rec.costUsd ?? 0)
      const mapCounts = (val: unknown): Array<{ label: string; count: number }> => {
        if (Array.isArray(val)) {
          return val.map(item => {
            const r = asRecord(item)
            return { label: String(r.label ?? r.name ?? r.model ?? r.source ?? 'unknown'), count: Number(r.count ?? r.sessions ?? r.messages ?? 0) }
          }).filter(x => x.count > 0)
        }
        const obj = asRecord(val)
        return Object.entries(obj).map(([label, count]) => ({ label, count: Number(count) || 0 })).filter(x => x.count > 0)
      }
      const byModel = mapCounts(rec.by_model ?? rec.byModel ?? rec.models).sort((a, b) => b.count - a.count)
      const bySource = mapCounts(rec.by_source ?? rec.bySource ?? rec.sources ?? rec.platforms).sort((a, b) => b.count - a.count)
      if (text || sessions > 0 || messages > 0 || byModel.length > 0 || bySource.length > 0) {
        return {
          profile: profileName,
          days,
          sessions: Number.isFinite(sessions) ? sessions : 0,
          messages: Number.isFinite(messages) ? messages : 0,
          ...(Number.isFinite(tokens) && tokens > 0 ? { tokens } : {}),
          ...(Number.isFinite(costUsd) && costUsd > 0 ? { costUsd } : {}),
          byModel,
          bySource,
          ...(text ? { rawText: text } : {})
        }
      }
    } catch {
      // Gateway may not expose /api/insights yet; aggregate from /api/sessions below.
    }

    // The gateway validates `/api/sessions?limit=` with `le=100`, so a larger
    // value is rejected with 422 (not clamped). Page in hundreds instead.
    const pageSize = 100
    const maxRows = 200
    const rows: Array<Record<string, unknown>> = []
    for (let offset = 0; offset < maxRows; offset += pageSize) {
      const page = await this.getJson(
        scopeQuery(`/api/sessions?limit=${pageSize}&offset=${offset}&order=recent`)
      )
      const pageRows = Array.isArray(page) ? page : asRecord(page).sessions
      if (!Array.isArray(pageRows) || pageRows.length === 0) break
      rows.push(...pageRows.map(asRecord))
      if (pageRows.length < pageSize) break
    }
    const cutoff = days >= 3650 ? 0 : Date.now() - days * 86_400_000
    const filtered = rows.filter(row => {
      if (!cutoff) return true
      const rawTs = row.updated_at ?? row.updatedAt ?? row.last_active ?? row.created_at
      const ts = typeof rawTs === 'number'
        ? (rawTs < 1e12 ? rawTs * 1000 : rawTs)
        : (typeof rawTs === 'string' ? Date.parse(rawTs) : 0)
      return !ts || !Number.isFinite(ts) || ts >= cutoff
    })
    const modelCounts = new Map<string, number>()
    const sourceCounts = new Map<string, number>()
    let totalMessages = 0
    for (const row of filtered) {
      totalMessages += Number(row.message_count ?? row.messageCount ?? 0) || 0
      const model = (typeof row.model === 'string' && row.model.trim()) ? row.model.trim() : 'default'
      modelCounts.set(model, (modelCounts.get(model) || 0) + 1)
      const source = (typeof row.source === 'string' && row.source.trim()) ? row.source.trim() : 'local'
      sourceCounts.set(source, (sourceCounts.get(source) || 0) + 1)
    }
    const toSorted = (map: Map<string, number>) =>
      [...map.entries()].map(([label, count]) => ({ label, count })).sort((a, b) => b.count - a.count)
    return {
      profile: profileName,
      days,
      sessions: filtered.length,
      messages: totalMessages,
      byModel: toSorted(modelCounts),
      bySource: toSorted(sourceCounts)
    }
  }

  private async usageReport(): Promise<string> {
    if (!this.live?.live) await this.ensureLive()
    const sessionId = this.live!.live
    const storedId = this.live!.stored
    const info = await this.sessionInfo(storedId).catch(() => null)
    let stats: Record<string, unknown> = {}
    try {
      stats = asRecord(await this.rpc('session.stats', this.scope({ session_id: sessionId })))
    } catch {
      // A history mount has no live stats; use the transcript estimate.
    }
    const usage = asRecord(stats.usage)
    const fmt = (value: unknown) => {
      const number = Number(value)
      return Number.isFinite(number) && number > 0 ? Math.round(number).toLocaleString('en-US') : ''
    }
    const lines = ['📊 Usage']
    const model = typeof stats.model === 'string' && stats.model ? stats.model : (typeof usage.model === 'string' ? usage.model : '')
    if (model) lines.push(`Model: ${model}`)
    if (fmt(stats.input_tokens)) lines.push(`Input: ${fmt(stats.input_tokens)} tokens`)
    if (fmt(stats.output_tokens)) lines.push(`Output: ${fmt(stats.output_tokens)} tokens`)
    if (fmt(stats.total_tokens)) lines.push(`Total: ${fmt(stats.total_tokens)} tokens`)
    if (fmt(stats.api_calls)) lines.push(`API calls: ${fmt(stats.api_calls)}`)
    const context = fmt(stats.context_tokens ?? stats.last_prompt_tokens ?? usage.context_used)
    const max = fmt(stats.context_length ?? usage.context_max)
    if (context) lines.push(`Context: ${context}${max ? ` / ${max}` : ''} tokens`)
    if (info) {
      if (!context && info.estimatedTokens) lines.push(`Estimated context: ~${info.estimatedTokens.toLocaleString('en-US')} tokens`)
      lines.push(`Messages: ${info.messages.toLocaleString('en-US')}`)
    }
    if (lines.length === 1) lines.push('No usage data is available for this session yet.')
    return lines.join('\n')
  }

  async newChat(refresh = true): Promise<void> {
    this.cacheActiveTranscript()
    this.openEpoch += 1
    this.openingEpoch = 0
    if (this.rowRefreshTimer !== null) {
      clearTimeout(this.rowRefreshTimer)
      this.rowRefreshTimer = null
    }
    this.stopSubagentPolling()
    const previous = this.live
    const previousProfile = this.activeProfile
    this.live = null
    this.executionGeneration = 0
    this.turnAdmissionId = ''
    this.revision = 0
    this.transcript = emptyTranscript()
    this.question = null
    this.subagents = []
    this.side.reasoning = ''
    if (this.side.globalModel) {
      this.side.models = {
        ...this.side.models,
        currentModel: this.side.globalModel,
        currentProvider: this.side.globalProvider || this.side.models.currentProvider
      }
    }
    this.resetTokenRate()
    this.forgetSession()
    this.emit()
    if (previous?.subscriptionId) {
      void this.detachSession(previous.live, previous.subscriptionId, previousProfile)
    }
    // The chat that just ended is still a stored session. Refresh the list so
    // it appears in History immediately instead of waiting for another event.
    if (refresh) void this.refreshSessions()
  }

  async send(
    text: string,
    attachments: OutgoingAttachment[] = [],
    replyTo?: ReplyToMeta,
    options?: { interruptActive?: boolean }
  ): Promise<void> {
    const body = text.trim()
    if (!body && attachments.length === 0) return
    await this.ensureLive()
    this.resetTokenRate()
    const submissionId = crypto.randomUUID()
    const interruptAdmissionId = options?.interruptActive && this.turnAdmissionId ? this.turnAdmissionId : ''
    const displayAttachments = attachments.map(file => ({
      name: file.name,
      mime: file.mime,
      image: file.mime.startsWith('image/'),
      // Keep a local preview for images and small text files. Large files stay
      // as a named chip instead of bloating every snapshot.
      ...(file.mime.startsWith('image/') || file.base64.length <= 2_000_000
        ? { dataUrl: `data:${file.mime || 'application/octet-stream'};base64,${file.base64}` }
        : {})
    }))
    this.transcript = appendUser(this.transcript, body, `local-${submissionId}`, displayAttachments, replyTo)
    this.setSessionRunning([this.live!.live, this.live!.stored], true)
    this.emit()
    try {
      const submitPrompt = async () => {
        const liveId = this.live!.live
        const params: Record<string, unknown> = {
          session_id: liveId,
          ...await this.promptContent(liveId, body, attachments),
          input_id: submissionId,
          ...(replyTo ? { reply_to: replyTo } : {}),
          ...(interruptAdmissionId ? { interrupt_admission_id: interruptAdmissionId } : {})
        }
        let receipt: unknown
        try {
          receipt = await this.rpc('prompt.submit', this.scope(params))
        } catch (error) {
          const message = error instanceof Error ? error.message : ''
          if (!/invalid|unexpected|unknown param/i.test(message)) throw error
          // Fall back if the gateway rejects interrupt_admission_id, reply_to, or input_id.
          const fallback = { ...params }
          if ('interrupt_admission_id' in fallback) delete fallback.interrupt_admission_id
          else if ('reply_to' in fallback) delete fallback.reply_to
          else delete fallback.input_id
          receipt = await this.rpc('prompt.submit', this.scope(fallback))
        }
        const rec = asRecord(receipt)
        if (typeof rec.admission_id === 'string' && rec.admission_id) {
          this.turnAdmissionId = rec.admission_id
        }
      }
      try {
        await submitPrompt()
      } catch (error) {
        const message = error instanceof Error ? error.message : ''
        const isTransportDrop = /10054|forcibly closed|connection reset|broken pipe|not connected|socket.*closed|eof/i.test(message)
        if (!isTransportDrop || !this.baseUrl) throw error
        // Stale idle WebSocket dropped mid-write (e.g. Windows WSAECONNRESET on Regenerate).
        // Re-dial once and resubmit with the same input_id before surfacing an error.
        try { this.socket?.close() } catch { /* ignore */ }
        const dial = await this.openSocket(this.baseUrl, this.token, false)
        this.wsUrl = dial.wsUrl
        this.protocols = dial.protocols
        this.socket = dial.socket
        await this.recoverLiveSession()
        await submitPrompt()
      }
    } catch (error) {
      const message = error instanceof Error ? error.message : 'Hermes did not accept the message.'
      this.transcript = {
        ...this.transcript,
        streaming: false,
        messages: this.transcript.messages.map(item => item.id === `local-${submissionId}` ? { ...item, error: message } : item)
      }
      this.setSessionRunning([this.live?.live, this.live?.stored], false)
      this.emit()
      throw error
    }
  }

  private async promptContent(liveId: string, body: string, attachments: OutgoingAttachment[]) {
    const refs: string[] = []
    const images: Array<{ path: string; mime: string }> = []
    for (const file of attachments) {
      const staged = await this.stageAttachment(liveId, file)
      if (staged.ref) refs.push(staged.ref)
      if (staged.image) images.push(staged.image)
    }
    return {
      text: [...refs, body].filter(Boolean).join('\n\n') || 'What do you see in this image?',
      ...(images.length ? { attachments: images } : {})
    }
  }

  async queue(text: string, attachments: OutgoingAttachment[] = []): Promise<void> {
    const body = text.trim()
    if (!body && !attachments.length) throw new Error('Write a message to queue.')
    await this.ensureLive()
    const session = this.live!
    const entry: QueuedMessage = {
      id: crypto.randomUUID(), sessionId: session.stored, text: body,
      attachmentNames: attachments.map(file => file.name), status: 'queued', createdAt: Date.now()
    }
    const content = await this.promptContent(session.live, body, attachments)
    const submit = () => this.rpc('prompt.submit', {
      ...this.scope({ session_id: this.live!.live }), ...content, input_id: entry.id, queued: true
    })
    let response: unknown
    try {
      response = await submit()
    } catch (error) {
      // Reconnect can leave this.live on a session the gateway no longer
      // serves; reopen the stored one and retry once before failing.
      const message = error instanceof Error ? error.message : String(error)
      if (!/not_found/i.test(message) || !(await this.recoverLiveSession())) throw error
      response = await submit()
    }
    this.trackReceipt(entry, asRecord(response))
  }

  private trackReceipt(entry: QueuedMessage, receipt: Record<string, unknown>): void {
    if (receipt.status === 'rejected' || receipt.status === 'failed' || receipt.outcome === 'failed') {
      throw new Error('Hermes could not run the queued message.')
    }
    if (receipt.status === 'started' || receipt.status === 'streaming' || receipt.status === 'terminal' || receipt.voice_stopped === true) return
    if (receipt.status !== 'queued' && receipt.status !== 'unknown') {
      throw new Error('Unexpected queue status. Check the chat before resending.')
    }
    if (typeof receipt.admission_id !== 'string' || !receipt.admission_id) {
      throw new Error('Hermes did not return a queue receipt. Check the chat before resending.')
    }
    entry.status = receipt.status
    entry.admissionId = receipt.admission_id
    this.queued.push(entry)
    this.startQueuePolling()
    this.emit()
  }

  /** Dismiss a failed row, or cancel a live one through the gateway's own verb. */
  async deleteQueued(id: string): Promise<void> {
    await this.removeQueued(id)
  }

  /**
   * Replace a queued message. The gateway admits the edit as a brand new entry at
   * the back of its FIFO, so the local list is reordered to match.
   */
  async editQueued(id: string, text: string): Promise<void> {
    const entry = this.queued.find(item => item.id === id)
    if (!entry) return
    const body = text.trim()
    if (!body) throw new Error('Write the message before saving it.')
    if (!entry.admissionId) throw new Error('This gateway did not give the queued message an admission id.')
    const receipt = asRecord(await this.rpc('prompt.replace_queued', {
      session_id: entry.sessionId,
      admission_id: entry.admissionId,
      submission_id: crypto.randomUUID(),
      text: body
    }))
    if (receipt.status === 'failed' || receipt.status === 'rejected' || receipt.outcome === 'failed') {
      throw new Error('Hermes could not save that edit.')
    }
    const next = typeof receipt.admission_id === 'string' ? receipt.admission_id : ''
    if (next) entry.admissionId = next
    entry.text = body
    entry.status = 'queued'
    entry.error = ''
    this.queued = [...this.queued.filter(item => item !== entry), entry]
    this.emit()
  }

  /** Cancel a queued message without ever interrupting a turn that already started. */
  async removeQueued(id: string): Promise<void> {
    const entry = this.queued.find(item => item.id === id)
    if (!entry) return
    if (entry.status === 'failed') {
      this.queued = this.queued.filter(item => item !== entry)
      this.emit()
      return
    }
    if (!entry.admissionId) throw new Error('This gateway did not give the queued message an admission id.')
    const receipt = asRecord(await this.rpc('prompt.cancel', {
      session_id: entry.sessionId,
      admission_id: entry.admissionId
    }))
    const outcome = typeof receipt.outcome === 'string' ? receipt.outcome : ''
    if (receipt.status === 'terminal' && outcome === 'cancelled') {
      this.queued = this.queued.filter(item => item !== entry)
      this.emit()
      return
    }
    if (receipt.status === 'started' || outcome === 'interrupted') {
      throw new Error('That message already started running, so it cannot be removed.')
    }
    throw new Error('Hermes did not confirm the cancel. Check the chat before trying again.')
  }

  /** Send a queued message into the running turn, or straight away when it is idle.
   *  Resolves with the steer note when it was steered (so the chat can show its card),
   *  or null when it went out as a normal turn. */
  async sendQueuedNow(id: string): Promise<string | null> {
    const entry = this.queued.find(item => item.id === id)
    if (!entry) return null
    const text = entry.text
    // Prefer the atomic server verb `prompt.steer_queued` when the row has an admission id
    // so a turn completing mid-flight never drops or duplicates the queued message.
    if (entry.admissionId) {
      try {
        const receipt = asRecord(await this.rpc('prompt.steer_queued', {
          session_id: entry.sessionId,
          admission_id: entry.admissionId
        }))
        if (receipt.status === 'queued' || receipt.status === 'started' || receipt.steering === true || receipt.ok === true) {
          this.queued = this.queued.filter(item => item !== entry)
          this.emit()
          return 'Steered — the agent will read it at its next tool call.'
        }
      } catch (error) {
        const msg = error instanceof Error ? error.message : ''
        // Fall through to legacy remove+steer only when the gateway doesn't support the verb.
        if (!/method not found|unknown method|invalid|unsupported|not_found/i.test(msg)) {
          throw error
        }
      }
    }
    await this.removeQueued(id)
    try {
      // steer() resolves with 'not_running' (instead of throwing) when the turn
      // ended in between; sending as the next turn keeps the text from vanishing.
      const note = await this.steer(text)
      if (note !== 'not_running') return note
    } catch {
      // fall through to a normal send
    }
    await this.send(text)
    return null
  }

  /** Priority-interrupt the active turn with a new prompt via `interrupt_admission_id`,
   *  falling back to `interrupt()` + `send()` when no admission id is active. */
  async interruptAndSend(text: string, attachments: OutgoingAttachment[] = [], replyTo?: ReplyToMeta): Promise<void> {
    if (this.turnAdmissionId) {
      await this.send(text, attachments, replyTo, { interruptActive: true })
      return
    }
    await this.interrupt().catch(() => undefined)
    await this.send(text, attachments, replyTo)
  }

  /** Resume a paused/held server-owned prompt queue for the active session. */
  async resumeQueue(): Promise<boolean> {
    const id = this.live?.live || this.live?.stored
    if (!id) return false
    try {
      await this.rpc('prompt.resume_queue', this.scope({ session_id: id }))
      void this.refreshQueued()
      return true
    } catch {
      return false
    }
  }

  /** Redirect the active model turn toward new instructions while keeping valid work. */
  async redirect(text: string): Promise<string> {
    await this.ensureLive()
    for (let attempt = 0; attempt < 2; attempt += 1) {
      let generation = this.executionGeneration
      if (!generation) generation = await this.fetchGeneration()
      if (!generation) return 'not_running'
      try {
        const result = await this.rpc('session.redirect', this.scope({
          session_id: this.live!.live,
          text: text.trim(),
          execution_generation: generation
        }))
        const record = asRecord(result)
        if (record.status === 'redirected' || record.status === 'queued') {
          return 'Redirected — adjusting the current task.'
        }
        if (record.status === 'rejected') return 'not_running'
        return 'Redirected — adjusting the current task.'
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error)
        if (attempt === 0 && /stale|generation/i.test(message)) {
          this.executionGeneration = await this.fetchGeneration()
          continue
        }
        if (/not supported|does not support|method not found/i.test(message)) {
          return this.steer(text)
        }
        throw error
      }
    }
    return 'not_running'
  }

  private startQueuePolling(): void {
    if (this.queuePoll) return
    this.queuePoll = setInterval(() => {
      void this.refreshQueued()
    }, 1500)
  }

  /** Restart receipt polling for entries that survived a disconnect. */
  private resumeQueuePolling(): void {
    if (!this.queued.some(entry => entry.status !== 'failed' && entry.admissionId)) return
    this.startQueuePolling()
    void this.refreshQueued()
  }

  private async refreshQueued(): Promise<void> {
    if (this.queuePolling) return
    const pending = this.queued.filter(entry => entry.status !== 'failed' && entry.admissionId)
    if (!pending.length) {
      if (this.queuePoll) clearInterval(this.queuePoll)
      this.queuePoll = null
      return
    }
    this.queuePolling = true
    try {
      for (const entry of pending) {
        try {
          const result = await this.rpc('prompt.receipt', {
            session_id: entry.sessionId,
            admission_id: entry.admissionId
          })
          const record = asRecord(result)
          if (record.status === 'failed' || record.status === 'rejected' || record.outcome === 'failed') {
            entry.status = 'failed'
            entry.error = 'Hermes could not run this queued message.'
          } else if (record.status === 'started' || record.status === 'terminal' || record.status === 'cancelled') {
            this.queued = this.queued.filter(item => item !== entry)
          } else if (record.status === 'unknown' || record.status === 'queued') {
            entry.status = record.status
          }
        } catch {
          // Keep the entry; a transient receipt error should not drop the user's message.
        }
      }
      this.emit()
    } finally {
      this.queuePolling = false
      if (!this.queued.some(entry => entry.status !== 'failed' && entry.admissionId) && this.queuePoll) {
        clearInterval(this.queuePoll)
        this.queuePoll = null
      }
    }
  }

  /** Reply mid-turn so the agent reads it at its next tool result. */
  async steer(text: string): Promise<string> {
    await this.ensureLive()
    for (let attempt = 0; attempt < 2; attempt += 1) {
      let generation = this.executionGeneration
      if (!generation) generation = await this.fetchGeneration()
      if (!generation) return 'not_running'
      try {
        const result = await this.rpc('session.steer', this.scope({ session_id: this.live!.live, text: text.trim(), execution_generation: generation }))
        const record = asRecord(result)
        if (record.status === 'queued') return 'Steered — the agent will read it at its next tool call.'
        // The contract's "not corrected, queue it as the next prompt": reporting
        // rejected here would leave the caller with a cleared composer and no send.
        if (record.status === 'rejected') return 'not_running'
        return 'Steer sent.'
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error)
        if (/stale_generation/i.test(message)) {
          this.executionGeneration = 0
          if (await this.fetchGeneration()) continue
          this.markSessionIdle()
          return 'not_running'
        }
        if (/invalid_params/i.test(message)) {
          // A gateway without the steer control answers invalid_params: let the
          // caller fall back to a normal send instead of dropping the text.
          this.executionGeneration = 0
          continue
        }
        // A reconnect can leave this.live on a session the gateway no longer
        // serves; reopen the stored one once and retry before giving up.
        if (/not_found/i.test(message) && attempt === 0 && await this.recoverLiveSession()) {
          this.executionGeneration = 0
          continue
        }
        if (/not_found/i.test(message)) return 'not_running'
        throw error
      }
    }
    return 'not_running'
  }

  /**
   * The gateway stopped serving this.live (dropped subscription after a
   * reconnect, restarted process, or a session from another profile). Re-open
   * the stored session so control RPCs can find it again; false when it is
   * genuinely gone and the caller must degrade instead of failing.
   */
  private async recoverLiveSession(): Promise<boolean> {
    const stored = this.live?.stored
    if (!stored) return false
    try {
      await this.openSession(stored)
    } catch {
      return false
    }
    return Boolean(this.live && (this.live.stored === stored || this.live.live === stored))
  }

  /** Run the gateway's dedicated compression RPC, then show its new history. */
  async compress(): Promise<string> {
    await this.ensureLive()
    const sessionId = this.live?.live
    if (!sessionId) throw new Error('This chat is not attached to a session yet — send a message first, then compress.')
    // `session.mutate operation:'compress'` is fenced by expected_revision and
    // expected_generation. Use `omit_messages: true` so long sessions don't ship the
    // full transcript just to read fresh revision/generation numbers.
    const readFences = async (): Promise<{ revision: number; generation: number }> => {
      const resumed = await this.rpc('session.resume', this.scope({
        session_id: sessionId,
        omit_messages: true
      })).catch(() => null)
      const resumedBody = asRecord(resumed)
      const generation = typeof resumedBody.execution_generation === 'number'
        ? resumedBody.execution_generation
        : (Number.isFinite(this.executionGeneration) ? this.executionGeneration : 0)
      const revision = typeof resumedBody.revision === 'number'
        ? resumedBody.revision
        : (Number.isFinite(this.revision) ? this.revision : 0)
      this.executionGeneration = generation
      this.revision = revision
      return { revision, generation }
    }
    let { revision, generation } = await readFences()
    const requestId = `compress:${crypto.randomUUID()}`
    const runMutate = (rid: string, rev: number, gen: number) => this.rpc('session.mutate', this.scope({
      session_id: sessionId,
      request_id: rid,
      expected_revision: rev,
      expected_generation: gen,
      operation: 'compress',
      payload: {}
    }), 300_000)
    let result: unknown
    try {
      result = await runMutate(requestId, revision, generation)
    } catch (error) {
      const message = error instanceof Error ? error.message : ''
      const isTransportDrop = /10054|forcibly closed|connection reset|broken pipe|not connected|socket.*closed|websocket.*closed|disconnect|eof/i.test(message)
      const isStaleFence = /stale_revision|stale_generation/i.test(message)
      if (isTransportDrop && this.baseUrl) {
        // The gateway wraps compress in asyncio.shield, so compression keeps running
        // even if the client WebSocket drops mid-way (e.g. at 92%). Re-dial and replay
        // with the exact same request_id so the gateway returns its stored receipt
        // instead of surfacing a false error or compressing twice.
        try { this.socket?.close() } catch { /* ignore */ }
        const dial = await this.openSocket(this.baseUrl, this.token, false)
        this.wsUrl = dial.wsUrl
        this.protocols = dial.protocols
        this.socket = dial.socket
        result = await runMutate(requestId, revision, generation)
      } else if (isStaleFence) {
        ({ revision, generation } = await readFences())
        result = await runMutate(`compress:${crypto.randomUUID()}`, revision, generation)
      } else {
        throw error
      }
    }
    const record = asRecord(result)
    const rows = Array.isArray(record.messages) ? record.messages : null
    if (rows) {
      this.transcript = historyFromRows(rows)
      this.emit()
    }
    void this.refreshSessions()
    // A messaging chat compresses through the gateway's own lane: rotation gives a
    // new session id, in-place compaction keeps the old one. Either way the viewer
    // must reload that transcript, otherwise the chat looks unchanged after a
    // successful compression.
    const targetSession = typeof record.target_session_id === 'string' ? record.target_session_id : ''
    if (record.status === 'compressed' && targetSession) {
      try {
        await this.openSession(targetSession)
      } catch {
        // Keep the report even if the reload fails; the next open fetches it.
      }
    }
    if (record.status === 'pending') {
      return 'Compression is still running on Hermes; the new history will appear when it finishes.'
    }
    const summary = asRecord(record.summary)
    const headline = typeof summary.headline === 'string' ? summary.headline : ''
    const tokenLine = typeof summary.token_line === 'string' ? summary.token_line : ''
    const hostAck = asRecord(record.host_ack)
    const ack = typeof hostAck.output === 'string' ? hostAck.output : ''
    const message = typeof record.message === 'string' ? record.message : ''
    return [headline, tokenLine, ack, message].filter(Boolean).join('\n') || 'Context compressed.'
  }

  /** Fallback for any other gateway slash command. */
  async slash(command: string): Promise<string> {
    await this.ensureLive()
    const cleaned = command.trim().replace(/^\/+/, '')
    const name = cleaned.split(/\s+/)[0] || 'command'
    if (name === 'usage' && !cleaned.includes(' ')) return await this.usageReport()
    const arg = cleaned.slice(name.length).trim()
    // /goal mutates this chat's goal state in-process; its slash.exec path runs the CLI
    // worker, which refuses a chat it does not own (permission_denied). command.dispatch is
    // the same handler the gateway's own /goal uses, so it works for a watcher client too.
    if (name === 'goal') {
      const dispatched = asRecord(await this.rpc('command.dispatch', this.scope({
        session_id: this.live!.live, name: 'goal', arg
      })))
      const kickoff = typeof dispatched.message === 'string' ? dispatched.message : ''
      if (dispatched.type === 'send' && kickoff.trim()) {
        await this.send(kickoff)
        return typeof dispatched.notice === 'string' ? dispatched.notice : 'Goal set.'
      }
      const goalOutput = [dispatched.output, dispatched.notice, dispatched.warning]
        .filter(value => typeof value === 'string' && value.trim()).join('\n')
      return goalOutput || '/goal: no output'
    }
    const result = await this.rpc('slash.exec', {
      session_id: this.live!.live,
      command: cleaned
    })
    const record = asRecord(result)
    // The gateway's dispatch payloads carry the prompt as `message` (the TUI reads it);
    // `text` stays for older payloads, which used to drop a /goal kickoff silently.
    const sent = typeof record.message === 'string' ? record.message : record.text
    if ((record.type === 'send' || record.type === 'skill') && typeof sent === 'string' && sent.trim()) {
      await this.send(sent)
      return typeof record.notice === 'string' ? record.notice : `/${name}: sent.`
    }
    const output = [record.output, record.warning].filter(value => typeof value === 'string' && value.trim()).join('\n')
    return output || `/${name}: no output`
  }

  /** The live turn's generation, or 0 when the session is not running. */
  private async fetchGeneration(): Promise<number> {
    if (!this.live) return 0
    try {
      const resumed = await this.rpc('session.resume', { session_id: this.live.live })
      const body = asRecord(resumed)
      if (body.running === false) {
        this.markSessionIdle()
        return 0
      }
      if (typeof body.execution_generation === 'number') this.executionGeneration = body.execution_generation
    } catch {
      // The caller turns a missing generation into a clear message.
    }
    return this.executionGeneration
  }

  /** Clear a stale working state when the gateway says this session has no live turn. */
  private markSessionIdle(): void {
    this.executionGeneration = 0
    this.transcript = { ...this.transcript, streaming: false }
    if (this.live) {
      this.sessions = this.sessions.map(row =>
        row.id === this.live?.live || row.id === this.live?.stored ? { ...row, running: false } : row)
    }
    this.emit()
  }

  private async ensureLive(): Promise<void> {
    if (this.live) return
    const created = await this.createSession()
    // session.create alone does not put the session in the connection's
    // subscriptions; file.attach (unlike prompt.submit) requires it.
    await this.openSession(created.stored)
    if (this.reasoningVisible) void this.setReasoningVisible(true)
  }

  /** Stage bytes in the session workspace, the same RPCs Hermes Desktop uses. */
  private async stageAttachment(sessionId: string, file: OutgoingAttachment): Promise<{ ref: string; image?: { path: string; mime: string } }> {
    try {
      return await this.attachStaged(sessionId, file)
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error)
      if (!/permission_denied/i.test(message)) throw error
      // A reconnect can drop the server-side subscription while the UI still
      // shows the session. Re-attach once, then retry the upload.
      await this.resumeSubscription(sessionId)
      return await this.attachStaged(sessionId, file)
    }
  }

  private async attachStaged(sessionId: string, file: OutgoingAttachment): Promise<{ ref: string; image?: { path: string; mime: string } }> {
    if (file.mime.startsWith('image/')) {
      const result = await this.rpc('image.attach_bytes', this.scope({
        session_id: sessionId,
        content_base64: file.base64,
        filename: file.name
      }))
      const record = asRecord(result)
      if (record.attached !== true) {
        throw new Error(typeof record.message === 'string' ? record.message : `Could not attach ${file.name}.`)
      }
      const path = typeof record.path === 'string' ? record.path : ''
      return { ref: path ? `@image:${path}` : '', image: path ? { path, mime: file.mime } : undefined }
    }
    const result = await this.rpc('file.attach', this.scope({
      session_id: sessionId,
      name: file.name,
      data_url: `data:${file.mime || 'application/octet-stream'};base64,${file.base64}`
    }))
    const record = asRecord(result)
    if (record.attached !== true || typeof record.ref_text !== 'string') {
      throw new Error(typeof record.message === 'string' ? record.message : `Could not attach ${file.name}.`)
    }
    return { ref: record.ref_text }
  }

  private async resumeSubscription(sessionId: string): Promise<void> {
    const resumed = await this.rpc('session.resume', this.scope({ session_id: sessionId })).catch(() => null)
    const body = asRecord(resumed)
    if (typeof body.subscription_id !== 'string' || !body.subscription_id) return
    if (!this.live || this.live.live === sessionId) {
      this.live = { ...(this.live || { live: sessionId, stored: sessionId }), subscriptionId: body.subscription_id, profile: this.live?.profile ?? this.activeProfile }
    }
  }

  async interrupt(): Promise<void> {
    if (!this.live) return
    await this.rpc('session.interrupt', this.scope({ session_id: this.live.live })).catch(() => undefined)
    this.transcript = { ...this.transcript, streaming: false }
    this.emit()
  }

  async answer(id: string, result: unknown): Promise<void> {
    const question = this.question
    if (question?.id === id && question.test) {
      this.question = null
      this.emit()
      return
    }
    if (question?.id === id && question.promptId) {
      const record = asRecord(result)
      if (question.method === 'approval.request') {
        const choice = typeof record.choice === 'string' ? record.choice : 'deny'
        try {
          await this.rpc('approval.respond', this.scope({
            session_id: question.sessionId,
            execution_generation: question.executionGeneration ?? 0,
            prompt_id: question.promptId,
            choice
          }))
        } catch (error) {
          // The same prompt can be settled from another surface (Hermes mobile) first:
          // the gateway then answers not_found, which is a no-op here, not an error.
          const message = error instanceof Error ? error.message : String(error)
          if (!/not_found|no such|unknown/i.test(message)) throw error
        }
      } else if (question.method === 'clarify.request') {
        let answer = typeof record.answer === 'string' ? record.answer : ''
        if (!answer && record.answers && typeof record.answers === 'object') {
          const answers = asRecord(record.answers)
          answer = Object.values(answers)
            .flatMap(value => Array.isArray(value) ? value : [value])
            .map(value => String(value))
            .filter(Boolean)
            .join(', ')
        }
        try {
          await this.rpc('clarify.respond', this.scope({
            session_id: question.sessionId,
            execution_generation: question.executionGeneration ?? 0,
            prompt_id: question.promptId,
            answer
          }))
        } catch (error) {
          // Already answered from another surface: not_found is the settled state.
          const message = error instanceof Error ? error.message : String(error)
          if (!/not_found|no such|unknown/i.test(message)) throw error
        }
      } else {
        this.socket?.respond(id, result)
      }
      if (this.question?.id === id) this.question = null
      this.emit()
      return
    }
    this.socket?.respond(id, result)
    if (this.question?.id === id) this.question = null
    this.emit()
  }

  async setModel(model: string, provider: string, confirm = false): Promise<string> {
    const previousModel = this.side.models.currentModel
    const previousProvider = this.side.models.currentProvider
    const previousGlobalModel = this.side.globalModel
    const previousGlobalProvider = this.side.globalProvider
    // Optimistically reflect the chosen model in the header immediately; roll back
    // if the gateway rejects the change or asks for confirmation.
    this.side.models = { ...this.side.models, currentModel: model, currentProvider: provider }
    this.side.globalModel = model
    this.side.globalProvider = provider
    this.emit()
    try {
      const response = await this.postJson('/api/model/set', {
        scope: 'main',
        provider,
        model,
        confirm_expensive_model: confirm,
        profile: this.activeProfile || undefined
      })
      const body = asRecord(response)
      if (body.confirm_required === true && !confirm) {
        throw new Error(String(body.confirm_message || 'Hermes asked for confirmation before switching to this model.'))
      }
      if (body.ok === false) {
        throw new Error(String(body.confirm_message || body.detail || 'Hermes did not change the model.'))
      }
    } catch (error) {
      this.side.models = { ...this.side.models, currentModel: previousModel, currentProvider: previousProvider }
      this.side.globalModel = previousGlobalModel
      this.side.globalProvider = previousGlobalProvider
      this.emit()
      throw error
    }
    if (this.live) {
      void this.tryRpc('command.dispatch', this.scope({ session_id: this.live.live, name: 'model', arg: model }))
    }
    void this.refreshSideData()
    return 'Model saved on Hermes. New messages use it.'
  }

  /** Save the ordered fallback model chain on the active profile's config. */
  async setFallbackModels(entries: FallbackModelEntry[]): Promise<string> {
    const cleaned: FallbackModelEntry[] = []
    for (const entry of Array.isArray(entries) ? entries : []) {
      if (!entry || typeof entry !== 'object') continue
      const provider = typeof entry.provider === 'string' ? entry.provider.trim() : ''
      const model = typeof entry.model === 'string' ? entry.model.trim() : ''
      if (!provider || !model) continue
      cleaned.push({ ...entry, provider, model })
    }
    const response = await this.putJson('/api/config', {
      config: { fallback_providers: cleaned },
      profile: this.activeProfile || undefined
    })
    const body = asRecord(response)
    if (body.ok === false) {
      throw new Error(String(body.detail || 'Hermes did not save the fallback models.'))
    }
    this.side = { ...this.side, fallbackModels: cleaned }
    this.profileSideCache.set(this.profileCacheKey(), { ...this.side })
    this.emit()
    return cleaned.length
      ? 'Fallback models saved on Hermes.'
      : 'Fallback models cleared on Hermes.'
  }

  /** Active scheduled cron jobs on the connected Hermes profile. */
  async listCronJobs(): Promise<Array<{
    id: string
    name: string
    schedule: string
    nextRunAt: string | null
    lastStatus: string | null
    enabled: boolean
    state: string
  }>> {
    try {
      const profile = encodeURIComponent(this.activeProfile || 'default')
      const raw = await this.getJson(`/api/cron/jobs?profile=${profile}`)
      const rec = asRecord(raw)
      const rows = Array.isArray(raw) ? raw : (Array.isArray(rec.jobs) ? rec.jobs : [])
      return rows.flatMap((entry) => {
        const row = asRecord(entry)
        const id = String(row.job_id || row.id || '').trim()
        if (!id) return []
        const enabled = row.enabled !== false
        const state = String(row.state || (enabled ? 'scheduled' : 'paused')).trim()
        return [{
          id,
          name: String(row.name || id).trim(),
          schedule: String(row.schedule_display || row.schedule || '').trim(),
          nextRunAt: typeof row.next_run_at === 'string' ? row.next_run_at : null,
          lastStatus: typeof row.last_status === 'string' ? row.last_status : null,
          enabled,
          state,
        }]
      })
    } catch {
      return []
    }
  }

  /** Trigger a cron job immediately on the connected Hermes profile. */
  async triggerCronJob(jobId: string): Promise<boolean> {
    try {
      const profile = encodeURIComponent(this.activeProfile || 'default')
      const response = await this.authFetch(
        buildGatewayHttpUrl(this.baseUrl, `/api/cron/jobs/${encodeURIComponent(jobId)}/trigger?profile=${profile}`),
        { method: 'POST', headers: this.headers(), cache: 'no-store' },
      )
      return response.ok
    } catch {
      return false
    }
  }

  /** Inbox: automated routine / cron deliveries via gateway WS RPC `inbox.list`. */
  async listInbox(limit = 200): Promise<{
    items: Array<{
      session_id: string
      job_id: string
      job_name: string
      delivered_at: number
      preview: string
      unread: boolean
      running: boolean
    }>
    unreadCount: number
  }> {
    try {
      const res = await this.rpc('inbox.list', this.scope({ limit }))
      const rec = asRecord(res)
      const rawItems = Array.isArray(rec.items) ? rec.items : []
      const items = rawItems.flatMap((entry) => {
        const r = asRecord(entry)
        const session_id = String(r.session_id || '').trim()
        if (!session_id) return []
        return [{
          session_id,
          job_id: String(r.job_id || '').trim(),
          job_name: String(r.job_name || r.job_id || 'Routine').trim(),
          delivered_at: Number(r.delivered_at || 0),
          preview: String(r.preview || '').trim(),
          unread: Boolean(r.unread),
          running: Boolean(r.running),
        }]
      })
      const unreadCount = typeof rec.unread_count === 'number'
        ? rec.unread_count
        : items.filter(i => i.unread).length
      return { items, unreadCount }
    } catch {
      return { items: [], unreadCount: 0 }
    }
  }

  /** Mark an Inbox item read or unread via gateway WS RPC `inbox.read`. */
  async markInboxRead(sessionId: string, read = true): Promise<boolean> {
    try {
      await this.rpc('inbox.read', this.scope({ session_id: sessionId, read }))
      return true
    } catch {
      return false
    }
  }

  /** Bot desktop display controls (`display.status/start/stop/observe/lease.*`). */
  async displayStatus(): Promise<Record<string, unknown> | null> {
    try {
      return asRecord(await this.rpc('display.status', this.scope({})))
    } catch {
      return null
    }
  }

  async displayStart(): Promise<Record<string, unknown> | null> {
    return asRecord(await this.rpc('display.start', this.scope({})))
  }

  async displayStop(force = false): Promise<Record<string, unknown> | null> {
    return asRecord(await this.rpc('display.stop', this.scope({ force })))
  }

  async displayObserve(viewerId?: string): Promise<Record<string, unknown> | null> {
    const params = viewerId ? { viewer_id: viewerId } : {}
    return asRecord(await this.rpc('display.observe', this.scope(params)))
  }

  async displayLeaseAcquire(viewerId: string, reason = 'user takeover'): Promise<Record<string, unknown> | null> {
    return asRecord(await this.rpc('display.lease.acquire', this.scope({ viewer_id: viewerId, reason })))
  }

  async displayLeaseRelease(viewerId: string, force = false): Promise<Record<string, unknown> | null> {
    const params = force ? { force: true } : { viewer_id: viewerId }
    return asRecord(await this.rpc('display.lease.release', this.scope(params)))
  }

  /** Provider quota / subscription remaining windows from `/api/model/options`. */
  async getProviderQuotas(): Promise<Record<string, { remainingPercent: number; resetsAt: string | null; label: string }>> {
    const out: Record<string, { remainingPercent: number; resetsAt: string | null; label: string }> = {}
    const extractFromProviders = (providers: unknown[]) => {
      const nowMs = Date.now()
      for (const raw of providers) {
        const p = asRecord(raw)
        const slug = String(p.slug || '').trim().toLowerCase()
        if (!slug) continue
        const usage = asRecord(p.usage)
        const windows: Array<Record<string, unknown>> = []
        if (Array.isArray(usage.windows)) {
          for (const w of usage.windows) windows.push(asRecord(w))
        }
        if (Array.isArray(usage.accounts)) {
          for (const acc of usage.accounts) {
            const a = asRecord(acc)
            if (Array.isArray(a.windows)) {
              for (const w of a.windows) windows.push(asRecord(w))
            }
          }
        }
        let tightest: { remainingPercent: number; resetsAt: string | null; label: string } | null = null
        for (const w of windows) {
          const used = typeof w.used_percent === 'number' ? w.used_percent : null
          if (used === null) continue
          const resetsAt = typeof w.resets_at === 'string' && w.resets_at ? w.resets_at : null
          if (resetsAt) {
            const ts = Date.parse(resetsAt)
            if (!Number.isNaN(ts) && ts <= nowMs) continue
          }
          const remaining = Math.max(0, Math.min(100, Math.round(100 - used)))
          if (!tightest || remaining < tightest.remainingPercent) {
            tightest = {
              remainingPercent: remaining,
              resetsAt,
              label: String(w.label || '').trim(),
            }
          }
        }
        // Also support Nous-style plan_usage.gauges[]
        if (!tightest) {
          const planUsage = asRecord(p.plan_usage)
          if (Array.isArray(planUsage.gauges)) {
            for (const gRaw of planUsage.gauges) {
              const g = asRecord(gRaw)
              const frac = typeof g.left_fraction === 'number' ? g.left_fraction : null
              if (frac === null) continue
              const remaining = Math.max(0, Math.min(100, Math.round(frac * 100)))
              const resetsAt = typeof g.resets_at_ms === 'number' ? new Date(g.resets_at_ms).toISOString() : null
              if (!tightest || remaining < tightest.remainingPercent) {
                tightest = {
                  remainingPercent: remaining,
                  resetsAt,
                  label: String(g.label || g.title || '').trim(),
                }
              }
            }
          }
        }
        if (tightest) out[slug] = tightest
      }
    }
    try {
      const profile = encodeURIComponent(this.activeProfile || 'default')
      const base = asRecord(await this.getJson(`/api/model/options?profile=${profile}&explicit_only=1`))
      const providers = Array.isArray(base.providers) ? base.providers : []
      extractFromProviders(providers)
      const needsOnDemand = providers.some(raw => asRecord(asRecord(raw).usage).on_demand === true)
      if (needsOnDemand) {
        const extra = asRecord(await this.getJson(`/api/model/options?profile=${profile}&picker_usage=1`).catch(() => ({})))
        if (Array.isArray(extra.providers)) extractFromProviders(extra.providers)
      }
    } catch {
      // Older gateway without /api/model/options
    }
    return out
  }

  /** The gateway's own background-process registry for this session.
   *  null when the gateway does not serve process.list (older build), so the
   *  caller can keep its tool-call heuristic instead of showing an empty card. */
  async listProcesses(): Promise<BackgroundProcess[] | null> {
    if (!this.live?.live) return null
    try {
      const result = await this.rpc('process.list', this.scope({ session_id: this.live.live }))
      const rows = asRecord(result).processes
      if (!Array.isArray(rows)) return null
      return rows.flatMap(raw => {
        const row = asRecord(raw)
        const id = typeof row.session_id === 'string' ? row.session_id : ''
        if (!id) return []
        const rawStatus = String(row.status || 'running').trim()
        const exitCode = typeof row.exit_code === 'number'
          ? row.exit_code
          : typeof row.returncode === 'number'
            ? row.returncode
            : null
        const isRunning = /running|started|queued|pending/i.test(rawStatus)
        const isFailed = !isRunning && (
          (exitCode !== null && exitCode !== 0)
          || /fail|error|kill|crash|timeout|timed_out|abort|signal|terminat/i.test(rawStatus)
        )
        const rawOut = row.output_preview ?? row.last_output ?? row.tail ?? row.preview ?? row.output ?? row.stderr ?? row.stdout
        let detail = ''
        if (typeof rawOut === 'string' && rawOut.trim()) {
          const lines = rawOut.trim().split(/\r?\n/).map(l => l.trim()).filter(Boolean)
          detail = (lines[lines.length - 1] || '').slice(0, 220)
        }
        return [{
          id,
          label: String(row.command || 'Background task').trim() || 'Background task',
          status: isRunning ? 'running' as const : isFailed ? 'failed' as const : 'done' as const,
          exitCode,
          rawStatus,
          detail: detail || undefined,
          pid: typeof row.pid === 'number' ? row.pid : undefined,
          startedAt: typeof row.started_epoch === 'number' ? row.started_epoch * 1000 : undefined
        }]
      })
    } catch {
      return null
    }
  }

  /** Ask the gateway to stream this session's reasoning: the UI toggle only decides
   *  whether to paint it, and the gateway installs its reasoning sink from this
   *  session flag (display.show_reasoning is only the launch default). */
  async setReasoningVisible(enabled: boolean): Promise<void> {
    this.reasoningVisible = enabled
    if (!this.live?.live) return
    try {
      await this.rpc('config.set', this.scope({
        session_id: this.live.live, key: 'show_reasoning', value: enabled ? '1' : '0'
      }))
    } catch {
      // An older gateway or a messaging lane answers invalid_params/not_found: the
      // toggle still hides/shows whatever does arrive.
    }
  }

  /** Read the live session's current reasoning effort from the gateway. */
  private async readReasoning(): Promise<void> {
    if (!this.live?.live || !this.socket?.isOpen) return
    try {
      const result = await this.rpc('config.get', this.scope({
        session_id: this.live.live,
        key: 'reasoning'
      }))
      const body = asRecord(result)
      const value = body.value
      // Older gateways only returned the effective effort. With the flag, an
      // inherited/frozen value is not an explicit session choice and must not
      // hide the current global default.
      this.side.reasoning = typeof body.explicit === 'boolean'
        ? (body.explicit && typeof value === 'string' ? value : '')
        : (typeof value === 'string' ? value : '')
    } catch {
      // A gateway without the reasoning control keeps the menu but leaves it unset.
    }
  }

  /** Change this session's reasoning effort, the same ``/reasoning`` the CLI uses. */
  async setReasoning(value: string): Promise<string> {
    const level = value.trim().toLowerCase()
    const allowed = new Set(['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra', 'reset'])
    if (!allowed.has(level)) throw new Error('Choose a reasoning level from the menu.')
    if (!this.live?.live) await this.ensureLive()
    const sessionId = this.live!.live
    const result = await this.rpc('config.set', this.scope({
      session_id: sessionId,
      key: 'reasoning',
      value: level,
      scope: 'session'
    }))
    const body = asRecord(result)
    const reported = typeof body.value === 'string' ? body.value : level
    const next = level === 'reset' ? '' : reported
    // Show the chosen level immediately. The gateway can keep returning the
    // previous agent's level until its next turn rebuilds the agent.
    this.side.reasoning = next
    this.emit()
    if (level === 'reset') return 'Reasoning reset to the profile default on Hermes.'
    return `Reasoning set to ${reported} on Hermes. New messages use it.`
  }

  /** Change only this session's model, the same ``/model --session`` the CLI uses. */
  async setSessionModel(model: string, provider: string, confirm = false): Promise<string | { confirmationRequired: true; message: string; model: string; provider: string }> {
    if (!this.live?.live) await this.ensureLive()
    const sessionId = this.live!.live
    const resumed = await this.rpc('session.resume', this.scope({ session_id: sessionId }))
    const resumedBody = asRecord(resumed)
    if (typeof resumedBody.revision === 'number') this.revision = resumedBody.revision
    if (typeof resumedBody.execution_generation === 'number') {
      this.executionGeneration = resumedBody.execution_generation
    }
    const payload: Record<string, string> = { model }
    if (provider) payload.provider = provider
    const pending = this.pendingModelConfirmation
    if (confirm && pending && pending.sessionId === sessionId && pending.model === model && pending.provider === provider) {
      payload.confirm = pending.token
    }
    const result = await this.rpc('session.mutate', this.scope({
      session_id: sessionId,
      request_id: `model:${crypto.randomUUID()}`,
      expected_revision: this.revision,
      expected_generation: this.executionGeneration,
      operation: 'model',
      payload
    }))
    const record = asRecord(result)
    if (record.status === 'confirmation_required') {
      const token = typeof record.confirm === 'string' ? record.confirm : ''
      if (!token) throw new Error('Hermes asked for confirmation but did not send a confirmation token.')
      this.pendingModelConfirmation = { sessionId, model, provider, token }
      const message = typeof record.confirm_message === 'string' && record.confirm_message
        ? record.confirm_message
        : 'This model needs confirmation on Hermes.'
      return { confirmationRequired: true, message, model, provider }
    }
    this.pendingModelConfirmation = null
    if (record.status === 'refused' || record.status === 'failed') {
      throw new Error(String(record.detail || record.message || 'Hermes did not change the model.'))
    }
    // A model pick rebuilds the turn agent from that model's defaults, which can
    // drop an explicit per-session reasoning choice. Re-apply it before the
    // refresh reads the effective level back, so it never silently becomes High.
    const priorReasoning = this.side.reasoning
    if (priorReasoning && priorReasoning !== 'reset') {
      try {
        await this.rpc('config.set', this.scope({
          session_id: sessionId,
          key: 'reasoning',
          value: priorReasoning,
          scope: 'session'
        }))
        this.side.reasoning = priorReasoning
      } catch {
        // The model switch already succeeded; keep the displayed level honest if
        // this gateway refuses the follow-up write.
      }
    }
    await this.refreshSideData()
    const appliedModel = typeof record.model === 'string' && record.model ? record.model : model
    const appliedProvider = typeof record.provider === 'string' && record.provider ? record.provider : provider
    if (appliedModel) {
      this.side.models.currentModel = appliedModel
      if (appliedProvider) this.side.models.currentProvider = appliedProvider
      const ids = new Set([sessionId, this.live?.stored].filter(Boolean))
      this.sessions = this.sessions.map(row => ids.has(row.id) ? { ...row, model: appliedModel } : row)
      this.emit()
    }
    return 'Model saved for this chat. New messages use it.'
  }

  /** Drop a pending guarded-model confirmation without switching. */
  cancelSessionModel(): void {
    this.pendingModelConfirmation = null
  }

  /** Change the profile-wide default reasoning effort. */
  async setGlobalReasoning(value: string): Promise<string> {
    const level = value.trim().toLowerCase()
    const allowed = new Set(['none', 'minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'])
    if (!allowed.has(level)) throw new Error('Choose a reasoning level from the menu.')
    const profile = this.activeProfile
    const epoch = this.profileEpoch
    let result: unknown
    if (this.live?.live) {
      try {
        result = await this.rpc('config.set', this.scope({
          session_id: this.live.live,
          key: 'reasoning',
          value: level,
          scope: 'global'
        }))
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error)
        // Switching profile leaves this.live on the previous profile's session,
        // and the gateway refuses a session it does not serve with not_found.
        // Anything else is a real failure and must surface.
        if (!/not_found/i.test(message)) throw error
        result = undefined
      }
    }
    if (result === undefined) {
      // The global level is agent.reasoning_effort on disk; the config REST
      // endpoint writes it per profile without a live session, so a stale or
      // missing session never blocks the setting (and no chat is disturbed).
      const saved = await this.putJson('/api/config', {
        config: { agent: { reasoning_effort: level } },
        profile: profile || undefined
      })
      const savedBody = asRecord(saved)
      if (savedBody.ok === false) {
        throw new Error(String(savedBody.detail || 'Hermes did not save the reasoning level.'))
      }
      result = { value: level }
      if (epoch !== this.profileEpoch) return `Global reasoning set to ${level}. New chats use it.`
    }
    const body = asRecord(result)
    const reported = typeof body.value === 'string' ? body.value : level
    const hadSessionOverride = Boolean(this.side.reasoning)
    this.side.globalReasoning = reported
    // Do not overwrite an explicit session override; otherwise the header
    // falls back to the new global value through pickReasoning().
    if (!hadSessionOverride) this.side.reasoning = ''
    await this.readGlobalReasoning().catch(() => undefined)
    this.emit()
    return `Global reasoning set to ${reported}. New chats use it.`
  }

  /** Read the profile-wide default reasoning effort, independent of any session override. */
  private async readGlobalReasoning(): Promise<void> {
    if (!this.socket?.isOpen) return
    try {
      const result = await this.rpc('config.get', this.scope({ key: 'reasoning' }))
      const body = asRecord(result)
      const value = typeof body.global === 'string' ? body.global : body.value
      this.side.globalReasoning = typeof value === 'string' ? value : ''
    } catch {
      // A gateway without the reasoning control keeps the menu but leaves it unset.
    }
  }

  private async createSession(): Promise<{ live: string; stored: string }> {
    const params = buildCreateParams(this.contract, crypto.randomUUID(), undefined, undefined, this.activeProfile || undefined)
    // runtime.describe advertises CREATE_FIELDS for session.create and 'profile' is
    // not one of them, so buildCreateParams drops it: the session was born on the
    // gateway's home profile while every later call carried the selected one, and
    // the first message died with not_found. Name the profile explicitly — the
    // gateway accepts it (CanonicalCreateParams extends ProfileParams).
    if (this.activeProfile) params.profile = this.activeProfile
    let created: unknown
    try {
      created = await this.rpc('session.create', params)
    } catch (error) {
      const message = error instanceof Error ? error.message : ''
      if (/source|policy|unsupported|client/i.test(message)) {
        created = await this.rpc('session.create', {
          source: params.source === 'gui' ? 'tui' : params.source || 'tui',
          ...(this.activeProfile ? { profile: this.activeProfile } : {})
        })
      } else {
        throw error instanceof Error ? error : new Error(message || 'Hermes did not start a chat.')
      }
    }
    const ids = pickSessionIds(created)
    if (!ids) throw new Error('Hermes did not return a session id.')
    const createdBody = asRecord(created)
    if (typeof createdBody.execution_generation === 'number') this.executionGeneration = createdBody.execution_generation
    if (typeof createdBody.revision === 'number') this.revision = createdBody.revision
    await this.tryRpc('onboarding.skip', this.scope({ session_id: ids.live }))
    return ids
  }

  private async afterReady(): Promise<void> {
    await this.tryRpc('client.capabilities', { server_requests: true })
    const described = await this.tryRpc('runtime.describe', {})
    if (described.ok) this.contract = readCreateContract(described.value)
    void this.refreshGroups()
    if (this.activeGroupId) void this.syncGroup(false)
  }

  private providerForModel(model: string, choices = this.side.models.models, preferredProvider = this.side.models.currentProvider): string {
    if (!model) return ''
    const matches = choices.filter(item => modelIdsMatch(item.id, model))
    if (!matches.length) return ''
    const pref = (preferredProvider || '').trim().toLowerCase()
    if (pref) {
      const exact = matches.find(item => {
        const pid = (item.providerId || '').toLowerCase()
        const pname = (item.provider || '').toLowerCase()
        return pid === pref || pname === pref || (pid && pref.includes(pid)) || (pid && pid.includes(pref))
      })
      if (exact) return exact.providerId || exact.provider || ''
    }
    const hit = matches[0]
    return hit?.providerId || hit?.provider || ''
  }

  /** Re-read just the model inventory for the live session, not the profile default. */
  private async refreshModelOptions(): Promise<void> {
    const currentModel = this.side.models.currentModel
    const currentProvider = this.side.models.currentProvider
    // Prefer WS RPC `model.options` with `session_id` (same as Hermes Desktop): REST
    // `/api/model/options` ignores `session_id` and always returns the profile default,
    // whereas WS `model.options` reads the live session's real provider & model (e.g. `vertex`).
    let models: unknown = null
    let fromWsRpc = false
    if (this.live?.live && this.socket?.isOpen) {
      models = await this.rpc('model.options', this.scope({ session_id: this.live.live })).catch(() => null)
      if (models) fromWsRpc = true
    }
    if (!models) {
      models = await this.getJson(modelOptionsPath(this.live?.live)).catch(() => null)
    }
    if (!models) return
    const next = normalizeModels(models)
    if (next.models.length === 0 && this.side.models.models.length > 0) {
      next.models = this.side.models.models
    }
    if (fromWsRpc && next.currentModel && next.currentProvider) {
      this.side.models = next
      return
    }
    if (currentModel) {
      const sameModel = modelIdsMatch(currentModel, next.currentModel)
      const provider = (sameModel ? next.currentProvider : '')
        || this.providerForModel(currentModel, next.models, next.currentProvider || currentProvider)
        || next.currentProvider
        || currentProvider
      next.currentModel = currentModel
      next.currentProvider = provider
    }
    this.side.models = next
  }

  private async refreshSideData(): Promise<void> {
    const profileEpoch = this.profileEpoch
    const soulPath = `/api/profiles/${encodeURIComponent(this.activeProfile || 'default')}/soul`
    const [models, globalModels, skills, memory, soul, config] = await Promise.all([
      this.getJson(modelOptionsPath(this.live?.live)).catch(() => null),
      this.getJson('/api/model/options').catch(() => null),
      this.getJson('/api/skills').catch(() => null),
      this.getJson('/api/memory').catch(() => null),
      this.getJson(soulPath).catch(() => null),
      this.getJson('/api/config').catch(() => null)
    ])
    // A profile switch while these requests were in flight must not repaint
    // the new profile with the previous profile's side data.
    if (profileEpoch !== this.profileEpoch) return
    const soulText = typeof asRecord(soul).content === 'string' ? String(asRecord(soul).content).trim() : ''
    const reasoning = this.side.reasoning
    const globalReasoning = this.side.globalReasoning
    const tokensPerSecond = this.side.tokensPerSecond
    const previousModel = this.side.models.currentModel
    const previousProvider = this.side.models.currentProvider
    const nextModels = models ? normalizeModels(models) : this.side.models
    const nextGlobal = globalModels ? normalizeModels(globalModels) : null
    if (this.live?.live) {
      const row = this.sessions.find(item => item.id === this.live?.live || item.id === this.live?.stored)
      const chosenModel = pickSessionModel(row?.model, previousModel)
      if (chosenModel) {
        const globalMatch = nextGlobal && modelIdsMatch(chosenModel, nextGlobal.currentModel)
        const sameModel = modelIdsMatch(chosenModel, previousModel)
        const authoritative = (sameModel ? previousProvider : '')
          || nextModels.currentProvider
          || (globalMatch ? nextGlobal.currentProvider : '')
        nextModels.currentModel = chosenModel
        nextModels.currentProvider = authoritative || this.providerForModel(chosenModel, nextModels.models) || previousProvider
      }
    }
    this.side = {
      models: nextModels,
      globalModel: nextGlobal ? nextGlobal.currentModel : this.side.globalModel,
      globalProvider: nextGlobal ? nextGlobal.currentProvider : this.side.globalProvider,
      fallbackModels: config ? normalizeFallbackModels(config) : this.side.fallbackModels,
      reasoning,
      globalReasoning,
      tokensPerSecond,
      skills: skills ? normalizeSkills(skills) : [],
      skillsNote: skills ? '' : 'This gateway does not share a skill list.',
      memory: memory ? normalizeMemory(memory) : { available: false, summary: '', notes: '', user: '', instructions: '' },
      instructionsNote: soulText
    }
    if (soulText) this.side.memory = { ...this.side.memory, instructions: soulText }
    await Promise.all([
      this.readReasoning().catch(() => undefined),
      this.readGlobalReasoning().catch(() => undefined)
    ])
    if (profileEpoch !== this.profileEpoch) return
    this.profileSideCache.set(this.profileCacheKey(), { ...this.side })
    this.emit()
  }

  side: {
    models: ReturnType<typeof normalizeModels>
    globalModel: string
    globalProvider: string
    fallbackModels: FallbackModelEntry[]
    reasoning: string
    globalReasoning: string
    tokensPerSecond: number | null
    skills: ReturnType<typeof normalizeSkills>
    skillsNote: string
    memory: MemoryView
    instructionsNote?: string
  } = {
    models: { currentModel: '', currentProvider: '', models: [] },
    globalModel: '',
    globalProvider: '',
    fallbackModels: [],
    reasoning: '',
    globalReasoning: '',
    tokensPerSecond: null,
    skills: [],
    skillsNote: '',
    memory: { available: false, summary: '', notes: '', user: '', instructions: '' },
    instructionsNote: ''
  }

  private async detachSession(sessionId: string, subscriptionId: string, profile: string): Promise<void> {
    if (!subscriptionId) return
    const params: Record<string, unknown> = { session_id: sessionId, subscription_id: subscriptionId }
    if (profile) params.profile = profile
    await this.tryRpc('session.detach', params)
  }

  private applyProfile(profile: AgentProfile): void {
    if (this.activeProfile !== profile.name || this.activeGatewayId !== profile.gatewayId) {
      // In-flight REST/WS reads from the profile the user just left must not
      // land in the new profile's history.
      this.profileEpoch += 1
      this.sessions = []
    }
    this.activeProfile = profile.name
    this.activeGatewayId = profile.gatewayId
    this.profileName = profile.label
    this.avatar = profile.avatar
  }

  /** Rename a profile's display label (presentation only: the directory never moves). */
  async renameProfile(gatewayId: string, name: string, title: string): Promise<string> {
    const profile = this.profiles.find(item => item.name === name && item.gatewayId === gatewayId)
    if (!profile) return 'That profile is not loaded any more.'
    const trimmed = title.trim()
    if (!trimmed) return 'Give the profile a name first.'
    const payload: Record<string, unknown> = {
      name: profile.name,
      ui_meta: { 'hermes-bots': { ...profile.botMeta, title: trimmed } }
    }
    if (typeof profile.metaRevision === 'number') {
      payload.ui_meta_expected_revisions = { 'hermes-bots': profile.metaRevision }
    }
    try {
      const result = asRecord(await this.rpc('profiles.configure', payload))
      if (Object.keys(asRecord(result.ui_meta_conflicts)).length > 0) {
        return 'The profile changed elsewhere. Reopen the app and try again.'
      }
      await this.refreshRoster()
      return ''
    } catch (err) {
      return err instanceof Error ? err.message : 'Could not rename that profile.'
    }
  }

  /** Set or clear a profile picture. PNG/JPEG/WebP up to 2 MB, as a data URL. */
  async setProfileAvatar(gatewayId: string, name: string, dataUrl: string | null): Promise<string> {
    const profile = this.profiles.find(item => item.name === name && item.gatewayId === gatewayId)
    if (!profile) return 'That profile is not loaded any more.'
    try {
      await this.rpc('profiles.set_asset', dataUrl
        ? { name: profile.name, asset: 'avatar', data: dataUrl }
        : { name: profile.name, asset: 'avatar', clear: true })
      await this.refreshRoster()
      return ''
    } catch (err) {
      return err instanceof Error ? err.message : 'Could not update that picture.'
    }
  }

  private async refreshRoster(): Promise<void> {
    const profiles: AgentProfile[] = []
    for (const gateway of this.gateways) {
      if (gateway.id === this.activeGatewayId && this.socket?.isOpen) {
        profiles.push(...await this.readProfiles(this.socket, gateway))
      } else {
        profiles.push(...await this.readProfiles(null, gateway))
      }
    }
    this.profiles = profiles
    if (!this.profiles.length) {
      this.profiles = [{
        gatewayId: this.activeGatewayId,
        name: 'default',
        label: 'Hermes',
        description: '',
        model: '',
        avatar: '',
        initial: 'H',
        hasAvatar: false,
        preview: '',
        lastActive: null,
        pinned: false,
        hidden: false,
        botMeta: {}
      }]
    }
    const current = this.profiles.find(profile => profile.gatewayId === this.activeGatewayId && profile.name === this.activeProfile)
    if (current) this.applyProfile(current)
    this.emit()
  }

  private async readProfiles(socket: HermesSocket | null, gateway: GatewayRef): Promise<AgentProfile[]> {
    let payload: unknown = null
    let owned = socket
    if (!owned) {
      try {
        const dial = await this.openSocket(gateway.url, gateway.token, false, false, { token: gateway.token, cookie: gateway.cookie })
        owned = dial.socket
      } catch {
        owned = null
      }
    }
    if (owned?.isOpen) {
      payload = await owned.request('profiles.list', { include_sessions: true }).catch(() => null)
    }
    let profiles = normalizeProfiles(payload, gateway.id)
    if (!profiles.length) {
      try {
        const headers = headersFor(gateway)
        if (this.browser) delete headers.Cookie
        const response = await this.authFetch(buildGatewayHttpUrl(gateway.url, '/api/profiles'), { headers })
        if (response.ok) profiles = normalizeProfiles(await response.json(), gateway.id)
      } catch {
        profiles = []
      }
    }
    if (owned?.isOpen) await this.attachAvatars(owned, profiles)
    if (owned && owned !== socket) owned.close()
    return profiles
  }

  private async attachAvatars(socket: HermesSocket, profiles: AgentProfile[]): Promise<void> {
    await Promise.all(profiles.map(async profile => {
      if (profile.hasAvatar === false) return
      const result = await socket.request('profiles.get_asset', { name: profile.name, asset: 'avatar' }).catch(() => null)
      const body = asRecord(result)
      if (body.found === true) profile.avatar = acceptAvatar(body.data)
    }))
  }

  private async activateGateway(gateway: GatewayRef): Promise<void> {
    this.socket?.close()
    this.socket = null
    this.live = null
    this.question = null
    this.transcript = emptyTranscript()
    this.listStyle = 'picker'
    this.baseUrl = gateway.url
    this.token = gateway.token
    this.activeGatewayId = gateway.id
    this.username = gateway.username || ''
    this.password = gateway.password || ''
    this.cookie = gateway.cookie || ''
    this.authMode = this.token ? 'token' : this.cookie ? 'password' : 'none'
    this.loginProvider = 'basic'
    if (this.username && this.password && !this.cookie && !this.token) {
      await this.passwordLogin(gateway.url)
      gateway.cookie = this.cookie
      this.authMode = 'password'
    }
    const status = await this.readStatus(gateway.url)
    this.version = status.version
    const dial = await this.openSocket(gateway.url, gateway.token, false)
    this.wsUrl = dial.wsUrl
    this.protocols = dial.protocols
    this.socket = dial.socket
    this.lastError = ''
    await this.afterReady()
  }

  /** Reload the hosted rooms this gateway serves (Bot Mode group chats). */
  async refreshGroups(): Promise<void> {
    if (!this.socket?.isOpen) return
    const listed = await this.tryRpc('groups.list', this.scope({ limit: 100, offset: 0 }))
    if (!listed.ok) {
      this.groupsError = listed.error
      this.emit()
      return
    }
    const body = asRecord(listed.value)
    const rooms = Array.isArray(body.rooms) ? body.rooms : []
    this.groups = rooms
      .map(normalizeGroupRoom)
      .filter((room): room is GroupSummary => Boolean(room))
      .sort((a, b) => b.updatedAt - a.updatedAt)
    this.groupsError = ''
    this.emit()
  }

  /** Create a local group chat with two or more Hermes profiles and open it. */
  async createGroup(name: string, memberProfiles: string[]): Promise<string> {
    const title = name.trim()
    if (!title) throw new Error('Give the group a name.')
    const unique = [...new Set(memberProfiles.map(profile => profile.trim()).filter(Boolean))]
    if (unique.length < 2) throw new Error('Pick at least two agents for the group.')
    if (unique.length > 6) throw new Error('A group can hold at most six agents.')
    const roomId = crypto.randomUUID()
    const members = unique.map(profile => ({
      member_id: profile,
      profile,
      handle: profile,
      target: { kind: 'local', profile }
    }))
    await this.rpc('groups.create', this.scope({ room_id: roomId, name: title, members }))
    await this.refreshGroups()
    await this.openGroup(roomId)
    return roomId
  }

  /** Open a group: paint its summary, load the log, and poll while it is visible. */
  async openGroup(roomId: string): Promise<void> {
    if (!roomId) return
    const summary = this.groups.find(room => room.id === roomId)
    this.activeGroupId = roomId
    this.activeGroup = {
      id: roomId,
      name: summary?.name || 'Group',
      members: summary?.members || [],
      events: [],
      cursor: 0,
      hasMore: false,
      running: false,
      working: false,
      blocked: false,
      loading: true
    }
    this.emit()
    await this.syncGroup(true)
    this.startGroupPolling()
  }

  closeGroup(): void {
    this.stopGroupPolling()
    if (!this.activeGroupId && !this.activeGroup) return
    this.activeGroupId = ''
    this.activeGroup = null
    this.emit()
  }

  /** Open a URL or remote VPS file in the right-hand Preview pane. */
  openDesktopPreview(url: string, label = ''): void {
    const trimmed = url.trim()
    if (!trimmed) return
    this.desktopPreview = {
      url: trimmed,
      label: label.trim(),
      sessionId: this.live?.stored || this.live?.live || '',
      openedAt: Date.now()
    }
    this.emit()
  }

  closeDesktopPreview(): void {
    if (!this.desktopPreview) return
    this.desktopPreview = null
    this.emit()
  }

  /** Read a file on the Hermes host via `/api/fs/read-data-url` or `/api/fs/read-text` (matching Hermes Desktop). */
  async readPreviewFile(path: string, mode: 'text' | 'dataUrl' = 'dataUrl'): Promise<{
    dataUrl?: string
    text?: string
    mimeType?: string
    language?: string
    binary?: boolean
    truncated?: boolean
    byteSize?: number
    path?: string
  }> {
    const trimmed = path.trim()
    if (!trimmed) throw new Error('Preview file path is empty.')
    const qs = new URLSearchParams({ path: trimmed })
    const sid = this.live?.live || this.live?.stored
    if (sid) qs.set('session_id', sid)
    const endpoint = mode === 'text' ? '/api/fs/read-text' : '/api/fs/read-data-url'
    const raw = await this.getJson(`${endpoint}?${qs.toString()}`)
    const body = asRecord(raw)
    return {
      ...(typeof body.dataUrl === 'string' ? { dataUrl: body.dataUrl } : {}),
      ...(typeof body.text === 'string' ? { text: body.text } : {}),
      ...(typeof body.mimeType === 'string' ? { mimeType: body.mimeType } : {}),
      ...(typeof body.language === 'string' ? { language: body.language } : {}),
      ...(typeof body.binary === 'boolean' ? { binary: body.binary } : {}),
      ...(typeof body.truncated === 'boolean' ? { truncated: body.truncated } : {}),
      ...(typeof body.byteSize === 'number' ? { byteSize: body.byteSize } : {}),
      ...(typeof body.path === 'string' ? { path: body.path } : {})
    }
  }

  /** Send a user message into the active group (gateway drives the member replies). */
  async sendGroupMessage(text: string): Promise<void> {
    const roomId = this.activeGroupId
    const trimmed = text.trim()
    if (!roomId) throw new Error('Open a group first.')
    if (!trimmed || this.groupSending) return
    this.groupSending = true
    this.emit()
    try {
      const eventId = crypto.randomUUID()
      await this.rpc('groups.send', this.scope({
        room_id: roomId,
        event_id: eventId,
        payload: { text: trimmed, thread_id: eventId }
      }))
      await this.syncGroup(false)
    } finally {
      this.groupSending = false
      this.emit()
    }
  }

  async disbandGroup(roomId: string): Promise<void> {
    if (!roomId) return
    await this.rpc('groups.disband', this.scope({ room_id: roomId }))
    if (this.activeGroupId === roomId) this.closeGroup()
    await this.refreshGroups()
  }

  private startGroupPolling(): void {
    if (this.groupPoll) return
    this.groupPoll = setInterval(() => {
      void this.syncGroup(false)
    }, 2000)
    ;(this.groupPoll as unknown as { unref?: () => void }).unref?.()
  }

  private stopGroupPolling(): void {
    if (this.groupPoll) clearInterval(this.groupPoll)
    this.groupPoll = null
    this.groupSyncing = false
  }

  private applyGroupState(value: unknown): void {
    if (!this.activeGroup) return
    const body = asRecord(value)
    const room = asRecord(body.room)
    const driver = asRecord(body.driver_status || body.driver)
    const name = typeof room.name === 'string' && room.name.trim() ? room.name.trim() : this.activeGroup.name
    const members = Array.isArray(room.members)
      ? room.members.map(normalizeGroupMember).filter((member): member is GroupMemberView => Boolean(member))
      : this.activeGroup.members
    const lastError = typeof driver.last_error === 'string' && driver.last_error ? driver.last_error : undefined
    this.activeGroup = {
      ...this.activeGroup,
      name,
      members: members.length ? members : this.activeGroup.members,
      running: driver.running === true,
      working: driver.working === true,
      blocked: driver.blocked === true,
      error: lastError
    }
  }

  /** Pull state + the log delta since the stored cursor for the open group. */
  private async syncGroup(reset = false): Promise<void> {
    const roomId = this.activeGroupId
    if (!roomId || !this.socket?.isOpen || this.groupSyncing) return
    this.groupSyncing = true
    try {
      if (reset) {
        const stated = await this.tryRpc('groups.state', this.scope({ room_id: roomId }))
        if (this.activeGroupId !== roomId) return
        if (stated.ok) this.applyGroupState(stated.value)
      }
      const cursor = reset ? 0 : (this.activeGroup?.cursor || 0)
      const logged = await this.tryRpc('groups.log', this.scope({ room_id: roomId, since_seq: cursor, limit: 200 }))
      if (this.activeGroupId !== roomId) return
      if (logged.ok) {
        const body = asRecord(logged.value)
        const rawEvents = Array.isArray(body.events) ? body.events : []
        const events = rawEvents.map(normalizeGroupEvent).filter((event): event is GroupEventView => Boolean(event))
        const previous = this.activeGroup
        if (previous) {
          this.activeGroup = {
            ...previous,
            events: reset ? events : mergeGroupEvents(previous.events, events),
            cursor: typeof body.cursor === 'number' ? body.cursor : previous.cursor,
            hasMore: body.has_more === true,
            loading: false,
            error: previous.error
          }
        }
      } else if (this.activeGroup) {
        this.activeGroup = {
          ...this.activeGroup,
          loading: false,
          error: reset ? logged.error : (this.activeGroup.error || logged.error)
        }
      }
      if (!reset) {
        const stated = await this.tryRpc('groups.state', this.scope({ room_id: roomId }))
        if (this.activeGroupId === roomId && stated.ok) this.applyGroupState(stated.value)
      }
      this.emit()
    } finally {
      this.groupSyncing = false
    }
  }

  private scope(params: Record<string, unknown>): Record<string, unknown> {
    // A session-scoped call names the profile that OWNS the session. Using the
    // profile the UI shows instead is how a steer/approval reached a session the
    // other authority does not serve and came back not_found.
    const owner = typeof params.session_id === 'string' && this.live?.profile ? this.live.profile : this.activeProfile
    if (!owner) return params
    return { ...params, profile: owner }
  }

  private async listSessions(params: Record<string, unknown>) {
    const scoped = this.scope(params)
    const listed = await this.tryRpc('session.list', scoped)
    if (listed.ok || !scoped.profile) return listed
    if (/extra inputs|invalid params/i.test(listed.error)) return this.tryRpc('session.list', params)
    return listed
  }

  /** Recent sessions over REST: the WS listing refuses limit > 200, so page 100 at a time. */
  private async listRecentSessions(maxRows: number): Promise<unknown[] | null> {
    const pageSize = 100
    const rows: unknown[] = []
    for (let offset = 0; offset < maxRows; offset += pageSize) {
      const page = await this.getJson(
        this.profileApiPath(`/api/sessions?limit=${pageSize}&offset=${offset}&order=recent`)
      ).catch(() => null)
      const pageRows = Array.isArray(page) ? page : asRecord(page).sessions
      if (!Array.isArray(pageRows) || pageRows.length === 0) break
      rows.push(...pageRows)
      if (pageRows.length < pageSize) break
    }
    return rows.length ? rows : null
  }

  /** A deferred resume answers before the transcript exists; page it over REST. Keyed by
   *  ``openEpoch`` so a chat opened meanwhile always wins. */
  private historyHydration: { id: string; epoch: number } | null = null
  private hydratedEpoch: number | null = null
  private historyHasMore = false
  private historyBeforeCursor: string | null = null
  private historyLoadedRows = 0
  private loadingEarlier = false

  private startHistoryHydration(id: string, epoch: number, expected: number): void {
    if (this.openEpoch !== epoch || this.hydratedEpoch === epoch) return
    if (this.historyHydration && this.historyHydration.epoch === epoch) return
    this.historyHydration = { id, epoch }
    this.historyHasMore = false
    this.historyBeforeCursor = null
    this.historyLoadedRows = 0
    void this.hydrateSessionHistory(id, epoch, expected)
  }

  private async hydrateSessionHistory(id: string, epoch: number, expected: number): Promise<void> {
    const pageSize = 120
    let painted = false
    try {
      // Fetch ONLY the newest 120 rows with bounded tool previews (matching Hermes Desktop).
      // Use /api/sessions/{id}/messages?profile=<name> (via getJson/withProfile) because
      // /p/<profile>/api/... returns the HTML shell on single-listener gateways.
      const latestRaw = await this.getJson(
        `/api/sessions/${encodeURIComponent(id)}/messages?limit=${pageSize}&offset=0&order=latest&include_compacted=true&tool_preview_chars=2048`
      ).catch(() => null)
      if (this.openEpoch !== epoch) return
      const latestRows = Array.isArray(latestRaw) ? latestRaw : asRecord(latestRaw).messages
      const latestPagination = asRecord(asRecord(latestRaw).pagination)
      if (Array.isArray(latestRows) && latestRows.length > 0) {
        const latestPage = historyFromRows(latestRows).messages
        // Always paint the fresh latest page from REST so returning to a cached
        // session never freezes on an old mid-turn snapshot missing the final reply.
        this.transcript = { messages: latestPage, streaming: this.transcript.streaming }
        this.historyLoadedRows = latestRows.length
        this.historyBeforeCursor = typeof latestPagination.next_cursor === 'string' && latestPagination.next_cursor
          ? latestPagination.next_cursor
          : null
        this.historyHasMore = latestPagination.has_more === true
          || latestRows.length >= pageSize
          || expected > this.historyLoadedRows
        painted = true
        if (this.openingEpoch === epoch) this.openingEpoch = 0
        this.emit()
        // If a single long agent turn filled the entire newest 120 rows without a
        // single user message (e.g. 200+ tool steps), pull older pages so the user
        // prompt and any earlier todo_list/context stay visible instead of vanishing.
        let extraPages = 0
        while (
          this.openEpoch === epoch
          && this.historyHasMore
          && extraPages < 5
          && !this.transcript.messages.some(m => m.role === 'user')
        ) {
          extraPages += 1
          const loaded = await this.loadEarlierHistory()
          if (!loaded) break
        }
      } else if (expected > 0 && !this.transcript.messages.length) {
        // Safety fallback: if REST returned empty/HTML on a non-empty session, pull messages via WS session.resume.
        const full = await this.rpc('session.resume', this.scope({ session_id: id })).catch(() => null)
        if (this.openEpoch !== epoch || !full) return
        const body = asRecord(full)
        const rawRows = Array.isArray(body.messages) ? body.messages : null
        const displayRows = Array.isArray(body.display_messages) ? body.display_messages : null
        const rows = rawRows ?? displayRows
        if (rows && rows.length > 0) {
          this.transcript = {
            messages: historyFromRows(rows, rawRows && displayRows ? displayRows : undefined).messages,
            streaming: this.transcript.streaming,
          }
          this.historyLoadedRows = rows.length
          this.historyHasMore = expected > rows.length || rows.length >= pageSize
          painted = true
          if (this.openingEpoch === epoch) this.openingEpoch = 0
          this.emit()
        }
      }
    } finally {
      if (this.historyHydration?.epoch === epoch) this.historyHydration = null
      if (painted && this.openEpoch === epoch) {
        this.hydratedEpoch = epoch
        this.cacheActiveTranscript()
        this.emit()
      }
    }
    if (!painted && expected === 0) return
  }

  /** Prepend one older page of 120 messages when the user clicks "Load earlier messages". */
  async loadEarlierHistory(): Promise<boolean> {
    const id = this.live?.stored || this.live?.live
    if (!id || this.loadingEarlier) return false
    const epoch = this.openEpoch
    const pageSize = 120
    const offset = this.historyLoadedRows > 0 ? this.historyLoadedRows : this.transcript.messages.length
    this.loadingEarlier = true
    this.emit()
    try {
      const qs = this.historyBeforeCursor
        ? `limit=${pageSize}&order=latest&before_cursor=${encodeURIComponent(this.historyBeforeCursor)}&include_compacted=true&tool_preview_chars=2048`
        : `limit=${pageSize}&offset=${offset}&order=latest&include_compacted=true&tool_preview_chars=2048`
      const raw = await this.getJson(
        `/api/sessions/${encodeURIComponent(id)}/messages?${qs}`
      ).catch(() => null)
      if (this.openEpoch !== epoch) return false
      const rows = Array.isArray(raw) ? raw : asRecord(raw).messages
      const pagination = asRecord(asRecord(raw).pagination)
      if (!Array.isArray(rows) || rows.length === 0) {
        this.historyHasMore = false
        return false
      }
      const older = historyFromRows(rows).messages.map((m, idx) => ({
        ...m,
        id: `older-${this.historyLoadedRows}-${idx}-${m.id}`,
      }))
      this.transcript = {
        messages: [...older, ...this.transcript.messages],
        streaming: this.transcript.streaming,
      }
      this.historyLoadedRows += rows.length
      this.historyBeforeCursor = typeof pagination.next_cursor === 'string' && pagination.next_cursor
        ? pagination.next_cursor
        : null
      this.historyHasMore = pagination.has_more === true || rows.length >= pageSize
      return true
    } finally {
      this.loadingEarlier = false
      if (this.openEpoch === epoch) this.emit()
    }
  }

  private withProfile(path: string): string {
    if (!this.activeProfile || /[?&]profile=/.test(path)) return path
    const join = path.includes('?') ? '&' : '?'
    return `${path}${join}profile=${encodeURIComponent(this.activeProfile)}`
  }

  /** REST profile selection is a URL prefix, not a `?profile=` hint. */
  private profileApiPath(path: string): string {
    const profile = (this.activeProfile || '').trim()
    if (!profile || profile === 'default' || path.startsWith('/p/')) return path
    return `/p/${encodeURIComponent(profile)}${path.startsWith('/') ? path : `/${path}`}`
  }

  private async readStatus(baseUrl: string): Promise<{ version: string; authRequired: boolean }> {
    const fetchStatus = () => this.authFetch(buildGatewayHttpUrl(baseUrl, '/api/status'), { headers: this.headers() })
    let response = await fetchStatus()
    if ((response.status === 401 || response.status === 403) && await this.renewSession()) response = await fetchStatus()
    if (response.status === 401 || response.status === 403) {
      throw new Error(this.cookie
        ? 'Hermes refused the username or password. Check the credentials on this gateway.'
        : 'Hermes refused the session token. Check the token from the machine running the gateway.')
    }
    if (!response.ok) {
      throw new Error(`The gateway status check returned ${response.status}.`)
    }
    const body = asRecord(await response.json())
    if (body.auth_required === true && !this.hasCredential()) {
      throw new Error('This gateway requires login. Add a session token or a username and password in Settings.')
    }
    return {
      version: typeof body.version === 'string' ? body.version : '',
      authRequired: body.auth_required === true
    }
  }

  private async openSocket(baseUrl: string, token = '', probe = false, attached = true, auth?: { token: string; cookie: string }): Promise<{ socket: HermesSocket; wsUrl: string; protocols: string[] }> {
    const useToken = auth ? (auth.token || '') : (token || this.token)
    const useCookie = auth ? (auth.cookie || '') : this.cookie
    const attempts: Array<{ url: string; protocols: string[] }> = []
    // Browsers (and Electron's WebSocket) cannot set Cookie or Authorization on
    // the upgrade. Hermes mints a single-use ticket from the session instead.
    if (useCookie) {
      const ticket = await this.mintTicket(baseUrl, useToken, useCookie)
      if (ticket) attempts.push({
        url: buildGatewayWsUrl(baseUrl, undefined, { native_dial: 'browser' }),
        protocols: ['hermes-gateway-v1', `hermes-gateway-ticket.${ticket}`]
      })
    }
    if (useToken) attempts.push({ url: buildGatewayWsUrl(baseUrl, { name: 'token', value: useToken }), protocols: [] })
    attempts.push({ url: buildGatewayWsUrl(baseUrl), protocols: [] })
    let lastError = 'The chat connection failed.'
    for (const attempt of attempts) {
      try {
        const socket = await this.dial(attempt.url, attempt.protocols, probe, attached)
        return { socket, wsUrl: attempt.url, protocols: attempt.protocols }
      } catch (error) {
        lastError = error instanceof Error ? error.message : lastError
      }
    }
    if (useToken && !useCookie) {
      const ticket = await this.mintTicket(baseUrl, useToken, useCookie)
      if (ticket) {
        const url = buildGatewayWsUrl(baseUrl, undefined, { native_dial: 'browser' })
        const protocols = ['hermes-gateway-v1', `hermes-gateway-ticket.${ticket}`]
        try {
          const socket = await this.dial(url, protocols, probe, attached)
          return { socket, wsUrl: url, protocols }
        } catch (error) {
          lastError = error instanceof Error ? error.message : lastError
        }
      }
    }
    throw new Error(`Reached the gateway over HTTP, but the live WebSocket (/api/ws) connection failed: ${lastError}`)
  }

  private dial(url: string, protocols: string[], probe: boolean, attached = true): Promise<HermesSocket> {
    return new Promise((resolve, reject) => {
      let ready = false
      let dropped = ''
      const socket = new HermesSocket({
        onEvent: event => {
          if (event.type === 'gateway.ready') ready = true
          if (attached && !probe) this.onEvent(event)
        },
        onQuestion: question => {
          if (attached && !probe) {
            this.question = question
            this.emit()
          }
        },
        onClose: message => {
          dropped = message
          if (attached && !probe && this.socket === socket) {
            this.socket = null
            this.onLost(message)
          }
        }
      })
      socket.connect(url, protocols).then(async () => {
        await waitForReady(() => ready || Boolean(dropped), 800)
        if (dropped) {
          socket.close()
          reject(new Error(dropped))
          return
        }
        if (probe) socket.close()
        resolve(socket)
      }).catch(error => {
        socket.close()
        reject(error instanceof Error ? error : new Error(redactSecrets(String(error))))
      })
    })
  }

  private noteStreamText(text: string): void {
    const chars = text.length
    if (!chars) return
    const now = Date.now()
    this.tokenWindow.push({ t: now, chars })
    const cutoff = now - 1000
    this.tokenWindow = this.tokenWindow.filter(entry => entry.t >= cutoff)
    const total = this.tokenWindow.reduce((sum, entry) => sum + entry.chars, 0)
    const live = Math.round(total / 4)
    this.side.tokensPerSecond = live > 0 ? live : this.usageTokensPerSecond
  }

  private resetTokenRate(): void {
    this.tokenWindow = []
    this.usageTokensPerSecond = null
    this.side.tokensPerSecond = null
  }

  private resetStreamRate(): void {
    this.tokenWindow = []
    this.side.tokensPerSecond = this.usageTokensPerSecond
  }

  /** Re-read the session's raw rows and rebuild the transcript.
   *
   * The provider does not always stream reasoning deltas, and the rows carry the
   * per-step `reasoning_content` the mobile client shows. Rebuilding while a turn
   * runs is what makes Thought rows appear in real time. */
  private scheduleRowRefresh(): void {
    if (this.rowRefreshTimer !== null) return
    this.rowRefreshTimer = setTimeout(() => {
      this.rowRefreshTimer = null
      void this.refreshTranscriptFromRows()
    }, 1200) as unknown as number
  }

  private async refreshTranscriptFromRows(): Promise<void> {
    const live = this.live
    const epoch = this.openEpoch
    if (!live) return
    const base = `/api/sessions/${encodeURIComponent(live.stored)}/messages?limit=200&include_compacted=true`
    // The gateway accepts only order=oldest|latest for /messages (anything else is a
    // 400). "latest" is the newest page; the rows come newest-first and are put
    // back into chronological order below.
    const payload = await this.getJson(this.profileApiPath(`${base}&order=latest`)).catch(() => null)
      ?? await this.getJson(this.profileApiPath(base)).catch(() => null)
    if (!payload || this.live !== live || this.openEpoch !== epoch) return
    const rawRows = Array.isArray(payload) ? payload : asRecord(payload).messages
    if (!Array.isArray(rawRows) || rawRows.length === 0) return
    const firstTs = Number(asRecord(rawRows[0]).timestamp ?? asRecord(rawRows[0]).created_at ?? 0)
    const lastTs = Number(asRecord(rawRows[rawRows.length - 1]).timestamp ?? asRecord(rawRows[rawRows.length - 1]).created_at ?? 0)
    const rows = (Number.isFinite(firstTs) && Number.isFinite(lastTs) && firstTs > lastTs) || rawRows.length > 1 && firstTs === 0 && lastTs === 0
      ? [...rawRows].reverse()
      : rawRows
    const rebuilt = historyFromRows(rows)
    if (!rebuilt.messages.length) return
    // The page holds only the newest 200 rows, so it may be SHORTER than what is
    // on screen: replacing the transcript with it dropped everything older (the
    // build-106 regression). Keep the head and refresh only the tail the page
    // actually covers, then re-append an unpersisted local tail.
    // Never rebuild the visible list. Updating the overlapping tail in place and
    // appending/prepending only what is missing keeps every React key stable, and a
    // stable list is what stops the scrolled view from jumping to older messages.
    const current = this.transcript.messages
    const overlap = Math.min(current.length, rebuilt.messages.length)
    let matchedTail = true
    for (let offset = 1; offset <= overlap; offset += 1) {
      const existing = current[current.length - offset]
      const fresh = rebuilt.messages[rebuilt.messages.length - offset]
      if (existing.role !== fresh.role || existing.text !== fresh.text) {
        matchedTail = false
        break
      }
      existing.reasoning = fresh.reasoning
      existing.reasoningSteps = fresh.reasoningSteps
      if (fresh.tools.length) existing.tools = fresh.tools
    }
    if (matchedTail) {
      const older = rebuilt.messages.length - current.length
      if (older > 0) {
        const existingIds = new Set(current.map(m => m.id))
        const existingUserTexts = new Set(current.filter(m => m.role === 'user').map(m => m.text))
        const head = rebuilt.messages.slice(0, older).filter(m => {
          if (existingIds.has(m.id)) return false
          // Never prepend a duplicate copy of a user turn already on screen
          // (e.g. local-<uuid> vs row-<id> during a live multi-tool turn).
          if (m.role === 'user' && existingUserTexts.has(m.text)) return false
          return true
        })
        if (head.length) current.unshift(...head)
      }
    } else {
      // Multi-step turns store multiple assistant/tool rows in the DB while
      // live streaming accumulates into one pending assistant message. Anchor
      // on the last matching user message so older rows keep stable keys and
      // the latest turn's tool groups / reasoning always appear without a manual refresh.
      let curUserIdx = -1
      for (let i = current.length - 1; i >= 0; i -= 1) {
        if (current[i].role === 'user') { curUserIdx = i; break }
      }
      if (curUserIdx < 0) return
      const curUserText = current[curUserIdx].text
      let freshUserIdx = -1
      for (let i = rebuilt.messages.length - 1; i >= 0; i -= 1) {
        if (rebuilt.messages[i].role === 'user' && rebuilt.messages[i].text === curUserText) {
          freshUserIdx = i
          break
        }
      }
      if (freshUserIdx < 0) return
      const freshTail = rebuilt.messages.slice(freshUserIdx + 1)
      if (!freshTail.length) return
      const curTail = current.slice(curUserIdx + 1)
      // Preserve any live in-progress streaming assistant tail that hasn't been persisted yet.
      if (this.transcript.streaming) {
        const lastLocal = curTail[curTail.length - 1]
        if (lastLocal && lastLocal.pending) {
          const freshToolIds = new Set(freshTail.flatMap(m => m.tools.map(t => t.id)))
          const extraTools = lastLocal.tools.filter(t => t.status === 'running' && !freshToolIds.has(t.id))
          let unpersistedText = lastLocal.text
          const localTrimmed = lastLocal.text.trim()
          if (localTrimmed) {
            for (const row of freshTail) {
              const rowTrimmed = row.text.trim()
              if (!rowTrimmed) continue
              if (localTrimmed === rowTrimmed) {
                unpersistedText = ''
                break
              }
              while (unpersistedText.trim().startsWith(rowTrimmed)) {
                unpersistedText = unpersistedText.trim().slice(rowTrimmed.length).trim()
              }
            }
          }
          // Also drop if the remaining unpersisted text itself duplicates an existing row in freshTail
          if (unpersistedText.trim() && freshTail.some(m => m.text.trim() === unpersistedText.trim())) {
            unpersistedText = ''
          }
          const localReasoning = (lastLocal.reasoning || '').trim()
          const reasoningAlreadyPersisted = Boolean(localReasoning) && freshTail.some(m => (m.reasoning || '').trim() === localReasoning)
          if (extraTools.length > 0 || unpersistedText || (localReasoning && !reasoningAlreadyPersisted)) {
            freshTail.push({
              ...lastLocal,
              text: unpersistedText,
              reasoning: reasoningAlreadyPersisted ? undefined : lastLocal.reasoning,
              reasoningSteps: reasoningAlreadyPersisted ? undefined : lastLocal.reasoningSteps,
              tools: extraTools.map(t => ({ ...t, textOffset: unpersistedText.length }))
            })
          } else {
            const lastFresh = freshTail[freshTail.length - 1]
            if (lastFresh && lastFresh.role === 'assistant') {
              lastFresh.pending = true
            }
          }
        }
      }
      current.splice(curUserIdx + 1, current.length - (curUserIdx + 1), ...freshTail)
    }
    const merged = current
    this.transcript = { messages: merged, streaming: this.transcript.streaming }
    this.emit()
  }

  private onEvent(event: GatewayEventFrame): void {
    if (event.type === 'gateway.ready') return
    if (event.type === 'groups.changed') {
      const payload = asRecord(event.payload)
      const roomIds = Array.isArray(payload.room_ids)
        ? payload.room_ids.filter((id): id is string => typeof id === 'string' && Boolean(id))
        : null
      void this.refreshGroups()
      if (this.activeGroupId && (!roomIds || roomIds.includes(this.activeGroupId))) {
        void this.syncGroup(false)
      }
      return
    }
    const sessionId = event.session_id
    const activeIds = this.live ? [this.live.live, this.live.stored] : []
    const matchesActive = typeof sessionId === 'string' && sessionId.length > 0 && activeIds.includes(sessionId)
    // Control events belong to the turn, not to the session list. A prompt can
    // arrive while the client is between a stored and a live session id, so do
    // not drop it on that mismatch alone.
    if (event.type === 'approval.request' || event.type === 'clarify.request') {
      if (typeof event.execution_generation === 'number') this.executionGeneration = event.execution_generation
      const question = questionFromControlEvent(event.type, sessionId || this.live?.live || '', event.payload || {})
      if (question) {
        this.question = question
        this.emit()
      }
      return
    }
    if (event.type === 'approval.settled' || event.type === 'clarify.settled') {
      const promptId = typeof event.payload?.prompt_id === 'string' ? event.payload.prompt_id : ''
      if (this.question && (!promptId || this.question.promptId === promptId || this.question.id === promptId)) {
        this.question = null
        this.emit()
      }
      return
    }
    if (event.type === 'preview.open') {
      // Agent-driven `desktop_preview` open (`tools/open_preview_tool.py`).
      // Match Hermes Desktop: only honor for the active session so background
      // turns never hijack the user's open pane.
      if (sessionId && !matchesActive) return
      const payload = asRecord(event.payload)
      const url = typeof payload.url === 'string' ? payload.url.trim() : ''
      if (!url) return
      const label = typeof payload.label === 'string' ? payload.label.trim() : ''
      this.desktopPreview = {
        url,
        label,
        sessionId: sessionId || this.live?.stored || this.live?.live || '',
        openedAt: Date.now()
      }
      this.emit()
      return
    }
    if (event.type === 'preview.close') {
      if (sessionId && !matchesActive) return
      const payload = asRecord(event.payload)
      const target = typeof payload.url === 'string' ? payload.url.trim() : ''
      if (!target || this.desktopPreview?.url === target) {
        if (this.desktopPreview) {
          this.desktopPreview = null
          this.emit()
        }
      }
      return
    }
    if (event.type === 'connection.request' || event.type === 'connection.update') {
      // The manage_connections card: the gateway streams the full target snapshot, so this
      // only replaces it when the frame is newer. Control events belong to the turn, like
      // approval/clarify, so they are not dropped on a stored/live id mismatch.
      const next = connectionCardFromEvent(this.connectionCard, event.type, event.payload)
      if (next !== this.connectionCard) {
        this.connectionCard = next
        this.emit()
      }
      return
    }
    if (event.type === 'session.resume_progress') {
      // A deferred resume loads its transcript in a worker; this is the signal that the
      // rows are ready, so the open chat can page them in without waiting for a timer.
      const payload = asRecord(event.payload ?? {})
      if (!this.live || !matchesActive) return
      if (payload.phase === 'history' && payload.status === 'complete') {
        this.startHistoryHydration(this.live.stored, this.openEpoch, Number(payload.message_count || 0))
        void this.refreshStoredSubagents(this.live.stored)
        void this.refreshLiveSubagents()
      }
      return
    }
    if (event.type.startsWith('subagent.')) {
      // A closed/empty chat has no subscriber to attribute this event to.
      if (!this.live || !matchesActive) return
      this.subagents = applySubagentEvent(this.subagents, event)
      if (event.type !== 'subagent.complete') this.startSubagentPolling()
      this.emit()
      return
    }
    if (event.type === 'session.info') {
      // The authoritative turn state. A tool-call preamble can emit
      // `message.complete` while the agent keeps working; a matching
      // session.info with running=true must keep the working/Stop UI alive.
      const payload = asRecord(event.payload)
      if (!this.live || !matchesActive) {
        if (typeof sessionId === 'string' && sessionId && typeof payload.running === 'boolean') {
          if (this.setSessionRunning([sessionId], payload.running)) this.emit()
        }
        return
      }
      if (typeof event.execution_generation === 'number') this.executionGeneration = event.execution_generation
      if (typeof payload.revision === 'number') this.revision = payload.revision
      if (typeof payload.running === 'boolean') {
        this.transcript = { ...this.transcript, streaming: payload.running }
        this.setSessionRunning([this.live.live, this.live.stored], payload.running)
      }
      this.emit()
      return
    }
    // A history refresh can still be useful while the chat is empty, but the
    // event must never be painted into the transcript.
    if (event.type === 'session.title' || event.type === 'message.complete') {
      if (!this.live || (sessionId && !matchesActive)) {
        void this.refreshSessions()
        return
      }
    }
    if (event.type === 'message.complete') {
      // A dispatch spawned mid-turn only appears in the store now: refresh both lists.
      void this.refreshLiveSubagents()
      if (this.live) void this.refreshStoredSubagents(this.live.stored)
    }
    if (event.type === 'tool.complete' || event.type === 'tool.start' || event.type === 'message.complete') {
      // Each finished step is a stored row with its own reasoning; pull them so
      // the Thought rows keep up with the turn instead of waiting for deltas.
      if (this.live && (!sessionId || matchesActive)) this.scheduleRowRefresh()
    }
    if (event.type === 'session.title') {
      const title = typeof event.payload?.title === 'string' ? event.payload.title : ''
      if (title) {
        this.sessions = this.sessions.map(row => row.id === this.live?.stored || row.id === this.live?.live ? { ...row, title } : row)
      }
      this.emit()
      return
    }
    if (event.type === 'session.usage') {
      if (!this.live || (sessionId && !matchesActive)) return
      const payload = asRecord(event.payload)
      const usage = asRecord(payload.usage)
      const raw = usage.avg_tps ?? payload.tokens_per_s
      const tokensPerSecond = typeof raw === 'number' && Number.isFinite(raw) && raw > 0 ? Math.round(raw) : null
      this.usageTokensPerSecond = tokensPerSecond
      this.side.tokensPerSecond = tokensPerSecond
      this.emit()
      return
    }
    const interesting = event.type.startsWith('message.')
      || event.type.startsWith('tool.')
      || event.type.startsWith('reasoning.')
      || event.type.startsWith('thinking.')
      || event.type === 'error'
    if (interesting) {
      // A message/tool/error event without an active matching session is from
      // another profile or a chat the user already left. Painting it into the
      // empty "New chat" transcript leaks another agent's turn.
      if (!this.live || !matchesActive) return
      const eventToolName = typeof event.payload?.name === 'string' ? event.payload.name : typeof event.payload?.tool === 'string' ? event.payload.tool : ''
      if ((event.type === 'tool.start' || event.type === 'tool.generating') && /delegate/i.test(eventToolName)) {
        // Some routes don't publish subagent.* progress; poll the authoritative
        // list when the delegation tool starts.
        this.startSubagentPolling()
      }
      if (event.type === 'error') this.stopSubagentPolling()
      if (typeof event.execution_generation === 'number') this.executionGeneration = event.execution_generation
      if (event.type === 'message.delta' && typeof event.payload?.text === 'string') this.noteStreamText(event.payload.text)
      if (event.type === 'message.complete' || event.type === 'error') this.resetStreamRate()
      this.transcript = applyGatewayEvent(this.transcript, event)
      if (event.type === 'message.complete') {
        this.cacheActiveTranscript()
        void this.refreshSessions()
      }
    }
    this.emit()
  }

  private onLost(message: string): void {
    // A deliberate reconnect closes the old socket first; its close event must
    // not overwrite the new socket's ready state.
    if (this.reconnecting) return
    this.lastError = message
    this.transcript = { ...this.transcript, streaming: false }
    this.emit()
  }

  private async mintTicket(baseUrl: string, token: string, cookie: string): Promise<string> {
    const headers: Record<string, string> = {}
    if (token) headers['X-Hermes-Session-Token'] = token
    if (cookie && !this.browser) headers['Cookie'] = cookie
    const paths = ['/api/auth/ws-ticket', '/api/webapp/socket-ticket?socket=gateway']
    for (const path of paths) {
      try {
        const response = await this.authFetch(buildGatewayHttpUrl(baseUrl, path), {
          method: 'POST',
          headers
        })
        if (!response.ok) continue
        const body = asRecord(await response.json())
        if (typeof body.ticket === 'string' && body.ticket) return body.ticket
      } catch {
        continue
      }
    }
    return ''
  }

  private async rpc(method: string, params: Record<string, unknown>, timeoutMs?: number): Promise<unknown> {
    if (!this.socket?.isOpen) throw new Error('Icyteru is not connected to Hermes.')
    try {
      return await this.socket.request(method, params, timeoutMs)
    } catch (error) {
      throw new Error(describeRpcError(method, params, error))
    }
  }

  private async tryRpc(method: string, params: Record<string, unknown>): Promise<{ ok: true; value: unknown } | { ok: false; error: string }> {
    try {
      return { ok: true, value: await this.rpc(method, params) }
    } catch (error) {
      return { ok: false, error: error instanceof Error ? error.message : 'request failed' }
    }
  }

  private async getJson(path: string): Promise<unknown> {
    let response = await this.httpGet(path)
    if (response.status === 401 && await this.renewSession()) response = await this.httpGet(path)
    const text = await response.text()
    let parsed: unknown = {}
    if (text) {
      try {
        parsed = JSON.parse(text) as unknown
      } catch {
        parsed = {}
      }
    }
    if (!response.ok) throw new GatewayHttpError(response.status, asRecord(parsed).detail)
    return parsed
  }

  private async postJson(path: string, body: unknown): Promise<unknown> {
    const send = () => this.httpPost(path, body)
    let response = await send()
    if (response.status === 401 && await this.renewSession()) response = await send()
    const text = await response.text()
    const parsed = text ? JSON.parse(text) as unknown : {}
    if (!response.ok) {
      const detail = asRecord(parsed).detail
      throw new Error(typeof detail === 'string' ? detail : `Hermes returned ${response.status}.`)
    }
    return parsed
  }

  private async patchJson(path: string, body: unknown): Promise<unknown> {
    const send = () => this.httpPatch(path, body)
    let response = await send()
    if (response.status === 401 && await this.renewSession()) response = await send()
    const text = await response.text()
    const parsed = text ? JSON.parse(text) as unknown : {}
    if (!response.ok) {
      const detail = asRecord(parsed).detail
      throw new GatewayHttpError(response.status, detail)
    }
    return parsed
  }

  private async putJson(path: string, body: unknown): Promise<unknown> {
    const send = () => this.httpPut(path, body)
    let response = await send()
    if (response.status === 401 && await this.renewSession()) response = await send()
    const text = await response.text()
    const parsed = text ? JSON.parse(text) as unknown : {}
    if (!response.ok) {
      const detail = asRecord(parsed).detail
      throw new GatewayHttpError(response.status, detail)
    }
    return parsed
  }

  private httpGet(path: string): Promise<Response> {
    return this.authFetch(buildGatewayHttpUrl(this.baseUrl, this.withProfile(path)), { headers: this.headers() })
  }

  private httpPost(path: string, body: unknown): Promise<Response> {
    return this.authFetch(buildGatewayHttpUrl(this.baseUrl, this.withProfile(path)), {
      method: 'POST',
      headers: { ...this.headers(), 'content-type': 'application/json' },
      body: JSON.stringify(body)
    })
  }

  private httpPatch(path: string, body: unknown): Promise<Response> {
    return this.authFetch(buildGatewayHttpUrl(this.baseUrl, this.withProfile(path)), {
      method: 'PATCH',
      headers: { ...this.headers(), 'content-type': 'application/json' },
      body: JSON.stringify(body)
    })
  }

  private httpPut(path: string, body: unknown): Promise<Response> {
    return this.authFetch(buildGatewayHttpUrl(this.baseUrl, this.withProfile(path)), {
      method: 'PUT',
      headers: { ...this.headers(), 'content-type': 'application/json' },
      body: JSON.stringify(body)
    })
  }

  private headers(): Record<string, string> {
    const headers: Record<string, string> = {}
    if (this.token) headers['X-Hermes-Session-Token'] = this.token
    if (this.cookie && !this.browser) headers['Cookie'] = this.cookie
    return headers
  }
}

function waitForReady(ready: () => boolean, graceMs: number): Promise<boolean> {
  if (ready()) return Promise.resolve(true)
  return new Promise(resolve => {
    const started = Date.now()
    const timer = setInterval(() => {
      if (ready()) {
        clearInterval(timer)
        resolve(true)
      } else if (Date.now() - started > graceMs) {
        clearInterval(timer)
        resolve(false)
      }
    }, 30)
  })
}

function gatewayRef(id: string, url: string, token: string, username: string, password: string, cookie = ''): GatewayRef {
  const parsed = parseGatewayBase(url)
  const base = `${parsed.protocol}//${parsed.host}${parsed.pathname.replace(/\/$/, '')}`
  return { id, url: base, token, username, password, cookie, label: parsed.host }
}

function headersFor(gateway: GatewayRef): Record<string, string> {
  const headers: Record<string, string> = {}
  if (gateway.token) headers['X-Hermes-Session-Token'] = gateway.token
  if (gateway.cookie) headers['Cookie'] = gateway.cookie
  return headers
}

function authModeHint(mode: AuthMode): string {
  if (mode === 'password') return 'username and password'
  if (mode === 'token') return 'session token'
  if (mode === 'either') return 'session token or password'
  if (mode === 'unknown') return 'gateway login'
  return 'open gateway'
}

function estimateContextTokens(rows: unknown[]): number {
  let chars = 0
  const collect = (value: unknown): string => {
    if (typeof value === 'string') return value
    if (Array.isArray(value)) return value.map(collect).join(' ')
    if (value && typeof value === 'object') {
      const record = value as Record<string, unknown>
      return [record.text, record.content, record.message].map(collect).filter(Boolean).join(' ')
    }
    return ''
  }
  for (const row of rows) {
    const record = asRecord(row)
    chars += collect(record.content ?? record.text ?? record.message).length
    if (Array.isArray(record.tool_calls)) chars += JSON.stringify(record.tool_calls).length
  }
  return Math.max(0, Math.round(chars / 4))
}

function sessionsActivityEqual(a: SessionRow[], b: SessionRow[]): boolean {
  if (a.length !== b.length) return false
  for (let i = 0; i < a.length; i += 1) {
    const left = a[i]
    const right = b[i]
    if (
      left.id !== right.id
      || left.running !== right.running
      || left.title !== right.title
      || left.messageCount !== right.messageCount
      || left.updatedAt !== right.updatedAt
      || left.pinned !== right.pinned
    ) return false
  }
  return true
}

function normalizeGroupMember(raw: unknown): GroupMemberView | null {
  const body = asRecord(raw)
  const profile = typeof body.profile === 'string' ? body.profile.trim() : ''
  const handle = typeof body.handle === 'string' && body.handle.trim() ? body.handle.trim() : profile
  const memberId = typeof body.member_id === 'string' && body.member_id.trim() ? body.member_id.trim() : handle
  if (!memberId && !profile && !handle) return null
  const label = (typeof body.display_name === 'string' && body.display_name.trim())
    || (profile === 'default' ? 'Hermes' : (profile || handle || memberId))
  return { memberId: memberId || handle, profile: profile || handle, handle: handle || profile, label }
}

function normalizeGroupRoom(raw: unknown): GroupSummary | null {
  const body = asRecord(raw)
  const id = typeof body.room_id === 'string' ? body.room_id.trim() : ''
  if (!id || body.disbanded_at != null) return null
  const members = Array.isArray(body.members)
    ? body.members.map(normalizeGroupMember).filter((member): member is GroupMemberView => Boolean(member))
    : []
  return {
    id,
    name: typeof body.name === 'string' && body.name.trim() ? body.name.trim() : 'Group',
    members,
    revision: typeof body.revision === 'number' ? body.revision : 0,
    updatedAt: typeof body.updated_at === 'number' ? body.updated_at : 0,
    latestSeq: typeof body.latest_seq === 'number' ? body.latest_seq : 0
  }
}

function normalizeGroupEvent(raw: unknown): GroupEventView | null {
  const body = asRecord(raw)
  const id = typeof body.event_id === 'string' && body.event_id ? body.event_id : ''
  if (!id) return null
  const payload = asRecord(body.payload)
  const actor = asRecord(body.actor)
  const actorKind = typeof actor.kind === 'string' ? actor.kind : ''
  const actorId = typeof actor.id === 'string' ? actor.id : ''
  const actorName = (typeof actor.display_name === 'string' && actor.display_name.trim())
    || (typeof actor.name === 'string' && actor.name.trim())
    || (actorKind === 'user' ? 'You' : actorId || 'Hermes')
  const createdAt = typeof body.created_at === 'number'
    ? (body.created_at > 1e12 ? body.created_at : body.created_at * 1000)
    : Date.now()
  return {
    id,
    seq: typeof body.seq === 'number' ? body.seq : 0,
    kind: typeof body.kind === 'string' ? body.kind : '',
    actorId,
    actorKind,
    actorName,
    text: typeof payload.text === 'string' ? payload.text : '',
    createdAt
  }
}

function mergeGroupEvents(previous: GroupEventView[], next: GroupEventView[]): GroupEventView[] {
  if (!next.length) return previous
  const seen = new Map(previous.map(event => [event.id, event]))
  for (const event of next) if (!seen.has(event.id)) seen.set(event.id, event)
  return [...seen.values()].sort((a, b) => {
    if (a.seq && b.seq && a.seq !== b.seq) return a.seq - b.seq
    return a.createdAt - b.createdAt
  })
}

function asRecord(value: unknown): Record<string, unknown> {
  return value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {}
}
