import { lazy, Suspense, useCallback, useContext, useEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from 'react'
import { createPortal } from 'react-dom'
import { Capacitor } from '@capacitor/core'
import { App as CapacitorApp } from '@capacitor/app'
import type { AgentProfile, ProfileInsights } from '../shared/protocol'
import { AvatarCrop } from './AvatarCrop'
import { hydrateWorkspaceSettings } from './workspace-config'
import type { Snapshot, ThemePreference } from '../shared/snapshot'
import { isTerminalSubagentStatus } from '../shared/protocol'
import { Avatar } from './Avatar'
import { ChatScreen } from './ChatScreen'
import { ConnectScreen } from './ConnectScreen'
import type { InboxItem, InboxSource } from './InboxScreen'
import { clearCrashRecoveryNotice, initCrashRecovery, type CrashRecoveryNotice } from './crashRecovery'
import { applyCustomThemeOverrides, CUSTOM_THEME_EVENT, getCustomTheme, resolveCustomBaseTheme, type CustomThemeConfig } from './customTheme'
import { initialPhone, PhoneNav, type PhoneView } from './phone'
import { PinIcon } from './PinIcon'
import { SakuraPetals } from './SakuraPetals'
import { Starfield } from './Starfield'
import { Snowflakes } from './Snowflakes'
import { initSakuga, syncSakugaPalette } from './sakuga'
import { initUiSounds, playUiNotification } from './uiSounds'
import { TitleBar } from './TitleBar'
import './groups.css'
import { applyPresentation, CHAT_LAYOUT_EVENT, FONT_PROFILE_EVENT, RESPONSE_STYLE_EVENT, TEXT_ZOOM_EVENT } from './presentation'
import { isRecent } from './time'

const SettingsScreen = lazy(() => import('./SettingsScreen').then(m => ({ default: m.SettingsScreen })))
const HomeScreen = lazy(() => import('./home/HomeScreen').then(m => ({ default: m.HomeScreen })))
const InboxScreen = lazy(() => import('./InboxScreen').then(m => ({ default: m.InboxScreen })))
const MemoryWikiScreen = lazy(() => import('./wiki/MemoryWikiScreen').then(m => ({ default: m.MemoryWikiScreen })))
const GroupScreen = lazy(() => import('./GroupScreen').then(m => ({ default: m.GroupScreen })))
const GroupCreateModal = lazy(() => import('./GroupCreateModal').then(m => ({ default: m.GroupCreateModal })))
const InsightsReport = lazy(() => import('./InsightsReport').then(m => ({ default: m.InsightsReport })))
const GalaxyBackdrop = lazy(() => import('./GalaxyBackdrop').then(m => ({ default: m.GalaxyBackdrop })))
const SeaBackdrop = lazy(() => import('./SeaBackdrop').then(m => ({ default: m.SeaBackdrop })))
const PhaetonRoomScreen = lazy(() => import('./PhaetonRoomScreen').then(m => ({ default: m.PhaetonRoomScreen })))

type Appearance = { dim: number; blur: number; light: string | null; dark: string | null }

export function App({ snapshot }: { snapshot: Snapshot }) {
  const [appearance, setAppearance] = useState<Appearance | null>(null)
  const [phoneView, setPhoneView] = useState<PhoneView>(initialPhone)
  const [leftWidth, setLeftWidth] = useState(() => readSize('icyteru-left-width', 272, 200, 440))
  const [rightWidth, setRightWidth] = useState(() => readSize('icyteru-details-width', 320, 240, 560))
  const [leftOpen, setLeftOpen] = useState(() => {
    try {
      return localStorage.getItem('icyteru-left-open') !== '0'
    } catch {
      return true
    }
  })
  const [leftTitle, setLeftTitle] = useState(() => localStorage.getItem('icyteru-left-title') || 'Agents')
  const [homeOpen, setHomeOpen] = useState(false)
  const [wikiOpen, setWikiOpen] = useState(false)
  const [inboxOpen, setInboxOpen] = useState(false)
  const [phaetonOpen, setPhaetonOpen] = useState(false)
  const [phaetonOnline, setPhaetonOnline] = useState(0)
  const [routineInboxItems, setRoutineInboxItems] = useState<InboxItem[]>([])
  const [inboxLoading, setInboxLoading] = useState(false)
  const [inboxError, setInboxError] = useState('')
  const [crashNotice, setCrashNotice] = useState<CrashRecoveryNotice | null>(() => initCrashRecovery())
  useEffect(() => {
    try {
      document.documentElement.dataset.accentTint = localStorage.getItem('icyteru-accent-bg-tint') === '1' ? 'on' : 'off'
    } catch {
      // Ignore storage errors.
    }
  }, [])
  const [socialReadMap, setSocialReadMap] = useState<Record<string, number>>(() => {
    try {
      const parsed = JSON.parse(localStorage.getItem('icyteru-inbox-read-v1') || '{}')
      return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed as Record<string, number> : {}
    } catch {
      return {}
    }
  })

  const saveSocialReadMap = useCallback((updater: (prev: Record<string, number>) => Record<string, number>) => {
    setSocialReadMap(prev => {
      const next = updater(prev)
      if (next === prev) return prev
      try {
        localStorage.setItem('icyteru-inbox-read-v1', JSON.stringify(next))
      } catch {
        // Ignore storage quota errors.
      }
      return next
    })
  }, [])

  // Seed existing Telegram/Discord sessions on first sight so old history doesn't
  // flood the badge; only newer incoming messages (`updatedAt > watermark`) light up unread.
  useEffect(() => {
    if (!snapshot.sessions.length) return
    saveSocialReadMap(prev => {
      let changed = false
      let next = prev
      for (const session of snapshot.sessions) {
        const src = (session.source || '').trim().toLowerCase()
        if (src !== 'telegram' && src !== 'discord') continue
        const key = `${snapshot.activeGatewayId}:${snapshot.activeProfile}:${session.id}`
        const ts = typeof session.updatedAt === 'number' && Number.isFinite(session.updatedAt) ? session.updatedAt : 0
        if (!(key in next)) {
          if (!changed) { next = { ...prev }; changed = true }
          next[key] = ts
        } else if (session.id === snapshot.activeSessionId && ts > (next[key] ?? 0)) {
          if (!changed) { next = { ...prev }; changed = true }
          next[key] = ts
        }
      }
      return changed ? next : prev
    })
  }, [snapshot.sessions, snapshot.activeGatewayId, snapshot.activeProfile, snapshot.activeSessionId, saveSocialReadMap])

  const refreshInbox = useCallback(async () => {
    setInboxLoading(true)
    setInboxError('')
    try {
      const [inboxRes] = await Promise.all([
        window.icyteru.listInbox ? window.icyteru.listInbox(200) : Promise.resolve({ items: [], unreadCount: 0 }),
        window.icyteru.refreshSessions().catch(() => undefined)
      ])
      setRoutineInboxItems(inboxRes.items.map(item => ({ ...item, source: 'routine' as const })))
    } catch (err) {
      setInboxError(err instanceof Error ? err.message : 'Could not load inbox.')
    } finally {
      setInboxLoading(false)
    }
  }, [])

  useEffect(() => {
    if (snapshot.phase !== 'ready') return
    void refreshInbox()
  }, [snapshot.phase, snapshot.activeProfile, refreshInbox])

  const inboxItems = useMemo<InboxItem[]>(() => {
    const merged: InboxItem[] = []
    const seen = new Set<string>()
    for (const item of routineInboxItems) {
      seen.add(item.session_id)
      merged.push({ ...item, source: 'routine' })
    }
    for (const session of snapshot.sessions) {
      const rawSrc = (session.source || '').trim().toLowerCase()
      if (rawSrc !== 'telegram' && rawSrc !== 'discord') continue
      if (seen.has(session.id)) continue
      seen.add(session.id)
      const source: InboxSource = rawSrc === 'telegram' ? 'telegram' : 'discord'
      const ts = typeof session.updatedAt === 'number' && Number.isFinite(session.updatedAt) ? session.updatedAt : 0
      const key = `${snapshot.activeGatewayId}:${snapshot.activeProfile}:${session.id}`
      const readAt = key in socialReadMap ? socialReadMap[key] : ts
      const unread = ts > readAt
      merged.push({
        session_id: session.id,
        job_id: source,
        job_name: session.title || (source === 'telegram' ? 'Telegram chat' : 'Discord chat'),
        delivered_at: ts,
        preview: session.preview || '',
        unread,
        running: Boolean(session.running),
        source
      })
    }
    return merged.sort((a, b) => (b.delivered_at || 0) - (a.delivered_at || 0))
  }, [routineInboxItems, snapshot.sessions, snapshot.activeGatewayId, snapshot.activeProfile, socialReadMap])

  const inboxUnread = useMemo(() => inboxItems.filter(item => item.unread).length, [inboxItems])

  const handleMarkInboxRead = useCallback(async (sessionId: string, read: boolean, source: InboxSource = 'routine') => {
    if (source === 'routine') {
      setRoutineInboxItems(prev => prev.map(item => (item.session_id === sessionId ? { ...item, unread: !read } : item)))
      await window.icyteru.markInboxRead?.(sessionId, read)
      return
    }
    const session = snapshot.sessions.find(s => s.id === sessionId)
    const ts = typeof session?.updatedAt === 'number' && Number.isFinite(session.updatedAt) ? session.updatedAt : Math.floor(Date.now() / 1000)
    const key = `${snapshot.activeGatewayId}:${snapshot.activeProfile}:${sessionId}`
    saveSocialReadMap(prev => ({ ...prev, [key]: read ? ts : 0 }))
  }, [snapshot.sessions, snapshot.activeGatewayId, snapshot.activeProfile, saveSocialReadMap])

  const handleOpenInboxItem = useCallback((item: InboxItem) => {
    if (item.unread) void handleMarkInboxRead(item.session_id, true, item.source || 'routine')
    setInboxOpen(false)
    setHomeOpen(false)
    setWikiOpen(false)
    void window.icyteru.closeGroup?.()
    setPhoneView('chat')
    void window.icyteru.openSession(item.session_id)
  }, [handleMarkInboxRead])
  const [appHidden, setAppHidden] = useState(() => typeof document !== 'undefined' && document.hidden)
  const [updateAvailable, setUpdateAvailable] = useState<string | null>(null)
  const [muted, setMuted] = useState(() => {
    try {
      // Older builds started muted; unmute once so desktop notifications are
      // discoverable, then respect whatever the user picks afterwards.
      if (localStorage.getItem('icyteru-notify-on-v1') !== '1') {
        localStorage.setItem('icyteru-notify-on-v1', '1')
        localStorage.removeItem('icyteru-muted')
        return false
      }
      return localStorage.getItem('icyteru-muted') === '1'
    } catch {
      return false
    }
  })
  const seenMessages = useRef<Set<string> | null>(null)
  const activeSessionRef = useRef(snapshot.activeSessionId)
  const wasHydratingRef = useRef(Boolean(snapshot.hydratingHistory))
  const notifyTimer = useRef<number | null>(null)
  const pendingReply = useRef<{ title: string; body: string; ids: string[] } | null>(null)
  const lastQuestion = useRef<string | null>(null)
  const prevRunningSessionsRef = useRef<Map<string, string>>(new Map())
  const sizeRef = useRef({ left: leftWidth, right: rightWidth })
  const [customTheme, setCustomThemeState] = useState<CustomThemeConfig>(getCustomTheme)
  useEffect(() => {
    const onCustom = () => setCustomThemeState(getCustomTheme())
    window.addEventListener(CUSTOM_THEME_EVENT, onCustom)
    return () => window.removeEventListener(CUSTOM_THEME_EVENT, onCustom)
  }, [])
  const dark = useDark(snapshot.connection.theme, customTheme)
  const mode = snapshot.connection.theme === 'system'
    ? (dark ? 'github-dark' : 'github-light')
    : snapshot.connection.theme === 'custom'
      ? resolveCustomBaseTheme(customTheme)
      : snapshot.connection.theme
  const image = snapshot.connection.theme === 'custom'
    ? (customTheme.imageSource === 'dark' ? appearance?.dark : customTheme.imageSource === 'light' ? appearance?.light : null)
    : mode === 'github-light' || mode === 'github-dark' || mode === 'liquid-light' || mode === 'liquid-dark'
      ? (mode === 'github-dark' || mode === 'liquid-dark' ? appearance?.dark : appearance?.light)
      : null
  useEffect(() => {
    applyCustomThemeOverrides(snapshot.connection.theme === 'custom', customTheme)
  }, [snapshot.connection.theme, customTheme])
  useEffect(() => {
    void window.icyteru.getAppearance().then(setAppearance).catch(() => undefined)
  }, [])
  useEffect(() => {
    initSakuga(mode)
    initUiSounds()
  }, [])
  useEffect(() => {
    const onSendFiles = () => {
      setHomeOpen(false)
      setWikiOpen(false)
      setInboxOpen(false)
      setPhaetonOpen(false)
      if (snapshot.activeGroupId) void window.icyteru.closeGroup?.()
      setPhoneView('chat')
    }
    window.addEventListener('icyteru:send-files', onSendFiles)
    return () => window.removeEventListener('icyteru:send-files', onSendFiles)
  }, [snapshot.activeGroupId])
  useEffect(() => {
    syncSakugaPalette(mode)
  }, [mode])
  useEffect(() => {
    void hydrateWorkspaceSettings().then(restored => {
      if (restored) window.dispatchEvent(new Event('icyteru-workspace-settings-changed'))
    })
  }, [])

  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return
    let cancelled = false
    let unsubscribe: (() => void) | null = null
    const timer = window.setTimeout(() => {
      void import('./updater').then(async mod => {
        if (cancelled) return
        const cached = mod.getCachedUpdate()
        if (cached) setUpdateAvailable(cached.version)
        unsubscribe = mod.subscribeUpdate(next => {
          if (!cancelled) setUpdateAvailable(next ? next.version : null)
        })
        await mod.checkForUpdate()
      }).catch(() => undefined)
    }, 5000)
    return () => {
      cancelled = true
      window.clearTimeout(timer)
      unsubscribe?.()
    }
  }, [])
  useEffect(() => {
    sizeRef.current = { left: leftWidth, right: rightWidth }
  }, [leftWidth, rightWidth])
  useEffect(() => {
    localStorage.setItem('icyteru-muted', muted ? '1' : '0')
  }, [muted])
  useEffect(() => {
    localStorage.setItem('icyteru-left-open', leftOpen ? '1' : '0')
  }, [leftOpen])
  useEffect(() => {
    if (notifyTimer.current != null) {
      window.clearTimeout(notifyTimer.current)
      notifyTimer.current = null
    }
    pendingReply.current = null
    const assistant = snapshot.transcript.messages.filter(message => message.role === 'assistant' && message.text.trim())
    // Opening a different stored session (or paging its history in) loads old
    // messages asynchronously. Mark all hydrated history as seen so old replies
    // from hours/days ago never fire as fresh desktop notifications.
    if (!seenMessages.current || activeSessionRef.current !== snapshot.activeSessionId) {
      activeSessionRef.current = snapshot.activeSessionId
      seenMessages.current = new Set(assistant.map(message => message.id))
      wasHydratingRef.current = Boolean(snapshot.hydratingHistory)
      lastQuestion.current = snapshot.question?.id || null
      return
    }
    const seen = seenMessages.current
    if (snapshot.hydratingHistory) {
      wasHydratingRef.current = true
      for (const message of assistant) seen.add(message.id)
      lastQuestion.current = snapshot.question?.id || null
      return
    }
    if (wasHydratingRef.current) {
      wasHydratingRef.current = false
      for (const message of assistant) seen.add(message.id)
      lastQuestion.current = snapshot.question?.id || null
      return
    }
    // A streaming snapshot can arrive before its final assistant row. Keep
    // fresh rows pending until streaming is over and no tool/subagent is still
    // running; a tool-call preamble must never look like a finished reply.
    const fresh = assistant.filter(message => !seen.has(message.id))
    const nowStreaming = snapshot.transcript.streaming
    const runningTool = snapshot.transcript.messages.some(message =>
      message.tools.some(tool => tool.status === 'running')
    )
    const liveSubagent = snapshot.subagents.some(item => !isTerminalSubagentStatus(item.status))
    // Android receives every turn through FCM. A second local notification would
    // duplicate it, so only desktop/web notify from the renderer.
    const canNotify = Capacitor.getPlatform() !== 'android'
    const sessionTitle = snapshot.sessions.find(session => session.id === snapshot.activeSessionId)?.title || 'New chat'
    if (!nowStreaming && !runningTool && !liveSubagent && fresh.length > 0 && !muted && canNotify) {
      const last = fresh[fresh.length - 1]
      const staleHistory = typeof last.timestamp === 'number' && last.timestamp > 0 && (Date.now() - last.timestamp > 120_000)
      if (staleHistory) {
        for (const message of fresh) seen.add(message.id)
      } else {
        pendingReply.current = {
          title: `${snapshot.profileName} · ${sessionTitle}`,
          body: notificationPreview(last.text, 280),
          ids: fresh.map(message => message.id)
        }
        notifyTimer.current = window.setTimeout(() => {
          const pending = pendingReply.current
          if (!pending) return
          pendingReply.current = null
          notifyTimer.current = null
          for (const id of pending.ids) seen.add(id)
          playUiNotification('done')
          void window.icyteru.notify({ title: pending.title, body: pending.body })
        }, 2000)
      }
    }
    const question = snapshot.question
    if (question && question.id !== lastQuestion.current && !muted && canNotify) {
      playUiNotification('done')
      void window.icyteru.notify({
        title: `${snapshot.profileName} needs you`,
        body: plainText(question.body || question.title).slice(0, 180)
      })
    }
    lastQuestion.current = question?.id || null
  }, [snapshot, muted])
  useEffect(() => () => {
    if (notifyTimer.current != null) window.clearTimeout(notifyTimer.current)
  }, [])
  // Notify when a non-active session finishes its turn in the background (its green
  // running dot turns off). Android receives FCM, so only desktop/web fire here.
  useEffect(() => {
    const canNotify = Capacitor.getPlatform() !== 'android'
    const currentRunning = new Map<string, string>()
    for (const session of snapshot.sessions) {
      if (session.running) currentRunning.set(session.id, session.title || 'Chat')
    }
    const prev = prevRunningSessionsRef.current
    if (!muted && canNotify && snapshot.phase === 'ready') {
      for (const [id, prevTitle] of prev.entries()) {
        if (currentRunning.has(id)) continue
        if (id === snapshot.activeSessionId) continue
        const row = snapshot.sessions.find(session => session.id === id)
        if (!row) continue
        const title = row.title || prevTitle || 'Chat'
        void window.icyteru.notify({
          title: `${snapshot.profileName} · ${title}`,
          body: 'Selesai membalas',
          sessionId: id
        })
      }
    }
    prevRunningSessionsRef.current = currentRunning
  }, [snapshot.sessions, snapshot.activeSessionId, snapshot.profileName, snapshot.phase, muted])
  useEffect(() => {
    const root = document.documentElement
    root.dataset.backdrop = mode === 'transparent'
      ? 'transparent'
      : image
        ? 'image'
        : mode === 'galaxy'
          ? 'galaxy'
          : mode === 'sea'
            ? 'sea'
            : mode === 'nous'
              ? 'nous'
              : mode === 'liquid-light'
        ? 'liquid-light'
        : mode === 'liquid-dark'
          ? 'liquid-dark'
          : mode === 'sakura'
            ? 'sakura'
            : mode === 'abyss'
              ? 'abyss'
              : mode === 'antartika'
                ? 'antartika'
                : mode === 'kraft'
                  ? 'kraft'
                  : mode === 'dark'
                    ? 'stars'
                    : 'plain'
    root.style.setProperty('--bg-dim', String(appearance?.dim ?? 0.4))
    root.style.setProperty('--panel-blur', `${appearance?.blur ?? 12}px`)
  }, [mode, image, dark, appearance, snapshot.connection.theme])

  useEffect(() => {
    const applyTint = () => {
      try {
        const raw = Number(localStorage.getItem('icyteru-liquid-tint'))
        const val = Number.isFinite(raw) ? Math.min(1, Math.max(0, raw)) : 0.15
        document.documentElement.style.setProperty('--liquid-tint', String(val))
      } catch {
        document.documentElement.style.setProperty('--liquid-tint', '0.15')
      }
    }
    applyTint()
    window.addEventListener('icyteru:liquid-tint', applyTint)
    return () => window.removeEventListener('icyteru:liquid-tint', applyTint)
  }, [])

  useEffect(() => {
    const sync = () => { applyPresentation() }
    sync()
    window.addEventListener(CHAT_LAYOUT_EVENT, sync)
    window.addEventListener(RESPONSE_STYLE_EVENT, sync)
    window.addEventListener(FONT_PROFILE_EVENT, sync)
    window.addEventListener(TEXT_ZOOM_EVENT, sync)
    return () => {
      window.removeEventListener(CHAT_LAYOUT_EVENT, sync)
      window.removeEventListener(RESPONSE_STYLE_EVENT, sync)
      window.removeEventListener(FONT_PROFILE_EVENT, sync)
      window.removeEventListener(TEXT_ZOOM_EVENT, sync)
    }
  }, [])

  useEffect(() => {
    let trayHidden = false
    const syncVisibility = () => {
      const hidden = trayHidden || document.hidden
      setAppHidden(hidden)
      document.documentElement.classList.toggle('app-hidden', hidden)
      window.dispatchEvent(new CustomEvent('icyteru:app-hidden', { detail: hidden }))
    }
    syncVisibility()
    document.addEventListener('visibilitychange', syncVisibility)
    let unlisten: (() => void) | null = null
    let cancelled = false
    if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
      void import('@tauri-apps/api/event').then(({ listen }) =>
        listen<boolean>('icyteru-window-visible', event => {
          if (cancelled) return
          trayHidden = event.payload === false
          syncVisibility()
        })
      ).then(fn => {
        if (cancelled) fn()
        else unlisten = fn
      }).catch(() => undefined)
    }
    return () => {
      cancelled = true
      if (unlisten) unlisten()
      document.removeEventListener('visibilitychange', syncVisibility)
      document.documentElement.classList.remove('app-hidden')
    }
  }, [])

  useEffect(() => {
    const openFromNotification = () => setPhoneView('chat')
    window.addEventListener('icyteru:open-session', openFromNotification)
    return () => window.removeEventListener('icyteru:open-session', openFromNotification)
  }, [])

  useEffect(() => {
    if (Capacitor.getPlatform() !== 'android') return
    let cancelled = false
    let listener: { remove: () => Promise<void> } | null = null
    void CapacitorApp.addListener('backButton', () => {
      const back = new CustomEvent('icyteru:back', { cancelable: true })
      window.dispatchEvent(back)
      if (back.defaultPrevented) return
      if (wikiOpen) {
        setWikiOpen(false)
        return
      }
      if (homeOpen) {
        setHomeOpen(false)
        return
      }
      if (snapshot.screen === 'settings') {
        void window.icyteru.showScreen('chat')
        return
      }
      if (phoneView === 'panel') {
        setPhoneView('chat')
        return
      }
      if (phoneView === 'chat') {
        setPhoneView('roster')
        return
      }
      void CapacitorApp.exitApp()
    }).then(handle => {
      if (cancelled) void handle.remove()
      else listener = handle
    })
    return () => {
      cancelled = true
      if (listener) void listener.remove()
    }
  }, [phoneView, snapshot.screen])

  const shellStyle = {
    '--sidebar-width': `${leftWidth}px`,
    '--details-width': `${rightWidth}px`
  } as CSSProperties
  const groupOpen = Boolean(snapshot.activeGroupId)

  function startResize(side: 'left' | 'right', event: ReactPointerEvent<HTMLDivElement>) {
    event.preventDefault()
    const handle = event.currentTarget
    const startX = event.clientX
    const startLeft = sizeRef.current.left
    const startRight = sizeRef.current.right
    handle.classList.add('dragging')
    const move = (next: PointerEvent) => {
      if (side === 'left') {
        const width = clampSize(startLeft + (next.clientX - startX), 200, 440)
        sizeRef.current.left = width
        setLeftWidth(width)
      } else {
        const width = clampSize(startRight - (next.clientX - startX), 240, 560)
        sizeRef.current.right = width
        setRightWidth(width)
      }
    }
    const stop = () => {
      handle.classList.remove('dragging')
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', stop)
      localStorage.setItem('icyteru-left-width', String(sizeRef.current.left))
      localStorage.setItem('icyteru-details-width', String(sizeRef.current.right))
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', stop)
  }

  function changeLeftTitle(next: string) {
    setLeftTitle(next)
    localStorage.setItem('icyteru-left-title', next)
  }

  return (
    <>
      <div className="sky" aria-hidden="true">
        {!appHidden && mode === 'dark' && !image && <Starfield />}
        {!appHidden && mode === 'sakura' && !image && <SakuraPetals />}
        {!appHidden && mode === 'antartika' && !image && <Snowflakes />}
        {!appHidden && mode === 'galaxy' && !image && <Suspense fallback={null}><GalaxyBackdrop /></Suspense>}
        {!appHidden && mode === 'sea' && !image && <Suspense fallback={null}><SeaBackdrop /></Suspense>}
        {image && <div className="sky-photo" style={{ backgroundImage: `url("${image}")` }} />}
        <div className="sky-dim" />
      </div>
      <TitleBar subtitle={snapshot.profileName || undefined} />
      {snapshot.screen === 'connect' || !snapshot.connection.url
        ? <ConnectScreen snapshot={snapshot} />
        : (
          <PhoneNav.Provider value={{ view: phoneView, setView: setPhoneView }}>
          <div className={`shell ${leftOpen ? '' : 'left-hidden'}${snapshot.screen === 'settings' || homeOpen || wikiOpen || inboxOpen || groupOpen || phaetonOpen ? ' in-settings' : ''}`} data-phone={phoneView} style={shellStyle}>
            <div
              className="resize-handle resize-left"
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize agents panel"
              onPointerDown={event => startResize('left', event)}
            />
            <Sidebar
              snapshot={snapshot}
              title={leftTitle}
              muted={muted}
              onMuted={setMuted}
              updateAvailable={updateAvailable}
              homeOpen={homeOpen}
              wikiOpen={wikiOpen}
              inboxOpen={inboxOpen}
              inboxUnread={inboxUnread}
              phaetonOpen={phaetonOpen}
              phaetonOnline={phaetonOnline}
              onToggleHome={() => { if (snapshot.activeGroupId) void window.icyteru.closeGroup?.(); setWikiOpen(false); setInboxOpen(false); setPhaetonOpen(false); setHomeOpen(open => !open) }}
              onCloseHome={() => { setHomeOpen(false); setWikiOpen(false); setInboxOpen(false); setPhaetonOpen(false) }}
              onToggleWiki={() => {
                if (snapshot.screen === 'settings') void window.icyteru.showScreen('chat')
                if (snapshot.activeGroupId) void window.icyteru.closeGroup?.()
                setHomeOpen(false)
                setInboxOpen(false)
                setPhaetonOpen(false)
                setWikiOpen(open => !open)
                setPhoneView('chat')
              }}
              onToggleInbox={() => {
                if (snapshot.screen === 'settings') void window.icyteru.showScreen('chat')
                if (snapshot.activeGroupId) void window.icyteru.closeGroup?.()
                setHomeOpen(false)
                setWikiOpen(false)
                setPhaetonOpen(false)
                setInboxOpen(open => {
                  const next = !open
                  if (next) void refreshInbox()
                  return next
                })
                setPhoneView('chat')
              }}
              onOpenGroup={roomId => {
                if (snapshot.screen === 'settings') void window.icyteru.showScreen('chat')
                setHomeOpen(false)
                setWikiOpen(false)
                setInboxOpen(false)
                setPhaetonOpen(false)
                setPhoneView('chat')
                void window.icyteru.openGroup?.(roomId)
              }}
              onTogglePhaeton={() => {
                if (snapshot.screen === 'settings') void window.icyteru.showScreen('chat')
                if (snapshot.activeGroupId) void window.icyteru.closeGroup?.()
                setHomeOpen(false)
                setWikiOpen(false)
                setInboxOpen(false)
                setPhaetonOpen(open => !open)
                setPhoneView('chat')
              }}
            />
            <Suspense fallback={null}>
              {snapshot.screen === 'settings' && (
                <SettingsScreen snapshot={snapshot} appearance={appearance} onAppearance={setAppearance} leftTitle={leftTitle} onLeftTitle={changeLeftTitle} />
              )}
              {homeOpen && snapshot.screen !== 'settings' && (
                <HomeScreen
                  snapshot={snapshot}
                  onBack={() => setHomeOpen(false)}
                  onOpenSession={(sid) => {
                    setHomeOpen(false)
                    setPhoneView('chat')
                    void window.icyteru.closeGroup?.()
                    void window.icyteru.openSession(sid)
                  }}
                />
              )}
              {inboxOpen && !homeOpen && snapshot.screen !== 'settings' && (
                <InboxScreen
                  items={inboxItems}
                  loading={inboxLoading}
                  error={inboxError}
                  onRefresh={() => void refreshInbox()}
                  onOpenItem={handleOpenInboxItem}
                  onMarkRead={(sid, read, src) => void handleMarkInboxRead(sid, read, src)}
                  onBack={() => setInboxOpen(false)}
                />
              )}
              {wikiOpen && !homeOpen && !inboxOpen && snapshot.screen !== 'settings' && (
                <MemoryWikiScreen
                  activeProfile={snapshot.activeProfile}
                  profiles={snapshot.profiles}
                  onOpenSession={async (sid, wikiProfile) => {
                    try {
                      if (wikiProfile && wikiProfile !== snapshot.activeProfile) {
                        await window.icyteru.selectProfile(snapshot.activeGatewayId, wikiProfile)
                      }
                      void window.icyteru.closeGroup?.()
                      await window.icyteru.openSession(sid)
                    } finally {
                      setWikiOpen(false)
                      setPhoneView('chat')
                    }
                  }}
                  onClose={() => setWikiOpen(false)}
                />
              )}
              {groupOpen && !homeOpen && !wikiOpen && !inboxOpen && !phaetonOpen && snapshot.screen !== 'settings' && (
                <GroupScreen
                  snapshot={snapshot}
                  onBack={() => {
                    void window.icyteru.closeGroup?.()
                    setPhoneView('chat')
                  }}
                />
              )}
              {phaetonOpen && !homeOpen && !wikiOpen && !inboxOpen && snapshot.screen !== 'settings' && (
                <PhaetonRoomScreen
                  onBack={() => {
                    setPhaetonOpen(false)
                    setPhoneView('chat')
                  }}
                  onOnlineCount={setPhaetonOnline}
                />
              )}
            </Suspense>
            <ChatScreen snapshot={snapshot} hidden={snapshot.screen === 'settings' || homeOpen || wikiOpen || inboxOpen || groupOpen || phaetonOpen} leftHidden={!leftOpen} onToggleLeft={() => setLeftOpen(open => !open)} />
            <div
              className="resize-handle resize-right"
              role="separator"
              aria-orientation="vertical"
              aria-label="Resize history panel"
              onPointerDown={event => startResize('right', event)}
            />
          </div>
          </PhoneNav.Provider>
        )}
      {crashNotice && (
        <div className="crash-recovery-toast" role="status" aria-live="polite">
          <span className="crash-recovery-dot" aria-hidden="true" />
          <span className="crash-recovery-copy">
            <strong>Recovered from an unexpected close</strong>
            <small>{crashNotice.detail || 'Your session history is intact.'}</small>
          </span>
          <button
            type="button"
            className="crash-recovery-dismiss"
            aria-label="Dismiss crash recovery notice"
            onClick={() => {
              clearCrashRecoveryNotice()
              setCrashNotice(null)
            }}
          >
            ×
          </button>
        </div>
      )}
    </>
  )
}

function Sidebar({ snapshot, title, muted, onMuted, updateAvailable, homeOpen, wikiOpen, inboxOpen, inboxUnread, phaetonOpen, phaetonOnline, onToggleHome, onCloseHome, onToggleWiki, onToggleInbox, onOpenGroup, onTogglePhaeton }: {
  snapshot: Snapshot
  title: string
  muted: boolean
  onMuted: (muted: boolean) => void
  updateAvailable: string | null
  homeOpen: boolean
  wikiOpen: boolean
  inboxOpen: boolean
  inboxUnread: number
  phaetonOpen: boolean
  phaetonOnline: number
  onToggleHome: () => void
  onCloseHome: () => void
  onToggleWiki: () => void
  onToggleInbox: () => void
  onOpenGroup: (roomId: string) => void
  onTogglePhaeton: () => void
}) {
  const phone = useContext(PhoneNav)
  const [adding, setAdding] = useState(false)
  const [name, setName] = useState('')
  const [error, setError] = useState('')
  const [groupAdding, setGroupAdding] = useState(false)
  const [groupsExpanded, setGroupsExpanded] = useState(false)
  const insightsShotRef = useRef<HTMLDivElement | null>(null)
  const [insightsShot, setInsightsShot] = useState<'idle' | 'saving' | 'saved' | 'failed'>('idle')
  const [insightsModal, setInsightsModal] = useState<{
    profile: AgentProfile
    days: number
    loading: boolean
    data?: ProfileInsights
    error?: string
  } | null>(null)

  async function shareInsights() {
    const node = insightsShotRef.current
    if (!node || insightsShot === 'saving') return
    setInsightsShot('saving')
    try {
      const { toPng } = await import('html-to-image')
      const dataUrl = await toPng(node, {
        pixelRatio: 2,
        cacheBust: true,
        backgroundColor: getComputedStyle(document.documentElement).getPropertyValue('--panel').trim() || '#fff'
      })
      const profile = insightsModal?.profile.label.toLowerCase().replace(/[^a-z0-9]+/g, '-') || 'profile'
      const name = `insights-${profile}-${insightsModal?.days ?? 30}d.png`
      await window.icyteru.saveDownload(name, dataUrl)
      setInsightsShot('saved')
      window.setTimeout(() => setInsightsShot('idle'), 2500)
    } catch {
      setInsightsShot('failed')
      window.setTimeout(() => setInsightsShot('idle'), 3000)
    }
  }

  function openInsights(profile: AgentProfile, days = 30) {
    setInsightsModal({ profile, days, loading: true })
    void window.icyteru.profileInsights(profile.gatewayId, profile.name, days)
      .then(data => setInsightsModal(cur => cur && cur.profile.name === profile.name && cur.days === days ? { profile, days, loading: false, data } : cur))
      .catch(err => setInsightsModal(cur => cur && cur.profile.name === profile.name && cur.days === days
        ? { profile, days, loading: false, error: err instanceof Error ? err.message : 'Could not load insights.' }
        : cur))
  }
  const [hiddenOpen, setHiddenOpen] = useState(false)
  const [identityOpen, setIdentityOpen] = useState(false)
  const [identityName, setIdentityName] = useState('')
  const [identityNote, setIdentityNote] = useState('')
  const identityFile = useRef<HTMLInputElement | null>(null)
  const identityRef = useRef<HTMLDivElement | null>(null)
  const [cropSrc, setCropSrc] = useState('')

  // Clicking anywhere else closes the identity menu, like the Hidden menu does.
  // Without this the menu kept the previous profile's values while another chat
  // became active, so a save could land on the wrong agent.
  useEffect(() => {
    if (!identityOpen) return
    const close = (event: PointerEvent) => {
      if (!identityRef.current?.contains(event.target as Node)) setIdentityOpen(false)
    }
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setIdentityOpen(false)
    }
    document.addEventListener('pointerdown', close)
    document.addEventListener('keydown', escape)
    return () => {
      document.removeEventListener('pointerdown', close)
      document.removeEventListener('keydown', escape)
    }
  }, [identityOpen])

  useEffect(() => {
    setIdentityOpen(false)
  }, [snapshot.activeProfile, snapshot.activeGatewayId])
  const activeProfile = snapshot.profiles.find(profile => profile.name === snapshot.activeProfile && profile.gatewayId === snapshot.activeGatewayId)

  async function saveIdentityName() {
    if (!activeProfile) return
    setIdentityNote('Saving…')
    const error = await window.icyteru.renameProfile(activeProfile.gatewayId, activeProfile.name, identityName)
    setIdentityNote(error || 'Name saved.')
  }

  async function readPicture(file: File): Promise<string> {
    return new Promise((resolve, reject) => {
      const reader = new FileReader()
      reader.onload = () => resolve(String(reader.result || ''))
      reader.onerror = () => reject(new Error('Could not read that file.'))
      reader.readAsDataURL(file)
    })
  }

  async function pickPicture(file: File | null | undefined) {
    if (!activeProfile || !file) return
    if (!/^image\/(png|jpeg|webp)$/.test(file.type)) {
      setIdentityNote('Use a PNG, JPEG or WebP image.')
      return
    }
    if (file.size > 2_000_000) {
      setIdentityNote('That image is larger than 2 MB.')
      return
    }
    try {
      setCropSrc(await readPicture(file))
      setIdentityNote('')
    } catch (err) {
      setIdentityNote(err instanceof Error ? err.message : 'Could not read that file.')
    }
  }

  async function saveCroppedPicture(dataUrl: string) {
    if (!activeProfile) return
    setCropSrc('')
    setIdentityNote('Uploading…')
    const error = await window.icyteru.setProfileAvatar(activeProfile.gatewayId, activeProfile.name, dataUrl)
    setIdentityNote(error || 'Picture updated.')
  }

  async function clearPicture() {
    if (!activeProfile) return
    setIdentityNote('Removing…')
    const error = await window.icyteru.setProfileAvatar(activeProfile.gatewayId, activeProfile.name, null)
    setIdentityNote(error || 'Picture removed.')
  }
  const footerRef = useRef<HTMLDivElement | null>(null)
  const visibleProfiles = snapshot.profiles.filter(profile => !profile.hidden)
  const hiddenProfiles = snapshot.profiles.filter(profile => profile.hidden)

  useEffect(() => {
    if (!hiddenOpen) return
    const close = (event: PointerEvent) => {
      if (!footerRef.current?.contains(event.target as Node)) setHiddenOpen(false)
    }
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setHiddenOpen(false)
    }
    document.addEventListener('pointerdown', close)
    document.addEventListener('keydown', escape)
    return () => {
      document.removeEventListener('pointerdown', close)
      document.removeEventListener('keydown', escape)
    }
  }, [hiddenOpen])

  async function addProfile() {
    setError('')
    try {
      await window.icyteru.createProfile(name)
      setName('')
      setAdding(false)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Hermes did not create that profile.')
    }
  }

  async function hideProfile(profile: Snapshot['profiles'][number]): Promise<void> {
    setError('')
    try {
      await window.icyteru.setProfileHidden(profile.gatewayId, profile.name, true)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Hermes did not hide that agent.')
    }
  }

  async function unhideProfile(profile: Snapshot['profiles'][number]): Promise<void> {
    setError('')
    try {
      await window.icyteru.setProfileHidden(profile.gatewayId, profile.name, false)
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Hermes did not unhide that agent.')
    }
  }

  return (
    <aside className="sidebar">
      <div className="bots-head">
        <span>{title.trim() || 'Agents'}</span>
        <span className="bots-tools">
          <HandsButton />
          <button
            className={wikiOpen ? 'icon-button on' : 'icon-button'}
            type="button"
            aria-pressed={wikiOpen}
            title="Memory Wiki"
            aria-label="Memory Wiki"
            onClick={onToggleWiki}
          >
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M2 5.5A2.5 2.5 0 0 1 4.5 3H11a2 2 0 0 1 2 2v15a1.5 1.5 0 0 0-1.5-1.5H4.5A2.5 2.5 0 0 1 2 16V5.5Z" />
              <path d="M22 5.5A2.5 2.5 0 0 0 19.5 3H13a2 2 0 0 0-2 2v15a1.5 1.5 0 0 1 1.5-1.5h7A2.5 2.5 0 0 0 22 16V5.5Z" />
            </svg>
          </button>
          <button
            className="icon-button"
            type="button"
            title="Profile insights"
            aria-label="Profile insights"
            onClick={() => {
              const target = snapshot.profiles.find(p => p.gatewayId === snapshot.activeGatewayId && p.name === snapshot.activeProfile)
                || visibleProfiles[0]
                || snapshot.profiles[0]
              if (target) openInsights(target, 30)
            }}
          >
            <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true">
              <rect x="4" y="13" width="3.2" height="7" rx="1" fill="currentColor" />
              <rect x="10.4" y="8" width="3.2" height="12" rx="1" fill="currentColor" />
              <rect x="16.8" y="3" width="3.2" height="17" rx="1" fill="currentColor" />
            </svg>
          </button>
          <button
            className={muted ? 'icon-button' : 'icon-button on'}
            type="button"
            aria-pressed={!muted}
            title={muted ? 'Notifications off — tap to enable' : 'Notifications on'}
            onClick={async () => {
              if (muted) {
                const granted = await window.icyteru.enableNotifications()
                onMuted(!granted)
              } else {
                onMuted(true)
              }
            }}
          >
            {muted ? <BellOff /> : <Bell />}
          </button>
          <button className="icon-button" type="button" title="New profile" onClick={() => setAdding(open => !open)}>
            <Plus />
          </button>
          <button
            className="icon-button phone-only"
            type="button"
            title="Back to active chat"
            aria-label="Back to active chat"
            onClick={() => {
              phone.setView('chat')
              if (snapshot.screen === 'settings') void window.icyteru.showScreen('chat')
            }}
          >
            <ChevronRight />
          </button>
        </span>
      </div>
      {adding && (
        <form className="add-bot" onSubmit={event => { event.preventDefault(); void addProfile() }}>
          <input autoFocus value={name} onChange={event => setName(event.target.value)} placeholder="Profile name" />
          <button className="solid tiny" type="submit" disabled={!name.trim()}>Add</button>
        </form>
      )}
      {error && <p className="inline-error side-note">{error}</p>}
      <div className="bot-list">
        {visibleProfiles.map(profile => {
          const selected = profile.gatewayId === snapshot.activeGatewayId && profile.name === snapshot.activeProfile
          const activeTool = selected
            ? snapshot.transcript.messages.flatMap(m => m.tools).find(t => t.status === 'running')
            : undefined
          const isWorking = selected
            ? (
              snapshot.transcript.streaming
              || Boolean(activeTool)
              || snapshot.sessions.some(s => s.running)
              || snapshot.subagents.some(s => !isTerminalSubagentStatus(s.status))
            )
            : Boolean(profile.running)
          return (
            <div className={selected ? 'bot-row active' : 'bot-row'} key={`${profile.gatewayId}:${profile.name}`}>
              <button
                className="bot-main"
                type="button"
                onClick={() => {
                  phone.setView('chat')
                  onCloseHome()
                  void window.icyteru.closeGroup?.()
                  if (snapshot.screen === 'settings') void window.icyteru.showScreen('chat')
                  if (!selected) void window.icyteru.selectProfile(profile.gatewayId, profile.name)
                }}
              >
                <Avatar label={profile.label} initial={profile.initial} src={profile.avatar} />
                <span className="bot-copy">
                  <span className="bot-name">
                    <i className={isWorking ? 'presence live' : 'presence'} aria-hidden="true" />
                    {profile.label}
                  </span>
                </span>
              </button>
              <button
                className="bot-hide"
                type="button"
                title={`Hide ${profile.label}`}
                aria-label={`Hide ${profile.label}`}
                onClick={event => {
                  event.stopPropagation()
                  void hideProfile(profile)
                }}
              >
                <EyeOff />
              </button>
              <button
                className={profile.pinned ? 'pin-button on' : 'pin-button'}
                type="button"
                title={profile.pinned ? 'Unpin' : 'Pin to top'}
                onClick={() => void window.icyteru.setPinned(profile.gatewayId, profile.name, !profile.pinned)}
              >
                <PinIcon filled={profile.pinned} />
              </button>
            </div>
          )
        })}
        {visibleProfiles.length === 0 && <p className="empty-list">All agents are hidden. Use the eye button beside Settings to unhide one.</p>}
      </div>
      <div className="side-groups" aria-label="Phaeton">
        <button
          className={`side-groups-toggle side-phaeton-toggle${phaetonOpen ? ' active' : ''}`}
          type="button"
          title="Phaeton Room (live multi-agent bridge)"
          aria-label="Phaeton"
          aria-pressed={phaetonOpen}
          onClick={onTogglePhaeton}
        >
          <span className="side-groups-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <circle cx="12" cy="12" r="9" />
              <path d="M3.6 9h16.8M3.6 15h16.8M12 3a13.5 13.5 0 0 1 0 18M12 3a13.5 13.5 0 0 0 0 18" />
            </svg>
            <span>Phaeton</span>
          </span>
          {phaetonOnline > 0 && (
            <span className="side-group-online-pill">{phaetonOnline}</span>
          )}
        </button>
      </div>
      <div className="side-groups" aria-label="Groups">
        <div className="side-groups-bar">
          <button
            className={`side-groups-toggle${groupsExpanded || Boolean(snapshot.activeGroupId) ? ' active' : ''}`}
            type="button"
            aria-expanded={groupsExpanded || Boolean(snapshot.activeGroupId)}
            onClick={() => setGroupsExpanded(open => !open)}
          >
            <span className="side-groups-left">
              <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2" />
                <circle cx="9" cy="7" r="4" />
                <path d="M23 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75" />
              </svg>
              <span>Groups</span>
            </span>
            <span className="side-groups-badge">{(snapshot.groups || []).length}</span>
          </button>
          <button
            className="side-groups-add"
            type="button"
            title="New Hermes group"
            aria-label="New group"
            onClick={() => {
              setGroupsExpanded(true)
              setGroupAdding(true)
            }}
          >
            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
              <path d="M12 5v14M5 12h14" />
            </svg>
          </button>
        </div>
        {(groupsExpanded || Boolean(snapshot.activeGroupId)) && (
          <div className="side-group-list">
            {(snapshot.groups || []).length === 0 && !snapshot.groupsError && (
              <p className="side-groups-empty">No Hermes groups yet. Tap + to create one.</p>
            )}
            {(snapshot.groups || []).map(group => {
              const active = snapshot.activeGroupId === group.id
              const names = group.members.map(member => {
                const profile = snapshot.profiles.find(item => item.name === member.profile)
                return profile?.label || member.label || member.profile
              }).join(', ')
              return (
                <button
                  key={group.id}
                  type="button"
                  className={active ? 'side-group-row active' : 'side-group-row'}
                  onClick={() => onOpenGroup(group.id)}
                >
                  <span className="side-group-icon" aria-hidden="true">
                    <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round">
                      <path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2" />
                      <circle cx="9" cy="7" r="4" />
                      <path d="M23 21v-2a4 4 0 0 0-3-3.87M16 3.13a4 4 0 0 1 0 7.75" />
                    </svg>
                  </span>
                  <span className="side-group-copy">
                    <span className="side-group-name">{group.name}</span>
                    <span className="side-group-members">{names || `${group.members.length} agents`}</span>
                  </span>
                </button>
              )
            })}
            {snapshot.groupsError && (
              <p className="side-groups-empty">{snapshot.groupsError}</p>
            )}
          </div>
        )}
      </div>
      {groupAdding && (
        <Suspense fallback={null}>
          <GroupCreateModal
            profiles={snapshot.profiles.filter(profile => profile.gatewayId === snapshot.activeGatewayId && !profile.hidden)}
            onClose={() => setGroupAdding(false)}
          />
        </Suspense>
      )}
      <div className="side-inbox-wrap">
        <button
          className={`side-inbox-btn${inboxOpen ? ' active' : ''}`}
          type="button"
          title="Inbox (routine & cron deliveries)"
          aria-label="Inbox"
          aria-pressed={inboxOpen}
          onClick={onToggleInbox}
        >
          <span className="side-inbox-left">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <polyline points="22 12 16 12 14 15 10 15 8 12 2 12" />
              <path d="M5.45 5.11 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.45-6.89A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z" />
            </svg>
            <span className="side-inbox-label">Inbox</span>
          </span>
          {inboxUnread > 0 && <span className="side-inbox-badge">{inboxUnread}</span>}
        </button>
      </div>
      <div className="side-footer" ref={footerRef}>
        {hiddenOpen && (
          <div className="hidden-bots-menu" role="dialog" aria-label="Hidden agents">
            <div className="hidden-bots-head">
              <span>Hidden agents</span>
              <button className="hidden-bots-close" type="button" onClick={() => setHiddenOpen(false)} aria-label="Close hidden agents">×</button>
            </div>
            {hiddenProfiles.length === 0 && <p className="hidden-bots-empty">No hidden agents.</p>}
            {hiddenProfiles.map(profile => (
              <div className="hidden-bot-row" key={`${profile.gatewayId}:${profile.name}`}>
                <Avatar label={profile.label} initial={profile.initial} src={profile.avatar} size={26} />
                <span className="hidden-bot-name">{profile.label}</span>
                <button className="ghost tiny" type="button" onClick={() => void unhideProfile(profile)}>Unhide</button>
              </div>
            ))}
          </div>
        )}
        <button
          className="settings-link hidden-bots-link"
          type="button"
          title="Hidden agents"
          aria-label="Hidden agents"
          aria-expanded={hiddenOpen}
          onClick={() => setHiddenOpen(open => !open)}
        >
          <span className="hidden-bots-eye">
            <Eye />
            {hiddenProfiles.length > 0 && <span className="hidden-count">{hiddenProfiles.length}</span>}
          </span>
          <span className="settings-label">Hidden</span>
        </button>
        <button
          className="settings-link"
          type="button"
          title="Agent name and picture"
          aria-label="Agent name and picture"
          aria-expanded={identityOpen}
          onClick={() => {
            setHiddenOpen(false)
            setIdentityNote('')
            setIdentityName(activeProfile?.label || '')
            setIdentityOpen(open => !open)
          }}
        >
          <Shirt />
          <span className="settings-label">Identity</span>
        </button>
        {identityOpen && activeProfile && (
          <div ref={identityRef} className="identity-menu" role="dialog" aria-label={`Rename ${activeProfile.label}`}>
            <label className="identity-field">
              <span>Display name</span>
              <input
                value={identityName}
                onChange={event => setIdentityName(event.target.value)}
                onKeyDown={event => {
                  if (event.key === 'Enter') { event.preventDefault(); void saveIdentityName() }
                  if (event.key === 'Escape') setIdentityOpen(false)
                }}
                placeholder={activeProfile.label}
              />
            </label>
            <div className="identity-row">
              <button className="identity-action primary" type="button" onClick={() => void saveIdentityName()}>Save name</button>
              <button className="identity-action" type="button" onClick={() => identityFile.current?.click()}>Change picture</button>
              {activeProfile.avatar && (
                <button className="identity-action danger" type="button" onClick={() => void clearPicture()}>Remove</button>
              )}
            </div>
            <input
              ref={identityFile}
              type="file"
              accept="image/png,image/jpeg,image/webp"
              hidden
              onChange={event => {
                void pickPicture(event.target.files?.[0])
                event.target.value = ''
              }}
            />
            <p className="hint">
              {identityNote || `Only the label and picture change — the profile stays "${activeProfile.name}". PNG/JPEG/WebP up to 2 MB.`}
            </p>
          </div>
        )}
        {cropSrc && createPortal(
          <AvatarCrop src={cropSrc} onCancel={() => setCropSrc('')} onDone={dataUrl => void saveCroppedPicture(dataUrl)} />,
          document.body
        )}
        <button
          className={homeOpen ? 'settings-link active' : 'settings-link'}
          onClick={() => {
            phone.setView('chat')
            setHiddenOpen(false)
            setIdentityOpen(false)
            if (snapshot.screen === 'settings') void window.icyteru.showScreen('chat')
            onToggleHome()
          }}
          type="button"
          title="Home (Pixel House & Life Log)"
          aria-label="Open Home"
          aria-pressed={homeOpen}
        >
          <HomeIcon />
          <span className="settings-label">Home</span>
        </button>
        <button
          className={snapshot.screen === 'settings' ? 'settings-link active' : 'settings-link'}
          onClick={() => {
            phone.setView('chat')
            onCloseHome()
            setHiddenOpen(false)
            setIdentityOpen(false)
            void window.icyteru.closeGroup?.()
            void window.icyteru.showScreen('settings')
          }}
          type="button"
          title={updateAvailable ? `Settings · Update ${updateAvailable} available` : 'Settings'}
          aria-label={updateAvailable ? `Settings, update ${updateAvailable} available` : 'Settings'}
        >
          <span className="settings-gear-wrap">
            <Gear />
            {updateAvailable && <span className="update-dot" aria-hidden="true" />}
          </span>
          <span className="settings-label">Settings</span>
        </button>
      </div>
      {insightsModal && createPortal(
        <div className="insights-backdrop" role="dialog" aria-modal="true" aria-label={`Insights for ${insightsModal.profile.label}`} onClick={() => setInsightsModal(null)}>
          <div className="insights-modal" onClick={event => event.stopPropagation()}>
            <div className="insights-head">
              <strong>Insights — {insightsModal.profile.label}</strong>
              <div className="insights-head-actions">
                <button
                  className="ghost tiny"
                  type="button"
                  onClick={() => void shareInsights()}
                  disabled={insightsShot === 'saving' || !insightsModal.data?.report}
                  aria-label="Share insights as a PNG"
                >
                  {insightsShot === 'saving' ? 'Saving…' : insightsShot === 'saved' ? 'Saved ✓' : insightsShot === 'failed' ? 'Failed' : 'Share PNG'}
                </button>
                <button className="ghost tiny" type="button" onClick={() => setInsightsModal(null)} aria-label="Close insights">×</button>
              </div>
            </div>
            {snapshot.profiles.length > 1 && (
              <div className="insights-profiles">
                {snapshot.profiles.map(p => (
                  <button
                    key={`${p.gatewayId}:${p.name}`}
                    type="button"
                    className={insightsModal.profile.gatewayId === p.gatewayId && insightsModal.profile.name === p.name ? 'solid tiny' : 'ghost tiny'}
                    onClick={() => openInsights(p, insightsModal.days)}
                  >
                    {p.label}
                  </button>
                ))}
              </div>
            )}
            <div className="insights-ranges">
              {[
                { label: '7 days', days: 7 },
                { label: '14 days', days: 14 },
                { label: '30 days', days: 30 },
                { label: '90 days', days: 90 },
                { label: 'All (1y+)', days: 3650 }
              ].map(opt => (
                <button
                  key={opt.days}
                  type="button"
                  className={insightsModal.days === opt.days ? 'solid tiny' : 'ghost tiny'}
                  onClick={() => openInsights(insightsModal.profile, opt.days)}
                >
                  {opt.label}
                </button>
              ))}
            </div>
            {insightsModal.loading && <p className="hint">Loading insights…</p>}
            {insightsModal.error && <p className="inline-error">{insightsModal.error}</p>}
            {insightsModal.data && !insightsModal.loading && (
              <div className="insights-body">
                {insightsModal.data.report ? (
                  <div ref={insightsShotRef} className="insights-shot">
                    <Suspense fallback={null}>
                      <InsightsReport report={insightsModal.data.report} firstSessionAt={insightsModal.data.firstSessionAt} />
                    </Suspense>
                  </div>
                ) : insightsModal.data.rawText ? (
                  <pre className="insights-raw">{insightsModal.data.rawText}</pre>
                ) : (
                  <>
                    <div className="insights-stats">
                      <div className="insights-stat">
                        <span>Sessions</span>
                        <strong>{insightsModal.data.sessions.toLocaleString('en-US')}</strong>
                      </div>
                      <div className="insights-stat">
                        <span>Messages</span>
                        <strong>{insightsModal.data.messages.toLocaleString('en-US')}</strong>
                      </div>
                      {insightsModal.data.tokens != null && (
                        <div className="insights-stat">
                          <span>Tokens</span>
                          <strong>{insightsModal.data.tokens.toLocaleString('en-US')}</strong>
                        </div>
                      )}
                      {insightsModal.data.costUsd != null && (
                        <div className="insights-stat">
                          <span>Est. Cost</span>
                          <strong>${insightsModal.data.costUsd.toFixed(2)}</strong>
                        </div>
                      )}
                    </div>
                    {insightsModal.data.byModel.length > 0 && (
                      <div className="insights-section">
                        <span className="insights-label">Models</span>
                        <ul className="insights-list">
                          {insightsModal.data.byModel.slice(0, 6).map(item => (
                            <li key={item.label}><span>{item.label}</span><strong>{item.count}</strong></li>
                          ))}
                        </ul>
                      </div>
                    )}
                    {insightsModal.data.bySource.length > 0 && (
                      <div className="insights-section">
                        <span className="insights-label">Platforms</span>
                        <ul className="insights-list">
                          {insightsModal.data.bySource.slice(0, 6).map(item => (
                            <li key={item.label}><span>{item.label}</span><strong>{item.count}</strong></li>
                          ))}
                        </ul>
                      </div>
                    )}
                  </>
                )}
              </div>
            )}
          </div>
        </div>,
        document.body
      )}
    </aside>
  )
}

function Bell() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M6 9a6 6 0 1 1 12 0c0 5 2 6 2 6H4s2-1 2-6Z" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <path d="M10 18a2 2 0 0 0 4 0" fill="none" stroke="currentColor" strokeWidth="1.7" />
    </svg>
  )
}

function BellOff() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M6 9a6 6 0 0 1 9.5-4.8M18 9c0 5 2 6 2 6H8M10 18a2 2 0 0 0 4 0M4 4l16 16" fill="none" stroke="currentColor" strokeWidth="1.7" />
    </svg>
  )
}

function Plus() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M12 5v14M5 12h14" fill="none" stroke="currentColor" strokeWidth="1.8" />
    </svg>
  )
}

function ChevronRight() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="m9 6 6 6-6 6" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function Eye() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M2.5 12s3.5-6 9.5-6 9.5 6 9.5 6-3.5 6-9.5 6-9.5-6-9.5-6Z" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <circle cx="12" cy="12" r="2.7" fill="none" stroke="currentColor" strokeWidth="1.7" />
    </svg>
  )
}

function EyeOff() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path d="M3 3l18 18M10.6 6.2A9.6 9.6 0 0 1 12 6c6 0 9.5 6 9.5 6a17 17 0 0 1-3 3.7M6.1 6.6C3.9 8.3 2.5 12 2.5 12s3.5 6 9.5 6c1.4 0 2.7-.3 3.8-.8" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />
      <path d="M9.9 9.9a3 3 0 0 0 4.2 4.2" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
    </svg>
  )
}

function Shirt() {
  return (
    <svg viewBox="0 0 24 24" width="17" height="17" aria-hidden="true" focusable="false">
      <path
        d="M9 3.5 4.2 5.9a1 1 0 0 0-.5.9l.3 3.4a1 1 0 0 0 1 .9h1.4V19a1.5 1.5 0 0 0 1.5 1.5h8.2A1.5 1.5 0 0 0 17.6 19v-7.9H19a1 1 0 0 0 1-.9l.3-3.4a1 1 0 0 0-.5-.9L15 3.5a3 3 0 0 1-6 0Z"
        fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round"
      />
    </svg>
  )
}

function HomeIcon() {
  return (
    <svg viewBox="0 0 24 24" width="17" height="17" aria-hidden="true" focusable="false">
      <path
        d="M3.5 10.5 12 3.5l8.5 7v9a1.5 1.5 0 0 1-1.5 1.5h-4.5v-6h-5v6H5a1.5 1.5 0 0 1-1.5-1.5v-9Z"
        fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round" strokeLinecap="round"
      />
    </svg>
  )
}

function Gear() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" width="18" height="18">
      <path d="M12 15.2a3.2 3.2 0 1 0 0-6.4 3.2 3.2 0 0 0 0 6.4Z" fill="none" stroke="currentColor" strokeWidth="1.7" />
      <path d="M19.4 13.2a7.8 7.8 0 0 0 0-2.4l2-1.5-2-3.4-2.4 1a8 8 0 0 0-2-1.2L14.6 3h-4l-.4 2.7a8 8 0 0 0-2 1.2l-2.4-1-2 3.4 2 1.5a7.8 7.8 0 0 0 0 2.4l-2 1.5 2 3.4 2.4-1a8 8 0 0 0 2 1.2l.4 2.7h4l.4-2.7a8 8 0 0 0 2-1.2l2.4 1 2-3.4-2-1.5Z" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" />
    </svg>
  )
}

function HandIcon() {
  return (
    <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
      <path d="M8 12V5.8a1.6 1.6 0 0 1 3.2 0V11" />
      <path d="M11.2 11V4.6a1.6 1.6 0 0 1 3.2 0V11" />
      <path d="M14.4 11V6a1.6 1.6 0 0 1 3.2 0v6.4" />
      <path d="M8 12.2 6.6 10a1.7 1.7 0 0 0-2.8 1.9l3.4 5A6 6 0 0 0 12.3 20h1.2a5.6 5.6 0 0 0 5.6-5.6V12a1.6 1.6 0 0 0-3.2 0" />
    </svg>
  )
}

/** Tauri rejects with the Rust error string, which is not an Error instance. */
function handsError(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message) return error.message
  if (typeof error === 'string' && error) return error
  return fallback
}

/** The hermes-hands node: connect/stop plus its live log, in the agents header. */
function HandsButton() {
  const available = typeof window.icyteru.handsStart === 'function'
  const [open, setOpen] = useState(false)
  const [url, setUrl] = useState(() => localStorage.getItem('icyteru-hands-url') || '')
  const [token, setToken] = useState(() => localStorage.getItem('icyteru-hands-token') || '')
  const [readOnly, setReadOnly] = useState(() => localStorage.getItem('icyteru-hands-readonly') === '1')
  const [running, setRunning] = useState(false)
  const [updating, setUpdating] = useState(false)
  const [lines, setLines] = useState<string[]>([])
  const [note, setNote] = useState('')
  useEffect(() => {
    if (!open || !available) return
    let cancelled = false
    const tick = async () => {
      try {
        const status = await window.icyteru.handsStatus?.()
        if (!cancelled && status) {
          setRunning(status.running)
          setLines(status.lines.slice(-40))
        }
      } catch {
        // Keep the last known state; the panel is a view over the child process.
      }
    }
    void tick()
    const timer = window.setInterval(tick, 1500)
    return () => { cancelled = true; window.clearInterval(timer) }
  }, [open, available])
  if (!available) return null

  async function start(): Promise<void> {
    setNote('')
    const target = url.trim()
    const secret = token.trim()
    if (!target || !secret) { setNote('URL dan token wajib diisi.'); return }
    localStorage.setItem('icyteru-hands-url', target)
    localStorage.setItem('icyteru-hands-token', secret)
    localStorage.setItem('icyteru-hands-readonly', readOnly ? '1' : '0')
    try {
      const result = await window.icyteru.handsStart?.(target, secret, readOnly)
      setNote(result === 'already running' ? 'Node sudah berjalan.' : readOnly ? 'Node dimulai (read-only).' : 'Node dimulai.')
      setRunning(true)
    } catch (error) {
      setNote(handsError(error, 'Gagal memulai node.'))
    }
  }

  async function stop(): Promise<void> {
    setNote('')
    try {
      await window.icyteru.handsStop?.()
      setRunning(false)
      setNote('Node dihentikan.')
    } catch (error) {
      setNote(handsError(error, 'Gagal menghentikan node.'))
    }
  }

  async function updateClient(): Promise<void> {
    if (!window.icyteru.handsUpdateClient || updating) return
    setUpdating(true)
    setNote('Mengambil versi terbaru dari GitHub…')
    try {
      const msg = await window.icyteru.handsUpdateClient()
      setNote(msg)
    } catch (error) {
      setNote(handsError(error, 'Gagal update client.'))
    } finally {
      setUpdating(false)
    }
  }

  return (
    <>
      <button
        className={open ? 'icon-button on' : 'icon-button'}
        type="button"
        title="Hermes hands"
        aria-label="Hermes hands"
        aria-pressed={open}
        onClick={() => setOpen(value => !value)}
      >
        <HandIcon />
      </button>
      {open && (
        <div className="hands-panel" role="dialog" aria-label="Hermes hands">
          <div className="hands-head">
            <strong>Hermes hands</strong>
            <span className={`hands-dot${running ? ' on' : ''}`} aria-hidden="true" />
            <span className="hands-state">{running ? 'connected' : 'off'}</span>
          </div>
          <label>
            Relay URL
            <input value={url} onChange={event => setUrl(event.target.value)} placeholder="wss://…" spellCheck={false} />
          </label>
          <label>
            Token
            <input type="password" value={token} onChange={event => setToken(event.target.value)} placeholder="relay token" autoComplete="off" />
          </label>
          <label className="hands-toggle">
            <input
              type="checkbox"
              checked={readOnly}
              disabled={running}
              onChange={event => {
                const next = event.target.checked
                setReadOnly(next)
                localStorage.setItem('icyteru-hands-readonly', next ? '1' : '0')
              }}
            />
            <span>
              <strong>Read-only mode</strong>
              <small>Hanya baca/inspeksi; blokir klik, ketik, shell, dan tulis file.</small>
            </span>
          </label>
          <div className="hands-actions">
            <button className="solid tiny" type="button" onClick={() => void start()} disabled={running || updating}>Connect</button>
            <button className="ghost tiny" type="button" onClick={() => void stop()} disabled={!running}>Stop</button>
            {typeof window.icyteru.handsUpdateClient === 'function' && (
              <button className="ghost tiny" type="button" onClick={() => void updateClient()} disabled={updating}>
                {updating ? 'Updating…' : 'Update'}
              </button>
            )}
          </div>
          {note && <p className="hint">{note}</p>}
          {lines.length > 0 && <pre className="hands-log">{lines.join('\n')}</pre>}
          <p className="hint">Device name: <code>icyteru-hand</code> · desktop only.</p>
        </div>
      )}
    </>
  )
}

function useDark(theme: ThemePreference, customTheme?: CustomThemeConfig): boolean {
  const [dark, setDark] = useState(() => resolveDark(theme, customTheme))
  useEffect(() => {
    const media = window.matchMedia('(prefers-color-scheme: dark)')
    const update = () => {
      applyTheme(theme, customTheme)
      setDark(resolveDark(theme, customTheme))
    }
    update()
    media.addEventListener('change', update)
    return () => media.removeEventListener('change', update)
  }, [theme, customTheme])
  return dark
}

const DARK_THEMES = new Set<ThemePreference>(['dark', 'abyss', 'github-dark', 'liquid-dark', 'transparent', 'galaxy', 'sea', 'nous'])

function resolveDark(theme: ThemePreference, customTheme?: CustomThemeConfig): boolean {
  if (theme === 'custom') return (customTheme ?? getCustomTheme()).textScheme === 'light'
  if (theme === 'system') return window.matchMedia('(prefers-color-scheme: dark)').matches
  return DARK_THEMES.has(theme)
}

function applyTheme(theme: ThemePreference, customTheme?: CustomThemeConfig): void {
  const cfg = customTheme ?? getCustomTheme()
  const mode = theme === 'system'
    ? (window.matchMedia('(prefers-color-scheme: dark)').matches ? 'github-dark' : 'github-light')
    : theme === 'custom'
      ? resolveCustomBaseTheme(cfg)
      : theme
  document.documentElement.dataset.theme = mode
  applyCustomThemeOverrides(theme === 'custom', cfg)
  localStorage.setItem('icyteru-theme', theme)
}

function readSize(key: string, fallback: number, min: number, max: number): number {
  const stored = Number(localStorage.getItem(key))
  return Number.isFinite(stored) && stored > 0 ? clampSize(stored, min, max) : fallback
}

function clampSize(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value))
}

function plainText(value: string): string {
  return value
    .replace(/```[\s\S]*?```/g, ' ')
    .replace(/~~([^~]+)~~/g, '$1')
    .replace(/[`*_>#|]+/g, ' ')
    .replace(/^\s*[-*+]\s+/gm, '')
    .replace(/^\s*\d+\.\s+/gm, '')
    .replace(/\s+/g, ' ')
    .replace(/\s+([:;,.!?])/g, '$1')
    .trim()
}

function notificationPreview(value: string, limit: number): string {
  const text = plainText(value)
  if (text.length <= limit) return text
  const slice = text.slice(0, limit)
  const finish = (cut: string) => `${cut.trimEnd().replace(/[.,;:!?]+$/, '')}…`
  const sentence = Math.max(
    slice.lastIndexOf('. '),
    slice.lastIndexOf('! '),
    slice.lastIndexOf('? ')
  )
  if (sentence >= limit * 0.6) return finish(slice.slice(0, sentence + 1))
  const word = slice.lastIndexOf(' ')
  return finish(slice.slice(0, word > 0 ? word : limit))
}
