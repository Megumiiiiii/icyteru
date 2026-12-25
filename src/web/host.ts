/**
 * Browser and Capacitor stand-in for the Electron main process.
 * The renderer keeps calling window.icyteru. On Android that object is this host,
 * which runs the same Hermes client inside the WebView.
 */
import { Capacitor, registerPlugin } from '@capacitor/core'
import { HermesClient } from '../../shared/hermes'
import { emptySnapshot, isThemePreference, type AppScreen, type Snapshot, type ThemePreference } from '../../shared/snapshot'
import type { AuthDiscovery, FallbackModelEntry, MemwikiData, NotificationPayload, OutgoingAttachment, ProfileInsights, SessionInfo, Transcript } from '../../shared/protocol'
import { enableNotifications, sendNotification } from '../notifications'
import { APP_VERSION } from '../version'
import type { ConnectionInput } from '../global'

type BackdropMode = 'light' | 'dark'

interface IcyteruPushBridge {
  getToken: () => Promise<{ token: string }>
  deleteToken: () => Promise<void>
  consumeSession: () => Promise<{ session_id: string }>
  setConnectionActive: (options: { active: boolean }) => Promise<void>
  addListener: (
    eventName: 'sessionOpened',
    listener: (data: { session_id: string }) => void
  ) => Promise<{ remove: () => Promise<void> }>
}

const IcyteruPush = registerPlugin<IcyteruPushBridge>('IcyteruPush')

interface IcyteruDownloadBridge {
  save: (options: { name: string; dataUrl: string }) => Promise<{ path: string; uri?: string }>
}

const IcyteruDownload = registerPlugin<IcyteruDownloadBridge>('IcyteruDownload')

interface SavedGateway {
  id: string
  url: string
  token: string
  username: string
  password: string
}

interface SavedConnection {
  url: string
  token: string
  username: string
  password: string
  method?: 'password' | 'token'
  theme: ThemePreference
  gateways: SavedGateway[]
}

export interface AppearanceState {
  dim: number
  blur: number
  light: string | null
  dark: string | null
}

const CONNECTION_KEY = 'icyteru-connection'
const BACKDROP_KEY = 'icyteru-backdrop'
const BG_CONNECTION_KEY = 'icyteru-android-bg-connection'
const DB_NAME = 'icyteru'
const STORE = 'backgrounds'
const RECONNECT_DELAYS_MS = [750, 1500, 2500, 4000, 6000, 10000]

let saved: SavedConnection = loadConnection()
let screen: AppScreen = saved.url ? 'chat' : 'connect'
let phase: Snapshot['phase'] = 'idle'
let error = ''
let status = ''
let publishTimer: ReturnType<typeof setTimeout> | null = null
let publishPending = false
let reconnectTimer: ReturnType<typeof setTimeout> | null = null
let reconnectAttempt = 0
const listeners = new Set<(snapshot: Snapshot) => void>()

function isAuthError(message: string): boolean {
  return /token|password|sign in|unauthorized|forbidden|401|403|refused the/i.test(message)
}

function clearReconnectTimer(): void {
  if (reconnectTimer) {
    clearTimeout(reconnectTimer)
    reconnectTimer = null
  }
}

function scheduleReconnect(): void {
  if (!saved.url || reconnectTimer || reconnecting || client.state.connected) return
  if (error && isAuthError(error)) return
  const delay = RECONNECT_DELAYS_MS[Math.min(reconnectAttempt, RECONNECT_DELAYS_MS.length - 1)]
  reconnectAttempt += 1
  reconnectTimer = setTimeout(() => {
    reconnectTimer = null
    void ensureConnected()
  }, delay)
}

function readBackgroundConnectionPref(): boolean {
  try {
    return localStorage.getItem(BG_CONNECTION_KEY) !== '0'
  } catch {
    return true
  }
}

/**
 * A dropped socket is not a broken setup, but the user still needs to know it
 * happened and must be able to retry. The raw Windows/Tauri text
 * ("IO error: An existing connection was forcibly closed ... os error 10054")
 * is unreadable, so the banner gets a plain reason plus a hint that Icyteru is
 * already retrying.
 */
function describeDisconnect(message: string): string {
  if (/os error 10054|forcibly closed|connection reset|reset by peer|econnreset/i.test(message)) {
    return 'Connection dropped by the network. Retrying automatically…'
  }
  if (/os error 10053|connection aborted/i.test(message)) {
    return 'Connection was aborted locally. Retrying automatically…'
  }
  if (/os error 1006|1001|1013|going away|try again later/i.test(message)) {
    return 'Hermes is restarting. Retrying automatically…'
  }
  if (/timed out|timeout|did not answer/i.test(message)) {
    return 'Hermes did not answer in time. Retrying automatically…'
  }
  return message
}

/**
 * A dropped socket is not a broken setup. Windows/Tailscale resets arrive as
 * "os error 10054 / forcibly closed"; show a quiet reconnect instead of an error
 * card, otherwise a routine retry looks like a failure.
 */
function isTransientNetworkError(message: string): boolean {
  return /os error 1005[0-9]|forcibly closed|connection reset|reset by peer|broken pipe|econnreset|connection aborted|network is unreachable|gateway closed|socket closed|timed out|timeout|failed to fetch|networkerror/i.test(message)
}

const client = new HermesClient(() => {
  if (client.lastError) {
    if (isTransientNetworkError(client.lastError)) {
      // Schedule before switching the phase: scheduleReconnect refuses 'connecting'.
      status = ''
      error = describeDisconnect(client.lastError)
      scheduleReconnect()
      phase = 'error'
    } else {
      phase = 'error'
      error = client.lastError
      scheduleReconnect()
    }
  }
  publish()
})

function loadConnection(): SavedConnection {
  try {
    const parsed = JSON.parse(localStorage.getItem(CONNECTION_KEY) || '') as Partial<SavedConnection>
    return {
      url: typeof parsed.url === 'string' ? parsed.url : '',
      token: typeof parsed.token === 'string' ? parsed.token : '',
      username: typeof parsed.username === 'string' ? parsed.username : '',
      password: typeof parsed.password === 'string' ? parsed.password : '',
      method: parsed.method === 'password' || parsed.method === 'token' ? parsed.method : undefined,
      theme: isThemePreference(parsed.theme) ? parsed.theme : 'system',
      gateways: Array.isArray(parsed.gateways)
        ? parsed.gateways.flatMap(gateway => {
          if (!gateway || typeof gateway.url !== 'string' || !gateway.url) return []
          return [{
            id: String(gateway.id || gateway.url),
            url: gateway.url,
            token: typeof gateway.token === 'string' ? gateway.token : '',
            username: typeof gateway.username === 'string' ? gateway.username : '',
            password: typeof gateway.password === 'string' ? gateway.password : ''
          }]
        })
        : []
    }
  } catch {
    return { url: '', token: '', username: '', password: '', theme: 'system', gateways: [] }
  }
}

function persist(): void {
  localStorage.setItem(CONNECTION_KEY, JSON.stringify(saved))
}

function connectionInfo() {
  return {
    url: saved.url,
    hasToken: Boolean(saved.token),
    hasPassword: Boolean(saved.username && saved.password),
    authMode: client.state.authMode,
    method: saved.method,
    theme: saved.theme,
    gateways: (saved.gateways || []).map(gateway => ({ id: gateway.id, url: gateway.url, label: gateway.url }))
  }
}

function credentials(input: ConnectionInput) {
  return {
    token: input.token === undefined ? saved.token : input.token.trim(),
    username: input.username === undefined ? saved.username : input.username.trim(),
    password: input.password === undefined ? saved.password : input.password,
    method: input.method
  }
}

function snapshot(): Snapshot {
  const state = client.state
  const base = emptySnapshot(connectionInfo())
  base.screen = screen
  base.phase = phase
  base.error = error
  base.status = status
  base.hermesVersion = state.version
  base.profileName = state.profileName || 'Hermes'
  base.avatar = state.avatar
  base.profiles = state.profiles
  base.activeProfile = state.activeProfile
  base.activeGatewayId = state.activeGatewayId
  base.sessions = state.sessions
  base.activeSessionId = state.activeSessionId
  base.transcript = state.transcript
  base.models = state.side.models.models
  base.currentModel = state.side.models.currentModel
  base.currentProvider = state.side.models.currentProvider
  base.globalModel = state.side.globalModel
  base.globalProvider = state.side.globalProvider
  base.fallbackModels = state.side.fallbackModels
  base.currentReasoning = state.side.reasoning
  base.globalReasoning = state.side.globalReasoning
  base.tokensPerSecond = state.side.tokensPerSecond
  base.skills = state.side.skills
  base.skillsNote = state.side.skillsNote
  base.memory = state.side.memory
  if (state.side.instructionsNote) base.instructionsNote = state.side.instructionsNote
  else if (state.side.memory.instructions) base.instructionsNote = ''
  base.question = state.question
  base.remoteClarifies = state.remoteClarifies
  base.remoteApprovals = state.remoteApprovals
  base.subagents = state.subagents
  base.storedSubagents = state.storedSubagents
  base.connectionCard = state.connectionCard
  base.hydratingHistory = state.hydratingHistory
  base.hasMoreHistory = state.hasMoreHistory
  base.loadingEarlierHistory = state.loadingEarlierHistory
  base.queued = state.queued
  base.groups = state.groups
  base.groupsError = state.groupsError
  base.activeGroupId = state.activeGroupId
  base.activeGroup = state.activeGroup
  base.groupSending = state.groupSending
  base.desktopPreview = state.desktopPreview
  return base
}

function publish(): void {
  void syncConnectionService()
  if (publishTimer) {
    publishPending = true
    return
  }
  const next = snapshot()
  listeners.forEach(listener => listener(next))
  publishTimer = setTimeout(() => {
    publishTimer = null
    if (publishPending) {
      publishPending = false
      publish()
    }
  }, 30)
}

let connectionServiceActive = false
let backgroundConnectionEnabled = readBackgroundConnectionPref()

async function syncConnectionService(force = false): Promise<void> {
  if (Capacitor.getPlatform() !== 'android') return
  const active = backgroundConnectionEnabled && phase === 'ready' && Boolean(saved.url)
  if (!force && active === connectionServiceActive) return
  connectionServiceActive = active
  try {
    await IcyteruPush.setConnectionActive({ active })
  } catch {
    connectionServiceActive = !active
  }
}

let reconnecting = false

async function ensureConnected(): Promise<void> {
  if (!saved.url || reconnecting || phase === 'connecting' || client.state.connected) return
  reconnecting = true
  try {
    await connectSaved(true)
  } finally {
    reconnecting = false
  }
  // connectSaved's own catch cannot re-arm the timer while `reconnecting` is
  // set, so the failed attempt would otherwise never schedule the next one.
  if (phase === 'error') scheduleReconnect()
}

async function openSessionFromNotification(sessionId: string): Promise<void> {
  if (!sessionId || phase !== 'ready') return
  screen = 'chat'
  publish()
  window.dispatchEvent(new CustomEvent('icyteru:open-session'))
  try {
    await client.openSession(sessionId)
  } catch {
    // The session may have been deleted; leave the current chat untouched.
  }
}

async function consumePendingSession(): Promise<void> {
  if (phase !== 'ready') return
  try {
    const pending = await IcyteruPush.consumeSession()
    await openSessionFromNotification(pending.session_id)
  } catch {
    // A native notification hint must never break chat.
  }
}

async function syncPushToken(): Promise<void> {
  if (Capacitor.getPlatform() !== 'android' || !saved.url) return
  await consumePendingSession()
  try {
    await enableNotifications()
    const { token } = await IcyteruPush.getToken()
    if (!token) return
    await client.registerPush(token, APP_VERSION)
  } catch {
    // Push registration is a courtesy; a gateway or FCM hiccup must not block chat.
  }
}

async function connectSaved(preserveScreen = false): Promise<void> {
  clearReconnectTimer()
  if (!saved.url) {
    screen = 'connect'
    phase = 'idle'
    publish()
    return
  }
  if (!preserveScreen || screen === 'connect') screen = 'chat'
  phase = 'connecting'
  error = ''
  status = 'Connecting to Hermes…'
  publish()
  try {
    await client.connect(saved.url, {
      token: saved.token,
      username: saved.username,
      password: saved.password,
      method: saved.method
    }, saved.gateways || [])
    phase = 'ready'
    status = ''
    error = ''
    client.lastError = ''
    reconnectAttempt = 0
    await syncPushToken()
  } catch (err) {
    const message = err instanceof Error ? err.message : ''
    if (isTransientNetworkError(message)) {
      status = ''
      error = describeDisconnect(client.lastError)
      scheduleReconnect()
      phase = 'error'
    } else {
      phase = 'error'
      error = message || 'Could not connect to Hermes.'
      status = ''
      scheduleReconnect()
    }
  }
  publish()
}

function normalizeUrl(url: string): string {
  const parsed = new URL(url)
  return `${parsed.origin}${parsed.pathname.replace(/\/$/, '')}`
}

function backdropMeta(): { dim: number; blur: number } {
  try {
    const parsed = JSON.parse(localStorage.getItem(BACKDROP_KEY) || '') as { dim?: number; blur?: number }
    return {
      dim: clamp(parsed.dim, 0, 0.75, 0.22),
      blur: clamp(parsed.blur, 0, 28, 10)
    }
  } catch {
    return { dim: 0.22, blur: 10 }
  }
}

function clamp(value: unknown, min: number, max: number, fallback: number): number {
  const number = Number(value)
  if (!Number.isFinite(number)) return fallback
  return Math.min(max, Math.max(min, number))
}

function database(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB_NAME, 1)
    request.onupgradeneeded = () => {
      if (!request.result.objectStoreNames.contains(STORE)) request.result.createObjectStore(STORE)
    }
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error ?? new Error('Could not open local storage.'))
  })
}

async function readImage(mode: BackdropMode): Promise<string | null> {
  const db = await database()
  return new Promise((resolve, reject) => {
    const tx = db.transaction(STORE, 'readonly')
    const request = tx.objectStore(STORE).get(mode)
    request.onsuccess = () => resolve(typeof request.result === 'string' ? request.result : null)
    request.onerror = () => reject(request.error ?? new Error('Could not read the background.'))
  })
}

async function writeImage(mode: BackdropMode, image: string | null): Promise<void> {
  const db = await database()
  await new Promise<void>((resolve, reject) => {
    const tx = db.transaction(STORE, 'readwrite')
    const store = tx.objectStore(STORE)
    if (image) store.put(image, mode)
    else store.delete(mode)
    tx.oncomplete = () => resolve()
    tx.onerror = () => reject(tx.error ?? new Error('Could not store the background.'))
  })
}

async function appearance(): Promise<AppearanceState> {
  const meta = backdropMeta()
  const [light, dark] = await Promise.all([readImage('light'), readImage('dark')])
  return { ...meta, light, dark }
}

export function installWebHost(): void {
  const api = {
    getSnapshot: () => Promise.resolve(snapshot()),
    testConnection: async (input: ConnectionInput) => {
      const url = (input.url || saved.url).trim()
      try {
        return await client.probe(url, credentials(input))
      } catch (err) {
        return { ok: false, message: err instanceof Error ? err.message : 'Could not reach Hermes.' }
      }
    },
    probeAuth: async (input: ConnectionInput) => {
      const url = (input.url || saved.url).trim()
      return client.discover(url)
    },
    saveConnection: async (input: ConnectionInput) => {
      const url = (input.url || '').trim()
      const next = credentials(input)
      const probe = await client.probe(url, next)
      if (!probe.ok) throw new Error(probe.message)
      saved = {
        ...saved,
        url: normalizeUrl(url),
        token: next.token,
        username: next.username,
        password: next.password,
        method: next.method
      }
      persist()
      screen = 'chat'
      await connectSaved()
      return snapshot()
    },
    forgetConnection: async () => {
      clearReconnectTimer()
      reconnectAttempt = 0
      if (Capacitor.getPlatform() === 'android') {
        try {
          const { token } = await IcyteruPush.getToken()
          if (token) await client.unregisterPush(token)
        } catch {
          // The gateway may already be unreachable; deleting the device token
          // below still makes FCM prune it on the next send.
        }
        void IcyteruPush.setConnectionActive({ active: false }).catch(() => undefined)
        try {
          await IcyteruPush.deleteToken()
        } catch {
          // Best effort; forgetting the gateway must still succeed.
        }
      }
      client.disconnect()
      client.lastError = ''
      saved = { ...saved, url: '', token: '', username: '', password: '', method: undefined, gateways: [] }
      persist()
      screen = 'connect'
      phase = 'idle'
      error = ''
      status = ''
      publish()
      return snapshot()
    },
    setTheme: async (theme: ThemePreference) => {
      if (!isThemePreference(theme)) return snapshot()
      saved = { ...saved, theme }
      persist()
      publish()
      return snapshot()
    },
    showScreen: async (next: AppScreen) => {
      if (next === 'connect' || next === 'settings' || next === 'chat') screen = next
      publish()
      return snapshot()
    },
    reconnect: () => connectSaved(),
    refreshSessions: () => client.refreshSessions(),
    openSession: (id: string) => client.openSession(id),
    setSessionPinned: (id: string, pinned: boolean) => client.setSessionPinned(id, pinned),
    renameSession: (id: string, title: string) => client.renameSession(id, title),
    sessionInfo: (id: string): Promise<SessionInfo> => client.sessionInfo(id),
    profileInsights: (gatewayId: string, name: string, days: number): Promise<ProfileInsights> => client.profileInsights(gatewayId, name, days),
    getMemwiki: (profileName: string): Promise<MemwikiData> => client.getMemwiki(profileName),
    readSessionTranscript: (id: string): Promise<Transcript> => client.readSessionTranscript(id),
    exportSessionMarkdown: (id: string): Promise<{ filename: string; markdown: string }> => client.exportSessionMarkdown(id),
    newChat: () => client.newChat(),
    sendMessage: async (text: string, attachments?: OutgoingAttachment[], replyTo?: { author: 'assistant' | 'user'; excerpt: string; message_id?: string; row_id?: number }) => client.send(text, attachments, replyTo),
    interruptAndSend: async (text: string, attachments?: OutgoingAttachment[], replyTo?: { author: 'assistant' | 'user'; excerpt: string; message_id?: string; row_id?: number }) => client.interruptAndSend(text, attachments, replyTo),
    steer: async (text: string) => client.steer(text),
    redirect: async (text: string) => client.redirect(text),
    queue: async (text: string, attachments?: OutgoingAttachment[]) => client.queue(text, attachments),
    resumeQueue: async () => client.resumeQueue(),
    deleteQueued: async (id: string) => client.removeQueued(id),
    editQueued: async (id: string, text: string) => client.editQueued(id, text),
    sendQueuedNow: async (id: string) => client.sendQueuedNow(id),
    mediaUrl: async (path: string) => client.mediaUrl(path),
    renameProfile: (gatewayId: string, name: string, title: string) => client.renameProfile(gatewayId, name, title),
    setProfileAvatar: (gatewayId: string, name: string, dataUrl: string | null) => client.setProfileAvatar(gatewayId, name, dataUrl),
    mediaData: async (path: string) => client.mediaData(path),
    synthesizeSpeech: async (text: string, options?: { provider?: string; voiceId?: string; speed?: number; language?: 'original' | 'japanese' }) =>
      client.synthesizeSpeech(text, options),
    translateSpeech: async (text: string, target?: 'ja') =>
      client.translateSpeech(text, target),
    listIrodoriVoices: async () => client.listIrodoriVoices(),
    saveDownload: async (name: string, dataUrl: string) => {
      if (Capacitor.getPlatform() !== 'android') return ''
      const result = await IcyteruDownload.save({ name, dataUrl })
      return result.path || ''
    },
    compress: async () => client.compress(),
    slash: async (command: string) => client.slash(command),
    testApproval: async () => client.testApproval(),
    enableNotifications: () => enableNotifications(),
    notify: async (payload: NotificationPayload) => sendNotification(payload),
    interrupt: () => client.interrupt(),
    answer: (id: string, result: unknown) => client.answer(id, result),
    refreshConnectionCard: (opId: string) => client.refreshConnectionCard(opId),
    dismissConnectionCard: (opId: string) => client.dismissConnectionCard(opId),
    respondConnection: (opId: string, targets: Array<{ name: string; status: 'approved' | 'skipped'; env?: Record<string, string> }>, settledBy?: 'continue') =>
      client.respondConnection(opId, targets, settledBy),
    openExternal: (url: string) => Promise.resolve(window.open(url, '_blank', 'noopener')).then(() => undefined),
    answerRemoteClarify: (clarifyId: string, answer: string) => client.answerRemoteClarify(clarifyId, answer),
    answerRemoteApproval: (sessionKey: string, requestId: string, choice: string, reason = '', commandDigest = '') => client.answerRemoteApproval(sessionKey, requestId, choice, reason, commandDigest),
    setModel: (model: string, provider: string, confirm = false) => client.setModel(model, provider, confirm),
    setReasoningVisible: (enabled: boolean) => client.setReasoningVisible(enabled),
    listProcesses: () => client.listProcesses(),
    listCronJobs: () => client.listCronJobs(),
    triggerCronJob: (jobId: string) => client.triggerCronJob(jobId),
    loadEarlierHistory: () => client.loadEarlierHistory(),
    listInbox: (limit?: number) => client.listInbox(limit),
    markInboxRead: (sessionId: string, read?: boolean) => client.markInboxRead(sessionId, read),
    refreshGroups: () => client.refreshGroups(),
    createGroup: (name: string, members: string[]) => client.createGroup(name, members),
    openGroup: (roomId: string) => client.openGroup(roomId),
    closeGroup: () => client.closeGroup(),
    sendGroupMessage: (text: string) => client.sendGroupMessage(text),
    disbandGroup: (roomId: string) => client.disbandGroup(roomId),
    openDesktopPreview: (url: string, label?: string) => client.openDesktopPreview(url, label),
    closeDesktopPreview: () => client.closeDesktopPreview(),
    readPreviewFile: (path: string, mode?: 'text' | 'dataUrl') => client.readPreviewFile(path, mode),
    displayStatus: () => client.displayStatus(),
    displayStart: () => client.displayStart(),
    displayStop: (force?: boolean) => client.displayStop(force),
    displayObserve: (viewerId?: string) => client.displayObserve(viewerId),
    displayLeaseAcquire: (viewerId: string, reason?: string) => client.displayLeaseAcquire(viewerId, reason),
    displayLeaseRelease: (viewerId: string, force?: boolean) => client.displayLeaseRelease(viewerId, force),
    getProviderQuotas: () => client.getProviderQuotas(),
    setFallbackModels: (entries: FallbackModelEntry[]) => client.setFallbackModels(entries),
    setSessionModel: (model: string, provider: string, confirm = false) => client.setSessionModel(model, provider, confirm),
    cancelSessionModel: () => client.cancelSessionModel(),
    setReasoning: (value: string) => client.setReasoning(value),
    setGlobalReasoning: (value: string) => client.setGlobalReasoning(value),
    selectProfile: (gatewayId: string, name: string) => client.selectProfile(gatewayId, name),
    setPinned: (gatewayId: string, name: string, pinned: boolean) => client.setPinned(gatewayId, name, pinned),
    setProfileHidden: (gatewayId: string, name: string, hidden: boolean) => client.setProfileHidden(gatewayId, name, hidden),
    createProfile: (label: string) => client.createProfile(label),
    getAppearance: () => appearance(),
    setBackground: async (mode: BackdropMode, image: string) => {
      if (mode !== 'light' && mode !== 'dark') throw new Error('Choose light or dark.')
      if (!image) throw new Error('That file was empty.')
      if (!/^data:image\/(png|jpeg|webp);base64,/i.test(image)) throw new Error('Use a PNG, JPEG, or WebP image.')
      if (image.length > Math.ceil(8 * 1024 * 1024 * 4 / 3) + 64) throw new Error('That image is larger than 8 MB.')
      await writeImage(mode, image)
      return appearance()
    },
    clearBackground: async (mode: BackdropMode) => {
      if (mode !== 'light' && mode !== 'dark') throw new Error('Choose light or dark.')
      await writeImage(mode, null)
      return appearance()
    },
    setBackdrop: async (dim: number, blur: number) => {
      localStorage.setItem(BACKDROP_KEY, JSON.stringify({
        dim: clamp(dim, 0, 0.75, 0.22),
        blur: clamp(blur, 0, 28, 10)
      }))
      return appearance()
    },
    ...(Capacitor.getPlatform() === 'android' ? {
      getBackgroundConnection: async () => backgroundConnectionEnabled,
      setBackgroundConnection: async (enabled: boolean) => {
        backgroundConnectionEnabled = Boolean(enabled)
        try {
          localStorage.setItem(BG_CONNECTION_KEY, backgroundConnectionEnabled ? '1' : '0')
        } catch {
          // Ignore storage quota errors; runtime state still updates.
        }
        await syncConnectionService(true)
        return backgroundConnectionEnabled
      }
    } : {}),
    addGateway: async (input: ConnectionInput) => {
      const url = (input.url || '').trim()
      const next = credentials(input)
      const probe = await client.probe(url, next)
      if (!probe.ok) throw new Error(probe.message)
      const gateway: SavedGateway = {
        id: `gw-${Date.now().toString(36)}`,
        url: normalizeUrl(url),
        token: next.token,
        username: next.username,
        password: next.password
      }
      saved = { ...saved, gateways: [...(saved.gateways || []), gateway] }
      persist()
      await client.setExtraGateways(saved.gateways)
      publish()
      return snapshot()
    },
    removeGateway: async (id: string) => {
      saved = { ...saved, gateways: (saved.gateways || []).filter(gateway => gateway.id !== id) }
      persist()
      await client.setExtraGateways(saved.gateways)
      publish()
      return snapshot()
    },
    onSnapshot: (listener: (snapshot: Snapshot) => void) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    }
  }
  window.icyteru = api
  if (Capacitor.getPlatform() === 'android') {
    void IcyteruPush.addListener('sessionOpened', () => {
      void consumePendingSession()
    }).catch(() => undefined)
  }
  if (saved.url) void connectSaved()
  else publish()
}


if (typeof document !== 'undefined') {
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) return
    clearReconnectTimer()
    reconnectAttempt = 0
    void ensureConnected()
    void syncConnectionService(true)
    if (phase === 'ready') void syncPushToken()
  })
  window.addEventListener('online', () => {
    clearReconnectTimer()
    reconnectAttempt = 0
    void ensureConnected()
  })
}
