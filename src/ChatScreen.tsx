import { Fragment, Suspense, lazy, memo, useCallback, useContext, useEffect, useMemo, useRef, useState, type ClipboardEvent as ReactClipboardEvent, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent, type ReactNode, type WheelEvent as ReactWheelEvent } from 'react'
import { createPortal } from 'react-dom'
import { Capacitor } from '@capacitor/core'
import { PhoneNav } from './phone'
import type { Snapshot } from '../shared/snapshot'
import { errorText, extractTodoItems, orderedParts, approvalLabel, isTerminalSubagentStatus, modelIdsMatch, modelShortName, pickReasoning, sourceLabel, isNoisyScheduleRun, latestTodoItems, retainedTodoOf, splitInlineMedia, toolDiffStats, toolDisplayText, type OutgoingAttachment, type ReasoningStep, type RemoteApproval, type RemoteClarify, type SessionInfo, type SessionRow, type SubagentProgress, type ToolCall } from '../shared/protocol'
import { GROUP_ORDER_KEY, normalizeGroupOrder, reorderGroups } from '../shared/group-order'
import { chatActivityState, formatToolActivity } from '../shared/chat-activity'
import { autoFocusSearch } from '../shared/model-choice'

import { Avatar } from './Avatar'
import { HtmlPreviewBlock, Markdown, copyText, splitPreviewSegments } from './Markdown'
import { RichLinkPreviewCard } from './RichLinkPreview'
import { AssistantContent } from './VividUi'
import {
  getLinkPreviews,
  getMemoryUpdates,
  getResponseStyle,
  LINK_PREVIEWS_EVENT,
  MEMORY_UPDATES_EVENT,
  RESPONSE_STYLE_EVENT,
  type ResponseStyle,
} from './presentation'
import { PinIcon } from './PinIcon'
import { WorkspacePane, type WorkspaceTab } from './WorkspacePane'
import { PreviewPane, extractDesktopPreviewCall } from './PreviewPane'
import { BackgroundProcessNotice } from './BackgroundProcessNotice'
import { parseBackgroundProcessNotice } from '../shared/bg-notice'
import { compressImageDataUrl } from './imageCompress'
import { loadPromptHistory, recordPromptHistory } from './promptHistory'
import { SakugaProgressBar, useSakugaEnabled } from './SakugaProgressBar'
import {
  getSpokenProgressSettings,
  setSpokenProgressSettings,
  SPOKEN_PROGRESS_EVENT,
  spokenProgress,
  type SpokenProgressSettings,
} from './spokenProgress'
import { SakugaField } from './SakugaField'
import { MessageActions } from './MessageActions'
import { ensureSakugaElement, playSendEffect, showSakugaToast } from './sakuga-ui'
import { ago } from './time'
import { getPetSettings, subscribePetSettings, type PetSettings, type PetState } from './pet/petStore'
import { extractSessionSubagents, extractTurnSubagents, mergeStoredSubagents, type SubagentRecord } from './subagents/subagentExtract'
import { SubagentInspectorScreen } from './subagents/SubagentInspectorScreen'
import { targetNeedsUser, type ConnectionTarget } from '../shared/connectionCard'

const VrmPetOverlay = lazy(() => import('./pet/VrmPetOverlay'))
const FairyPetOverlay = lazy(() => import('./pet/FairyPetOverlay'))

type IncomingAttachment = {
  path: string
  name: string
  image: boolean
}

const MEDIA_TAG_RE = /(?:^|\s)MEDIA:\s*([^\s]+)/g

function cleanMediaPath(raw: string): string {
  return raw.replace(/[)\]};.,]+$/g, '')
}

function splitMedia(text: string): { text: string; attachments: IncomingAttachment[] } {
  const inline = splitInlineMedia(text)
  const attachments: IncomingAttachment[] = [...inline.attachments]
  const stripped = inline.text.replace(MEDIA_TAG_RE, (_match, raw: string) => {
    const path = cleanMediaPath(raw)
    if (!path) return ''
    const name = path.split(/[\\/]/).pop() || path
    attachments.push({ path, name, image: /\.(png|jpe?g|webp|gif)$/i.test(path) })
    return ''
  })
  return { text: stripped.replace(/\n{3,}/g, '\n\n').trim(), attachments }
}

const isAndroid = Capacitor.getPlatform() === 'android'
const isTauri = '__TAURI_INTERNALS__' in window

type PreviewTarget = { url: string; label: string; id: string }

function recordValue(value: unknown): Record<string, unknown> {
  return value && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {}
}

/** Find the latest desktop_preview open/close in the transcript. */
function previewTargetFrom(messages: Snapshot['transcript']['messages']): PreviewTarget | null {
  for (let messageIndex = messages.length - 1; messageIndex >= 0; messageIndex -= 1) {
    const tools = messages[messageIndex].tools
    for (let toolIndex = tools.length - 1; toolIndex >= 0; toolIndex -= 1) {
      const tool = tools[toolIndex]
      if (tool.name !== 'desktop_preview' && tool.name !== 'preview_panel') continue
      let args: Record<string, unknown> = {}
      let result: Record<string, unknown> = {}
      try { args = recordValue(JSON.parse(tool.argsText || '{}')) } catch { /* older rows may not be JSON */ }
      try { result = recordValue(JSON.parse(tool.resultText || '{}')) } catch { /* result is optional */ }
      const action = typeof args.action === 'string' ? args.action : ''
      if (action === 'close') return null
      const url = typeof args.url === 'string' ? args.url.trim() : typeof result.url === 'string' ? result.url.trim() : ''
      if (!url) continue
      const fallbackLabel = /^https?:\/\//i.test(url)
        ? (() => { try { return new URL(url).hostname } catch { return url } })()
        : (url.replace(/^file:\/\//i, '').split(/[/\\]/).pop() || url)
      const label = typeof args.label === 'string' && args.label.trim()
        ? args.label.trim()
        : typeof result.label === 'string' && result.label.trim()
          ? result.label.trim()
          : fallbackLabel
      return { url, label, id: tool.id }
    }
  }
  return null
}

function DesktopPreviewPanel({ target, onClose }: { target: PreviewTarget; onClose: () => void }) {
  return (
    <aside className="desktop-preview" aria-label={`Preview ${target.label}`}>
      <header className="desktop-preview-head">
        <div>
          <span className="desktop-preview-kicker">PREVIEW</span>
          <strong>{target.label}</strong>
        </div>
        <div className="desktop-preview-actions">
          <a href={target.url} target="_blank" rel="noreferrer">Open in browser</a>
          <button type="button" onClick={onClose} aria-label="Close preview" title="Close preview">×</button>
        </div>
      </header>
      <iframe
        className="desktop-preview-frame"
        src={target.url}
        title={target.label}
        sandbox="allow-scripts allow-forms allow-same-origin allow-popups"
        referrerPolicy="no-referrer"
      />
    </aside>
  )
}

function StatusBar({
  state,
  title,
  message,
  elapsed,
  track
}: {
  state: 'running' | 'done' | 'error' | 'info'
  title: string
  message?: string
  elapsed?: number
  track?: boolean
}) {
  const icon = state === 'running'
    ? <span className="statusbar-spinner" aria-hidden="true" />
    : state === 'error'
      ? <span className="statusbar-icon error" aria-hidden="true">✕</span>
      : state === 'done'
        ? <span className="statusbar-icon done" aria-hidden="true">✓</span>
        : <span className="statusbar-icon info" aria-hidden="true">i</span>

  return (
    <div className={`statusbar ${state}`} role="status" aria-live="polite">
      <div className="statusbar-head">
        {icon}
        <span className="statusbar-label">{title}</span>
        {typeof elapsed === 'number' && <span className="statusbar-time">{elapsed}s</span>}
      </div>
      {message && <p className="statusbar-message">{message}</p>}
      {track && <div className="statusbar-track"><span /></div>}
    </div>
  )
}

function dataUrlMime(dataUrl: string): string {
  const match = /^data:([^;,]+)(;base64)?,/i.exec(dataUrl)
  return match ? match[1].toLowerCase() : ''
}

function dataUrlText(dataUrl: string): string {
  const base64 = dataUrl.slice(dataUrl.indexOf(',') + 1)
  const binary = atob(base64)
  const bytes = Uint8Array.from(binary, char => char.charCodeAt(0))
  return new TextDecoder().decode(bytes)
}

function ZoomableImage({ src, name }: { src: string; name: string }) {
  const [zoom, setZoom] = useState(1)
  const [pan, setPan] = useState({ x: 0, y: 0 })
  const frame = useRef<HTMLDivElement>(null)
  const pointers = useRef(new Map<number, { x: number; y: number }>())
  const lastPinchDistance = useRef<number | null>(null)
  const panStart = useRef<{ x: number; y: number; panX: number; panY: number } | null>(null)

  const clampZoom = (value: number) => Math.min(5, Math.max(1, value))

  const zoomAround = (clientX: number, clientY: number, factor: number) => {
    const rect = frame.current?.getBoundingClientRect()
    if (!rect) return
    setZoom(current => {
      const next = clampZoom(current * factor)
      if (next === current) return current
      if (next === 1) {
        setPan({ x: 0, y: 0 })
        return 1
      }
      const originX = clientX - rect.left - rect.width / 2
      const originY = clientY - rect.top - rect.height / 2
      const ratio = next / current
      setPan(currentPan => ({
        x: originX * (1 - ratio) + ratio * currentPan.x,
        y: originY * (1 - ratio) + ratio * currentPan.y
      }))
      return next
    })
  }

  const zoomFromCenter = (factor: number) => {
    const rect = frame.current?.getBoundingClientRect()
    if (!rect) return
    zoomAround(rect.left + rect.width / 2, rect.top + rect.height / 2, factor)
  }

  const onPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    pointers.current.set(event.pointerId, { x: event.clientX, y: event.clientY })
    if (pointers.current.size === 1) {
      panStart.current = { x: event.clientX, y: event.clientY, panX: pan.x, panY: pan.y }
    }
    if (pointers.current.size === 2) {
      const [first, second] = Array.from(pointers.current.values())
      lastPinchDistance.current = Math.hypot(first.x - second.x, first.y - second.y)
      panStart.current = null
    }
    event.currentTarget.setPointerCapture?.(event.pointerId)
  }

  const onPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (!pointers.current.has(event.pointerId)) return
    pointers.current.set(event.pointerId, { x: event.clientX, y: event.clientY })
    if (pointers.current.size === 1 && panStart.current && zoom > 1) {
      setPan({
        x: panStart.current.panX + (event.clientX - panStart.current.x),
        y: panStart.current.panY + (event.clientY - panStart.current.y)
      })
      return
    }
    if (pointers.current.size === 2) {
      const [first, second] = Array.from(pointers.current.values())
      const distance = Math.hypot(first.x - second.x, first.y - second.y)
      const previous = lastPinchDistance.current ?? distance
      if (previous > 0 && distance > 0) {
        zoomAround((first.x + second.x) / 2, (first.y + second.y) / 2, distance / previous)
      }
      lastPinchDistance.current = distance
    }
  }

  const releasePointer = (event: ReactPointerEvent<HTMLDivElement>) => {
    pointers.current.delete(event.pointerId)
    if (pointers.current.size < 2) lastPinchDistance.current = null
    if (pointers.current.size === 1) {
      const [remaining] = Array.from(pointers.current.values())
      panStart.current = { x: remaining.x, y: remaining.y, panX: pan.x, panY: pan.y }
      return
    }
    if (pointers.current.size === 0) panStart.current = null
  }

  const onWheel = (event: ReactWheelEvent<HTMLDivElement>) => {
    event.preventDefault()
    const factor = event.deltaY < 0 ? 1.1 : 1 / 1.1
    zoomAround(event.clientX, event.clientY, factor)
  }

  const reset = () => {
    setZoom(1)
    setPan({ x: 0, y: 0 })
  }

  return (
    <div
      ref={frame}
      className={`media-zoom${zoom > 1 ? ' zoomed' : ''}`}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={releasePointer}
      onPointerCancel={releasePointer}
      onWheel={onWheel}
      onDoubleClick={reset}
    >
      <img
        src={src}
        alt={name}
        draggable={false}
        style={{ transform: `translate(${pan.x}px, ${pan.y}px) scale(${zoom})` }}
      />
      <div className="media-zoom-controls">
        <button type="button" onClick={() => zoomFromCenter(1.25)} title="Zoom in" aria-label="Zoom in">+</button>
        <button type="button" onClick={() => zoomFromCenter(0.8)} title="Zoom out" aria-label="Zoom out">−</button>
        <button type="button" onClick={reset} title="Reset zoom" aria-label="Reset zoom">⟲</button>
      </div>
    </div>
  )
}

function MediaAttachment({ path, name, image, src }: IncomingAttachment & { src?: string }) {
  const [dataUrl, setDataUrl] = useState(src || '')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState('')
  const [previewOpen, setPreviewOpen] = useState(false)
  const [saveNote, setSaveNote] = useState('')
  const [inView, setInView] = useState(Boolean(src))
  const holderRef = useRef<HTMLDivElement>(null)
  const loadingRef = useRef(false)

  const ensureLoaded = useCallback(async (): Promise<string> => {
    if (dataUrl) return dataUrl
    if (src) {
      setDataUrl(src)
      return src
    }
    if (loadingRef.current) return ''
    loadingRef.current = true
    setLoading(true)
    setError('')
    try {
      const data = await window.icyteru.mediaData(path)
      setDataUrl(data)
      return data
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not load that file.')
      return ''
    } finally {
      loadingRef.current = false
      setLoading(false)
    }
  }, [dataUrl, path, src])

  async function download(event: ReactMouseEvent<HTMLAnchorElement>) {
    event.preventDefault()
    const url = await ensureLoaded()
    if (!url) return
    if (!isAndroid && !isTauri) {
      const a = document.createElement('a')
      a.href = url
      a.download = name
      a.click()
      return
    }
    try {
      const saved = await window.icyteru.saveDownload(name, url)
      const message = saved ? 'Saved to Downloads' : 'Saved'
      if (await showSakugaToast(message)) return
      setSaveNote(message)
      setTimeout(() => setSaveNote(''), 2600)
    } catch (err) {
      setSaveNote(err instanceof Error ? err.message : 'Could not save that file.')
    }
  }

  async function openPreview() {
    const url = await ensureLoaded()
    if (url) setPreviewOpen(true)
  }

  useEffect(() => {
    if (src) {
      setDataUrl(src)
      setError('')
      return
    }
    // Only auto-fetch image thumbnails when they scroll near the viewport;
    // non-image files (PDF, video, zip, etc.) fetch on demand when clicked.
    if (!image) return
    const node = holderRef.current
    if (!node || typeof IntersectionObserver === 'undefined') {
      setInView(true)
      return
    }
    const observer = new IntersectionObserver(
      entries => {
        if (entries.some(e => e.isIntersecting)) {
          setInView(true)
          observer.disconnect()
        }
      },
      { rootMargin: '250px' }
    )
    observer.observe(node)
    return () => observer.disconnect()
  }, [image, src])

  useEffect(() => {
    if (!image || !inView || src || dataUrl) return
    let cancelled = false
    const load = async () => {
      try {
        const data = await window.icyteru.mediaData(path)
        if (!cancelled) setDataUrl(data)
      } catch (err) {
        if (!cancelled) setError(err instanceof Error ? err.message : 'Could not load that file.')
      }
    }
    void load()
    return () => { cancelled = true }
  }, [image, inView, path, src, dataUrl])

  useEffect(() => {
    if (!previewOpen) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setPreviewOpen(false)
    }
    const onBack = (event: Event) => {
      event.preventDefault()
      setPreviewOpen(false)
    }
    window.addEventListener('keydown', onKey)
    window.addEventListener('icyteru:back', onBack)
    return () => {
      window.removeEventListener('keydown', onKey)
      window.removeEventListener('icyteru:back', onBack)
    }
  }, [previewOpen])

  if (error) return <span className="incoming-file error">{error}</span>
  if (dataUrl) {
    const mime = dataUrlMime(dataUrl)
    const isImage = mime.startsWith('image/')
    const isText = mime.startsWith('text/') || mime === 'application/json' || mime === 'application/xml' || mime === 'application/javascript'
    const isPdf = mime === 'application/pdf'
    const isAudio = mime.startsWith('audio/')
    const isVideo = mime.startsWith('video/')
    return (
      <>
        <div className="incoming-media">
          <button type="button" className={`incoming-media-view ${image || isImage ? 'image' : 'file'}`} onClick={() => setPreviewOpen(true)} title={`View ${name}`} aria-label={`View ${name}`}>
            {image || isImage
              ? <img className="incoming-image" src={dataUrl} alt={name} />
              : <span className="incoming-file-name">{name}</span>}
          </button>
          <a className="incoming-media-download" href={dataUrl} download={name} onClick={event => void download(event)} title={saveNote || `Download ${name}`} aria-label={`Download ${name}`}>
            <span aria-hidden="true">{saveNote ? '✓' : '↓'}</span>
          </a>
          {saveNote && <span className="media-save-note">{saveNote}</span>}
        </div>
        {previewOpen && typeof document !== 'undefined' && createPortal(
          <div className="media-preview" role="dialog" aria-modal="true" aria-label={`${name} preview`}>
            <div className="media-preview-backdrop" onClick={() => setPreviewOpen(false)} />
            <div className="media-preview-card">
              <header className="media-preview-head">
                <span className="media-preview-name" title={name}>{name}</span>
                <div className="media-preview-actions">
                  <a className="media-preview-download" href={dataUrl} download={name} onClick={event => void download(event)} title={saveNote || `Download ${name}`} aria-label={`Download ${name}`}>
                    <span aria-hidden="true">{saveNote ? '✓' : '↓'}</span> Download
                  </a>
                  <button type="button" className="media-preview-close" onClick={() => setPreviewOpen(false)} title="Close preview" aria-label="Close preview">
                    <span aria-hidden="true">×</span>
                  </button>
                </div>
              </header>
              <div className="media-preview-body">
                {isImage && <ZoomableImage src={dataUrl} name={name} />}
                {isText && <pre className="media-preview-text">{dataUrlText(dataUrl)}</pre>}
                {isPdf && <iframe className="media-preview-frame" src={dataUrl} title={name} />}
                {isAudio && <audio className="media-preview-audio" controls preload="metadata" src={dataUrl} />}
                {isVideo && <video className="media-preview-video" controls playsInline preload="metadata" src={dataUrl} />}
                {!isImage && !isText && !isPdf && !isAudio && !isVideo && (
                  <div className="media-preview-fallback">
                    <p>{name}</p>
                    <p>Preview is not available for this file type.</p>
                  </div>
                )}
              </div>
            </div>
          </div>,
          document.body
        )}
      </>
    )
  }
  return (
    <div className="incoming-media" ref={holderRef}>
      <button
        type="button"
        className={`incoming-media-view ${image ? 'image' : 'file'}`}
        onClick={() => void openPreview()}
        title={loading ? `Loading ${name}…` : `View ${name}`}
        aria-label={`View ${name}`}
        disabled={loading}
      >
        <span className="incoming-file-name">{loading ? `Loading ${name}…` : name}</span>
      </button>
      <a
        className="incoming-media-download"
        href="#download"
        onClick={event => void download(event)}
        title={saveNote || `Download ${name}`}
        aria-label={`Download ${name}`}
      >
        <span aria-hidden="true">{saveNote ? '✓' : '↓'}</span>
      </a>
      {saveNote && <span className="media-save-note">{saveNote}</span>}
    </div>
  )
}

/** Resolve a theme variable to an opaque colour: glass themes ship translucent
 *  surfaces, and a popover painted with one is invisible over the transcript. */
function opaqueVar(name: string, fallback: string): string {
  const css = getComputedStyle(document.documentElement)
  const hex = (value: string) => {
    const text = value.trim()
    if (!text.startsWith('#')) return null
    const raw = text.slice(1)
    const full = raw.length === 3 ? raw.split('').map(char => char + char).join('') : raw
    if (full.length !== 6 && full.length !== 8) return null
    const n = parseInt(full.slice(0, 6), 16)
    return { r: (n >> 16) & 255, g: (n >> 8) & 255, b: n & 255, a: full.length === 8 ? parseInt(full.slice(6, 8), 16) / 255 : 1 }
  }
  const rgb = (value: string) => {
    const match = value.match(/rgba?\(([^)]+)\)/i)
    if (!match) return null
    const parts = match[1].split(/[,\s/]+/).filter(Boolean).map(Number)
    if (parts.length < 3) return null
    return { r: parts[0], g: parts[1], b: parts[2], a: parts.length > 3 ? parts[3] : 1 }
  }
  const parse = (value: string) => hex(value) ?? rgb(value)
  const base = parse(css.getPropertyValue('--bg')) ?? { r: 255, g: 255, b: 255, a: 1 }
  const top = parse(css.getPropertyValue(name))
  if (!top) return fallback
  const alpha = Math.max(0, Math.min(1, top.a))
  const mix = (front: number, back: number) => Math.round(front * alpha + back * (1 - alpha))
  return `rgb(${mix(top.r, base.r)}, ${mix(top.g, base.g)}, ${mix(top.b, base.b)})`
}

const REASONING_SESSIONS_KEY = 'icyteru-reasoning-sessions'

/** Per-session Show reasoning choice; the gateway's flag is per session too. */
function readReasoningSessions(): Record<string, boolean> {
  try {
    const parsed = JSON.parse(localStorage.getItem(REASONING_SESSIONS_KEY) || '{}') as unknown
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {}
    return Object.fromEntries(
      Object.entries(parsed as Record<string, unknown>)
        .filter(([, value]) => typeof value === 'boolean')
        .map(([key, value]) => [key, value as boolean])
    )
  } catch {
    return {}
  }
}

type SlashCommandDef = { cmd: string; desc: string; instant?: boolean }

const SLASH_COMMANDS: readonly SlashCommandDef[] = [
  { cmd: '/compress', desc: 'Summarize older turns to free context window', instant: true },
  { cmd: '/status', desc: 'Show gateway and session status' },
  { cmd: '/model', desc: 'Inspect or switch the active model' },
  { cmd: '/reasoning', desc: 'Inspect or change reasoning effort' },
  { cmd: '/goal', desc: 'Set, check or clear this chat goal' },
  { cmd: '/help', desc: 'Show available Hermes commands' },
]

export function ChatScreen({ snapshot, hidden = false, leftHidden = false, onToggleLeft }: {
  snapshot: Snapshot
  hidden?: boolean
  leftHidden?: boolean
  onToggleLeft?: () => void
}) {
  const [reasoningSessions, setReasoningSessions] = useState<Record<string, boolean>>(() => readReasoningSessions())
  const showReasoning = Boolean(snapshot.activeSessionId && reasoningSessions[snapshot.activeSessionId])
  const reasonFor = (sessionId: string) => Boolean(reasoningSessions[sessionId])
  function setReasoningFor(sessionId: string, enabled: boolean) {
    setReasoningSessions(current => {
      const next = { ...current, [sessionId]: enabled }
      localStorage.setItem(REASONING_SESSIONS_KEY, JSON.stringify(next))
      return next
    })
    if (sessionId === snapshot.activeSessionId) void window.icyteru.setReasoningVisible?.(enabled)
  }
  // Opening another session hands the gateway that session's own choice.
  useEffect(() => {
    if (!snapshot.activeSessionId) return
    void window.icyteru.setReasoningVisible?.(reasonFor(snapshot.activeSessionId))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [snapshot.activeSessionId])
  const phone = useContext(PhoneNav)
  const draftRef = useRef('')
  const [hasDraft, setHasDraft] = useState(false)
  const composerHeightRef = useRef(48)
  const composerLenRef = useRef(0)
  const composerGrowRaf = useRef<number | null>(null)
  const [panel, setPanel] = useState(() => {
    const shot = new URLSearchParams(location.search).get('shot') || ''
    if (['history', 'profile', 'dark-history'].includes(shot)) return true
    return !window.matchMedia('(max-width: 980px)').matches
  })
  const [pane, setPane] = useState<'history' | 'profile' | 'preview' | WorkspaceTab>(() => {
    const shot = new URLSearchParams(location.search).get('shot') || ''
    return shot === 'profile' ? 'profile' : shot === 'preview' ? 'preview' : 'history'
  })
  const lastPreviewOpenedAt = useRef<number>(0)
  useEffect(() => {
    const openedAt = snapshot.desktopPreview?.openedAt || 0
    if (openedAt && openedAt !== lastPreviewOpenedAt.current) {
      lastPreviewOpenedAt.current = openedAt
      setPanel(true)
      setPane('preview')
    }
  }, [snapshot.desktopPreview?.openedAt])
  const [query, setQuery] = useState('')
  const [sending, setSending] = useState(false)
  const [sendActions, setSendActions] = useState<{ text: string; files: OutgoingAttachment[] } | null>(null)
  const [notice, setNotice] = useState('')
  const [compress, setCompress] = useState<{ sessionId: string; status: 'running' | 'done' | 'error'; started: number; message: string } | null>(null)
  const [draftPreview, setDraftPreview] = useState<{ src: string; name: string } | null>(null)
  const activeCompress = compress && compress.sessionId === snapshot.activeSessionId ? compress : null
  const [compressElapsed, setCompressElapsed] = useState(0)
  const sakugaOn = useSakugaEnabled()
  const [responseStyle, setResponseStyleState] = useState<ResponseStyle>(getResponseStyle)
  const [linkPreviews, setLinkPreviewsState] = useState<boolean>(getLinkPreviews)
  const [memoryUpdates, setMemoryUpdatesState] = useState<boolean>(getMemoryUpdates)
  useEffect(() => {
    const syncStyle = () => setResponseStyleState(getResponseStyle())
    const syncLinks = () => setLinkPreviewsState(getLinkPreviews())
    const syncMem = () => setMemoryUpdatesState(getMemoryUpdates())
    window.addEventListener(RESPONSE_STYLE_EVENT, syncStyle)
    window.addEventListener(LINK_PREVIEWS_EVENT, syncLinks)
    window.addEventListener(MEMORY_UPDATES_EVENT, syncMem)
    return () => {
      window.removeEventListener(RESPONSE_STYLE_EVENT, syncStyle)
      window.removeEventListener(LINK_PREVIEWS_EVENT, syncLinks)
      window.removeEventListener(MEMORY_UPDATES_EVENT, syncMem)
    }
  }, [])

  const [steerPending, setSteerPending] = useState<{ toolCount: number; startedAt: number } | null>(null)
  const [steerNote, setSteerNote] = useState<{ text: string; age: number } | null>(null)
  const [queueOpen, setQueueOpen] = useState(false)
  const [queueEdit, setQueueEdit] = useState<{ id: string; text: string } | null>(null)
  const [atBottom, setAtBottom] = useState(true)
  const autoLoadCooldownRef = useRef(0)
  const hasMoreHistoryRef = useRef(false)
  const loadingEarlierRef = useRef(false)
  const hydratingHistoryRef = useRef(false)
  hasMoreHistoryRef.current = Boolean(snapshot.hasMoreHistory)
  loadingEarlierRef.current = Boolean(snapshot.loadingEarlierHistory)
  hydratingHistoryRef.current = Boolean(snapshot.hydratingHistory)
  const [files, setFiles] = useState<OutgoingAttachment[]>([])
  const [promptHistory, setPromptHistory] = useState<string[]>(() => loadPromptHistory())
  const historyIndexRef = useRef(-1)
  const historyStashRef = useRef('')
  const [sessionRefs, setSessionRefs] = useState<Array<{ id: string; title: string; profile: string }>>([])
  const [replyQuote, setReplyQuote] = useState<{ author: 'assistant' | 'user' | null; excerpt: string; fullText: string; messageId?: string; rowId?: number } | null>(null)
  const [composerDropActive, setComposerDropActive] = useState(false)
  useEffect(() => {
    setReplyQuote(null)
  }, [snapshot.activeSessionId, snapshot.activeProfile])
  useEffect(() => {
    const onDragState = (event: Event) => {
      const detail = (event as CustomEvent<{ overComposer?: boolean }>).detail
      setComposerDropActive(Boolean(detail?.overComposer))
    }
    const onSessionDrop = (event: Event) => {
      setComposerDropActive(false)
      const detail = (event as CustomEvent<{ id?: string; title?: string; profile?: string }>).detail
      if (!detail?.id) return
      const item = {
        id: detail.id,
        title: detail.title || detail.id,
        profile: detail.profile || snapshot.activeProfile || 'default'
      }
      setSessionRefs(prev => (prev.some(p => p.id === item.id) ? prev : [...prev, item]))
      composer.current?.focus()
    }
    const onReplyText = (event: Event) => {
      const detail = (event as CustomEvent<{ text?: string; author?: 'assistant' | 'user' | null; messageId?: string; rowId?: number }>).detail
      const text = detail?.text?.trim()
      if (!text) return
      const oneLine = text.replace(/\s+/g, ' ').trim()
      const excerpt = oneLine.length > 240 ? `${oneLine.slice(0, 239)}…` : oneLine
      setReplyQuote({
        author: detail?.author ?? null,
        excerpt,
        fullText: text,
        ...(detail?.messageId ? { messageId: detail.messageId } : {}),
        ...(typeof detail?.rowId === 'number' && detail.rowId > 0 ? { rowId: detail.rowId } : {})
      })
      try { window.getSelection()?.removeAllRanges() } catch { /* ignore */ }
      requestAnimationFrame(() => composer.current?.focus())
    }
    const onQuoteText = (event: Event) => {
      const text = (event as CustomEvent<{ text?: string }>).detail?.text?.trim()
      if (!text) return
      const quoted = text.split(/\r?\n/).map(line => `> ${line}`).join('\n')
      const current = draftRef.current
      const next = current.trim().length > 0
        ? `${current.replace(/\s+$/, '')}\n\n${quoted}\n\n`
        : `${quoted}\n\n`
      setDraftValue(next)
      try { window.getSelection()?.removeAllRanges() } catch { /* ignore */ }
      requestAnimationFrame(() => {
        const el = composer.current
        if (!el) return
        el.focus()
        el.setSelectionRange(next.length, next.length)
      })
    }
    window.addEventListener('icyteru:session-drag', onDragState)
    window.addEventListener('icyteru:session-drop-composer', onSessionDrop)
    window.addEventListener('icyteru:reply-text', onReplyText)
    window.addEventListener('icyteru:quote-text', onQuoteText)
    return () => {
      window.removeEventListener('icyteru:session-drag', onDragState)
      window.removeEventListener('icyteru:session-drop-composer', onSessionDrop)
      window.removeEventListener('icyteru:reply-text', onReplyText)
      window.removeEventListener('icyteru:quote-text', onQuoteText)
    }
  }, [snapshot.activeProfile])
  const scroller = useRef<HTMLDivElement>(null)
  const fileInput = useRef<HTMLInputElement>(null)
  const composer = useRef<HTMLTextAreaElement>(null)
  const sakugaComposerRef = useRef<HTMLElement & { value: string } | null>(null)
  const [sakugaComposer, setSakugaComposer] = useState(false)
  const [contextPct, setContextPct] = useState(0)
  const [slashQuery, setSlashQuery] = useState<string | null>(null)
  const [slashIndex, setSlashIndex] = useState(0)
  const [dismissedLongSession, setDismissedLongSession] = useState('')
  const [sessionInfo, setSessionInfo] = useState<{
    sessionId: string
    title: string
    loading: boolean
    data?: SessionInfo
    error?: string
  } | null>(null)
  const [sessionIdCopied, setSessionIdCopied] = useState(false)
  // The newest todo list of the LAST turn, kept after that turn's tool rows leave
  // the loaded transcript (long sessions, a 200-row REST fallback). Keyed by the
  // turn's first message id so an older list never reappears under a newer turn.
  const [retainedTodos, setRetainedTodos] = useState<Record<string, { key: string; todos: Array<{ id: string; label: string; status: 'done' | 'running' | 'pending' }> }>>({})
  useEffect(() => {
    const id = snapshot.activeSessionId
    if (!id) return
    const entry = retainedTodoOf(snapshot.transcript.messages)
    setRetainedTodos(current => {
      const previous = current[id]
      if (!entry) {
        if (!previous) return current
        const next = { ...current }
        delete next[id]
        return next
      }
      if (previous && previous.key === entry.key && previous.todos.length === entry.todos.length && previous.todos.every((item, index) => item.id === entry.todos[index].id && item.status === entry.todos[index].status)) return current
      return { ...current, [id]: entry }
    })
  }, [snapshot.activeSessionId, snapshot.transcript.messages])

  useEffect(() => {
    const id = snapshot.activeSessionId
    if (!id || !snapshot.transcript.messages.length) {
      setContextPct(0)
      return
    }
    if (snapshot.transcript.streaming) return
    let cancelled = false
    void window.icyteru.sessionInfo(id).then(info => {
      if (!cancelled) setContextPct(info.contextPercent ?? 0)
    }).catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [snapshot.activeSessionId, snapshot.transcript.messages.length, snapshot.transcript.streaming, compress?.status])

  useEffect(() => {
    if (!sessionInfo || hidden) return
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setSessionInfo(null)
    }
    const onBack = (event: Event) => {
      event.preventDefault()
      setSessionInfo(null)
    }
    window.addEventListener('keydown', onKey)
    window.addEventListener('icyteru:back', onBack)
    return () => {
      window.removeEventListener('keydown', onKey)
      window.removeEventListener('icyteru:back', onBack)
    }
  }, [hidden, sessionInfo])

  function openActiveSessionInfo() {
    const id = snapshot.activeSessionId
    if (!id) return
    const current = snapshot.sessions.find(s => s.id === id)
    const title = current?.title || 'Current session'
    setSessionInfo({ sessionId: id, title, loading: true })
    setSessionIdCopied(false)
    void window.icyteru.sessionInfo(id)
      .then(data => {
        setContextPct(data.contextPercent ?? 0)
        setSessionInfo(curr => curr?.sessionId === id ? { sessionId: id, title, loading: false, data } : curr)
      })
      .catch(error => setSessionInfo(curr => curr?.sessionId === id
        ? { sessionId: id, title, loading: false, error: error instanceof Error ? error.message : 'Could not read session info.' }
        : curr))
  }

  const slashMatches = useMemo(() => {
    if (slashQuery === null) return []
    const q = slashQuery.toLowerCase()
    return SLASH_COMMANDS.filter(item => item.cmd.slice(1).startsWith(q) || item.desc.toLowerCase().includes(q))
  }, [slashQuery])

  async function triggerCompress() {
    if (compress?.status === 'running' || streaming) return
    const targetSessionId = snapshot.activeSessionId
    setSessionInfo(null)
    setCompress({ sessionId: targetSessionId, status: 'running', started: Date.now(), message: 'Summarizing older turns…' })
    setCompressElapsed(0)
    try {
      const summary = await window.icyteru.compress()
      setCompress({ sessionId: targetSessionId, status: 'done', started: Date.now(), message: summary })
    } catch (error) {
      setCompress({
        sessionId: targetSessionId,
        status: 'error',
        started: Date.now(),
        message: error instanceof Error ? error.message : 'Could not compress this session.'
      })
    }
  }

  function selectSlashCommand(item: SlashCommandDef) {
    setSlashQuery(null)
    setSlashIndex(0)
    if (item.cmd === '/compress') {
      setDraftValue('')
      void triggerCompress()
      return
    }
    if (item.cmd === '/new') {
      setDraftValue('')
      void window.icyteru.newChat()
      return
    }
    setDraftValue(`${item.cmd} `)
    composer.current?.focus()
  }

  async function retryPrompt(promptText: string) {
    const clean = promptText.trim()
    if (!clean || streaming || sending || snapshot.phase !== 'ready') return
    setNotice('')
    setSending(true)
    try {
      await window.icyteru.sendMessage(clean, [])
    } catch (error) {
      setNotice(error instanceof Error ? error.message : 'Could not resend that message.')
    } finally {
      setSending(false)
    }
  }
  const queueWrap = useRef<HTMLDivElement>(null)
  const sendMenuRef = useRef<HTMLDivElement>(null)
  const atBottomRef = useRef(true)
  const scrollTimer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const active = snapshot.sessions.find(session => session.id === snapshot.activeSessionId)
  const profile = snapshot.profiles.find(item => item.gatewayId === snapshot.activeGatewayId && item.name === snapshot.activeProfile)
  // A delegated child can keep running after the parent has already finished
  // its turn. Keep that progress visible without locking the composer: only
  // the authoritative transcript state controls Stop/steer/queue behavior.
  const hasLiveSubagent = snapshot.subagents.some(item => !isTerminalSubagentStatus(item.status))
  const { turnRunning: streaming } = chatActivityState(snapshot.transcript.streaming, hasLiveSubagent)
  const desktopPreview = useMemo(() => previewTargetFrom(snapshot.transcript.messages), [snapshot.transcript.messages])
  const [dismissedPreview, setDismissedPreview] = useState('')
  const showDesktopPreview = Boolean(desktopPreview && dismissedPreview !== desktopPreview.id)
  const toolRunning = useMemo(
    () => snapshot.transcript.messages.some(message => message.tools.some(tool => tool.status === 'running')),
    [snapshot.transcript.messages]
  )
  const lastUserIndex = snapshot.transcript.messages.map(message => message.role).lastIndexOf('user')
  const hasAssistantText = snapshot.transcript.messages.some(
    (message, index) => index > lastUserIndex && message.role === 'assistant' && message.text.trim().length > 0
  )
  const runningTool = useMemo(
    () => snapshot.transcript.messages
      .flatMap(message => message.tools)
      .find(tool => tool.status === 'running') || null,
    [snapshot.transcript.messages]
  )
  const thinking = streaming && !toolRunning && !snapshot.tokensPerSecond && !hasAssistantText
  const showTokensPerSecond = Boolean(
    streaming && !thinking && !toolRunning && snapshot.tokensPerSecond && snapshot.tokensPerSecond > 0
  )
  const [thinkingStartedAt, setThinkingStartedAt] = useState<number | null>(null)
  useEffect(() => {
    if (thinking) setThinkingStartedAt(current => current ?? Date.now())
    else setThinkingStartedAt(null)
  }, [thinking])

  // The gateway's process registry is the truth; the tool-call scan is only the
  // fallback for a gateway that does not serve process.list.
  const [registryTasks, setRegistryTasks] = useState<Array<{
    id: string
    label: string
    status: 'done' | 'running' | 'pending' | 'failed'
    exitCode?: number | null
    rawStatus?: string
    detail?: string
    pid?: number
    startedAt?: number
  }> | null>(null)
  const hasRunningRegistryTask = Boolean(registryTasks?.some(task => task.status === 'running'))
  useEffect(() => {
    if (snapshot.phase !== 'ready' || hidden) return
    let cancelled = false
    const read = async () => {
      const rows = await window.icyteru.listProcesses?.().catch(() => null)
      if (cancelled) return
      setRegistryTasks(rows
        ? rows.map(row => ({
            id: `bg-${row.id}`,
            label: row.label,
            status: row.status,
            exitCode: row.exitCode,
            rawStatus: row.rawStatus,
            detail: row.detail,
            pid: row.pid,
            startedAt: row.startedAt
          }))
        : null)
    }
    void read()
    // Poll fast (3s) while streaming or while any background process is running,
    // and gently (8s) while idle so running background tasks stay visible even when
    // the agent is waiting between turns.
    const intervalMs = streaming || hasRunningRegistryTask ? 3000 : 8000
    const timer = window.setInterval(() => void read(), intervalMs)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [snapshot.phase, snapshot.activeProfile, snapshot.activeSessionId, hidden, streaming, hasRunningRegistryTask])
  // When the current turn began, so the registry's retained (finished) processes can be told
  // apart from the ones this turn actually spawned.
  const turnStartedAtRef = useRef<number | null>(null)
  useEffect(() => {
    if (!streaming) { turnStartedAtRef.current = null; return }
    if (turnStartedAtRef.current === null) turnStartedAtRef.current = Date.now()
  }, [streaming])

  const bgTasks = useMemo(() => {
    if (registryTasks) {
      // Always show currently running background processes even when the agent is idle
      // between turns; show finished ones only if the active turn spawned them.
      const turnStart = turnStartedAtRef.current
      const seen = new Set<string>()
      return registryTasks.filter(task => {
        if (seen.has(task.id)) return false
        if (task.status === 'running') { seen.add(task.id); return true }
        if (!streaming || turnStart === null || (task.startedAt ?? 0) < turnStart - 5000) return false
        seen.add(task.id)
        return true
      })
    }
    if (!streaming) return []
    const lastUser = snapshot.transcript.messages.map(m => m.role).lastIndexOf('user')
    const turnTools = snapshot.transcript.messages.slice(lastUser + 1).flatMap(m => m.tools)
    return extractBackgroundTasks(turnTools)
  }, [streaming, registryTasks, snapshot.transcript.messages])

  const hasLiveProgress = bgTasks.length > 0

  const [petSettings, setPetSettingsState] = useState<PetSettings>(() => getPetSettings())
  const [petTransient, setPetTransient] = useState<PetState | null>(null)
  const [spokenSettings, setSpokenSettings] = useState<SpokenProgressSettings>(() => getSpokenProgressSettings())
  useEffect(() => {
    const sync = () => setSpokenSettings(getSpokenProgressSettings())
    window.addEventListener(SPOKEN_PROGRESS_EVENT, sync)
    return () => window.removeEventListener(SPOKEN_PROGRESS_EVENT, sync)
  }, [])
  const spokenIdsRef = useRef<Set<string>>(new Set())
  const spokenTextSigsRef = useRef<Set<string>>(new Set())
  const spokenSessionRef = useRef<string>(snapshot.activeSessionId)
  const spokenWasHydratingRef = useRef<boolean>(Boolean(snapshot.hydratingHistory))
  const spokenWasStreamingRef = useRef<boolean>(false)
  const spokenTurnSawLiveRef = useRef<boolean>(false)
  const spokenDebounceRef = useRef<number | null>(null)

  // Speak live assistant progress preambles (mid-turn) and a concise summary of
  // the final reply when Spoken Progress is turned on — never historical turns,
  // never on session switch, and never replaying when DB re-sync renumbers message IDs.
  useEffect(() => {
    const messages = snapshot.transcript.messages
    const assistantWithText = messages.filter(m => m.role === 'assistant' && m.text.trim().length > 0)
    const sigOf = (m: { text: string }) => m.text.trim().slice(0, 180)
    const markSeen = (list: typeof assistantWithText) => {
      for (const m of list) {
        spokenIdsRef.current.add(m.id)
        spokenTextSigsRef.current.add(sigOf(m))
      }
    }
    const alreadySpoken = (m: { id: string; text: string }) =>
      spokenIdsRef.current.has(m.id) || spokenTextSigsRef.current.has(sigOf(m))

    if (spokenSessionRef.current !== snapshot.activeSessionId) {
      spokenSessionRef.current = snapshot.activeSessionId
      spokenIdsRef.current = new Set()
      spokenTextSigsRef.current = new Set()
      markSeen(assistantWithText)
      spokenWasHydratingRef.current = Boolean(snapshot.hydratingHistory)
      spokenWasStreamingRef.current = streaming
      spokenTurnSawLiveRef.current = false
      if (spokenDebounceRef.current != null) {
        window.clearTimeout(spokenDebounceRef.current)
        spokenDebounceRef.current = null
      }
      spokenProgress.stop()
      return
    }
    if (snapshot.hydratingHistory) {
      spokenWasHydratingRef.current = true
      spokenTurnSawLiveRef.current = false
      markSeen(assistantWithText)
      return
    }
    if (spokenWasHydratingRef.current) {
      spokenWasHydratingRef.current = false
      spokenTurnSawLiveRef.current = false
      markSeen(assistantWithText)
      return
    }
    if (!spokenSettings.enabled) {
      markSeen(assistantWithText)
      spokenWasStreamingRef.current = streaming
      spokenTurnSawLiveRef.current = false
      return
    }

    // Only consider assistant messages belonging to the CURRENT turn (strictly after the last user message).
    const lastUserIdx = messages.map(m => m.role).lastIndexOf('user')
    const turnAssistants = lastUserIdx >= 0
      ? messages.slice(lastUserIdx + 1).filter(m => m.role === 'assistant' && m.text.trim().length > 0)
      : []

    // While not streaming and not transitioning out of streaming, mark any newly loaded
    // history rows as seen so a later stream flicker can never speak an old session's tail.
    if (!streaming && !spokenWasStreamingRef.current) {
      markSeen(assistantWithText)
      spokenTurnSawLiveRef.current = false
      return
    }

    // 1. Mid-turn preamble progress lines (assistant text that preceded a tool call or settled while streaming)
    if (streaming) {
      if (turnAssistants.some(m => !alreadySpoken(m))) {
        spokenTurnSawLiveRef.current = true
      }
      const readyPreambles = turnAssistants.filter((m, idx) =>
        !alreadySpoken(m)
        && (m.tools.length > 0 || !m.pending || idx < turnAssistants.length - 1)
      )
      if (readyPreambles.length > 0) {
        if (spokenDebounceRef.current != null) window.clearTimeout(spokenDebounceRef.current)
        spokenDebounceRef.current = window.setTimeout(() => {
          spokenDebounceRef.current = null
          for (const m of readyPreambles) {
            if (alreadySpoken(m)) continue
            spokenIdsRef.current.add(m.id)
            spokenTextSigsRef.current.add(sigOf(m))
            spokenProgress.enqueue(m.text, 260)
          }
        }, 450)
      }
    }

    // 2. Final reply summary once the turn finishes streaming (strictly for the turn that just ran)
    if (spokenWasStreamingRef.current && !streaming) {
      if (spokenDebounceRef.current != null) {
        window.clearTimeout(spokenDebounceRef.current)
        spokenDebounceRef.current = null
      }
      const fresh = turnAssistants.filter(m => !alreadySpoken(m))
      markSeen(assistantWithText)
      if (spokenTurnSawLiveRef.current || fresh.length > 0) {
        const last = fresh[fresh.length - 1]
        if (last) spokenProgress.enqueue(last.text, 220)
      }
      spokenTurnSawLiveRef.current = false
    }

    spokenWasStreamingRef.current = streaming
  }, [snapshot.activeSessionId, snapshot.hydratingHistory, snapshot.transcript.messages, streaming, spokenSettings.enabled])

  useEffect(() => () => {
    if (spokenDebounceRef.current != null) window.clearTimeout(spokenDebounceRef.current)
    spokenProgress.stop()
  }, [])
  const [subagentInspectorId, setSubagentInspectorId] = useState<string | null>(null)
  const sessionSubagents = useMemo(
    () => mergeStoredSubagents(
      extractSessionSubagents(snapshot.transcript.messages, snapshot.subagents),
      snapshot.storedSubagents ?? []
    ),
    [snapshot.transcript.messages, snapshot.subagents, snapshot.storedSubagents]
  )
  const runningSubagentCount = useMemo(
    () => sessionSubagents.filter(s => s.running).length,
    [sessionSubagents]
  )
  useEffect(() => {
    setSubagentInspectorId(null)
  }, [snapshot.activeSessionId])
  const [appHidden, setAppHidden] = useState(() =>
    typeof document !== 'undefined' && (document.hidden || document.documentElement.classList.contains('app-hidden'))
  )
  const prevStreamingRef = useRef(false)
  const prevSessionRef = useRef(snapshot.activeSessionId)

  useEffect(() => subscribePetSettings(setPetSettingsState), [])
  useEffect(() => {
    const onAppHidden = (event: Event) => {
      const hidden = Boolean((event as CustomEvent<boolean>).detail)
      setAppHidden(hidden)
    }
    const onVis = () => setAppHidden(document.hidden || document.documentElement.classList.contains('app-hidden'))
    window.addEventListener('icyteru:app-hidden', onAppHidden)
    document.addEventListener('visibilitychange', onVis)
    return () => {
      window.removeEventListener('icyteru:app-hidden', onAppHidden)
      document.removeEventListener('visibilitychange', onVis)
    }
  }, [])

  useEffect(() => {
    const wasStreaming = prevStreamingRef.current
    const prevSession = prevSessionRef.current
    prevStreamingRef.current = streaming
    prevSessionRef.current = snapshot.activeSessionId
    if (prevSession !== snapshot.activeSessionId) {
      setPetTransient(null)
      return
    }
    if (!wasStreaming || streaming) return
    const lastMsg = snapshot.transcript.messages[snapshot.transcript.messages.length - 1]
    const lastTodos = lastMsg ? extractTodoItems(lastMsg.tools) : []
    const allTodosDone = lastTodos.length > 0 && lastTodos.every(t => t.status === 'done')
    const nextState: PetState = lastMsg?.error ? 'failed' : allTodosDone ? 'jump' : 'wave'
    setPetTransient(nextState)
    const ms = nextState === 'failed' ? 4000 : nextState === 'jump' ? 3500 : 3000
    const timer = window.setTimeout(() => setPetTransient(null), ms)
    return () => window.clearTimeout(timer)
  }, [streaming, snapshot.activeSessionId, snapshot.transcript.messages])

  const petState: PetState = streaming
    ? (toolRunning ? 'run' : 'review')
    : (petTransient ?? 'idle')

  const phaseStartedAt = toolRunning ? (runningTool?.startedAt ?? null) : thinkingStartedAt
  const writingTool = Boolean(runningTool && ['write_file', 'patch'].includes(runningTool.name))
  const phaseIcon: PhaseKind = toolRunning ? (writingTool ? 'writing' : 'working') : 'thinking'
  // The chat line names the phase only: the sidebar row already says which tool
  // is running ("Using terminal…"), and doubling it read as "Using Ran command".
  const phaseLabel = toolRunning
    ? (writingTool ? 'Writing file' : 'Working')
    : (snapshot.transcript.thinkingStatus || 'Thinking')
  const toolCount = useMemo(
    () => snapshot.transcript.messages.reduce((count, message) => count + message.tools.length, 0),
    [snapshot.transcript.messages]
  )
  // beginSteer runs after an await, so the render-time toolCount it closed over
  // may already be stale; read the latest one through a ref.
  const toolCountRef = useRef(toolCount)
  toolCountRef.current = toolCount

  useEffect(() => {
    const shot = new URLSearchParams(location.search).get('shot') || ''
    if (shot !== 'profile') setPane('history')
    setQuery('')
  }, [snapshot.activeProfile, snapshot.activeGatewayId])

  // A new session starts at the newest message.
  useEffect(() => {
    atBottomRef.current = true
    setAtBottom(true)
    autoLoadCooldownRef.current = 0
  }, [snapshot.activeSessionId])

  const subagentInspectorOpen = subagentInspectorId !== null

  // Follow streaming replies only while the user is already at the bottom.
  // Scrolling up must never yank the transcript back down.
  useEffect(() => {
    const node = scroller.current
    if (!node || !atBottomRef.current) return
    node.scrollTop = node.scrollHeight
  }, [snapshot.transcript, snapshot.question, subagentInspectorOpen])

  // A wide table or code block keeps its sideways bar hidden until it is actually scrolled:
// scroll does not bubble, so listen in the capture phase and clean the class up shortly
// after the last movement.
useEffect(() => {
    const timers = new WeakMap<HTMLElement, ReturnType<typeof setTimeout>>()
    const onScroll = (event: Event) => {
      const node = event.target as HTMLElement | null
      if (!node || typeof node.matches !== 'function') return
      if (!node.matches('.md-table-wrap, .md pre, .tool-body pre')) return
      node.classList.add('scrolling')
      const pending = timers.get(node)
      if (pending) clearTimeout(pending)
      timers.set(node, setTimeout(() => node.classList.remove('scrolling'), 700))
    }
    document.addEventListener('scroll', onScroll, { capture: true, passive: true })
    return () => document.removeEventListener('scroll', onScroll, { capture: true })
  }, [])

useEffect(() => {
    const node = scroller.current
    if (!node) return
    const syncAtBottom = () => {
      const near = node.scrollHeight - node.scrollTop - node.clientHeight < 80
      if (near !== atBottomRef.current) {
        atBottomRef.current = near
        setAtBottom(near)
      }
    }
    const onScroll = () => {
      node.classList.add('scrolling')
      if (scrollTimer.current) clearTimeout(scrollTimer.current)
      scrollTimer.current = setTimeout(() => node.classList.remove('scrolling'), 700)
      syncAtBottom()
      // Auto-load older messages when scrolling near the top (Hermes Webapp parity).
      // The top pill remains visible as a manual fallback if auto-load fails.
      if (
        node.scrollTop < 120
        && hasMoreHistoryRef.current
        && !loadingEarlierRef.current
        && !hydratingHistoryRef.current
        && Date.now() >= autoLoadCooldownRef.current
        && typeof window.icyteru.loadEarlierHistory === 'function'
      ) {
        const prevHeight = node.scrollHeight
        const prevTop = node.scrollTop
        autoLoadCooldownRef.current = Date.now() + 1500
        void window.icyteru.loadEarlierHistory()
          .then(ok => {
            if (!ok) {
              autoLoadCooldownRef.current = Date.now() + 8000
              return
            }
            requestAnimationFrame(() => {
              const delta = node.scrollHeight - prevHeight
              if (delta > 0) node.scrollTop = prevTop + delta
            })
          })
          .catch(() => {
            autoLoadCooldownRef.current = Date.now() + 8000
          })
      }
    }
    syncAtBottom()
    node.addEventListener('scroll', onScroll, { passive: true })
    const viewport = window.visualViewport
    const onViewportResize = () => {
      if (!atBottomRef.current) return
      requestAnimationFrame(() => {
        if (atBottomRef.current) node.scrollTop = node.scrollHeight
      })
    }
    viewport?.addEventListener('resize', onViewportResize)
    // Keep the latest reply pinned when the transcript container itself resizes
    // (opening/closing the right panel, desktop window resize, sidebar collapse).
    const ro = typeof ResizeObserver !== 'undefined'
      ? new ResizeObserver(() => {
          if (!atBottomRef.current) return
          requestAnimationFrame(() => {
            if (atBottomRef.current) node.scrollTop = node.scrollHeight
          })
        })
      : null
    ro?.observe(node)
    return () => {
      node.removeEventListener('scroll', onScroll)
      viewport?.removeEventListener('resize', onViewportResize)
      ro?.disconnect()
      if (scrollTimer.current) clearTimeout(scrollTimer.current)
    }
  }, [subagentInspectorOpen, snapshot.activeSessionId])

  function jumpToLatest() {
    const node = scroller.current
    if (!node) return
    atBottomRef.current = true
    setAtBottom(true)
    node.scrollTo({ top: node.scrollHeight, behavior: 'smooth' })
  }

  function measureComposer(forceShrink = false): void {
    const node = composer.current
    if (!node) return
    const len = node.value.length
    if (len === 0) {
      composerLenRef.current = 0
      if (composerHeightRef.current !== 48) {
        composerHeightRef.current = 48
        node.style.height = '48px'
      }
      if (node.style.overflowY !== 'hidden') node.style.overflowY = 'hidden'
      return
    }
    const shrinking = forceShrink || len < composerLenRef.current
    composerLenRef.current = len
    if (shrinking && composerHeightRef.current > 48) {
      node.style.height = 'auto'
    }
    const measured = node.scrollHeight
    const next = Math.max(Math.min(measured, 280), 48)
    if (next !== composerHeightRef.current || shrinking) {
      composerHeightRef.current = next
      node.style.height = `${next}px`
    }
    const overflow = measured > 280 ? 'auto' : 'hidden'
    if (node.style.overflowY !== overflow) node.style.overflowY = overflow
  }

  function scheduleComposerGrow(forceShrink = false): void {
    if (composerGrowRaf.current != null) cancelAnimationFrame(composerGrowRaf.current)
    composerGrowRaf.current = requestAnimationFrame(() => {
      composerGrowRaf.current = null
      measureComposer(forceShrink)
    })
  }

  useEffect(() => () => {
    if (composerGrowRaf.current != null) cancelAnimationFrame(composerGrowRaf.current)
  }, [])

  function syncSlashFromDraft(next: string): void {
    const match = next.match(/^\/([a-z0-9_-]*)$/i)
    if (match) {
      setSlashQuery(match[1])
      setSlashIndex(0)
    } else {
      setSlashQuery(null)
    }
  }

  function syncDraftFromDom(next: string): void {
    draftRef.current = next
    const nonEmpty = next.trim().length > 0
    setHasDraft(current => (current === nonEmpty ? current : nonEmpty))
    syncSlashFromDraft(next)
    if (!sakugaComposer) scheduleComposerGrow()
  }

  function setDraftValue(next: string): void {
    draftRef.current = next
    const nonEmpty = next.trim().length > 0
    setHasDraft(current => (current === nonEmpty ? current : nonEmpty))
    syncSlashFromDraft(next)
    if (composer.current && composer.current.value !== next) {
      composer.current.value = next
      measureComposer(true)
    }
    if (sakugaComposerRef.current && sakugaComposerRef.current.value !== next) {
      sakugaComposerRef.current.value = next
    }
  }

  // Mirror the draft when switching between the native textarea and sakuga-textarea.
  useEffect(() => {
    const current = draftRef.current
    if (sakugaComposer) {
      const node = sakugaComposerRef.current
      if (node && node.value !== current) node.value = current
    } else if (composer.current) {
      if (composer.current.value !== current) composer.current.value = current
      measureComposer(true)
    }
  }, [sakugaComposer])

  // The custom element lives in the vendor bundle: mount it once it is defined.
  useEffect(() => {
    if (!sakugaOn) {
      setSakugaComposer(false)
      return
    }
    let cancelled = false
    void ensureSakugaElement('sakuga-textarea').then(ready => {
      if (!cancelled) setSakugaComposer(ready)
    })
    return () => {
      cancelled = true
    }
  }, [sakugaOn])

  function composerKeyDown(event: ReactKeyboardEvent<HTMLElement>): void {
    if (slashMatches.length > 0) {
      if (event.key === 'ArrowDown') {
        event.preventDefault()
        setSlashIndex(i => (i + 1) % slashMatches.length)
        return
      }
      if (event.key === 'ArrowUp') {
        event.preventDefault()
        setSlashIndex(i => (i - 1 + slashMatches.length) % slashMatches.length)
        return
      }
      if (event.key === 'Escape') {
        event.preventDefault()
        setSlashQuery(null)
        return
      }
      if (event.key === 'Tab' || (event.key === 'Enter' && !event.shiftKey)) {
        event.preventDefault()
        selectSlashCommand(slashMatches[slashIndex] ?? slashMatches[0])
        return
      }
    }
    // Cycle sent prompt history with Shift+ArrowUp / Shift+ArrowDown so plain
    // ArrowUp/ArrowDown remain free for cursor navigation inside the composer.
    if (event.shiftKey && !event.ctrlKey && !event.metaKey && !event.altKey && promptHistory.length > 0) {
      const valueNow = draftRef.current
      if (event.key === 'ArrowUp') {
        if (historyIndexRef.current === -1) historyStashRef.current = valueNow
        const nextIdx = Math.min(historyIndexRef.current + 1, promptHistory.length - 1)
        if (nextIdx !== historyIndexRef.current) {
          event.preventDefault()
          historyIndexRef.current = nextIdx
          setDraftValue(promptHistory[nextIdx])
          return
        }
      } else if (event.key === 'ArrowDown' && historyIndexRef.current >= 0) {
        event.preventDefault()
        const nextIdx = historyIndexRef.current - 1
        historyIndexRef.current = nextIdx
        setDraftValue(nextIdx < 0 ? historyStashRef.current : promptHistory[nextIdx])
        return
      }
    }
    if (event.key !== 'Enter' || event.shiftKey || isAndroid) return
    event.preventDefault()
    if (streaming && draftRef.current.trim()) {
      const text = draftRef.current.trim()
      if (event.ctrlKey || event.metaKey) {
        setDraftValue('')
        setSending(true)
        setNotice('')
        void window.icyteru.steer(text)
          .then(note => {
            if (/^Steered|^Steer sent/.test(note)) beginSteer(note)
            else if (note !== 'not_running') setNotice(note)
          })
          .catch(error => {
            if (!draftRef.current) setDraftValue(text)
            setNotice(errorText(error, 'Steer failed.'))
          })
          .finally(() => setSending(false))
        return
      }
      const pendingFiles = files
      setDraftValue('')
      setFiles([])
      void window.icyteru.queue(text, pendingFiles).catch(error => {
        if (!draftRef.current) setDraftValue(text)
        setNotice(error instanceof Error ? error.message : 'Could not queue the message.')
      })
      return
    }
    // Enter submits without a click, so the send button's burst has to be played here.
    const form = event.currentTarget.closest('form')
    playSendEffect(form?.querySelector('button[type="submit"]') ?? null)
    void send()
  }


  function queueAction(run: () => Promise<void> | undefined): void {
    setNotice('')
    void (async () => {
      try {
        await run()
      } catch (error) {
        setNotice(error instanceof Error ? error.message : 'That queue change did not go through.')
      }
    })()
  }

  function saveQueueEdit(): void {
    const draft = queueEdit
    if (!draft) return
    queueAction(async () => {
      await window.icyteru.editQueued?.(draft.id, draft.text)
      setQueueEdit(null)
    })
  }

  function composerPaste(event: ReactClipboardEvent<HTMLElement>): void {
    const items = event.clipboardData?.items
    if (!items) return
    const pasted: File[] = []
    for (const item of Array.from(items)) {
      if (item.kind !== 'file') continue
      const file = item.getAsFile()
      if (file) pasted.push(file)
    }
    if (pasted.length) {
      event.preventDefault()
      void addFiles(pasted)
    }
  }

  async function addFiles(list: FileList | File[] | null): Promise<void> {
    if (!list || !list.length) return
    setNotice('')
    const accepted: OutgoingAttachment[] = []
    for (const file of Array.from(list)) {
      const image = file.type.startsWith('image/')
      const limit = image ? 20 * 1024 * 1024 : 50 * 1024 * 1024
      if (file.size > limit) {
        setNotice(`${file.name} is larger than ${image ? 20 : 50} MB.`)
        continue
      }
      try {
        let base64 = await readBase64(file)
        let mime = file.type || 'application/octet-stream'
        let name = file.name
        if (image) {
          const result = await compressImageDataUrl(base64, mime, name, file.size)
          base64 = result.dataUrl
          mime = result.mime
          name = result.name
        }
        accepted.push({ name, mime, base64 })
      } catch {
        setNotice(`Could not read ${file.name}.`)
      }
    }
    if (accepted.length) setFiles(current => [...current, ...accepted])
  }

  useEffect(() => {
    if (typeof window === 'undefined' || !window.icyteru.takePendingFiles) return
    let active = true
    const drain = () => {
      void window.icyteru.takePendingFiles?.()
        .then(async items => {
          if (!active || !items?.length) return
          const accepted: OutgoingAttachment[] = []
          const errs: string[] = []
          for (const item of items) {
            if (item.base64) {
              let mime = item.mime || 'application/octet-stream'
              let name = item.name
              let base64 = item.base64
              if (mime.startsWith('image/')) {
                const dataUrl = base64.startsWith('data:') ? base64 : `data:${mime};base64,${base64}`
                const res = await compressImageDataUrl(dataUrl, mime, name)
                if (res.compressed) {
                  base64 = res.dataUrl
                  mime = res.mime
                  name = res.name
                }
              }
              accepted.push({ name, mime, base64 })
            } else if (item.error) {
              errs.push(`${item.name}: ${item.error}`)
            }
          }
          if (!active) return
          if (accepted.length) {
            setFiles(current => [...current, ...accepted])
            window.setTimeout(() => composer.current?.focus(), 60)
          }
          if (errs.length) setNotice(errs[0])
        })
        .catch(() => undefined)
    }
    drain()
    window.addEventListener('icyteru:send-files', drain)
    return () => {
      active = false
      window.removeEventListener('icyteru:send-files', drain)
    }
  }, [])

  async function submit(text: string, sendingFiles: OutgoingAttachment[], force = false): Promise<void> {
    if ((!text && sendingFiles.length === 0 && sessionRefs.length === 0) || (sending && !force)) return
    const refsToSend = sessionRefs
    const quoteToSend = replyQuote
    const refPrefix = refsToSend.length
      ? refsToSend.map(r => `@session:${r.profile}/${r.id}`).join(' ')
      : ''
    const replyToWire = quoteToSend
      ? {
          author: quoteToSend.author === 'user' ? 'user' as const : 'assistant' as const,
          excerpt: quoteToSend.excerpt,
          ...(quoteToSend.messageId ? { message_id: quoteToSend.messageId } : {}),
          ...(quoteToSend.rowId && quoteToSend.rowId > 0 ? { row_id: quoteToSend.rowId } : {}),
          ...(!quoteToSend.messageId && !(quoteToSend.rowId && quoteToSend.rowId > 0) ? { message_id: 'quote' } : {})
        }
      : undefined
    const outboundText = [refPrefix, text].filter(Boolean).join('\n\n')
    if (text.trim()) {
      setPromptHistory(recordPromptHistory(text))
    }
    historyIndexRef.current = -1
    historyStashRef.current = ''
    setDraftValue('')
    setFiles([])
    setSessionRefs([])
    setReplyQuote(null)
    setSending(true)
    setNotice('')
    atBottomRef.current = true
    setAtBottom(true)
    try {
      await window.icyteru.sendMessage(outboundText, sendingFiles, replyToWire)
    } catch (error) {
      // A failed send must not eat what the user typed: put the draft and the
      // attachments back so they can retry (the clarify answer path does this too).
      setDraftValue(text)
      if (quoteToSend) setReplyQuote(quoteToSend)
      if (refsToSend.length) setSessionRefs(current => [...refsToSend, ...current.filter(c => !refsToSend.some(r => r.id === c.id))])
      if (sendingFiles.length) setFiles(current => [...sendingFiles, ...current])
      setNotice(error instanceof Error ? error.message : 'Message was not sent.')
    } finally {
      setSending(false)
    }
  }

  useEffect(() => {
    if (!streaming) setSendActions(null)
  }, [streaming])

  useEffect(() => {
    if (!notice) return
    const timer = setTimeout(() => setNotice(''), 8000)
    return () => clearTimeout(timer)
  }, [notice])

  // A steer is read at the agent's next tool call, not on a timer. Keep the
  // notice until a new tool row appears or the turn ends, but never less than
  // three seconds: a row can land a frame after the steer resolves, which used
  // to clear the card before it was ever painted.
  useEffect(() => {
    if (!steerPending) return
    if (!(toolCount > steerPending.toolCount || !streaming)) return
    const wait = Math.max(0, 3000 - (Date.now() - steerPending.startedAt))
    const timer = setTimeout(() => {
      setSteerPending(null)
      setSteerNote(null)
    }, wait)
    return () => clearTimeout(timer)
  }, [toolCount, streaming, steerPending])

  useEffect(() => {
    if (!steerNote) return
    const started = Date.now()
    const timer = setInterval(() => {
      const age = Math.floor((Date.now() - started) / 1000)
      if (age >= 60) setSteerNote(null)
      else setSteerNote(current => current ? { ...current, age } : null)
    }, 500)
    return () => clearInterval(timer)
  }, [steerNote?.text])

  useEffect(() => {
    if (!queueOpen) return
    const close = (event: MouseEvent) => {
      if (!queueWrap.current?.contains(event.target as Node)) setQueueOpen(false)
    }
    document.addEventListener('pointerdown', close)
    return () => document.removeEventListener('pointerdown', close)
  }, [queueOpen])

  useEffect(() => {
    if (!sendActions) return
    const close = (event: PointerEvent) => {
      if (!sendMenuRef.current?.contains(event.target as Node)) setSendActions(null)
    }
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setSendActions(null)
    }
    document.addEventListener('pointerdown', close)
    document.addEventListener('keydown', escape)
    return () => {
      document.removeEventListener('pointerdown', close)
      document.removeEventListener('keydown', escape)
    }
  }, [sendActions])

  useEffect(() => {
    if (hidden) return
    const onBack = (event: Event) => {
      if (queueOpen) {
        event.preventDefault()
        setQueueOpen(false)
        return
      }
      if (sendActions) {
        event.preventDefault()
        setSendActions(null)
      }
    }
    window.addEventListener('icyteru:back', onBack)
    return () => window.removeEventListener('icyteru:back', onBack)
  }, [hidden, queueOpen, sendActions])

  // Compression is one long gateway call, so keep a local status bar alive:
  // the backend does not stream a percentage, but elapsed time and phase are real.
  useEffect(() => {
    if (!compress || compress.status !== 'running') return
    const tick = () => setCompressElapsed(Math.floor((Date.now() - compress.started) / 1000))
    tick()
    const timer = setInterval(tick, 500)
    return () => clearInterval(timer)
  }, [compress])

  useEffect(() => {
    if (!compress || compress.status === 'running') return
    const timer = setTimeout(() => setCompress(null), compress.status === 'error' ? 8000 : 6000)
    return () => clearTimeout(timer)
  }, [compress])

  async function enqueue(text: string, attachments: OutgoingAttachment[]): Promise<void> {
    const submittedDraft = draftRef.current
    setSending(true)
    setNotice('')
    try {
      await window.icyteru.queue(text, attachments)
      if (draftRef.current === submittedDraft) setDraftValue('')
      setFiles(current => current.filter(file => !attachments.includes(file)))
    } catch (error) {
      setNotice(error instanceof Error ? error.message : 'Could not queue the message.')
    } finally {
      setSending(false)
    }
  }

  function beginSteer(text: string): void {
    setNotice('')
    setSteerNote({ text, age: 0 })
    setSteerPending({ toolCount: toolCountRef.current, startedAt: Date.now() })
  }

  async function send() {
    const text = draftRef.current.trim()
    if ((!text && files.length === 0) || sending) return

    // A free-text reply while a clarify card is open is the answer to that card,
    // not a new chat turn.
    if (text && files.length === 0 && snapshot.question?.questions.length === 1) {
      const item = snapshot.question.questions[0]
      setDraftValue('')
      setSending(true)
      setNotice('')
      try {
        await window.icyteru.answer(snapshot.question.id, { answers: { [item.id]: text }, outcome: 'submitted' })
      } catch (error) {
        setNotice(error instanceof Error ? error.message : 'Message was not sent.')
        setDraftValue(text)
      } finally {
        setSending(false)
      }
      return
    }

    if (text.startsWith('/')) {
      const match = text.match(/^\/([^\s]+)(?:\s+([\s\S]*))?$/)
      const name = (match?.[1] || '').toLowerCase()
      const arg = (match?.[2] || '').trim()

      if (name === 'queue') {
        if (!arg && !files.length) {
          setNotice('Usage: /queue <message>')
          return
        }
        await enqueue(arg, files)
        return
      }
      if (files.length) {
        setNotice('Slash commands do not take attachments.')
        return
      }

      if (name === 'steer') {
        if (!arg) {
          setNotice('Usage: /steer <message>')
          return
        }
        setDraftValue('')
        if (!streaming) {
          await submit(arg, [])
          return
        }
        setSending(true)
        setNotice('')
        try {
          const note = await window.icyteru.steer(arg)
          if (note === 'not_running') {
            await submit(arg, [], true)
            return
          }
          if (/^Steered|^Steer sent/.test(note)) beginSteer(note)
          else setNotice(note)
        } catch (error) {
          // Never eat what the user typed: put it back in the composer.
          if (!draftRef.current) setDraftValue(arg)
          setNotice(errorText(error, 'Steer failed.'))
        } finally {
          setSending(false)
        }
        return
      }

      if (name === 'compress' || name === 'compact') {
        const targetSessionId = snapshot.activeSessionId
        setDraftValue('')
        setSending(true)
        setNotice('')
        setCompress({ sessionId: targetSessionId, status: 'running', started: Date.now(), message: '' })
        setCompressElapsed(0)
        try {
          const summary = await window.icyteru.compress()
          setCompress({ sessionId: targetSessionId, status: 'done', started: Date.now(), message: summary })
        } catch (error) {
          setCompress({
            sessionId: targetSessionId,
            status: 'error',
            started: Date.now(),
            message: error instanceof Error ? error.message : 'Compression failed.'
          })
        } finally {
          setSending(false)
        }
        return
      }

      setDraftValue('')
      setSending(true)
      setNotice('')
      try {
        setNotice(await window.icyteru.slash(text))
      } catch (error) {
        setNotice(error instanceof Error ? error.message : `/${name} failed.`)
      } finally {
        setSending(false)
      }
      return
    }

    if (streaming) {
      setSendActions({ text, files: [...files] })
      return
    }
    await submit(text, files)
  }

  async function chooseSendAction(action: 'stop' | 'interrupt-send' | 'steer' | 'redirect' | 'queue'): Promise<void> {
    const pending = sendActions
    if (!pending) return
    if (action === 'stop') {
      setSendActions(null)
      await window.icyteru.interrupt()
      setNotice('Stopped the current task. Your message is still in the composer.')
      return
    }
    if (action === 'interrupt-send') {
      setSendActions(null)
      setDraftValue('')
      setFiles([])
      try {
        if (window.icyteru.interruptAndSend) {
          await window.icyteru.interruptAndSend(pending.text, pending.files)
        } else {
          await window.icyteru.interrupt()
          await submit(pending.text, pending.files)
        }
        setNotice('Interrupted current task and sent your message.')
      } catch (error) {
        setDraftValue(pending.text)
        setFiles(pending.files)
        setNotice(error instanceof Error ? error.message : 'Could not interrupt and send.')
      }
      return
    }
    if (action === 'redirect') {
      if (pending.files.length > 0) {
        setNotice('Redirect only sends text. Use Queue for attachments.')
        return
      }
      setSendActions(null)
      setDraftValue('')
      setFiles([])
      try {
        const result = window.icyteru.redirect
          ? await window.icyteru.redirect(pending.text)
          : await window.icyteru.steer(pending.text)
        if (result === 'not_running') {
          await submit(pending.text, pending.files)
        } else {
          setNotice(result)
        }
      } catch (error) {
        setDraftValue(pending.text)
        setFiles(pending.files)
        setNotice(error instanceof Error ? error.message : 'Redirect was not sent.')
      }
      return
    }
    if (action === 'steer') {
      if (pending.files.length > 0) {
        setNotice('Steer only sends text. Use Queue for attachments.')
        return
      }
      setSendActions(null)
      setSending(true)
      setNotice('')
      try {
        const note = await window.icyteru.steer(pending.text)
        if (note === 'not_running') {
          await submit(pending.text, [], true)
          return
        }
        if (/^Steered|^Steer sent/.test(note)) beginSteer(note)
        else setNotice(note)
        setDraftValue('')
      } catch (error) {
        if (!draftRef.current) setDraftValue(pending.text)
        setNotice(errorText(error, 'Steer failed.'))
      } finally {
        setSending(false)
      }
      return
    }
    setSendActions(null)
    await enqueue(pending.text, pending.files)
  }

  const setDraftValueRef = useRef(setDraftValue)
  setDraftValueRef.current = setDraftValue
  const retryPromptRef = useRef(retryPrompt)
  retryPromptRef.current = retryPrompt

  const handleTranscriptAsk = useCallback((question: string) => {
    setDraftValueRef.current(question)
    composer.current?.focus()
  }, [])
  const handleTranscriptRetry = useCallback((promptText: string) => {
    void retryPromptRef.current(promptText)
  }, [])
  const handleInspectSubagent = useCallback((id: string) => {
    setSubagentInspectorId(id)
  }, [])

  const activeRunningTool = snapshot.transcript.messages.flatMap(m => m.tools).find(t => t.status === 'running')
  const needsApproval = Boolean(
    snapshot.question || snapshot.remoteApprovals.length > 0 || snapshot.remoteClarifies.length > 0
  )
  const chatIdentityStatus = snapshot.phase === 'connecting'
    ? { text: 'Connecting…', kind: 'conn' as const }
    : snapshot.phase === 'error'
      ? { text: 'Connection problem', kind: 'conn' as const }
      : needsApproval
        ? { text: 'Waiting for approval…', kind: 'approval' as const }
        : activeRunningTool
          ? { text: formatToolActivity(activeRunningTool.name), kind: 'live' as const }
          : streaming
            ? { text: thinking ? 'Thinking…' : 'Responding…', kind: 'live' as const }
            : hasLiveSubagent
              ? { text: 'Running subagents…', kind: 'live' as const }
              : null

  return (
    <>
      <main className="chat" aria-hidden={hidden || undefined}>
        <header className="chat-bar">
          <div className="chat-left">
            <button
              className="icon-button left-toggle"
              type="button"
              aria-label={leftHidden ? 'Show agents panel' : 'Hide agents panel'}
              title={leftHidden ? 'Show agents panel' : 'Hide agents panel'}
              onClick={() => {
                if (window.matchMedia('(max-width: 760px)').matches) {
                  phone.setView('roster')
                  return
                }
                onToggleLeft?.()
              }}
            >
              <span aria-hidden="true">{leftHidden ? '›' : '‹'}</span>
            </button>
            <div className="chat-identity">
              <Avatar label={snapshot.profileName} initial={profile?.initial || snapshot.profileName.slice(0, 1)} src={snapshot.avatar} size={28} />
              <div>
                <strong>{profile?.label || snapshot.profileName}</strong>
                {chatIdentityStatus && (
                  <span className={chatIdentityStatus.kind === 'conn' ? undefined : `chat-status ${chatIdentityStatus.kind}`}>
                    {chatIdentityStatus.text}
                  </span>
                )}
              </div>
            </div>
          </div>
          <div className="chat-title">
            {hidden
              ? <span className="chat-title-hidden" title={active?.title || 'New chat'}>{active?.title || 'New chat'}</span>
              : <h1 title={active?.title || 'New chat'}>{active?.title || 'New chat'}</h1>}
          </div>
          <div className="bar-actions">
            <button
              type="button"
              className={`spoken-head-btn${spokenSettings.enabled ? ' active' : ''}`}
              aria-pressed={spokenSettings.enabled}
              title={spokenSettings.enabled ? 'Spoken Progress: On (click to mute)' : 'Spoken Progress: Off (click to hear live progress)'}
              aria-label={spokenSettings.enabled ? 'Mute spoken progress' : 'Enable spoken progress'}
              onClick={() => {
                const next = setSpokenProgressSettings({ enabled: !spokenSettings.enabled })
                setSpokenSettings(next)
                if (!next.enabled) spokenProgress.stop()
              }}
            >
              {spokenSettings.enabled ? (
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
                  <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
                  <path d="M19.07 4.93a10 10 0 0 1 0 14.14" />
                </svg>
              ) : (
                <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5" />
                  <line x1="23" y1="9" x2="17" y2="15" />
                  <line x1="17" y1="9" x2="23" y2="15" />
                </svg>
              )}
            </button>
            {sessionSubagents.length > 0 && (
              <button
                type="button"
                className={`subagent-head-btn${runningSubagentCount > 0 ? ' running' : ''}${subagentInspectorId !== null ? ' active' : ''}`}
                aria-pressed={subagentInspectorId !== null}
                title={runningSubagentCount > 0 ? `${runningSubagentCount} subagent(s) running — click to inspect` : `${sessionSubagents.length} subagent(s) in this session — click to view history`}
                onClick={() => setSubagentInspectorId(cur => (cur !== null ? null : (sessionSubagents[0]?.id || '')))}
              >
                <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
                  <circle cx="9" cy="7" r="4" />
                  <path d="M22 21v-2a4 4 0 0 0-3-3.87" />
                  <path d="M16 3.13a4 4 0 0 1 0 7.75" />
                </svg>
                <span className="subagent-head-count">{runningSubagentCount > 0 ? runningSubagentCount : sessionSubagents.length}</span>
              </button>
            )}
            <ReasoningMenu snapshot={snapshot} onNotice={setNotice} />
            <ModelMenu snapshot={snapshot} onNotice={setNotice} />
            <button
              className="top-action tiny history-button"
              onClick={() => {
                if (window.matchMedia('(max-width: 760px)').matches) {
                  setPanel(true)
                  phone.setView('panel')
                  return
                }
                setPanel(open => !open)
              }}
              type="button"
              aria-label="Open chat history"
            >
              <span className="history-arrow" aria-hidden="true">›</span>
            </button>
          </div>
        </header>
        {subagentInspectorId !== null ? (
          <SubagentInspectorScreen
            subagents={sessionSubagents}
            initialId={subagentInspectorId || null}
            onClose={() => setSubagentInspectorId(null)}
          />
        ) : (
        <>
        {snapshot.phase === 'error' && snapshot.error && (
          <div className="banner wrap">
            {snapshot.error}
            <button className="ghost tiny" onClick={() => void window.icyteru.reconnect()} type="button">Try again</button>
          </div>
        )}
        <div className="transcript-stage">
          <div className="transcript" ref={scroller} key={snapshot.activeSessionId || 'new-chat'}>
            {snapshot.hasMoreHistory && (
              <div className="load-earlier-wrap">
                <button
                  type="button"
                  className="ghost tiny load-earlier-btn"
                  disabled={snapshot.loadingEarlierHistory === true}
                  onClick={() => void window.icyteru.loadEarlierHistory?.()}
                >
                  <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                    <path d="M3 12a9 9 0 1 0 3-6.7L3 8" />
                    <path d="M3 3v5h5" />
                    <path d="M12 7v5l3 2" />
                  </svg>
                  <span>{snapshot.loadingEarlierHistory ? 'Loading earlier messages…' : 'Load earlier messages'}</span>
                </button>
              </div>
            )}
            <TranscriptMessages
              key={`${snapshot.activeGatewayId}:${snapshot.activeProfile}:${snapshot.activeSessionId || 'new'}`}
              messages={snapshot.transcript.messages}
              profileName={snapshot.profileName}
              showReasoning={showReasoning}
              streaming={streaming}
              responseStyle={responseStyle}
              linkPreviews={linkPreviews}
              memoryUpdates={memoryUpdates}
              retainedTodo={retainedTodos[snapshot.activeSessionId ?? '']}
              hydrating={snapshot.hydratingHistory === true}
              onAsk={handleTranscriptAsk}
              onRetry={handleTranscriptRetry}
              retryDisabled={streaming || sending || snapshot.phase !== 'ready'}
              liveSubagents={snapshot.subagents}
              onInspectSubagent={handleInspectSubagent}
            />
            {streaming && !hasLiveProgress && (
              thinking || toolRunning
                ? <WorkingPhase startedAt={phaseStartedAt} icon={phaseIcon} label={phaseLabel} />
                : (
                  <p className="working">
                    <span className="working-emoji" aria-hidden="true"><PhaseIcon kind="replying" /></span>
                    <span>
                      Typing
                      <span className="thinking-dots" aria-hidden="true"><i>.</i><i>.</i><i>.</i></span>
                    </span>
                  </p>
                )
            )}
          </div>
          {!atBottom && (
            <button className="jump-latest" onClick={jumpToLatest} type="button" aria-label="Jump to the latest message">
              <span aria-hidden="true">↓</span> Latest
            </button>
          )}
        </div>
        {snapshot.question && <QuestionCard key={snapshot.question.id} question={snapshot.question} />}
        {snapshot.connectionCard && <ConnectionPrompt key={snapshot.connectionCard.opId} card={snapshot.connectionCard} />}
        {!snapshot.question && snapshot.remoteApprovals[0] && (
          <RemoteApprovalCard key={`${snapshot.remoteApprovals[0].sessionKey}:${snapshot.remoteApprovals[0].requestId}`} approval={snapshot.remoteApprovals[0]} more={snapshot.remoteApprovals.length - 1} />
        )}
        {!snapshot.question && snapshot.remoteClarifies[0] && (
          <RemoteClarifyCard key={`${snapshot.remoteClarifies[0].sessionKey}:${snapshot.remoteClarifies[0].clarifyId}`} clarify={snapshot.remoteClarifies[0]} more={snapshot.remoteClarifies.length - 1} />
        )}
        {steerNote && (
          <StatusBar
            state="running"
            title="Steering the current turn…"
            message={steerNote.text}
            elapsed={steerNote.age}
            track
          />
        )}
        {notice && (
          <StatusBar
            state={/error|failed|could not|did not|refused|invalid|too many|not connected/i.test(notice) ? 'error' : 'info'}
            title={notice}
          />
        )}
        {activeCompress && (
          <div className={`compress-bar ${activeCompress.status}`} role="status" aria-live="polite">
            <div className="compress-head">
              <span className="compress-spinner" aria-hidden="true" />
              <span className="compress-label">
                {activeCompress.status === 'running'
                  ? (compressElapsed < 2 ? 'Preparing compression…' : compressElapsed < 8 ? 'Summarizing the conversation…' : 'Summarizing a long conversation…')
                  : activeCompress.status === 'done' ? 'Compression complete' : 'Compression failed'}
              </span>
              {activeCompress.status === 'running' && <span className="compress-time">{compressElapsed}s</span>}
            </div>
            {sakugaOn && activeCompress.status !== 'error' ? (
              <SakugaProgressBar
                value={activeCompress.status === 'done' ? 1 : Math.min(0.92, 0.14 + (1 - Math.exp(-compressElapsed / 7)) * 0.78)}
                label="Compressing conversation"
                doneLabel="Compressed ✓"
              />
            ) : (
              activeCompress.status === 'running' && <div className="compress-track"><span /></div>
            )}
            {activeCompress.status !== 'running' && <p className="compress-message">{activeCompress.message}</p>}
          </div>
        )}

        {files.length > 0 && (
          <div className="attachments">
            {files.map((file, index) => {
              const imgSrc = file.mime.startsWith('image/') && file.base64
                ? `data:${file.mime};base64,${file.base64}`
                : null
              return (
                <span className={`attachment-chip${imgSrc ? ' is-previewable' : ''}`} key={`${file.name}-${index}`}>
                  {imgSrc ? (
                    <button
                      type="button"
                      className="attachment-preview-trigger"
                      title={`Preview ${file.name}`}
                      onClick={() => setDraftPreview({ src: imgSrc, name: file.name })}
                    >
                      <img className="attachment-thumb" src={imgSrc} alt={file.name} />
                      <span className="attachment-name">{file.name}</span>
                    </button>
                  ) : (
                    <>
                      <span className="attachment-badge" aria-hidden="true">
                        {file.mime.startsWith('video/') ? (
                          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8">
                            <rect x="3" y="5" width="14" height="14" rx="2.5" />
                            <path d="m17 10 4-2.5v9L17 14Z" />
                          </svg>
                        ) : file.mime.startsWith('audio/') ? (
                          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8">
                            <path d="M9 18V6l10-2v12" />
                            <circle cx="6.5" cy="18" r="2.5" />
                            <circle cx="16.5" cy="16" r="2.5" />
                          </svg>
                        ) : (
                          <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8">
                            <path d="M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8Z" />
                            <path d="M14 3v5h5" />
                          </svg>
                        )}
                      </span>
                      <span className="attachment-name" title={file.name}>{file.name}</span>
                    </>
                  )}
                  <button
                    type="button"
                    aria-label={`Remove ${file.name}`}
                    onClick={() => setFiles(current => current.filter((_, at) => at !== index))}
                  >
                    ×
                  </button>
                </span>
              )
            })}
          </div>
        )}
        {draftPreview && createPortal(
          <div
            className="draft-image-lightbox"
            role="dialog"
            aria-modal="true"
            aria-label={draftPreview.name}
            onClick={() => setDraftPreview(null)}
          >
            <div className="draft-image-lightbox-inner" onClick={e => e.stopPropagation()}>
              <div className="draft-image-lightbox-bar">
                <span>{draftPreview.name}</span>
                <button type="button" onClick={() => setDraftPreview(null)} aria-label="Close preview">×</button>
              </div>
              <img src={draftPreview.src} alt={draftPreview.name} />
            </div>
          </div>,
          document.body
        )}
        {snapshot.queued.length > 0 && (
          <div className="queue-wrap" ref={queueWrap}>
            <button
              className="queue-pill"
              type="button"
              aria-expanded={queueOpen}
              onClick={() => setQueueOpen(open => !open)}
            >
              <span className="queue-dot" aria-hidden="true" />
              {snapshot.queued.length} {snapshot.queued.every(entry => entry.status === 'queued') ? 'queued' : 'queue updates'}
              <span className="queue-caret" aria-hidden="true">{queueOpen ? '⌄' : '⌃'}</span>
            </button>
            {queueOpen && (
              <div className="queue-list">
                {snapshot.queued.map(entry => (
                  <div className={`queue-item ${entry.status}`} key={entry.id}>
                    <div className="queue-text">
                      <span>{[entry.text, ...(entry.attachmentNames || [])].filter(Boolean).join(' · ')}</span>
                      {entry.status === 'unknown' && <small>Gateway status unknown</small>}
                      {entry.error && <small>{entry.error}</small>}
                      {queueEdit?.id === entry.id && (
                        <textarea
                          className="queue-edit"
                          value={queueEdit.text}
                          rows={2}
                          aria-label="Edit queued message"
                          onChange={event => setQueueEdit({ id: entry.id, text: event.target.value })}
                          onKeyDown={event => {
                            if (event.key === 'Enter' && !event.shiftKey) {
                              event.preventDefault()
                              saveQueueEdit()
                            }
                            if (event.key === 'Escape') setQueueEdit(null)
                          }}
                        />
                      )}
                    </div>
                    {entry.status !== 'unknown' && (
                      <div className="queue-actions">
                        {queueEdit?.id === entry.id ? (
                          <>
                            <button type="button" className="ghost tiny" onClick={saveQueueEdit}>Save</button>
                            <button type="button" className="ghost tiny" onClick={() => setQueueEdit(null)}>Cancel</button>
                          </>
                        ) : (
                          <>
                            <button
                              type="button"
                              className="ghost tiny queue-icon"
                              title="Send now"
                              aria-label="Send queued message now"
                              onClick={() => queueAction(async () => {
                                const note = await window.icyteru.sendQueuedNow?.(entry.id)
                                if (note) beginSteer(note)
                                else if (note === null) setNotice('Steer tidak tersedia — pesan dikirim sebagai turn baru.')
                              })}
                            >↑</button>
                            <button
                              type="button"
                              className="ghost tiny queue-icon"
                              title="Edit"
                              aria-label="Edit queued message"
                              onClick={() => setQueueEdit({ id: entry.id, text: entry.text })}
                            >✎</button>
                            <button
                              type="button"
                              className="ghost tiny queue-icon danger"
                              title={entry.status === 'failed' ? 'Dismiss' : 'Remove from the queue'}
                              aria-label={entry.status === 'failed' ? 'Dismiss failed message' : 'Remove queued message'}
                              onClick={() => queueAction(() => window.icyteru.deleteQueued(entry.id))}
                            >🗑</button>
                          </>
                        )}
                      </div>
                    )}
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
        {bgTasks.length > 0 && (
          <LiveProgressCard
            items={bgTasks}
            title="Background Task"
            statusLabel={phaseLabel}
            startedAt={phaseStartedAt}
            streaming={streaming}
          />
        )}
        {contextPct >= 80 && !streaming && compress?.status !== 'running' && snapshot.activeSessionId && dismissedLongSession !== snapshot.activeSessionId && (
          <div className="long-session-notice" role="status">
            <span>Context is at <strong>{Math.round(contextPct)}%</strong> — compress older turns to keep replies sharp.</span>
            <div className="long-session-actions">
              <button className="solid tiny" type="button" onClick={() => void triggerCompress()}>Compress</button>
              <button className="ghost tiny" type="button" aria-label="Dismiss notice" onClick={() => setDismissedLongSession(snapshot.activeSessionId)}>×</button>
            </div>
          </div>
        )}
        {slashMatches.length > 0 && (
          <div className="slash-menu" role="listbox" aria-label="Slash commands">
            {slashMatches.map((item, idx) => (
              <button
                key={item.cmd}
                type="button"
                role="option"
                aria-selected={idx === slashIndex}
                className={`slash-item${idx === slashIndex ? ' active' : ''}`}
                onMouseDown={event => {
                  event.preventDefault()
                }}
                onClick={() => selectSlashCommand(item)}
              >
                <strong>{item.cmd}</strong>
                <span>{item.desc}</span>
              </button>
            ))}
          </div>
        )}
        {sessionRefs.length > 0 && (
          <div className="session-ref-strip" aria-label="Referenced sessions">
            {sessionRefs.map(ref => (
              <span className="session-ref-chip" key={`${ref.profile}:${ref.id}`} title={`@session:${ref.profile}/${ref.id}`}>
                <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" />
                </svg>
                <span className="session-ref-title">{ref.title || ref.id}</span>
                <button
                  type="button"
                  className="session-ref-remove"
                  aria-label={`Remove reference to ${ref.title || ref.id}`}
                  onClick={() => setSessionRefs(prev => prev.filter(item => item.id !== ref.id))}
                >
                  ×
                </button>
              </span>
            ))}
          </div>
        )}
        {replyQuote && (
          <div className="reply-quote-bar" role="status" aria-label="Replying to quoted text">
            <span className="reply-quote-icon" aria-hidden="true">↳</span>
            <span className="reply-quote-text" title={replyQuote.fullText}>
              <span className="reply-quote-label">
                Replying to {replyQuote.author === 'user' ? 'You' : (snapshot.profileName || 'Hermes')}:
              </span>{' '}
              <span className="reply-quote-excerpt">{replyQuote.excerpt}</span>
            </span>
            <button
              type="button"
              className="reply-quote-close"
              aria-label="Clear quoted reply"
              onClick={() => setReplyQuote(null)}
            >
              ×
            </button>
          </div>
        )}
        <form
          className={composerDropActive ? 'composer drop-active' : 'composer'}
          onSubmit={event => { event.preventDefault(); void send() }}
          onDragOver={event => {
            const types = Array.from(event.dataTransfer?.types || [])
            if (types.includes('application/x-icyteru-session') || types.includes('Files')) {
              event.preventDefault()
              event.dataTransfer.dropEffect = types.includes('application/x-icyteru-session') ? 'link' : 'copy'
              if (!composerDropActive) setComposerDropActive(true)
            }
          }}
          onDragLeave={event => {
            if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
              setComposerDropActive(false)
            }
          }}
          onDrop={event => {
            setComposerDropActive(false)
            const rawSession = event.dataTransfer?.getData('application/x-icyteru-session')
            if (rawSession) {
              event.preventDefault()
              try {
                const parsed = JSON.parse(rawSession) as { id?: string; title?: string; profile?: string }
                if (parsed.id) {
                  const item = {
                    id: parsed.id,
                    title: parsed.title || parsed.id,
                    profile: parsed.profile || snapshot.activeProfile || 'default'
                  }
                  setSessionRefs(prev => (prev.some(p => p.id === item.id) ? prev : [...prev, item]))
                  composer.current?.focus()
                }
              } catch {
                // Ignore malformed drag payload.
              }
              return
            }
            if (event.dataTransfer?.files?.length) {
              event.preventDefault()
              void addFiles(event.dataTransfer.files)
            }
          }}
        >
          {sendActions && (
            <div className="send-menu" ref={sendMenuRef} role="menu" aria-label="What should happen to this message?">
              <button className="danger" type="button" onClick={() => void chooseSendAction('stop')}>
                <span aria-hidden="true">■</span> Stop current task
              </button>
              <button type="button" onClick={() => void chooseSendAction('interrupt-send')}>
                <span aria-hidden="true">⚡</span> Interrupt &amp; send now
              </button>
              <span className="send-menu-line" />
              <button type="button" disabled={sendActions.files.length > 0} onClick={() => void chooseSendAction('steer')}>
                <span aria-hidden="true">↪</span> Steer current task
              </button>
              <button type="button" disabled={sendActions.files.length > 0} onClick={() => void chooseSendAction('redirect')}>
                <span aria-hidden="true">⇄</span> Redirect current task
              </button>
              <button type="button" onClick={() => void chooseSendAction('queue')}>
                <span aria-hidden="true">⇥</span> Queue for next turn
              </button>
            </div>
          )}
          <input
            ref={fileInput}
            type="file"
            multiple
            hidden
            onChange={event => {
              void addFiles(event.target.files)
              event.target.value = ''
            }}
          />
          <div className="composer-tools">
            <button
              className="attach"
              type="button"
              title="Attach images or files"
              aria-label="Attach images or files"
              onClick={() => fileInput.current?.click()}
            >
              <Paperclip />
            </button>
          </div>
          <div className="composer-field">
            {contextPct > 0 && (
              <div
                className="composer-liquid"
                data-heat={contextPct > 65 ? 4 : contextPct > 60 ? 3 : contextPct > 55 ? 2 : contextPct > 50 ? 1 : 0}
                style={{ height: `${Math.min(100, Math.max(6, contextPct))}%` }}
                aria-hidden="true"
              >
                <svg className="composer-liquid-wave" viewBox="0 0 1200 28" preserveAspectRatio="none">
                  <path d="M0,14 C150,28 300,0 450,14 C600,28 750,0 900,14 C1050,28 1200,0 1200,14 L1200,28 L0,28 Z" />
                </svg>
              </div>
            )}
            {sakugaComposer ? (
              <sakuga-textarea
                ref={node => {
                  sakugaComposerRef.current = node as unknown as (HTMLElement & { value: string }) | null
                }}
                // Sakuga is here for its typing dust only: the composer keeps its own
                // field chrome, so the element must not draw a card of its own.
                data-plain=""
                data-liquid={contextPct > 0 ? '' : undefined}
                placeholder={
                  snapshot.phase !== 'ready'
                    ? 'Connect to Hermes to send a message'
                    : streaming
                      ? `Message ${snapshot.profileName}: ↵ queues it, Ctrl+↵ steers it in`
                      : `Message ${snapshot.profileName}`
                }
                disabled={snapshot.phase !== 'ready'}
                rows={1}
                label={snapshot.phase === 'ready' ? `Message ${snapshot.profileName}` : 'Message'}
                onInput={event => syncDraftFromDom((event.target as unknown as { value: string }).value)}
                onPaste={composerPaste}
                onKeyDown={composerKeyDown}
              />
            ) : (
              <textarea
                ref={composer}
                defaultValue=""
                placeholder={
                  snapshot.phase !== 'ready'
                    ? 'Connect to Hermes to send a message'
                    : streaming
                      ? `Message ${snapshot.profileName}: ↵ queues it, Ctrl+↵ steers it in`
                      : `Message ${snapshot.profileName}`
                }
                disabled={snapshot.phase !== 'ready'}
                rows={1}
                onInput={event => syncDraftFromDom(event.currentTarget.value)}
                onPaste={composerPaste}
                onKeyDown={composerKeyDown}
              />
            )}
            {snapshot.activeSessionId && (
              <button
                className="composer-context-ring"
                data-heat={contextPct > 65 ? 4 : contextPct > 60 ? 3 : contextPct > 55 ? 2 : contextPct > 50 ? 1 : 0}
                type="button"
                onClick={openActiveSessionInfo}
                title={`Session info · ${Math.round(contextPct)}% context used`}
                aria-label={`Session info, ${Math.round(contextPct)} percent context used`}
              >
                <svg className="context-ring-svg" viewBox="0 0 20 20" width="16" height="16" aria-hidden="true">
                  <circle className="context-ring-track" cx="10" cy="10" r="7" fill="none" strokeWidth="2.6" />
                  <circle
                    className="context-ring-fill"
                    cx="10"
                    cy="10"
                    r="7"
                    fill="none"
                    strokeWidth="2.6"
                    strokeLinecap="round"
                    strokeDasharray={43.982}
                    strokeDashoffset={43.982 * (1 - Math.min(100, Math.max(0, contextPct)) / 100)}
                    transform="rotate(-90 10 10)"
                  />
                </svg>
                <span className="context-ring-pct">{Math.round(contextPct)}%</span>
              </button>
            )}
          </div>
          {streaming && !hasDraft && files.length === 0
            ? <button className="solid" onClick={() => void window.icyteru.interrupt()} type="button">Stop</button>
            : <button className="solid" disabled={snapshot.phase !== 'ready' || sending || (!hasDraft && files.length === 0)} type="submit">Send</button>}
        </form>
        {showTokensPerSecond && (
          <div className="composer-tok-line" title="Live output speed" aria-label="Tokens per second">
            <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M13 2 4 14h7l-1 8 9-12h-7l1-8Z" />
            </svg>
            <span>{`${snapshot.tokensPerSecond} tok/s`}</span>
          </div>
        )}
        {petSettings.mode === 'vrm' && petSettings.fileName && !appHidden && (
          <Suspense fallback={null}>
            <VrmPetOverlay
              state={petState}
              fileName={petSettings.fileName}
              scale={petSettings.scale}
              position={petSettings.position}
              x={petSettings.x}
              y={petSettings.y}
              animKey={JSON.stringify(petSettings.customAnims)}
            />
          </Suspense>
        )}
        {petSettings.mode === 'fairy' && !appHidden && (
          <Suspense fallback={null}>
            <FairyPetOverlay
              state={petState}
              scale={petSettings.scale}
              position={petSettings.position}
              x={petSettings.x}
              y={petSettings.y}
            />
          </Suspense>
        )}
        </>
        )}
        {desktopPreview && snapshot.desktopPreview?.url !== desktopPreview.url && (
          <button
            className="preview-reopen"
            type="button"
            onClick={() => {
              window.icyteru.openDesktopPreview?.(desktopPreview.url, desktopPreview.label)
              setPanel(true)
              setPane('preview')
              phone.setView('panel')
            }}
          >
            <span aria-hidden="true">▣</span> Preview: {desktopPreview.label}
          </button>
        )}
        {sessionInfo && createPortal(
          <div className="session-info-backdrop" role="presentation" onPointerDown={event => {
            if (event.currentTarget === event.target) setSessionInfo(null)
          }}>
            <section className="session-info-card" role="dialog" aria-modal="true" aria-labelledby="session-info-title">
              <header className="session-info-head">
                <span id="session-info-title">
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" aria-hidden="true">
                    <path d="M2.5 13.5h11" />
                    <path d="M4.5 13.5V9" />
                    <path d="M8 13.5v-9" />
                    <path d="M11.5 13.5V7" />
                  </svg>
                  Session Info
                </span>
                <button type="button" className="session-info-close" onClick={() => setSessionInfo(null)} title="Close session info" aria-label="Close session info">×</button>
              </header>
              <p className="session-info-session" title={sessionInfo.title}>{sessionInfo.title}</p>
              {sessionInfo.loading && <p className="hint">Reading session stats…</p>}
              {sessionInfo.error && <p className="inline-error">{sessionInfo.error}</p>}
              {sessionInfo.data && !sessionInfo.loading && !sessionInfo.error && (
                <div className="session-info-stats">
                  <p><strong>Messages:</strong> {sessionInfo.data.messages.toLocaleString()}</p>
                  <p><strong>Estimated context:</strong> ~{sessionInfo.data.estimatedTokens.toLocaleString()} tokens{sessionInfo.data.contextPercent != null ? ` (${Math.round(sessionInfo.data.contextPercent)}%)` : ''}</p>
                  {sessionInfo.data.cacheWarmUntil != null && (
                    <CacheMeter
                      warmUntil={sessionInfo.data.cacheWarmUntil}
                      tier={sessionInfo.data.cacheTier}
                      confidence={sessionInfo.data.cacheConfidence}
                      warmingOff={sessionInfo.data.cacheWarmingOff}
                      readTokens={sessionInfo.data.cacheReadTokens}
                    />
                  )}
                  <button
                    className="session-id-copy"
                    type="button"
                    title="Tap to copy session ID"
                    aria-label="Copy session ID"
                    onClick={() => {
                      void copyText(sessionInfo.sessionId).then(copied => {
                        if (!copied) return
                        setSessionIdCopied(true)
                        setTimeout(() => setSessionIdCopied(false), 1800)
                      })
                    }}
                  >
                    <span className="session-id-label">Session ID</span>
                    <code>{sessionInfo.sessionId}</code>
                    <span className="session-id-action">{sessionIdCopied ? '✓ Copied' : 'Copy'}</span>
                  </button>
                  <button
                    className="solid session-compress-btn"
                    type="button"
                    disabled={streaming || compress?.status === 'running'}
                    onClick={() => void triggerCompress()}
                  >
                    {compress?.status === 'running' ? 'Compressing…' : 'Compress context'}
                  </button>
                </div>
              )}
            </section>
          </div>,
          document.body
        )}
      </main>
      {panel && (
        <SidePanel
          snapshot={snapshot}
          hidden={hidden}
          pane={pane}
          setPane={setPane}
          query={query}
          setQuery={setQuery}
          onNotice={setNotice}
          reasoning={reasoningSessions}
          onReasoning={setReasoningFor}
        />
      )}
    </>
  )
}

const MONTHS_SHORT = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'] as const
const MEMORY_NOTE_LINE_RE = /^\s*(?:💾\s*|Self-improvement review:|Memory updated:|Skill ['"`][^'"`]+['"`] (?:patched|updated|created))/i

function stripMemoryNotes(text: string): string {
  return text
    .split('\n')
    .filter(line => !MEMORY_NOTE_LINE_RE.test(line))
    .join('\n')
    .trim()
}

function extractPreviewLinks(text: string): Array<{ url: string; host: string; path: string }> {
  const matches = text.match(/https:\/\/[^\s<>)\]"'`]+/g)
  if (!matches) return []
  const seen = new Set<string>()
  const out: Array<{ url: string; host: string; path: string }> = []
  for (const raw of matches) {
    const cleaned = raw.replace(/[.,;:!?]+$/, '')
    if (seen.has(cleaned)) continue
    try {
      const parsed = new URL(cleaned)
      if (parsed.protocol !== 'https:') continue
      seen.add(cleaned)
      const path = `${parsed.pathname}${parsed.search}`.replace(/^\/$/, '')
      out.push({ url: cleaned, host: parsed.hostname.replace(/^www\./, ''), path: path || parsed.hostname })
      if (out.length >= 3) break
    } catch { /* ignore */ }
  }
  return out
}

function formatDayDivider(ms?: number): { key: string; label: string } | null {
  if (!ms || !Number.isFinite(ms)) return null
  const date = new Date(ms)
  if (Number.isNaN(date.getTime())) return null
  const key = `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`
  const now = new Date()
  const todayKey = `${now.getFullYear()}-${now.getMonth()}-${now.getDate()}`
  const yest = new Date(now)
  yest.setDate(now.getDate() - 1)
  const yestKey = `${yest.getFullYear()}-${yest.getMonth()}-${yest.getDate()}`
  if (key === todayKey) return { key, label: 'Today' }
  if (key === yestKey) return { key, label: 'Yesterday' }
  const sameYear = date.getFullYear() === now.getFullYear()
  const label = sameYear
    ? `${date.getDate()} ${MONTHS_SHORT[date.getMonth()]}`
    : `${date.getDate()} ${MONTHS_SHORT[date.getMonth()]} ${date.getFullYear()}`
  return { key, label }
}


type ProgressItem = {
  id: string
  label: string
  status: 'done' | 'running' | 'pending' | 'failed'
  exitCode?: number | null
  rawStatus?: string
  detail?: string
  pid?: number
}

function extractBackgroundTasks(tools: ToolCall[]): ProgressItem[] {
  const tasks: ProgressItem[] = []
  const killedIds = new Set<string>()
  for (const tool of tools) {
    if (!tool.argsText) continue
    try {
      const parsed = JSON.parse(tool.argsText) as Record<string, unknown>
      if (/^(process|process_manage)$/i.test(tool.name.trim())) {
        const action = String(parsed.action ?? '').toLowerCase()
        const sid = String(parsed.session_id ?? parsed.id ?? '')
        if (sid && (action === 'kill' || action === 'stop' || action === 'terminate')) {
          killedIds.add(sid)
        }
      }
    } catch {
      // ignore
    }
  }
  for (const tool of tools) {
    if (!tool.argsText) continue
    try {
      const parsed = JSON.parse(tool.argsText) as Record<string, unknown>
      const isBgTerminal = /^(terminal|run_command|bash|shell)$/i.test(tool.name.trim()) && parsed.background === true
      const isBgProcess = /^(process|process_manage)$/i.test(tool.name.trim()) && /^(start|spawn|poll|wait|log)$/i.test(String(parsed.action ?? ''))
      if (!isBgTerminal && !isBgProcess) continue
      const sid = String(parsed.session_id ?? parsed.id ?? '')
      if (sid && killedIds.has(sid)) continue
      const cmd = String(parsed.command ?? parsed.cmd ?? parsed.action ?? tool.name).trim()
      const resText = tool.resultText || ''
      const exitMatch = resText.match(/exit(?:_|\s+)code[:=\s]+(-?\d+)/i)
      const exitCode = exitMatch ? Number(exitMatch[1]) : null
      const failed = (exitCode !== null && exitCode !== 0)
        || /\b(failed|killed|terminated|crashed|error)\b/i.test(resText)
      const done = !failed && tool.status === 'done' && /exited|completed|finished|stopped/i.test(resText)
      const lines = resText.trim().split(/\r?\n/).map(l => l.trim()).filter(Boolean)
      const detail = lines.length ? lines[lines.length - 1].slice(0, 220) : undefined
      tasks.push({
        id: `bg-${sid || tool.id}`,
        label: cmd || 'Background task',
        status: failed ? 'failed' : done ? 'done' : 'running',
        exitCode,
        detail
      })
    } catch {
      // ignore
    }
  }
  return tasks
}

function progressItemSubtitle(item: ProgressItem): string {
  if (item.status === 'running') return item.pid ? `Running · PID ${item.pid}` : 'Running'
  if (item.status === 'failed') {
    if (typeof item.exitCode === 'number') return `Failed · exit code ${item.exitCode}`
    if (item.rawStatus && !/^fail/i.test(item.rawStatus)) return `Failed · ${item.rawStatus}`
    return 'Failed'
  }
  if (item.status === 'done') {
    if (typeof item.exitCode === 'number' && item.exitCode === 0) return 'Completed · exit 0'
    return 'Completed'
  }
  return 'Pending'
}

function LiveProgressCard({ items, title, statusLabel, startedAt, streaming, inChat }: {
  items: ProgressItem[]
  title?: string
  statusLabel: string
  startedAt: number | null
  streaming: boolean
  inChat?: boolean
}) {
  const [open, setOpen] = useState(true)
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({})
  const [elapsed, setElapsed] = useState(() => startedAt ? Math.max(0, Math.floor((Date.now() - startedAt) / 1000)) : 0)
  useEffect(() => {
    if (!streaming || !startedAt) return
    const tick = () => setElapsed(Math.max(0, Math.floor((Date.now() - startedAt) / 1000)))
    tick()
    const timer = window.setInterval(tick, 1000)
    return () => window.clearInterval(timer)
  }, [streaming, startedAt])

  const doneCount = items.filter(i => i.status === 'done' || i.status === 'failed').length
  const runningCount = items.filter(i => i.status === 'running').length
  const current = items.find(i => i.status === 'running') ?? items.find(i => i.status === 'pending') ?? items[items.length - 1]
  const currentIdx = Math.min(items.length, doneCount + (runningCount > 0 ? 1 : 0))
  const elapsedText = elapsed >= 60 ? `${Math.floor(elapsed / 60)} min` : `${elapsed}s`
  const toggleItem = (id: string) => setExpandedIds(prev => ({ ...prev, [id]: !prev[id] }))

  return (
    <div className={`live-progress-wrap${inChat ? ' in-chat' : ''}`}>
      {streaming && (
        <div className="live-progress-status">
          <span className="live-progress-dot" aria-hidden="true" />
          <span>{statusLabel}{startedAt ? ` · ${elapsedText}` : ''}</span>
        </div>
      )}
      <div className="live-progress-card">
        <button type="button" className="live-progress-head" aria-expanded={open} onClick={() => setOpen(v => !v)}>
          <span className="live-progress-title">
            <svg className="live-progress-icon" width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
              <circle cx="8" cy="8" r="6.25" stroke="currentColor" strokeWidth="1.4" opacity="0.7" />
              <path d="M8 4.6v3.6l2.3 1.3" stroke="currentColor" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
            {title ? (
              <>
                <strong>{title}</strong>
                <span className="live-progress-sep">·</span>
                <span className="live-progress-count">
                  {runningCount > 0 ? `${runningCount}/${items.length} running` : `${items.length}`}
                </span>
              </>
            ) : (
              <>
                <span className="live-progress-count">{currentIdx} of {items.length}</span>
                <span className="live-progress-sep">·</span>
                <strong>{current?.label || statusLabel}</strong>
              </>
            )}
          </span>
          <svg className={`live-progress-chevron${open ? ' open' : ''}`} width="14" height="14" viewBox="0 0 16 16" fill="none" aria-hidden="true">
            <path d="M4.5 6.25 8 9.75l3.5-3.5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </button>
        {open && (
          <ul className="live-progress-list">
            {items.map(item => {
              const isExpanded = Boolean(expandedIds[item.id])
              const subtitle = progressItemSubtitle(item)
              return (
                <li key={item.id} className={`live-progress-item ${item.status}${isExpanded ? ' expanded' : ''}`}>
                  <button
                    type="button"
                    className="live-progress-row-btn"
                    aria-expanded={isExpanded}
                    onClick={() => toggleItem(item.id)}
                  >
                    <span className="live-progress-mark" aria-hidden="true">
                      {item.status === 'failed' ? (
                        <svg width="14" height="14" viewBox="0 0 16 16" fill="none">
                          <circle cx="8" cy="8" r="6.5" fill="currentColor" opacity="0.18" />
                          <circle cx="8" cy="8" r="6.5" stroke="currentColor" strokeWidth="1.4" />
                          <path d="M5.7 5.7 10.3 10.3M10.3 5.7 5.7 10.3" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" />
                        </svg>
                      ) : item.status === 'done' ? (
                        <svg width="14" height="14" viewBox="0 0 16 16" fill="none">
                          <path d="M3.5 8.3 6.5 11.3 12.5 4.8" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />
                        </svg>
                      ) : item.status === 'running' ? (
                        <span className="live-progress-run-dot" />
                      ) : (
                        '○'
                      )}
                    </span>
                    <span className="live-progress-main">
                      <span className="live-progress-cmd">{item.label}</span>
                      <span className="live-progress-sub">
                        {subtitle}
                        {!isExpanded && item.detail ? ` · ${item.detail}` : ''}
                      </span>
                    </span>
                    <svg className={`live-progress-row-chevron${isExpanded ? ' open' : ''}`} width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
                      <path d="M6 3.5 10.5 8 6 12.5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
                    </svg>
                  </button>
                  {isExpanded && (
                    <div className="live-progress-expanded">
                      <code className="live-progress-full-cmd">{item.label}</code>
                      <div className="live-progress-expanded-meta">{subtitle}</div>
                      {item.detail && (
                        <div className="live-progress-output">{item.detail}</div>
                      )}
                    </div>
                  )}
                </li>
              )
            })}
          </ul>
        )}
      </div>
    </div>
  )
}

function formatBubbleTime(ms?: number): { short: string; full: string; iso: string } | null {
  if (!ms || !Number.isFinite(ms)) return null
  const date = new Date(ms)
  if (Number.isNaN(date.getTime())) return null
  const day = date.getDate()
  const month = MONTHS_SHORT[date.getMonth()]
  const hh = String(date.getHours()).padStart(2, '0')
  const mm = String(date.getMinutes()).padStart(2, '0')
  const sameYear = date.getFullYear() === new Date().getFullYear()
  return {
    short: sameYear ? `${day} ${month} at ${hh}:${mm}` : `${day} ${month} ${date.getFullYear()} at ${hh}:${mm}`,
    full: date.toLocaleString(),
    iso: date.toISOString(),
  }
}

const TranscriptMessages = memo(function TranscriptMessages({ messages, profileName, showReasoning, streaming, responseStyle, linkPreviews, memoryUpdates, retainedTodo, hydrating, onAsk, onRetry, retryDisabled, liveSubagents, onInspectSubagent }: {
  messages: Snapshot['transcript']['messages']
  profileName: string
  showReasoning: boolean
  streaming: boolean
  responseStyle: ResponseStyle
  linkPreviews: boolean
  memoryUpdates: boolean
  retainedTodo?: { key: string; todos: Array<{ id: string; label: string; status: 'done' | 'running' | 'pending' }> }
  hydrating?: boolean
  onAsk: (question: string) => void
  onRetry: (promptText: string) => void
  retryDisabled: boolean
  liveSubagents: SubagentProgress[]
  onInspectSubagent: (id: string) => void
}) {
  if (messages.length === 0) {
    if (hydrating) {
      return (
        <div className="history-loading" role="status" aria-live="polite" aria-label="Loading conversation">
          <div className="history-loading-head">
            <span className="history-spinner" aria-hidden="true" />
            <span>Loading conversation…</span>
          </div>
          <div className="history-skeleton" aria-hidden="true">
            <div className="history-skel-bubble user">
              <span className="history-skel-line w-60" />
              <span className="history-skel-line w-35" />
            </div>
            <div className="history-skel-bubble assistant">
              <span className="history-skel-line w-85" />
              <span className="history-skel-line w-70" />
              <span className="history-skel-line w-45" />
            </div>
            <div className="history-skel-bubble assistant short">
              <span className="history-skel-line w-75" />
              <span className="history-skel-line w-50" />
            </div>
          </div>
        </div>
      )
    }
    return (
      <div className="welcome">
        <h2>Ask {profileName}</h2>
        <p>Ready whenever you are.</p>
      </div>
    )
  }

  // Group consecutive assistant messages (between user messages) into one turn
  // so all tools + reasoning steps sit in ONE "Worked for X · N tools" group above the reply.
  const turns: Array<{ kind: 'user'; message: Snapshot['transcript']['messages'][number] } | { kind: 'assistant'; messages: Snapshot['transcript']['messages'] }> = []
  for (const message of messages) {
    if (message.role === 'user') {
      turns.push({ kind: 'user', message })
    } else {
      const last = turns[turns.length - 1]
      if (last && last.kind === 'assistant') last.messages.push(message)
      else turns.push({ kind: 'assistant', messages: [message] })
    }
  }

  let lastDayKey = ''

  // The newest todo's card is drawn by its own turn. Only when that message is
  // no longer in the loaded transcript (long session, 200-row REST page) does
  // the retained list draw it at the bottom, so nothing duplicates and nothing
  // vanishes. Older turns keep their own cards as history.
  const lastTurn = turns[turns.length - 1]
  const showRetained = !streaming
    && lastTurn?.kind === 'assistant'
    && retainedTodo != null
    && retainedTodo.todos.length > 0
    && !messages.some(message => message.id === retainedTodo.key)

  return (
    <>
      {turns.map((turn, turnIdx) => {
        const turnTs = turn.kind === 'user' ? turn.message.timestamp : turn.messages[0]?.timestamp
        const day = formatDayDivider(turnTs)
        const showDay = Boolean(day && day.key !== lastDayKey)
        if (day) lastDayKey = day.key

        if (turn.kind === 'user') {
          const message = turn.message
          const media = splitMedia(message.text)
          const hasAttach = media.attachments.length > 0 || (message.attachments && message.attachments.length > 0)
          const userTime = formatBubbleTime(message.timestamp)
          if (!media.text.trim() && !hasAttach && !message.error) return null
          const bgNotice = !hasAttach ? parseBackgroundProcessNotice(media.text) : null
          if (bgNotice) {
            return (
              <Fragment key={message.id}>
                {showDay && day && (
                  <div className="date-divider" role="separator"><span>{day.label}</span></div>
                )}
                <div className="bg-notice-wrap">
                  <BackgroundProcessNotice notice={bgNotice} />
                </div>
                {message.error && <p className="inline-error standalone-error">{message.error}</p>}
              </Fragment>
            )
          }
          return (
            <Fragment key={message.id}>
              {showDay && day && (
                <div className="date-divider" role="separator"><span>{day.label}</span></div>
              )}
              {(media.text.trim() || hasAttach) && (
                <article className="bubble user" data-msg-id={message.id}>
                  <MessageActions
                    id={`${message.id}:0`}
                    role="user"
                    text={media.text}
                    onRetry={media.text.trim() ? () => onRetry(media.text) : undefined}
                    retryDisabled={retryDisabled}
                  />
                  {message.replyTo && (
                    <div className="msg-reply-ref" title={message.replyTo.excerpt}>
                      <span className="msg-reply-arrow" aria-hidden="true">↳</span>
                      <span className="msg-reply-author">{message.replyTo.author === 'user' ? 'You' : profileName}:</span>
                      <span className="msg-reply-excerpt">{message.replyTo.excerpt}</span>
                    </div>
                  )}
                  {media.text.trim() && <Markdown text={media.text} />}
                  {media.attachments.length > 0 && (
                    <div className="incoming-attachments">
                      {media.attachments.map(attachment => (
                        <MediaAttachment key={attachment.path} path={attachment.path} name={attachment.name} image={attachment.image} />
                      ))}
                    </div>
                  )}
                  {message.attachments && message.attachments.length > 0 && (
                    <div className="incoming-attachments outgoing-attachments">
                      {message.attachments.map(attachment => (
                        <MediaAttachment
                          key={`${message.id}:${attachment.name}`}
                          path=""
                          name={attachment.name}
                          image={attachment.image}
                          src={attachment.dataUrl}
                        />
                      ))}
                    </div>
                  )}
                  {userTime && (
                    <time className="bubble-time" dateTime={userTime.iso} title={userTime.full}>
                      {userTime.short}
                    </time>
                  )}
                </article>
              )}
              {message.error && <p className="inline-error standalone-error">{message.error}</p>}
            </Fragment>
          )
        }

        const isLiveTurn = streaming && turnIdx === turns.length - 1
        const turnTools: ToolCall[] = []
        for (const msg of turn.messages) {
          for (const part of orderedParts(msg)) {
            if (part.tools.length) turnTools.push(...part.tools)
          }
        }
        const firstMsgId = turn.messages[0]?.id || `turn-${turnIdx}`
        const prevTurn = turnIdx > 0 ? turns[turnIdx - 1] : null
        const prevUserText = prevTurn && prevTurn.kind === 'user' ? splitMedia(prevTurn.message.text).text.trim() : ''

        // Merge consecutive tool/reasoning-only steps into ONE activity group,
        // splitting ONLY when visible text/attachments appear (preamble or reply),
        // while keeping each part's tools AFTER its own preamble text!
        const blocks: Array<{
          key: string
          tools: ToolCall[]
          reasoning: ReasoningStep[]
          message: Snapshot['transcript']['messages'][number] | null
          parts: ReturnType<typeof orderedParts>
          isLastMsg: boolean
          errors: string[]
        }> = []
        let accTools: ToolCall[] = []
        let accReasoning: ReasoningStep[] = []
        let accErrors: string[] = []
        let accKey = ''

        for (let msgIdx = 0; msgIdx < turn.messages.length; msgIdx += 1) {
          const message = turn.messages[msgIdx]
          const parts = orderedParts(message)
          const isLastMsg = msgIdx === turn.messages.length - 1
          const hasMsgAttachments = Boolean(message.attachments && message.attachments.length > 0)

          if (showReasoning) {
            const baseToolCount = accTools.length
            const steps = message.reasoningSteps ?? (message.reasoning ? [{ text: message.reasoning, afterTools: 0 }] : [])
            for (const step of steps) {
              if (step.text.trim()) accReasoning.push({ text: step.text, afterTools: baseToolCount + step.afterTools })
            }
          }
          if (message.error) accErrors.push(message.error)
          if (!accKey) accKey = message.id

          for (let partIdx = 0; partIdx < parts.length; partIdx += 1) {
            const part = parts[partIdx]
            const isLastPart = partIdx === parts.length - 1
            const media = splitMedia(part.text)
            const display = memoryUpdates ? media.text : stripMemoryNotes(media.text)
            const hasVisiblePart = Boolean(display.trim()) || media.attachments.length > 0 || (isLastPart && hasMsgAttachments)

            if (hasVisiblePart) {
              blocks.push({
                key: `${accKey || message.id}:${partIdx}`,
                tools: accTools,
                reasoning: accReasoning,
                message,
                parts: [{ text: part.text, tools: [] }],
                isLastMsg: isLastMsg && isLastPart,
                errors: isLastPart ? accErrors : []
              })
              accTools = []
              accReasoning = []
              if (isLastPart) accErrors = []
              accKey = ''
            }
            if (part.tools.length) {
              if (!accKey) accKey = `${message.id}:t${partIdx}`
              accTools.push(...part.tools)
            }
          }
        }
        if (accTools.length > 0 || accReasoning.length > 0 || accErrors.length > 0) {
          blocks.push({
            key: accKey || `${firstMsgId}-tail`,
            tools: accTools,
            reasoning: accReasoning,
            message: null,
            parts: [],
            isLastMsg: true,
            errors: accErrors
          })
        }

        return (
          <Fragment key={firstMsgId}>
            {blocks.map((block, blockIdx) => {
              const message = block.message
              const parts = block.parts
              const botTime = message && block.isLastMsg ? formatBubbleTime(message.timestamp) : null
              const visibleReasoning = showReasoning ? block.reasoning.filter(step => step.text.trim().length > 0) : []
              return (
                <Fragment key={block.key}>
                  {(block.tools.length > 0 || visibleReasoning.length > 0) && (
                    <div className="tool-standalone">
                      <ToolGroup
                        tools={block.tools}
                        reasoning={visibleReasoning}
                        showReasoning={showReasoning}
                        live={isLiveTurn && blockIdx === blocks.length - 1}
                      />
                    </div>
                  )}
                  {message && parts.map((part, i) => {
                    const media = splitMedia(part.text)
                    const hasMediaAttachments = media.attachments.length > 0 || (message.attachments && message.attachments.length > 0)
                    const segments = splitPreviewSegments(media.text)
                    const lastTextIdx = segments.reduce((acc, s, idx) => (s.kind === 'text' ? idx : acc), -1)
                    const isLastPart = i === parts.length - 1
                    return (
                      <Fragment key={i}>
                        {segments.map((seg, segIdx) => {
                          if (seg.kind === 'preview') {
                            return (
                              <div className="preview-standalone" key={`p-${segIdx}`}>
                                <HtmlPreviewBlock text={seg.text} />
                              </div>
                            )
                          }
                          const showAttach = hasMediaAttachments && segIdx === lastTextIdx
                          const showTime = Boolean(botTime && isLastPart && segIdx === lastTextIdx)
                          const displayText = memoryUpdates ? seg.text : stripMemoryNotes(seg.text)
                          if (!displayText.trim() && !showAttach) return null
                          const links = linkPreviews && displayText.trim() ? extractPreviewLinks(displayText) : []
                          return (
                            <article className={`bubble ${message.role}`} data-msg-id={message.id} key={`t-${segIdx}`}>
                              <MessageActions
                                id={`${message.id}:${i}:${segIdx}`}
                                role="assistant"
                                text={displayText}
                                onRetry={prevUserText ? () => onRetry(prevUserText) : undefined}
                                retryDisabled={retryDisabled}
                              />
                              {displayText.trim() && (
                                <AssistantContent text={displayText} style={responseStyle} streaming={isLiveTurn} onAsk={onAsk} />
                              )}
                              {links.length > 0 && (
                                <div className="link-preview-list">
                                  {links.map(link => (
                                    <RichLinkPreviewCard
                                      key={link.url}
                                      url={link.url}
                                      onOpen={u => void window.icyteru.openExternal(u)}
                                    />
                                  ))}
                                </div>
                              )}
                              {showAttach && media.attachments.length > 0 && (
                                <div className="incoming-attachments">
                                  {media.attachments.map(attachment => (
                                    <MediaAttachment key={attachment.path} path={attachment.path} name={attachment.name} image={attachment.image} />
                                  ))}
                                </div>
                              )}
                              {showAttach && message.attachments && message.attachments.length > 0 && (
                                <div className="incoming-attachments outgoing-attachments">
                                  {message.attachments.map(attachment => (
                                    <MediaAttachment
                                      key={`${message.id}:${attachment.name}`}
                                      path=""
                                      name={attachment.name}
                                      image={attachment.image}
                                      src={attachment.dataUrl}
                                    />
                                  ))}
                                </div>
                              )}
                              {showTime && botTime && (
                                <time className="bubble-time" dateTime={botTime.iso} title={botTime.full}>
                                  {botTime.short}
                                </time>
                              )}
                            </article>
                          )
                        })}
                        {lastTextIdx === -1 && hasMediaAttachments && (
                          <article className={`bubble ${message.role}`}>
                            <MessageActions id={`${message.id}:${i}:att`} role="assistant" text="" />
                            {media.attachments.length > 0 && (
                              <div className="incoming-attachments">
                                {media.attachments.map(attachment => (
                                  <MediaAttachment key={attachment.path} path={attachment.path} name={attachment.name} image={attachment.image} />
                                ))}
                              </div>
                            )}
                            {message.attachments && message.attachments.length > 0 && (
                              <div className="incoming-attachments outgoing-attachments">
                                {message.attachments.map(attachment => (
                                  <MediaAttachment
                                    key={`${message.id}:${attachment.name}`}
                                    path=""
                                    name={attachment.name}
                                    image={attachment.image}
                                    src={attachment.dataUrl}
                                  />
                                ))}
                              </div>
                            )}
                          </article>
                        )}
                      </Fragment>
                    )
                  })}
                  {block.errors.map((errText, errIdx) => (
                    <p className="inline-error standalone-error" key={`err-${errIdx}`}>{errText}</p>
                  ))}
                </Fragment>
              )
            })}
            {(() => {
              const todos = extractTodoItems(turnTools)
              return todos.length > 0 ? <div className="tool-todo-standalone"><TodoChecklist todos={todos} /></div> : null
            })()}
            {(() => {
              const turnSubagents = extractTurnSubagents(turnTools, liveSubagents)
              if (!turnSubagents.length) return null
              // Show the card while the children work too: hiding it until every task finished
              // left the turn with no sign that work was delegated at all.
              const totalTools = turnSubagents.reduce((sum, s) => sum + s.toolCount, 0)
              return (
                <div className="subagent-history-card">
                  <div className="subagent-history-head">
                    <span className="subagent-history-title">
                      <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                        <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
                        <circle cx="9" cy="7" r="4" />
                        <path d="M22 21v-2a4 4 0 0 0-3-3.87" />
                        <path d="M16 3.13a4 4 0 0 1 0 7.75" />
                      </svg>
                      <span>
                        {turnSubagents.length} subagent{turnSubagents.length === 1 ? '' : 's'}
                        {totalTools > 0 ? ` · ${totalTools} tools` : ''}
                      </span>
                    </span>
                    <button
                      type="button"
                      className="subagent-history-open"
                      onClick={() => onInspectSubagent(turnSubagents[0].id)}
                    >
                      View work →
                    </button>
                  </div>
                  <div className="subagent-history-rows">
                    {turnSubagents.map((sub: SubagentRecord) => {
                      const failed = /fail|error|timeout|cancel|interrupt/i.test(sub.status)
                      return (
                        <button
                          key={sub.id}
                          type="button"
                          className="subagent-history-row"
                          onClick={() => onInspectSubagent(sub.id)}
                        >
                          <span className="subagent-history-row-left">
                            <span className={`subagent-dot ${sub.running ? 'running' : failed ? 'failed' : 'done'}`} aria-hidden="true" />
                            <span className="subagent-history-goal">{sub.goal}</span>
                          </span>
                          <span className="subagent-history-meta">
                            {sub.running ? 'Working…' : sub.toolCount > 0 ? `${sub.toolCount} tools` : sub.status}
                          </span>
                        </button>
                      )
                    })}
                  </div>
                </div>
              )
            })()}
          </Fragment>
        )
      })}
      {showRetained && retainedTodo && (
        <div className="tool-todo-standalone retained-todo">
          <TodoChecklist todos={retainedTodo.todos} />
        </div>
      )}
    </>
  )
})

/** Prompt-cache warmth as a thermometer: the mercury follows the time left in the tier. */
function CacheMeter({ warmUntil, tier, confidence, warmingOff = false, readTokens }: {
  warmUntil: number
  tier?: string
  confidence?: string
  warmingOff?: boolean
  readTokens?: number
}) {
  const windowSecs = tier === '5m' ? 300 : 3600
  const left = Math.max(0, warmUntil - Date.now() / 1000)
  const ratio = Math.max(0.05, Math.min(1, left / windowSecs))
  const time = left >= 3600 ? `${(left / 3600).toFixed(1)}h` : `${Math.max(1, Math.round(left / 60))}m`
  const mercuryBottom = 11.6
  const mercuryTop = mercuryBottom - 8.2 * ratio
  const tokens = readTokens == null ? '' : readTokens >= 1e6 ? `${(readTokens / 1e6).toFixed(1)}M` : readTokens >= 1e3 ? `${Math.round(readTokens / 1e3)}k` : String(readTokens)
  return (
    <p
      className={`session-cache${warmingOff ? ' off' : ''}`}
      title={`Prompt cache window · tier ${tier || 'unknown'} · confidence ${confidence || 'unknown'}`}
    >
      <svg width="18" height="18" viewBox="0 0 16 16" aria-hidden="true">
        <path d="M6.6 2.4a1.4 1.4 0 0 1 2.8 0v6.2a2.7 2.7 0 1 1-2.8 0Z" fill="none" stroke="currentColor" strokeWidth="1.2" strokeLinejoin="round" />
        <rect x="7.25" y={mercuryTop} width="1.5" height={mercuryBottom - mercuryTop + 0.6} rx="0.75" fill="currentColor" />
        <circle cx="8" cy="12.1" r="1.6" fill="currentColor" />
      </svg>
      <span>
        <strong>Prompt cache:</strong> {warmingOff ? 'keep-alive off' : `warm ~${time}`}
        {tier ? ` · ${tier} tier` : ''}{tokens ? ` · ${tokens} read` : ''}
      </span>
    </p>
  )
}

type PhaseKind = 'thinking' | 'working' | 'writing' | 'replying'

/** The phase marks as SVGs: emoji rendered differently on every platform. */
function PhaseIcon({ kind }: { kind: PhaseKind }) {
  const common = {
    width: 14, height: 14, viewBox: '0 0 16 16', fill: 'none', stroke: 'currentColor',
    strokeWidth: 1.4, strokeLinecap: 'round' as const, strokeLinejoin: 'round' as const, 'aria-hidden': true
  }
  if (kind === 'thinking') {
    return (
      <svg {...common}>
        <path d="M7.4 1.9 8.7 5.5l3.6 1.3-3.6 1.3-1.3 3.6-1.3-3.6L2.5 6.8l3.6-1.3 1.3-3.6Z" />
        <path d="M12.6 10.9l.6 1.5 1.5.6-1.5.6-.6 1.5-.6-1.5-1.5-.6 1.5-.6.6-1.5Z" />
      </svg>
    )
  }
  if (kind === 'writing') {
    return (
      <svg {...common}>
        <path d="M10.8 2.4 13.6 5.2 5.9 12.9l-3.4.6.6-3.4Z" />
        <path d="M9.4 3.8l2.8 2.8" />
      </svg>
    )
  }
  if (kind === 'working') {
    return (
      <svg {...common}>
        <path d="M5.6 3.1 2.7 6l2.9 2.9" />
        <path d="M2.7 6h6.1c2.6 0 4.2 1.6 4.6 4.1" />
        <circle cx="13.6" cy="11.9" r="1.2" />
      </svg>
    )
  }
  return (
    <svg {...common}>
      <path d="M2.6 3.6h10.8v6.6H6.4L3.7 12.6v-2.4H2.6Z" />
      <path d="M5 6.3h6M5 8.4h4" />
    </svg>
  )
}

function WorkingPhase({ startedAt, icon, label }: { startedAt: number | null; icon: PhaseKind; label: string }) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!startedAt) return
    setNow(Date.now())
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [startedAt])
  const seconds = startedAt ? Math.max(0, Math.floor((now - startedAt) / 1000)) : 0
  const displayLabel = label.replace(/[.…]+$/, '')
  return (
    <p className="working">
      <span className="working-emoji" aria-hidden="true"><PhaseIcon kind={icon} /></span>
      <span>
        {displayLabel}
        <span className="thinking-dots" aria-hidden="true"><i>.</i><i>.</i><i>.</i></span>
        <span className="tok-elapsed">{seconds}s</span>
      </span>
    </p>
  )
}

function ToolStatus({ running }: { running: boolean }) {
  return <span className={`tool-status ${running ? 'running' : 'done'}`} role="img" aria-label={running ? 'Running' : 'Done'}>{running ? null : '✓'}</span>
}


function toolDuration(tool: ToolCall, now: number): number {
  if (!tool.startedAt) return 0
  const end = tool.finishedAt || (tool.status === 'running' ? now : tool.startedAt)
  return Math.max(0, Math.round((end - tool.startedAt) / 1000))
}

function durationLabel(seconds: number): string {
  if (seconds < 60) return `${seconds} ${seconds === 1 ? 'sec' : 'secs'}`
  const minutes = Math.floor(seconds / 60)
  return `${minutes}m ${seconds % 60}s`
}

function toolSummary(tools: ToolCall[], running: boolean, now: number, reasoningCount = 0): string {
  const count = tools.length
  if (!count && reasoningCount) return 'Thought process'
  const started = tools.map(tool => tool.startedAt).filter((value): value is number => typeof value === 'number')
  const finished = tools.map(tool => tool.finishedAt).filter((value): value is number => typeof value === 'number')
  if (!started.length) return count === 1 ? '1 tool call' : `${count} tool calls`
  const elapsed = Math.max(0, Math.round(((running ? now : Math.max(...finished, ...started)) - Math.min(...started)) / 1000))
  const noun = count === 1 ? 'tool' : 'tools'
  return `${running ? 'Working' : 'Worked'} for ${durationLabel(elapsed)} · ${count} ${noun}`
}

function toolLabel(name: string): string {
  const key = name.toLowerCase().replace(/[_-]+/g, '')
  if (['terminal', 'bash', 'shell', 'runcommand'].includes(key)) return 'Ran command'
  if (key === 'executecode') return 'Ran code'
  if (key === 'clarify') return 'Clarify'
  if (key === 'patch') return 'Patch'
  if (key === 'writefile') return 'Write file'
  if (key === 'editfile') return 'Edit file'
  if (key === 'readfile') return 'Read file'
  if (key === 'searchfiles') return 'Searched files'
  if (key === 'websearch') return 'Web search'
  if (key === 'webextract') return 'Read web page'
  if (key === 'visionanalyze') return 'Looked at image'
  if (key === 'memory') return 'Memory'
  if (key === 'cronjobmanage') return 'Scheduled job'
  if (key === 'todolist') return 'Todo list'
  if (key === 'processmanage') return 'Process'
  if (key === 'delegatetask') return 'Subagent'
  if (key === 'imagegenerate') return 'Image'
  if (['skillslist', 'skillview', 'skillmanage'].includes(key)) return 'Skills'
  return name.replace(/[_-]+/g, ' ')
}

function toolPreviewText(tool: ToolCall): string {
  return toolDisplayText(tool).slice(0, 110)
}

function ToolGroup({ tools, reasoning = [], showReasoning = false, live = false }: {
  tools: ToolCall[]
  reasoning?: ReasoningStep[]
  showReasoning?: boolean
  live?: boolean
}) {
  const [open, setOpen] = useState(() => live && showReasoning && reasoning.length > 0)
  const caretTouched = useRef(false)
  const prevLive = useRef(live)
  useEffect(() => {
    if (!caretTouched.current && live && showReasoning && reasoning.length > 0) {
      setOpen(true)
    } else if (prevLive.current && !live && !caretTouched.current) {
      setOpen(false)
    }
    prevLive.current = live
  }, [live, showReasoning, reasoning.length])
  const [now, setNow] = useState(() => Date.now())
  const running = live || tools.some(tool => tool.status === 'running')
  useEffect(() => {
    if (!running) return
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [running])
  useEffect(() => {
    if (!running) setNow(Date.now())
  }, [running])
  const steps = showReasoning ? reasoning.filter(step => step.text.trim().length > 0) : []
  if (tools.length === 0 && steps.length === 0) return null
  const rows: ReactNode[] = []
  let stepIndex = 0
  for (let index = 0; index <= tools.length; index += 1) {
    while (stepIndex < steps.length && steps[stepIndex].afterTools <= index) {
      const isLast = stepIndex === steps.length - 1
      rows.push(<ReasoningRow key={`reasoning-${stepIndex}`} step={steps[stepIndex]} live={live && isLast} />)
      stepIndex += 1
    }
    if (index < tools.length) rows.push(<ToolRow key={tools[index].id} tool={tools[index]} now={now} />)
  }
  // Any trailing step whose afterTools exceeded this block's tool count (e.g. split turn)
  // still renders instead of leaving an expanded "Thought process" pill empty.
  while (stepIndex < steps.length) {
    const isLast = stepIndex === steps.length - 1
    rows.push(<ReasoningRow key={`reasoning-${stepIndex}`} step={steps[stepIndex]} live={live && isLast} />)
    stepIndex += 1
  }
  return (
    <div className={`tools ${running ? 'running' : 'done'} ${open ? 'expanded' : ''}`}>
      <button
        className="tool-toggle"
        onClick={() => { caretTouched.current = true; setOpen(value => !value) }}
        type="button"
        aria-expanded={open}
      >
        <span className="tool-summary-icon" aria-hidden="true">
          {running ? <span className="tool-status running" /> : <span className="tool-check">✓</span>}
        </span>
        <span className="tool-summary-text">{toolSummary(tools, running, now, steps.length)}</span>
        <span className="tool-caret" aria-hidden="true">{open ? '⌃' : '⌄'}</span>
      </button>
      {open && (
        <div className="tool-list">
          {rows}
        </div>
      )}
    </div>
  )
}

function TodoChecklist({ todos }: { todos: Array<{ id: string; label: string; status: 'done' | 'running' | 'pending' }> }) {
  return (
    <div className="tool-todo" role="list" aria-label="Task steps">
      <ul className="tool-todo-list">
        {todos.map(item => (
          <li key={item.id} className={`tool-todo-item ${item.status}`} role="listitem">
            <span className="tool-todo-mark" aria-hidden="true">
              {item.status === 'done' ? (
                <svg width="15" height="15" viewBox="0 0 16 16" fill="none">
                  <circle cx="8" cy="8" r="6.25" stroke="currentColor" strokeWidth="1.25" />
                  <path d="M5.4 8.2 7.15 9.95 10.75 6.35" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
              ) : item.status === 'running' ? (
                <svg className="tool-todo-spinner" width="15" height="15" viewBox="0 0 16 16" fill="currentColor">
                  <circle cx="5.2" cy="5.2" r="1.65" className="d1" />
                  <circle cx="10.8" cy="5.2" r="1.65" className="d2" />
                  <circle cx="10.8" cy="10.8" r="1.65" className="d3" />
                  <circle cx="5.2" cy="10.8" r="1.65" className="d4" />
                </svg>
              ) : (
                <svg width="15" height="15" viewBox="0 0 16 16" fill="none">
                  <circle cx="8" cy="8" r="6.25" stroke="currentColor" strokeWidth="1.25" />
                </svg>
              )}
            </span>
            <span className="tool-todo-label">{item.label}</span>
          </li>
        ))}
      </ul>
    </div>
  )
}

function ReasoningRow({ step, live = false }: { step: ReasoningStep; live?: boolean }) {
  const [open, setOpen] = useState(live)
  useEffect(() => {
    if (live) setOpen(true)
    else setOpen(false)
  }, [live])
  const clean = step.text.trim()
  if (!clean) return null
  return (
    <div className={open ? 'reasoning-step-block open' : 'reasoning-step-block'}>
      <button onClick={() => setOpen(value => !value)} type="button" className="reasoning-toggle" aria-expanded={open}>
        <span>{live ? 'Thinking' : 'Thought'}</span>
        <span className="reasoning-chevron" aria-hidden="true">{open ? '⌄' : '›'}</span>
      </button>
      <div className={open ? 'reasoning-text' : 'reasoning-text clamped'}>
        {clean}
      </div>
    </div>
  )
}

type ToolGlyphKind = 'terminal' | 'edit' | 'file' | 'files' | 'search' | 'globe' | 'eye' | 'brain' | 'clock' | 'question' | 'image' | 'checklist' | 'tools'

/** Which glyph a tool row shows: the same families the Hermes webapp's TOOL_META uses. */
function toolGlyphKind(name: string): ToolGlyphKind {
  const key = name.toLowerCase().replace(/[_-]+/g, '')
  if (['terminal', 'bash', 'shell', 'runcommand', 'executecode', 'processmanage'].includes(key)) return 'terminal'
  if (['patch', 'writefile', 'editfile'].includes(key)) return 'edit'
  if (key === 'readfile') return 'file'
  if (['listfiles', 'searchfiles'].includes(key)) return 'files'
  if (['websearch', 'sessionsearchrecall', 'skillview', 'skillslist', 'skillmanage'].includes(key)) return 'search'
  if (['webextract', 'browserexec', 'browsercdp', 'browsernavigate', 'browserclick'].includes(key)) return 'globe'
  if (['visionanalyze', 'museedit'].includes(key)) return 'eye'
  if (key === 'memory') return 'brain'
  if (['cronjobmanage', 'todo', 'todolist'].includes(key)) return 'clock'
  if (['clarify', 'askuser'].includes(key)) return 'question'
  if (['imagegenerate', 'imggenerate'].includes(key)) return 'image'
  if (key === 'delegatetask') return 'tools'
  return 'tools'
}

function ToolIcon({ name }: { name: string }) {
  const kind = toolGlyphKind(name)
  return (
    <svg viewBox="0 0 24 24" width="14" height="14" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
      {kind === 'terminal' && <><rect x="3" y="4" width="18" height="16" rx="2" /><path d="M7 9l3 3-3 3M12 15h5" /></>}
      {kind === 'edit' && <><path d="M5 4h9l4 4v12H5z" strokeLinejoin="round" /><path d="M14 4v5h5M8 13h7M8 17h5" /></>}
      {kind === 'file' && <><path d="M6 3h8l4 4v14H6z" strokeLinejoin="round" /><path d="M14 3v5h5" /></>}
      {kind === 'files' && <><path d="M4 6h10l3 3v10H4z" strokeLinejoin="round" /><path d="M8 3h8l3 3M7 12h7M7 16h5" /></>}
      {kind === 'search' && <><circle cx="10.5" cy="10.5" r="5.5" /><path d="M15 15l5 5" /></>}
      {kind === 'globe' && <><circle cx="12" cy="12" r="9" /><path d="M3 12h18M12 3c3 3.2 3 14.8 0 18M12 3c-3 3.2-3 14.8 0 18" /></>}
      {kind === 'eye' && <><path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12Z" /><circle cx="12" cy="12" r="3" /></>}
      {kind === 'brain' && <><path d="M9.5 4a3 3 0 0 0-3 3 3 3 0 0 0-1.5 5.6A3 3 0 0 0 8 18a2.8 2.8 0 0 0 4 1.6V5.4A2.4 2.4 0 0 0 9.5 4Z" strokeLinejoin="round" /><path d="M14.5 4a3 3 0 0 1 3 3 3 3 0 0 1 1.5 5.6A3 3 0 0 1 16 18a2.8 2.8 0 0 1-4 1.6" strokeLinejoin="round" /></>}
      {kind === 'clock' && <><circle cx="12" cy="12" r="9" /><path d="M12 7v5l3.5 2" /></>}
      {kind === 'question' && <><path d="M4 5h16v10H9l-5 4z" strokeLinejoin="round" /><path d="M9.5 8.5a2.5 2.5 0 1 1 3.5 2.3c-.7.4-1 .8-1 1.7M12 14.6v.1" /></>}
      {kind === 'image' && <><rect x="3" y="4" width="18" height="16" rx="2" /><circle cx="8.5" cy="9" r="1.5" /><path d="M4 17l5-5 4 4 3-3 4 4" /></>}
      {kind === 'checklist' && <><path d="M9 6h11M9 12h11M9 18h11" /><path d="M4 6l1.5 1.5L8 5M4 12l1.5 1.5L8 11M4 18l1.5 1.5L8 17" /></>}
      {kind === 'tools' && <><path d="M14.5 4.5l5 5-9.5 9.5H5v-5z" strokeLinejoin="round" /><path d="M12.5 6.5l5 5" /></>}
    </svg>
  )
}

function ToolRow({ tool, now }: { tool: ToolCall; now: number }) {
  const [open, setOpen] = useState(false)
  const elapsed = toolDuration(tool, now)
  const preview = toolPreviewText(tool)
  const diff = tool.status === 'done' ? toolDiffStats(tool) : null
  return (
    <div className={`tool ${tool.status === 'running' ? 'running' : 'done'}`}>
      <button onClick={() => setOpen(value => !value)} type="button" aria-expanded={open}>
        <span className="tool-row-icon" aria-hidden="true"><ToolIcon name={tool.name} /></span>
        <strong>{toolLabel(tool.name)}</strong>
        {preview && <span className="tool-row-preview">{preview}</span>}
        {diff && (
          <span className="tool-row-diff" aria-label={`${diff.added} baris ditambah, ${diff.removed} dihapus`}>
            {diff.added > 0 && <span className="add">+{diff.added}</span>}
            {diff.removed > 0 && <span className="del">−{diff.removed}</span>}
          </span>
        )}
        <span className="tool-row-time">{tool.status === 'running' ? <ToolStatus running /> : elapsed > 0 ? durationLabel(elapsed) : null}</span>
        <span className="tool-row-caret" aria-hidden="true">{open ? '⌃' : '⌄'}</span>
      </button>
      {open && (
        <div className="tool-body">
          {tool.argsText && <pre>{tool.argsText}</pre>}
          {tool.resultText && <pre>{tool.resultText}</pre>}
          {(() => {
            const previewCall = extractDesktopPreviewCall(tool)
            if (!previewCall) return null
            return (
              <button
                type="button"
                className="tool-open-preview"
                onClick={() => window.icyteru.openDesktopPreview?.(previewCall.url, previewCall.label)}
              >
                <span aria-hidden="true">▣</span> Open preview{previewCall.label ? `: ${previewCall.label}` : ''}
              </button>
            )
          })()}
        </div>
      )}
    </div>
  )
}

function subagentStatusText(subagent: SubagentProgress): string {
  if (subagent.status === 'completed') return 'Completed'
  if (subagent.status === 'failed' || subagent.status === 'error') return 'Failed'
  if (subagent.status === 'timeout' || subagent.status === 'timed_out') return 'Timed out'
  if (['cancelled', 'canceled', 'stopped', 'interrupted'].includes(subagent.status)) return 'Stopped'
  if (subagent.status === 'queued') return 'Queued'
  if (subagent.activity === 'thinking') return 'Thinking'
  if (subagent.activity === 'tool') return subagent.toolName ? `Using ${subagent.toolName}` : 'Using tools'
  if (subagent.activity === 'progress') return 'Working'
  return 'Running'
}

function SubagentGroup({ subagents }: { subagents: SubagentProgress[] }) {
  const [open, setOpen] = useState(false)
  const sakugaOn = useSakugaEnabled()
  const [responseStyle, setResponseStyleState] = useState<ResponseStyle>(getResponseStyle)
  const [linkPreviews, setLinkPreviewsState] = useState<boolean>(getLinkPreviews)
  const [memoryUpdates, setMemoryUpdatesState] = useState<boolean>(getMemoryUpdates)
  useEffect(() => {
    const syncStyle = () => setResponseStyleState(getResponseStyle())
    const syncLinks = () => setLinkPreviewsState(getLinkPreviews())
    const syncMem = () => setMemoryUpdatesState(getMemoryUpdates())
    window.addEventListener(RESPONSE_STYLE_EVENT, syncStyle)
    window.addEventListener(LINK_PREVIEWS_EVENT, syncLinks)
    window.addEventListener(MEMORY_UPDATES_EVENT, syncMem)
    return () => {
      window.removeEventListener(RESPONSE_STYLE_EVENT, syncStyle)
      window.removeEventListener(LINK_PREVIEWS_EVENT, syncLinks)
      window.removeEventListener(MEMORY_UPDATES_EVENT, syncMem)
    }
  }, [])
  const live = subagents.filter(item => !isTerminalSubagentStatus(item.status))
  if (live.length === 0) return null
  const active = [...live].sort((a, b) => b.updatedAt - a.updatedAt)[0]
  const batchTotal = Math.max(1, ...subagents.map(item => item.taskCount || 1), subagents.length)
  const batchIndex = Math.min(batchTotal, Math.max(1, ...subagents.map(item => (item.taskIndex || 0) + 1)))
  const percent = Math.round((batchIndex / batchTotal) * 100)
  const completedCount = subagents.filter(item => isTerminalSubagentStatus(item.status)).length
  const sakugaValue = batchTotal > 1
    ? Math.min(0.95, Math.max(0.18, (completedCount + 0.5) / batchTotal))
    : Math.min(0.92, 0.22 + (1 - Math.exp(-(active.toolCount || 0) / 5)) * 0.7)

  return (
    <div className="tools subagent-group">
      <button className="tool-toggle subagent-toggle" onClick={() => setOpen(value => !value)} type="button">
        <span>{open ? '▾' : '▸'}</span>
        <ToolStatus running />
        <span>{live.length} subagent{live.length === 1 ? '' : 's'}</span>
      </button>
      <div className="subagent-detail">
        <div className="subagent-detail-head">
          <span className="subagent-kicker">SUBAGENT</span>
          <span className="subagent-status">{subagentStatusText(active)}</span>
        </div>
        <p className="subagent-goal">{active.goal}</p>
        {active.activity === 'tool' && active.lastText && (
          <p className="subagent-line">{active.lastText}</p>
        )}
        {sakugaOn ? (
          <SakugaProgressBar
            value={sakugaValue}
            label={`${batchIndex} of ${batchTotal} subagent tasks`}
            doneLabel="Done ✓"
          />
        ) : (
          <div className="subagent-progress" aria-label={`${batchIndex} of ${batchTotal} subagent tasks`}>
            <span style={{ width: `${percent}%` }} />
          </div>
        )}
        <div className="subagent-foot">
          <span>{batchIndex}/{batchTotal}</span>
          <span>Running {live.length} subagent{live.length === 1 ? '' : 's'}</span>
        </div>
      </div>
      {open && (
        <div className="subagent-list">
          {subagents.map(item => (
            <div className="tool subagent-row" key={item.id}>
              <div className="subagent-row-head">
                <ToolStatus running={!isTerminalSubagentStatus(item.status)} />
                <strong>{item.goal}</strong>
                <span className="subagent-row-status">{subagentStatusText(item)}</span>
              </div>
              {item.toolCount > 0 && (
                <span className="subagent-row-meta">{item.toolCount} tool {item.toolCount === 1 ? 'call' : 'calls'}</span>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

function connectionStateWord(target: ConnectionTarget): string {
  switch (target.state) {
    case 'connected': return 'tersambung'
    case 'skipped': return 'dilewati'
    case 'failed': return 'gagal'
    case 'expired': return 'kedaluwarsa'
    case 'initiated': return 'menunggu otorisasi'
    case 'not_connected': return 'belum tersambung'
    default: return 'menunggu'
  }
}

/** The `manage_connections` card: every row is the gateway's own snapshot, so this only shows
 *  state and answers — it never assumes a row is connected. */
function ConnectionPrompt({ card }: { card: NonNullable<Snapshot['connectionCard']> }) {
  const [busy, setBusy] = useState('')
  const [note, setNote] = useState('')
  const [hidden, setHidden] = useState('')
  // Credential values live here until the user submits them: they ride connection.respond
  // straight to the gateway, never the transcript.
  const [env, setEnv] = useState<Record<string, Record<string, string>>>({})
  // Continue with rows still waiting settles the operation without connecting anything, so it
  // takes a second click: the first one says what is about to happen.
  const [confirmContinue, setConfirmContinue] = useState(false)
  // Lanjut only appears once the user has opened a link: the card reads as one ordered flow
  // (Buka → otorisasi → Lanjut), not three equally valid buttons.
  const [opened, setOpened] = useState(false)
  if (hidden === card.opId) return null
  const waiting = card.targets.filter(targetNeedsUser)

  useEffect(() => {
    // A browser leg can finish the work without this card hearing an update, and the gateway
    // reaps a settled operation — so ask while it is answerable, and close when it is gone.
    if (card.settled || !waiting.length) return
    const timer = window.setInterval(() => void window.icyteru.refreshConnectionCard(card.opId), 4000)
    return () => window.clearInterval(timer)
  }, [card.opId, card.settled, waiting.length])

  function envValue(target: string, field: string, fallback = ''): string {
    return env[target]?.[field] ?? fallback
  }

  function setEnvValue(target: string, field: string, value: string) {
    setEnv(previous => ({ ...previous, [target]: { ...previous[target], [field]: value } }))
  }

  async function send(
    targets: Array<{ name: string; status: 'approved' | 'skipped'; env?: Record<string, string> }>,
    settledBy?: 'continue',
    key = 'send'
  ) {
    if (busy) return
    setBusy(key)
    setNote('')
    try {
      await window.icyteru.respondConnection(card.opId, targets, settledBy)
    } catch (error) {
      const message = error instanceof Error ? error.message : 'Tidak bisa mengirim jawaban.'
      if (/no open operation|no such operation|not found|expired/i.test(message)) {
        // Nothing left to answer: the operation settled while the card sat open.
        window.icyteru.dismissConnectionCard(card.opId)
        return
      }
      setNote(message)
    } finally {
      setBusy('')
    }
  }

  return (
    <div className="connection-card" role="group" aria-label="Connections">
      <div className="connection-head">
        <span className="connection-title">Connections</span>
        <span className="connection-meta">
          {waiting.length ? `${waiting.length} perlu tindakan` : 'semua selesai'}
        </span>
        <button className="conn-close" type="button" title="Sembunyikan" aria-label="Sembunyikan" onClick={() => setHidden(card.opId)}>×</button>
      </div>
      <ul className="connection-rows">
        {card.targets.map(target => {
          const isWaiting = target.state === 'initiated' || target.state === 'pending' || target.state === 'not_connected'
          const isDone = target.state === 'connected'
          const isFailed = target.state === 'failed' || target.state === 'expired'
          return (
            <li key={target.name} className={`connection-row is-${target.state}`}>
              <span className="connection-mark" aria-hidden="true">
                {isWaiting ? (
                  <svg className="tool-todo-spinner connection-spinner" width="14" height="14" viewBox="0 0 16 16" fill="currentColor">
                    <circle cx="5.2" cy="5.2" r="1.65" className="d1" />
                    <circle cx="10.8" cy="5.2" r="1.65" className="d2" />
                    <circle cx="10.8" cy="10.8" r="1.65" className="d3" />
                    <circle cx="5.2" cy="10.8" r="1.65" className="d4" />
                  </svg>
                ) : isDone ? (
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="none">
                    <circle cx="8" cy="8" r="6.25" stroke="currentColor" strokeWidth="1.3" />
                    <path d="M5.4 8.2 7.15 9.95 10.75 6.35" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round" />
                  </svg>
                ) : isFailed ? (
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="none">
                    <circle cx="8" cy="8" r="6.25" stroke="currentColor" strokeWidth="1.3" />
                    <path d="M5.8 5.8 10.2 10.2M10.2 5.8 5.8 10.2" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" />
                  </svg>
                ) : (
                  <span className="connection-dot" />
                )}
              </span>
              <div className="connection-text">
                <div className="connection-line">
                  <span className="connection-name">
                    {target.name}{target.alias ? ` · ${target.alias}` : ''}
                  </span>
                  <span className="connection-sep" aria-hidden="true">·</span>
                  <span className="connection-state">{connectionStateWord(target)}</span>
                </div>
                {target.detail && <span className="connection-detail">{target.detail}</span>}
                {target.requiredEnv?.length ? (
                  <div className="connection-env">
                    {target.requiredEnv.map(field => (
                      <label key={field.name} className="connection-field">
                        <span>{field.prompt || field.name}</span>
                        <input
                          className="connection-input"
                          type={field.secret ? 'password' : 'text'}
                          autoComplete="off"
                          spellCheck={false}
                          value={envValue(target.name, field.name, field.default)}
                          onChange={event => setEnvValue(target.name, field.name, event.target.value)}
                        />
                      </label>
                    ))}
                  </div>
                ) : null}
                {target.instructions && <span className="connection-detail">{target.instructions}</span>}
              </div>
              <div className="connection-actions">
                {target.connectUrl && targetNeedsUser(target) && !card.settled && (
                  <button
                    className="conn-btn primary"
                    type="button"
                    onClick={() => {
                      setOpened(true)
                      void window.icyteru.openExternal(target.connectUrl as string)
                        .catch(() => setNote('Tidak bisa membuka tautan itu.'))
                    }}
                  >
                    {target.action === 'install' ? 'Install' : target.action === 'enable' ? 'Aktifkan' : 'Buka'}
                  </button>
                )}
                {target.requiredEnv?.length && !card.settled ? (
                  <button
                    className="conn-btn primary"
                    type="button"
                    disabled={busy !== '' || target.requiredEnv.some(field => field.required
                      && !envValue(target.name, field.name, field.default).trim())}
                    onClick={() => {
                      const values: Record<string, string> = {}
                      for (const field of target.requiredEnv ?? []) {
                        const value = envValue(target.name, field.name, field.default).trim()
                        if (value) values[field.name] = value
                      }
                      void send([{ name: target.name, status: 'approved', env: values }], undefined, target.name)
                    }}
                  >
                    Simpan
                  </button>
                ) : null}
                {targetNeedsUser(target) && !card.settled && (
                  <button
                    className="conn-btn ghost"
                    type="button"
                    disabled={busy !== ''}
                    onClick={() => void send([{ name: target.name, status: 'skipped' }], undefined, target.name)}
                  >
                    Lewati
                  </button>
                )}
              </div>
            </li>
          )
        })}
      </ul>
      <div className="connection-foot">
        {card.settled ? (
          <button className="conn-btn ghost" type="button" onClick={() => window.icyteru.dismissConnectionCard(card.opId)}>
            Tutup
          </button>
        ) : (opened || !waiting.length) ? (
          <button
            className="conn-btn primary"
            type="button"
            disabled={busy !== ''}
            onClick={() => {
              if (waiting.length && !confirmContinue) {
                setConfirmContinue(true)
                return
              }
              void send([], 'continue', 'continue')
            }}
          >
            Lanjut
          </button>
        ) : (
          <span className="connection-meta">Klik Buka dulu, otorisasi di browser, lalu Lanjut.</span>
        )}
        {card.settled && <span className="connection-meta">operasi selesai</span>}
        {!card.settled && confirmContinue && (
          <span className="connection-meta">Belum ada yang tersambung — klik Lanjut lagi untuk melanjutkan tanpa koneksi.</span>
        )}
        {note && <span className="connection-note">{note}</span>}
      </div>
    </div>
  )
}

function QuestionCard({ question }: { question: NonNullable<Snapshot['question']> }) {
  const [secret, setSecret] = useState('')
  const [identifier, setIdentifier] = useState('')
  const [answers, setAnswers] = useState<Record<string, string>>({})
  const [multi, setMulti] = useState<Record<string, string[]>>({})
  const [custom, setCustom] = useState<Record<string, string>>({})
  const [note, setNote] = useState('')
  const [sending, setSending] = useState(false)
  const sendingRef = useRef(false)
  const sakugaOn = useSakugaEnabled()
  const [responseStyle, setResponseStyleState] = useState<ResponseStyle>(getResponseStyle)
  const [linkPreviews, setLinkPreviewsState] = useState<boolean>(getLinkPreviews)
  const [memoryUpdates, setMemoryUpdatesState] = useState<boolean>(getMemoryUpdates)
  useEffect(() => {
    const syncStyle = () => setResponseStyleState(getResponseStyle())
    const syncLinks = () => setLinkPreviewsState(getLinkPreviews())
    const syncMem = () => setMemoryUpdatesState(getMemoryUpdates())
    window.addEventListener(RESPONSE_STYLE_EVENT, syncStyle)
    window.addEventListener(LINK_PREVIEWS_EVENT, syncLinks)
    window.addEventListener(MEMORY_UPDATES_EVENT, syncMem)
    return () => {
      window.removeEventListener(RESPONSE_STYLE_EVENT, syncStyle)
      window.removeEventListener(LINK_PREVIEWS_EVENT, syncLinks)
      window.removeEventListener(MEMORY_UPDATES_EVENT, syncMem)
    }
  }, [])
  const [sakugaButton, setSakugaButton] = useState(() => sakugaOn && Boolean(customElements.get('sakuga-button')))

  useEffect(() => {
    if (!sakugaOn) {
      setSakugaButton(false)
      return
    }
    let cancelled = false
    void ensureSakugaElement('sakuga-button').then(ready => {
      if (!cancelled) setSakugaButton(ready)
    })
    return () => {
      cancelled = true
    }
  }, [sakugaOn])

  async function send(result: unknown) {
    if (sendingRef.current) return
    sendingRef.current = true
    setSending(true)
    setNote('')
    try {
      await window.icyteru.answer(question.id, result)
    } catch (error) {
      setNote(error instanceof Error ? error.message : 'Could not send that answer.')
    } finally {
      sendingRef.current = false
      setSending(false)
    }
  }

  const hasAnswer = question.questions.some(item => {
    if (custom[item.id]?.trim()) return true
    if (item.multiSelect) return (multi[item.id] || []).length > 0
    return Boolean((answers[item.id] || '').trim())
  })

  function submitAnswers() {
    const merged: Record<string, string> = { ...answers }
    for (const [id, value] of Object.entries(custom)) {
      if (value.trim()) merged[id] = value.trim()
    }
    for (const item of question.questions) {
      if (!item.multiSelect) continue
      if (custom[item.id]?.trim()) continue
      const selected = multi[item.id] || []
      if (!selected.length) continue
      merged[item.id] = selected
        .map(choice => item.choices.indexOf(choice) + 1)
        .filter(index => index > 0)
        .join(', ')
    }
    void send({ answers: merged, outcome: 'submitted' })
  }
  const saveLogin = question.vault?.kind === 'save_login'
  const secretPlaceholder = question.vault?.kind === 'code' ? 'One-time code' : 'Master password'

  return (
    <section className="question">
      <h2>{question.title}</h2>
      {question.body && question.body !== question.questions[0]?.question && <p className="question-body">{question.body}</p>}
      {question.choices.length > 0 && (
        <div className="row">
          {question.choices.map(choice => (
            <button key={choice} className={choice === 'deny' ? 'ghost' : 'solid'} disabled={sending} onClick={() => void send({ choice })} type="button">
              {approvalLabel(choice)}
            </button>
          ))}
        </div>
      )}
      {question.questions.map(item => (
        <div className="clarify" key={item.id}>
          <p>{item.question}</p>
          <div className="row">
            {item.choices.map(choice => {
              const picked = item.multiSelect
                ? (multi[item.id] || []).includes(choice)
                : answers[item.id] === choice
              return (
                <button
                  key={choice}
                  className={picked ? 'solid picked' : 'ghost'}
                  aria-pressed={picked}
                  onClick={() => {
                    if (!item.multiSelect) {
                      setAnswers(current => ({ ...current, [item.id]: choice }))
                      return
                    }
                    setMulti(current => {
                      const selected = current[item.id] || []
                      const next = selected.includes(choice)
                        ? selected.filter(value => value !== choice)
                        : [...selected, choice]
                      return { ...current, [item.id]: next }
                    })
                  }}
                  type="button"
                >
                  {picked ? `✓ ${choice}` : choice}
                </button>
              )
            })}
          </div>
          {item.choices.length === 0 && (
            <input
              value={answers[item.id] || ''}
              onChange={event => setAnswers(current => ({ ...current, [item.id]: event.target.value }))}
            />
          )}
          <SakugaField
            className="custom-answer"
            value={custom[item.id] || ''}
            onChange={next => setCustom(current => ({ ...current, [item.id]: next }))}
            placeholder="Or type your own answer"
            label="Custom answer"
          />
        </div>
      ))}
      {question.questions.length > 0 && (
        <div className="question-actions">
          {sakugaButton ? (
            <sakuga-button
              disabled={!hasAnswer || sending}
              onClick={() => submitAnswers()}
            >
              {sending ? 'Sending…' : 'Send answers'}
            </sakuga-button>
          ) : (
            <button
              className="solid"
              disabled={!hasAnswer || sending}
              aria-busy={sending}
              onClick={() => submitAnswers()}
              type="button"
            >
              {sending ? 'Sending…' : 'Send answers'}
            </button>
          )}
        </div>
      )}
      {saveLogin && (
        <form
          className="vault-fields"
          onSubmit={event => {
            event.preventDefault()
            const login = identifier.trim()
            if (!login || !secret) return
            void send({ value: JSON.stringify({ identifier: login, password: secret }) })
          }}
        >
          <label>
            <span>Email, phone, or username</span>
            <input
              value={identifier}
              onChange={event => setIdentifier(event.target.value)}
              autoComplete="username"
              placeholder="Email, phone, or username"
            />
          </label>
          <label>
            <span>Password</span>
            <input
              type="password"
              value={secret}
              onChange={event => setSecret(event.target.value)}
              autoComplete="current-password"
              placeholder="Password"
            />
          </label>
          <div className="row">
            <button className="solid" type="submit" disabled={!identifier.trim() || !secret || sending}>
              {sending ? 'Saving…' : 'Save login'}
            </button>
            <button className="ghost" onClick={() => void send({ value: '' })} disabled={sending} type="button">Skip</button>
          </div>
        </form>
      )}
      {question.secret && !saveLogin && (
        <form onSubmit={event => { event.preventDefault(); void send({ value: secret }) }}>
          <input
            type="password"
            value={secret}
            onChange={event => setSecret(event.target.value)}
            autoComplete={question.vault?.kind === 'code' ? 'one-time-code' : 'current-password'}
            placeholder={secretPlaceholder}
          />
          <div className="row">
            <button className="solid" type="submit" disabled={sending}>Send</button>
            <button className="ghost" onClick={() => void send({ value: '' })} disabled={sending} type="button">Skip</button>
          </div>
        </form>
      )}
      {note && <p className="inline-error">{note}</p>}
    </section>
  )
}

function remoteSourceLabel(sessionKey: string): string {
  if (!sessionKey) return 'another session'
  if (sessionKey.includes(':telegram:')) return 'Telegram session'
  if (sessionKey.includes(':discord:')) return 'Discord session'
  if (sessionKey.includes(':slack:')) return 'Slack session'
  if (sessionKey.includes(':detached:')) return `session ${sessionKey.split(':').pop()?.slice(0, 10) ?? ''}…`
  if (sessionKey.includes(':local:')) return 'Desktop session'
  return sessionKey.split(':').pop() || sessionKey
}

function RemoteClarifyCard({ clarify, more }: { clarify: RemoteClarify; more: number }) {
  const [picked, setPicked] = useState<string[]>([])
  const [custom, setCustom] = useState('')
  const [note, setNote] = useState('')
  const [sending, setSending] = useState(false)

  async function send(answer: string) {
    if (!answer.trim() || sending) return
    setSending(true)
    setNote('')
    try {
      await window.icyteru.answerRemoteClarify(clarify.clarifyId, answer.trim())
      setPicked([])
      setCustom('')
    } catch (error) {
      setNote(error instanceof Error ? error.message : 'Could not send that answer.')
    } finally {
      setSending(false)
    }
  }

  function toggle(choice: string) {
    if (!clarify.multiSelect) {
      setPicked([choice])
      return
    }
    setPicked(current => current.includes(choice) ? current.filter(item => item !== choice) : [...current, choice])
  }

  const selected = picked
    .map(choice => clarify.choices.indexOf(choice) + 1)
    .filter(index => index > 0)
    .join(', ')
  const value = custom.trim() || selected

  return (
    <section className="question remote-card">
      <h2>Question from Hermes</h2>
      <p className="question-source">Pending in {remoteSourceLabel(clarify.sessionKey)}{more > 0 ? ` · +${more} more` : ''}</p>
      <div className="clarify">
        <p>{clarify.question}</p>
        {clarify.choices.length > 0 && (
          <div className="row">
            {clarify.choices.map(choice => {
              const isPicked = picked.includes(choice)
              return (
                <button
                  key={choice}
                  className={isPicked ? 'solid picked' : 'ghost'}
                  aria-pressed={isPicked}
                  onClick={() => toggle(choice)}
                  type="button"
                >
                  {isPicked ? `✓ ${choice}` : choice}
                </button>
              )
            })}
          </div>
        )}
        <SakugaField
          value={custom}
          onChange={setCustom}
          placeholder={clarify.choices.length ? 'Or type your own answer' : 'Type your answer'}
          label="Answer"
        />
      </div>
      <div className="question-actions">
        <button className="solid" disabled={!value || sending} onClick={() => void send(value)} type="button">
          {sending ? 'Sending…' : 'Send answer'}
        </button>
      </div>
      {note && <p className="inline-error">{note}</p>}
    </section>
  )
}

async function sha256Hex(value: string): Promise<string> {
  const bytes = new TextEncoder().encode(value)
  const digest = await crypto.subtle.digest('SHA-256', bytes)
  return Array.from(new Uint8Array(digest)).map(byte => byte.toString(16).padStart(2, '0')).join('')
}

function RemoteApprovalCard({ approval, more }: { approval: RemoteApproval; more: number }) {
  const [note, setNote] = useState('')
  const [reason, setReason] = useState('')
  const [sending, setSending] = useState('')

  async function answer(choice: string) {
    if (sending) return
    setSending(choice)
    setNote('')
    try {
      const commandDigest = choice === 'deny' ? '' : await sha256Hex(approval.command)
      await window.icyteru.answerRemoteApproval(approval.sessionKey, approval.requestId, choice, reason, commandDigest)
    } catch (error) {
      setNote(error instanceof Error ? error.message : 'Could not send that approval.')
    } finally {
      setSending('')
    }
  }

  const choices = ['once', 'session', 'always', 'deny'].filter(choice => {
    if (choice === 'session') return approval.allowSession && !approval.smartDenied
    if (choice === 'always') return approval.allowPermanent && !approval.smartDenied
    return true
  })

  return (
    <section className="question remote-card approval-card">
      <h2>Approval required</h2>
      <p className="question-source">Pending in {remoteSourceLabel(approval.sessionKey)}{more > 0 ? ` · +${more} more` : ''}</p>
      {approval.description && <p className="question-body">{approval.description}</p>}
      <pre className="remote-command">{approval.command}</pre>
      {approval.denyOnly && <p className="question-note">This request was Deny-only until the full command was shown. Review it before approving.</p>}
      <div className="row">
        {choices.map(choice => (
          <button
            key={choice}
            className={choice === 'deny' ? 'ghost' : 'solid'}
            onClick={() => void answer(choice)}
            disabled={Boolean(sending)}
            type="button"
          >
            {sending === choice ? 'Sending…' : approvalLabel(choice)}
          </button>
        ))}
      </div>
      <input
        className="custom-answer"
        value={reason}
        onChange={event => setReason(event.target.value)}
        placeholder="Optional reason for deny"
        aria-label="Approval reason"
      />
      {note && <p className="inline-error">{note}</p>}
    </section>
  )
}

function ModelMenu({ snapshot, onNotice }: { snapshot: Snapshot; onNotice: (text: string) => void }) {
  const [open, setOpen] = useState(false)
  const [filter, setFilter] = useState('')
  const [provider, setProvider] = useState('all')
  const [pending, setPending] = useState<{ message: string; model: string; provider: string } | null>(null)
  const menu = useRef<HTMLDivElement>(null)
  const dragged = useRef(false)
  const currentProvider = (snapshot.currentProvider || '').toLowerCase()

  function isModelActive(model: { id: string; provider: string; providerId?: string }): boolean {
    if (!modelIdsMatch(model.id, snapshot.currentModel)) return false
    if (!currentProvider) return true
    const providerId = (model.providerId || model.provider).toLowerCase()
    const providerName = model.provider.toLowerCase()
    return providerId === currentProvider || providerName === currentProvider ||
      providerId.includes(currentProvider) || currentProvider.includes(providerId)
  }

  function isProviderActive(name: string): boolean {
    const lower = name.toLowerCase()
    if (currentProvider && (lower === currentProvider || lower.includes(currentProvider) || currentProvider.includes(lower))) return true
    return snapshot.models.some(model => isModelActive(model) && (model.providerId || model.provider) === name)
  }

  function chooseProvider(name: string) {
    if (dragged.current) {
      dragged.current = false
      return
    }
    setProvider(name)
  }

  function closeMenu() {
    setOpen(false)
    setFilter('')
    setProvider('all')
  }

  function startTabDrag(event: ReactPointerEvent<HTMLDivElement>) {
    const node = event.currentTarget
    if (node.scrollWidth <= node.clientWidth) return
    event.preventDefault()
    dragged.current = false
    const startX = event.clientX
    const startLeft = node.scrollLeft
    node.classList.add('dragging')
    const move = (next: PointerEvent) => {
      if (Math.abs(next.clientX - startX) > 3) dragged.current = true
      node.scrollLeft = startLeft - (next.clientX - startX)
    }
    const stop = () => {
      node.classList.remove('dragging')
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', stop)
    }
    window.addEventListener('pointermove', move)
    window.addEventListener('pointerup', stop)
  }

  useEffect(() => {
    if (!open) return
    const onPointer = (event: PointerEvent) => {
      if (pending) return
      if (!menu.current?.contains(event.target as Node)) closeMenu()
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        if (pending) {
          window.icyteru.cancelSessionModel()
          setPending(null)
        }
        closeMenu()
      }
    }
    const onBack = (event: Event) => {
      event.preventDefault()
      if (pending) {
        window.icyteru.cancelSessionModel()
        setPending(null)
      }
      closeMenu()
    }
    document.addEventListener('pointerdown', onPointer)
    document.addEventListener('keydown', onKey)
    window.addEventListener('icyteru:back', onBack)
    return () => {
      document.removeEventListener('pointerdown', onPointer)
      document.removeEventListener('keydown', onKey)
      window.removeEventListener('icyteru:back', onBack)
    }
  }, [open, pending])

  const [favorites, setFavorites] = useState<string[]>(() => {
    try {
      const raw = localStorage.getItem('icyteru-favorite-models')
      const parsed = raw ? JSON.parse(raw) : []
      return Array.isArray(parsed) ? parsed.filter((x): x is string => typeof x === 'string') : []
    } catch {
      return []
    }
  })
  const [quotas, setQuotas] = useState<Record<string, { remainingPercent: number; resetsAt: string | null; label: string }>>({})

  useEffect(() => {
    if (!open || !window.icyteru.getProviderQuotas) return
    let alive = true
    window.icyteru.getProviderQuotas().then(data => {
      if (alive && data) setQuotas(data)
    }).catch(() => undefined)
    return () => { alive = false }
  }, [open, snapshot.activeProfile])

  const favSet = useMemo(() => new Set(favorites), [favorites])
  const modelKey = (m: { providerId?: string; provider?: string; id: string }) => `${m.providerId || m.provider || 'other'}:${m.id}`
  const toggleFavorite = (key: string) => {
    setFavorites(prev => {
      const next = prev.includes(key) ? prev.filter(k => k !== key) : [...prev, key]
      try { localStorage.setItem('icyteru-favorite-models', JSON.stringify(next)) } catch { /* ignore */ }
      return next
    })
  }
  const formatQuotaReset = (iso: string | null): string => {
    if (!iso) return ''
    const ts = Date.parse(iso)
    if (Number.isNaN(ts)) return ''
    const d = new Date(ts)
    const daysLeft = Math.max(0, Math.ceil((ts - Date.now()) / 86400000))
    const dateStr = d.toLocaleDateString('en-US', { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })
    return daysLeft > 1 ? `resets ${dateStr} (${daysLeft}d)` : `resets ${dateStr}`
  }

  const providerRows = useMemo(() => {
    const labels = new Map<string, string>()
    for (const model of snapshot.models) {
      const id = model.providerId || model.provider || 'other'
      if (!labels.has(id)) labels.set(id, model.provider || id)
    }
    return [...labels].map(([id, label]) => ({ id, label }))
  }, [snapshot.models])
  const models = useMemo(() => {
    const needle = filter.trim().toLowerCase()
    return snapshot.models.filter(model => {
      if (provider === 'favorites') {
        if (!favSet.has(modelKey(model))) return false
      } else if (provider !== 'all' && (model.providerId || model.provider || 'other') !== provider) {
        return false
      }
      return `${model.label} ${model.provider} ${model.id}`.toLowerCase().includes(needle)
    })
  }, [filter, provider, snapshot.models, favSet])
  const activeQuotaSlug = provider !== 'all' && provider !== 'favorites'
    ? provider.toLowerCase()
    : (snapshot.currentProvider || '').toLowerCase()
  const activeQuota = activeQuotaSlug ? quotas[activeQuotaSlug] : undefined
  if (snapshot.models.length === 0) return null
  const current = snapshot.currentModel || 'Model'
  const currentLabel = modelShortName(current)
  return (
    <div className="model-menu" ref={menu}>
      <button className="top-action tiny" onClick={() => open ? closeMenu() : setOpen(true)} type="button" title={current}>{currentLabel}</button>
      {open && (
        <div className="model-pop">
          {pending && (
            <div className="model-confirm">
              <p>{pending.message}</p>
              <div className="row">
                <button
                  className="solid"
                  onClick={() => {
                    const target = pending
                    void window.icyteru.setSessionModel(target.model, target.provider, true).then(result => {
                      setPending(null)
                      closeMenu()
                      onNotice(typeof result === 'string' ? result : result.message)
                    }).catch(error => {
                      onNotice(error instanceof Error ? error.message : 'Could not change the model.')
                    })
                  }}
                  type="button"
                >
                  Switch anyway
                </button>
                <button
                  className="ghost"
                  onClick={() => {
                    window.icyteru.cancelSessionModel()
                    setPending(null)
                    closeMenu()
                  }}
                  type="button"
                >
                  Cancel
                </button>
              </div>
            </div>
          )}
          <input autoFocus={autoFocusSearch(Capacitor.getPlatform())} value={filter} onChange={event => setFilter(event.target.value)} placeholder="Search models" />
          {providerRows.length > 1 && (
            <div
              className="provider-tabs"
              role="tablist"
              aria-label="Model providers"
              onPointerDown={startTabDrag}
              onWheel={event => {
                const node = event.currentTarget
                if (node.scrollWidth > node.clientWidth) node.scrollLeft += event.deltaY
              }}
            >
              <button
                className={provider === 'all' ? 'active' : ''}
                onClick={() => chooseProvider('all')}
                type="button"
                role="tab"
                aria-selected={provider === 'all'}
              >
                All
              </button>
              <button
                className={provider === 'favorites' ? 'active' : ''}
                onClick={() => chooseProvider('favorites')}
                type="button"
                role="tab"
                aria-selected={provider === 'favorites'}
              >
                ★ Favorite{favorites.length > 0 ? ` (${favorites.length})` : ''}
              </button>
              {providerRows.map(item => (
                <button
                  key={item.id}
                  className={provider === item.id ? 'active' : ''}
                  onClick={() => chooseProvider(item.id)}
                  type="button"
                  role="tab"
                  aria-selected={provider === item.id}
                >
                  {item.label}
                  {isProviderActive(item.id) && <span className="provider-inuse" aria-label="in use">•</span>}
                </button>
              ))}
            </div>
          )}
          {activeQuota && (
            <div className={`model-quota-bar${activeQuota.remainingPercent <= 20 ? ' is-low' : ''}`}>
              <div className="model-quota-head">
                <span className="model-quota-provider">{activeQuotaSlug}</span>
                <span className="model-quota-text">
                  {activeQuota.remainingPercent}% left
                  {activeQuota.resetsAt ? ` · ${formatQuotaReset(activeQuota.resetsAt)}` : ''}
                </span>
              </div>
              <div className="model-quota-track">
                <span style={{ width: `${activeQuota.remainingPercent}%` }} />
              </div>
            </div>
          )}
          <div className="model-list">
            {models.map(model => {
              const active = isModelActive(model)
              const key = modelKey(model)
              const isFav = favSet.has(key)
              return (
                <div className={`model-row${active ? ' active' : ''}`} key={`${model.provider}:${model.id}`}>
                  <button
                    type="button"
                    className={`model-fav-btn${isFav ? ' is-fav' : ''}`}
                    title={isFav ? 'Remove from favorites (⇧ Click)' : 'Add to favorites (⇧ Click)'}
                    aria-label={isFav ? `Remove ${model.label} from favorites` : `Add ${model.label} to favorites`}
                    onClick={e => {
                      e.stopPropagation()
                      toggleFavorite(key)
                    }}
                  >
                    {isFav ? '★' : '☆'}
                  </button>
                  <button
                    className={`model-pick-btn${active ? ' active' : ''}`}
                    onClick={e => {
                      if (e.shiftKey) {
                        e.preventDefault()
                        toggleFavorite(key)
                        return
                      }
                      const targetModel = model.id
                      const targetProvider = model.providerId || model.provider
                      void window.icyteru.setSessionModel(targetModel, targetProvider).then(result => {
                        if (typeof result === 'string') {
                          setPending(null)
                          closeMenu()
                          onNotice(result)
                          return
                        }
                        setPending({ message: result.message, model: result.model, provider: result.provider })
                      }).catch(error => {
                        onNotice(error instanceof Error ? error.message : 'Could not change the model.')
                      })
                    }}
                    type="button"
                  >
                    <span className="model-label">
                      <strong>{model.label}</strong>
                      <em>{model.provider}</em>
                    </span>
                    {active && <span className="model-check" aria-label="Current model">✓</span>}
                  </button>
                </div>
              )
            })}
            {models.length === 0 && (
              <p className="hint">
                {provider === 'favorites' ? 'No favorite models yet. Click ★ on any model to pin it here.' : 'No models in this provider.'}
              </p>
            )}
          </div>
        </div>
      )}
    </div>
  )
}

function ReasoningMenu({ snapshot, onNotice }: { snapshot: Snapshot; onNotice: (text: string) => void }) {
  const [open, setOpen] = useState(false)
  const menu = useRef<HTMLDivElement>(null)
  const levels = [
    { id: 'none', label: 'Off' },
    { id: 'minimal', label: 'Minimal' },
    { id: 'low', label: 'Low' },
    { id: 'medium', label: 'Medium' },
    { id: 'high', label: 'High' },
    { id: 'xhigh', label: 'X-High' },
    { id: 'max', label: 'Max' },
    { id: 'ultra', label: 'Ultra' }
  ]
  const current = pickReasoning(snapshot.currentReasoning, snapshot.globalReasoning)
  const shortLabels: Record<string, string> = {
    none: 'Off',
    minimal: 'Min',
    low: 'Low',
    medium: 'Med',
    high: 'High',
    xhigh: 'XHigh',
    max: 'Max',
    ultra: 'Ultra'
  }
  const currentLabel = shortLabels[current] || current

  useEffect(() => {
    if (!open) return
    const onPointer = (event: PointerEvent) => {
      if (!menu.current?.contains(event.target as Node)) setOpen(false)
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false)
    }
    const onBack = (event: Event) => {
      event.preventDefault()
      setOpen(false)
    }
    document.addEventListener('pointerdown', onPointer)
    document.addEventListener('keydown', onKey)
    window.addEventListener('icyteru:back', onBack)
    return () => {
      document.removeEventListener('pointerdown', onPointer)
      document.removeEventListener('keydown', onKey)
      window.removeEventListener('icyteru:back', onBack)
    }
  }, [open])

  return (
    <div className="model-menu reasoning-menu" ref={menu}>
      <button className="top-action tiny" onClick={() => setOpen(value => !value)} type="button" title={`Reasoning: ${currentLabel}`} aria-label="Reasoning">
        {currentLabel}
      </button>
      {open && (
        <div className="model-pop">
          <div className="model-list">
            {levels.map(level => (
              <button
                key={level.id}
                className={current === level.id ? 'active' : ''}
                onClick={() => {
                  setOpen(false)
                  void window.icyteru.setReasoning(level.id).then(onNotice).catch(error => {
                    onNotice(error instanceof Error ? error.message : 'Could not change reasoning.')
                  })
                }}
                type="button"
              >
                <span className="model-label">
                  <strong>{level.label}</strong>
                  <em>Effort</em>
                </span>
                {current === level.id && <span className="model-check" aria-label="Current reasoning">✓</span>}
              </button>
            ))}
            <button
              onClick={() => {
                setOpen(false)
                void window.icyteru.setReasoning('reset').then(onNotice).catch(error => {
                  onNotice(error instanceof Error ? error.message : 'Could not reset reasoning.')
                })
              }}
              type="button"
            >
              <span className="model-label">
                <strong>Reset</strong>
                <em>Back to profile default</em>
              </span>
            </button>
          </div>
        </div>
      )}
    </div>
  )
}

function SessionGroupIcon({ label }: { label: string }) {
  const key = label.trim().toLowerCase()
  if (key.includes('telegram')) {
    return (
      <svg className="session-group-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M21.5 3.5 2.5 11l6.8 2.4L19 6.5l-7.2 8.7 5.5 4.3 4.2-16Z" />
      </svg>
    )
  }
  if (key.includes('discord')) {
    return (
      <svg className="session-group-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M8.5 7.5c2.2-.8 4.8-.8 7 0l1.8 1.2c1.2 2.4 1.6 5.2 1.2 7.8-1.3 1-2.8 1.6-4.4 2l-.9-1.5c-.8.2-1.6.2-2.4 0l-.9 1.5c-1.6-.4-3.1-1-4.4-2-.4-2.6 0-5.4 1.2-7.8l1.8-1.2Z" />
        <circle cx="9.5" cy="13" r="1" fill="currentColor" stroke="none" />
        <circle cx="14.5" cy="13" r="1" fill="currentColor" stroke="none" />
      </svg>
    )
  }
  if (key.includes('api') || key.includes('server') || key.includes('cli')) {
    return (
      <svg className="session-group-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <rect x="3" y="4" width="18" height="16" rx="2.5" />
        <path d="m7.5 9.5 3 2.5-3 2.5" />
        <path d="M13 14.5h3.5" />
      </svg>
    )
  }
  if (key.includes('desktop') || key.includes('local') || key.includes('web')) {
    return (
      <svg className="session-group-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <rect x="3" y="4" width="18" height="12.5" rx="2" />
        <path d="M8.5 20h7M12 16.5V20" />
      </svg>
    )
  }
  if (key.includes('whatsapp') || key.includes('phone') || key.includes('mobile')) {
    return (
      <svg className="session-group-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M20 11.5a8 8 0 0 1-11.8 7L4 20l1.5-4.1A8 8 0 1 1 20 11.5Z" />
      </svg>
    )
  }
  return (
    <svg className="session-group-icon" viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M3.5 6.5A2 2 0 0 1 5.5 4.5h4.2l1.8 2H18.5a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2v-11Z" />
    </svg>
  )
}

const SidePanel = memo(function SidePanel({ snapshot, hidden = false, pane, setPane, query, setQuery, onNotice, reasoning, onReasoning }: {
  snapshot: Snapshot
  hidden?: boolean
  pane: 'history' | 'profile' | 'preview' | WorkspaceTab
  setPane: (pane: 'history' | 'profile' | 'preview' | WorkspaceTab) => void
  query: string
  setQuery: (query: string) => void
  onNotice: (text: string) => void
  reasoning: Record<string, boolean>
  onReasoning: (sessionId: string, enabled: boolean) => void
}) {
  const phone = useContext(PhoneNav)
  const [reasoningMenu, setReasoningMenu] = useState<{ id: string; top: number; left: number; background: string; color: string } | null>(null)
  const [openGroups, setOpenGroups] = useState<Set<string>>(() => new Set())
  const [groupOrder, setGroupOrder] = useState<string[]>(() => {
    try {
      return normalizeGroupOrder(JSON.parse(localStorage.getItem(GROUP_ORDER_KEY) || '[]'))
    } catch {
      return normalizeGroupOrder([])
    }
  })
  const [sessionOrder, setSessionOrder] = useState<Record<string, string[]>>(() => {
    try {
      const parsed = JSON.parse(localStorage.getItem('icyteru-session-order-v1') || '{}')
      return parsed && typeof parsed === 'object' && !Array.isArray(parsed) ? parsed as Record<string, string[]> : {}
    } catch {
      return {}
    }
  })
  const [draggingSessionId, setDraggingSessionId] = useState<string | null>(null)
  const [draggingSessionGroup, setDraggingSessionGroup] = useState<string | null>(null)
  const [draggingSessionGhost, setDraggingSessionGhost] = useState<{ title: string; x: number; y: number; overComposer: boolean } | null>(null)
  const [sessionDropTarget, setSessionDropTarget] = useState<{ id: string; pos: 'before' | 'after' } | null>(null)
  const sessionDragRef = useRef<{
    pointerId: number
    session: SessionRow
    label: string
    groupIds: string[]
    startX: number
    startY: number
    active: boolean
  } | null>(null)
  const suppressSessionClickRef = useRef(false)
  const [draggingGroup, setDraggingGroup] = useState<string | null>(null)
  const [dropTarget, setDropTarget] = useState<string | null>(null)
  const groupDragPointer = useRef<number | null>(null)
  const [renamingId, setRenamingId] = useState<string | null>(null)
  const [renameDraft, setRenameDraft] = useState('')
  const [renameBusy, setRenameBusy] = useState(false)
  const renameAttempt = useRef(0)
  const renameSubmitting = useRef(false)

  useEffect(() => {
    if (!renamingId || hidden) return
    const onBack = (event: Event) => {
      event.preventDefault()
      cancelRename()
    }
    window.addEventListener('icyteru:back', onBack)
    return () => window.removeEventListener('icyteru:back', onBack)
  }, [hidden, renamingId])

  function startRename(session: SessionRow) {
    renameAttempt.current += 1
    renameSubmitting.current = false
    setRenameBusy(false)
    setRenamingId(session.id)
    setRenameDraft(session.title)
  }

  function cancelRename() {
    renameAttempt.current += 1
    renameSubmitting.current = false
    setRenamingId(null)
    setRenameDraft('')
    setRenameBusy(false)
  }

  async function submitRename(session: SessionRow) {
    if (renameSubmitting.current) return
    const next = renameDraft.trim()
    if (!next) {
      onNotice('Enter a name for this session.')
      return
    }
    if (next.length > 200) {
      onNotice('Session names can be at most 200 characters.')
      return
    }
    if (next === session.title.trim()) {
      cancelRename()
      return
    }
    const attempt = ++renameAttempt.current
    renameSubmitting.current = true
    setRenameBusy(true)
    try {
      await window.icyteru.renameSession(session.id, next)
      if (attempt !== renameAttempt.current) return
      cancelRename()
    } catch (error) {
      if (attempt !== renameAttempt.current) return
      renameSubmitting.current = false
      setRenameBusy(false)
      onNotice(error instanceof Error ? error.message : 'Could not rename the session.')
    }
  }

  const [exportingSessionId, setExportingSessionId] = useState<string | null>(null)

  function exportSession(session: SessionRow) {
    if (exportingSessionId) return
    setExportingSessionId(session.id)
    void window.icyteru.exportSessionMarkdown(session.id)
      .then(async ({ filename, markdown }) => {
        const dataUrl = `data:text/markdown;charset=utf-8;base64,${btoa(unescape(encodeURIComponent(markdown)))}`
        await window.icyteru.saveDownload(filename, dataUrl)
        onNotice(`Exported ${filename}`)
      })
      .catch(error => {
        onNotice(error instanceof Error ? error.message : 'Could not export session.')
      })
      .finally(() => {
        setExportingSessionId(current => current === session.id ? null : current)
      })
  }
  const needle = query.trim().toLowerCase()
  const activeSessionRunning = snapshot.transcript.streaming
    || snapshot.transcript.messages.some(message => message.tools.some(tool => tool.status === 'running'))
    || snapshot.subagents.some(item => !isTerminalSubagentStatus(item.status))
  const isSessionRunning = (session: SessionRow) =>
    session.id === snapshot.activeSessionId ? activeSessionRunning : session.running
  const sessions = snapshot.sessions.filter(session => !isNoisyScheduleRun(session)).filter(session => `${session.title} ${session.preview} ${session.source}`.toLowerCase().includes(needle))
  const bySource = new Map<string, typeof sessions>()
  for (const session of sessions) {
    const label = sourceLabel(session.source)
    const list = bySource.get(label) || []
    list.push(session)
    bySource.set(label, list)
  }
  const order = groupOrder
  const sessionGroupKey = (label: string) => `${snapshot.activeGatewayId}:${snapshot.activeProfile}:${label}`
  const saveSessionOrder = (label: string, ids: string[]) => {
    const key = sessionGroupKey(label)
    setSessionOrder(prev => {
      const next = { ...prev, [key]: ids }
      try {
        localStorage.setItem('icyteru-session-order-v1', JSON.stringify(next))
      } catch {
        // Ignore storage quota errors.
      }
      return next
    })
  }
  const groups = [...bySource.entries()]
    // Schedule / Jobs outputs now live in the dedicated Inbox view; hide them from chat history.
    .filter(([label]) => label !== 'Schedule' && label !== 'Jobs')
    .map(([label, list]) => {
      const savedIds = sessionOrder[sessionGroupKey(label)] || []
      const rank = (id: string) => {
        const idx = savedIds.indexOf(id)
        return idx < 0 ? Number.MAX_SAFE_INTEGER : idx
      }
      return [
        label,
        [...list].sort((a, b) =>
          Number(b.pinned) - Number(a.pinned)
          || rank(a.id) - rank(b.id)
          || (b.updatedAt || 0) - (a.updatedAt || 0)
        )
      ] as const
    })
    .sort(([a], [b]) => {
      const ia = order.indexOf(a)
      const ib = order.indexOf(b)
      return (ia < 0 ? order.length : ia) - (ib < 0 ? order.length : ib) || a.localeCompare(b)
    })

  useEffect(() => {
    // Groups start folded. A search should reveal the matching chats without
    // making the user open each group, and clearing it returns to the compact view.
    setOpenGroups(needle ? new Set(groups.map(([label]) => label)) : new Set())
  }, [needle])

  function saveGroupOrder(next: string[]): void {
    setGroupOrder(next)
    try {
      localStorage.setItem(GROUP_ORDER_KEY, JSON.stringify(next))
    } catch {
      // A quota/private-mode failure must not break dragging.
    }
  }

  function startGroupDrag(event: ReactPointerEvent<HTMLButtonElement>, label: string): void {
    if (event.pointerType === 'mouse' && event.button !== 0) return
    event.preventDefault()
    event.stopPropagation()
    try {
      event.currentTarget.setPointerCapture(event.pointerId)
    } catch {
      // Some older WebViews do not expose pointer capture; the handlers still work.
    }
    groupDragPointer.current = event.pointerId
    setDraggingGroup(label)
    setDropTarget(null)
  }

  function moveGroupDrag(event: ReactPointerEvent<HTMLButtonElement>): void {
    if (draggingGroup === null || groupDragPointer.current !== event.pointerId) return
    const hit = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>('.session-group')
    const target = hit?.dataset.group || ''
    if (!target || target === draggingGroup) {
      setDropTarget(null)
      return
    }
    const rect = hit!.getBoundingClientRect()
    const after = event.clientY > rect.top + rect.height / 2
    setDropTarget(target)
    const next = reorderGroups(groupOrder, draggingGroup, target, after)
    if (next !== groupOrder) saveGroupOrder(next)
  }

  function endGroupDrag(event: ReactPointerEvent<HTMLButtonElement>): void {
    if (groupDragPointer.current !== event.pointerId) return
    try {
      event.currentTarget.releasePointerCapture(event.pointerId)
    } catch {
      // Capture may already be gone.
    }
    groupDragPointer.current = null
    setDraggingGroup(null)
    setDropTarget(null)
  }
  function beginSessionPointerDrag(event: ReactPointerEvent<HTMLButtonElement>, session: SessionRow, label: string, groupIds: string[]): void {
    if (event.pointerType === 'mouse' && event.button !== 0) return
    sessionDragRef.current = {
      pointerId: event.pointerId,
      session,
      label,
      groupIds,
      startX: event.clientX,
      startY: event.clientY,
      active: false
    }
    const onMove = (ev: PointerEvent) => {
      const drag = sessionDragRef.current
      if (!drag || ev.pointerId !== drag.pointerId) return
      const dx = ev.clientX - drag.startX
      const dy = ev.clientY - drag.startY
      if (!drag.active) {
        if (Math.hypot(dx, dy) < 6) return
        drag.active = true
        suppressSessionClickRef.current = true
        document.body.classList.add('icyteru-session-dragging')
        setDraggingSessionId(drag.session.id)
        setDraggingSessionGroup(drag.label)
      }
      const hit = document.elementFromPoint(ev.clientX, ev.clientY)
      const overComposer = Boolean(hit?.closest?.('form.composer'))
      window.dispatchEvent(new CustomEvent('icyteru:session-drag', { detail: { overComposer } }))
      setDraggingSessionGhost({
        title: drag.session.title || drag.session.id,
        x: ev.clientX,
        y: ev.clientY,
        overComposer
      })
      if (overComposer) {
        setSessionDropTarget(null)
        return
      }
      const row = hit?.closest?.<HTMLElement>('.session-row[data-session-id]')
      const targetId = row?.dataset.sessionId || ''
      const targetGroup = row?.dataset.sessionGroup || ''
      if (!targetId || targetGroup !== drag.label || targetId === drag.session.id) {
        setSessionDropTarget(null)
        return
      }
      const rect = row!.getBoundingClientRect()
      const pos: 'before' | 'after' = ev.clientY > rect.top + rect.height / 2 ? 'after' : 'before'
      setSessionDropTarget({ id: targetId, pos })
    }
    const finish = (ev: PointerEvent, cancelled: boolean) => {
      const drag = sessionDragRef.current
      if (!drag || ev.pointerId !== drag.pointerId) return
      window.removeEventListener('pointermove', onMove)
      window.removeEventListener('pointerup', onUp)
      window.removeEventListener('pointercancel', onCancel)
      sessionDragRef.current = null
      document.body.classList.remove('icyteru-session-dragging')
      window.dispatchEvent(new CustomEvent('icyteru:session-drag', { detail: { overComposer: false } }))
      if (drag.active && !cancelled) {
        const hit = document.elementFromPoint(ev.clientX, ev.clientY)
        const overComposer = Boolean(hit?.closest?.('form.composer'))
        if (overComposer) {
          window.dispatchEvent(new CustomEvent('icyteru:session-drop-composer', {
            detail: {
              id: drag.session.id,
              title: drag.session.title,
              profile: snapshot.activeProfile || 'default'
            }
          }))
        } else {
          const row = hit?.closest?.<HTMLElement>('.session-row[data-session-id]')
          const targetId = row?.dataset.sessionId || ''
          const targetGroup = row?.dataset.sessionGroup || ''
          if (targetId && targetGroup === drag.label && targetId !== drag.session.id) {
            const rect = row!.getBoundingClientRect()
            const after = ev.clientY > rect.top + rect.height / 2
            const ids = drag.groupIds.filter(id => id !== drag.session.id)
            const targetIdx = ids.indexOf(targetId)
            if (targetIdx >= 0) {
              ids.splice(after ? targetIdx + 1 : targetIdx, 0, drag.session.id)
              saveSessionOrder(drag.label, ids)
            }
          }
        }
        window.setTimeout(() => { suppressSessionClickRef.current = false }, 50)
      }
      setDraggingSessionId(null)
      setDraggingSessionGroup(null)
      setDraggingSessionGhost(null)
      setSessionDropTarget(null)
    }
    const onUp = (ev: PointerEvent) => finish(ev, false)
    const onCancel = (ev: PointerEvent) => finish(ev, true)
    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', onUp)
    window.addEventListener('pointercancel', onCancel)
  }

  const toggleGroup = (label: string) => setOpenGroups(prev => {
    const next = new Set(prev)
    if (next.has(label)) next.delete(label)
    else next.add(label)
    return next
  })
  const toolPaneActive = pane === 'preview' || pane === 'screen' || pane === 'terminal'
  const lastToolPane = useRef<'preview' | 'screen' | 'terminal'>('preview')
  if (toolPaneActive) lastToolPane.current = pane
  return (
    <aside className="details">
      <button className="top-action tiny phone-only back-link" type="button" onClick={() => phone.setView('chat')}>Back to chat</button>
      <div className="pane-switch pane-switch-main">
        <button className={pane === 'history' ? 'on' : ''} type="button" onClick={() => setPane('history')}>History</button>
        <button className={pane === 'profile' ? 'on' : ''} type="button" onClick={() => setPane('profile')}>Profile</button>
        <button
          className={toolPaneActive ? 'pane-switch-icon-btn on' : 'pane-switch-icon-btn'}
          type="button"
          title="Preview / Screen / Terminal"
          aria-label="Preview, Screen, and Terminal"
          aria-pressed={toolPaneActive}
          onClick={() => setPane(toolPaneActive ? pane : lastToolPane.current)}
        >
          <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <rect x="3" y="4" width="18" height="12.5" rx="2" />
            <path d="M8.5 20h7M12 16.5V20" />
          </svg>
          {snapshot.desktopPreview ? <span className="pane-switch-dot" aria-hidden="true" /> : null}
        </button>
      </div>
      {toolPaneActive && (
        <div className="pane-sub-switch" role="tablist" aria-label="Workspace view">
          <button
            className={pane === 'preview' ? 'on' : ''}
            type="button"
            role="tab"
            aria-selected={pane === 'preview'}
            onClick={() => setPane('preview')}
          >
            Preview{snapshot.desktopPreview ? <span className="pane-switch-dot" aria-hidden="true" /> : null}
          </button>
          <button
            className={pane === 'screen' ? 'on' : ''}
            type="button"
            role="tab"
            aria-selected={pane === 'screen'}
            onClick={() => setPane('screen')}
          >
            Screen
          </button>
          <button
            className={pane === 'terminal' ? 'on' : ''}
            type="button"
            role="tab"
            aria-selected={pane === 'terminal'}
            onClick={() => setPane('terminal')}
          >
            Terminal
          </button>
        </div>
      )}
      {pane === 'preview' ? (
        <PreviewPane snapshot={snapshot} />
      ) : pane === 'screen' || pane === 'terminal' ? (
        <WorkspacePane
          tab={pane}
          snapshot={snapshot}
          onGiveToAgent={url => {
            phone.setView('chat')
            void window.icyteru.sendMessage(`Check this page: ${url}`)
            onNotice(`Sent ${url} to ${snapshot.profileName}`)
          }}
        />
      ) : pane === 'history' ? (
        <>
          <div className="history-tools">
            <label className="search">
              <span className="sr">Search this profile's chats</span>
              <input value={query} onChange={event => setQuery(event.target.value)} placeholder="Search chats" />
            </label>
            <button className="ghost tiny" type="button" onClick={() => { phone.setView('chat'); setQuery(''); void window.icyteru.newChat() }}>New chat</button>
          </div>
          <div className="session-list">
            {sessions.length === 0 && <p className="empty-list">No chats for {snapshot.profileName} yet. Telegram and Discord chats show up here when Hermes has them.</p>}
            {groups.map(([label, group]) => {
              const open = openGroups.has(label)
              const groupRunning = group.some(isSessionRunning)
              return (
                <div
                  className={`session-group${draggingGroup === label ? ' dragging' : ''}${dropTarget === label ? ' drop-target' : ''}`}
                  data-group={label}
                  key={label}
                >
                  <div
                    className={open ? 'session-group-title' : 'session-group-title closed'}
                    role="button"
                    tabIndex={0}
                    aria-expanded={open}
                    onClick={() => toggleGroup(label)}
                    onKeyDown={event => {
                      if (event.key === 'Enter' || event.key === ' ') {
                        event.preventDefault()
                        toggleGroup(label)
                      }
                    }}
                  >
                    <button
                      className="group-drag"
                      type="button"
                      aria-label={`Reorder ${label} group`}
                      title={`Drag to reorder ${label}`}
                      onClick={event => event.stopPropagation()}
                      onPointerDown={event => startGroupDrag(event, label)}
                      onPointerMove={moveGroupDrag}
                      onPointerUp={endGroupDrag}
                      onPointerCancel={endGroupDrag}
                    >
                      <span aria-hidden="true">⠿</span>
                    </button>
                    <SessionGroupIcon label={label} />
                    <span className="session-group-name">{label}</span>
                    {groupRunning && (
                      <span className="dot session-group-dot" title="Active session in this group" aria-label="Active session in this group" />
                    )}
                    <span className="session-group-count">{group.length}</span>
                    <i aria-hidden="true">›</i>
                  </div>
                  {open && (
                    <div className="session-group-children">
                      {group.map(session => {
                        const dropPos = sessionDropTarget?.id === session.id && draggingSessionGroup === label ? sessionDropTarget.pos : undefined
                        const isDragging = draggingSessionId === session.id
                        return (
                        <div
                          className={`${session.id === snapshot.activeSessionId ? 'session-row active' : 'session-row'}${isDragging ? ' dragging' : ''}`}
                          key={session.id}
                          data-session-id={session.id}
                          data-session-group={label}
                          data-drop-pos={dropPos}
                        >
                      {renamingId === session.id ? (
                        <form
                          className="session-rename-form"
                          onSubmit={event => {
                            event.preventDefault()
                            void submitRename(session)
                          }}
                        >
                          <input
                            className="session-rename-input"
                            autoFocus
                            disabled={renameBusy}
                            value={renameDraft}
                            maxLength={200}
                            aria-label={`Rename ${session.title}`}
                            onFocus={event => event.currentTarget.select()}
                            onChange={event => setRenameDraft(event.target.value)}
                            onKeyDown={event => {
                              if (event.key === 'Escape') {
                                event.preventDefault()
                                cancelRename()
                              }
                            }}
                          />
                          <button
                            className="session-rename-button"
                            type="submit"
                            disabled={renameBusy || !renameDraft.trim()}
                            title="Save name"
                            aria-label="Save name"
                          >
                            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                              <path d="m5 12 4.5 4.5L19 6.5" />
                            </svg>
                          </button>
                          <button
                            className="session-rename-button"
                            type="button"
                            disabled={renameBusy}
                            title="Cancel rename"
                            aria-label="Cancel rename"
                            onClick={cancelRename}
                          >
                            <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                              <path d="M6 6l12 12M18 6 6 18" />
                            </svg>
                          </button>
                        </form>
                      ) : (
                        <>
                          <button
                            className={session.id === snapshot.activeSessionId ? 'session active' : 'session'}
                            type="button"
                            title="Drag to composer to reference, or drag within group to reorder"
                            onPointerDown={event => beginSessionPointerDrag(event, session, label, group.map(item => item.id))}
                            onClick={() => {
                              if (suppressSessionClickRef.current) {
                                suppressSessionClickRef.current = false
                                return
                              }
                              phone.setView('chat')
                              void window.icyteru.openSession(session.id)
                            }}
                          >
                            <span className="session-title">
                              {isSessionRunning(session) && (
                                <i className="dot" title="Session is running" aria-label="Session is running" />
                              )}
                              {session.title}
                            </span>
                            <span className="session-meta">
                              <span>{session.messageCount.toLocaleString()} msgs</span>
                              {session.updatedAt ? <time>{ago(session.updatedAt)}</time> : null}
                            </span>
                          </button>
                          <div className="session-actions-pentagon">
                            <button
                              className={session.pinned ? 'session-pin on' : 'session-pin'}
                              type="button"
                              title={session.pinned ? 'Unpin session' : 'Pin session'}
                              aria-label={session.pinned ? 'Unpin session' : 'Pin session'}
                              onClick={() => {
                                void window.icyteru.setSessionPinned(session.id, !session.pinned).catch(error => {
                                  onNotice(error instanceof Error ? error.message : 'Could not change the session pin.')
                                })
                              }}
                            >
                              <PinIcon filled={session.pinned} />
                            </button>
                            <span className="session-reasoning-slot">
                              <button
                                className={reasoning[session.id] ? 'session-reasoning on' : 'session-reasoning'}
                                type="button"
                                title={`Reasoning: ${reasoning[session.id] ? 'shown' : 'hidden'}`}
                                aria-label={`Reasoning for ${session.title}`}
                                aria-expanded={reasoningMenu?.id === session.id}
                                onClick={event => {
                                  const rect = event.currentTarget.getBoundingClientRect()
                                  const width = 176
                                  // Sit beside the button, never on top of it or the running dot.
                                  const left = rect.left - width - 8 >= 8
                                    ? rect.left - width - 8
                                    : Math.min(window.innerWidth - width - 8, rect.right + 8)
                                  const top = Math.min(window.innerHeight - 92, Math.max(8, rect.top - 6))
                                  setReasoningMenu(current => (current?.id === session.id ? null : {
                                    id: session.id,
                                    top,
                                    left,
                                    background: opaqueVar('--surface', '#fffef9'),
                                    color: opaqueVar('--ink', '#1c1915')
                                  }))
                                }}
                              >
                                <svg viewBox="0 0 24 24" width="15" height="15" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                                  <path d="M12 3a5 5 0 0 0-5 5c0 1.6.8 2.6 1.4 3.4.5.7.6 1.2.6 1.9V15h6v-1.7c0-.7.1-1.2.6-1.9C16.2 10.6 17 9.6 17 8a5 5 0 0 0-5-5Z" />
                                  <path d="M9.5 18.5h5M10.5 21h3" />
                                </svg>
                              </button>

                            </span>
<button
                              className="session-rename-button"
                              type="button"
                              title={`Rename session: ${session.title}`}
                              aria-label={`Rename ${session.title}`}
                              onClick={() => startRename(session)}
                            >
                              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                                <path d="M12 20h9" />
                                <path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z" />
                              </svg>
                            </button>
                            <button
                              className="session-export-button"
                              type="button"
                              disabled={exportingSessionId === session.id}
                              title={`Export redacted Markdown: ${session.title}`}
                              aria-label={`Export ${session.title} as Markdown`}
                              onClick={() => exportSession(session)}
                            >
                              <svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                                <path d="M12 3v12" />
                                <path d="m7 10 5 5 5-5" />
                                <path d="M4 19h16" />
                              </svg>
                            </button>

                          </div>
                        </>
                      )}
                    </div>
                        )
                      })}
                    </div>
                  )}
                </div>
              )
            })}
          </div>
        </>
      ) : (
        <div className="profile-pane">
          <details className="profile-doc">
            <summary>SOUL.md</summary>
            <div className="profile-doc-body">
              {snapshot.memory.instructions
                ? <Markdown text={snapshot.memory.instructions} />
                : <p>{snapshot.instructionsNote}</p>}
            </div>
          </details>
          <details className="profile-doc">
            <summary>Skills</summary>
            <div className="profile-doc-body">
              {snapshot.skillsNote && <p>{snapshot.skillsNote}</p>}
              <ul className="skills">
                {snapshot.skills.slice(0, 80).map(skill => (
                  <li key={skill.name}>
                    <strong>{skill.name}</strong>
                    {skill.description && <span>{skill.description}</span>}
                  </li>
                ))}
              </ul>
            </div>
          </details>
        </div>
      )}
      {createPortal(
        reasoningMenu ? (
          <div
            className="session-reasoning-menu"
            role="menu"
            style={{
              top: `${reasoningMenu.top}px`,
              left: `${reasoningMenu.left}px`,
              background: reasoningMenu.background,
              color: reasoningMenu.color
            }}
          >
            <button
              type="button"
              role="menuitemradio"
              aria-checked={Boolean(reasoning[reasoningMenu.id])}
              className={reasoning[reasoningMenu.id] ? 'on' : ''}
              onClick={() => { onReasoning(reasoningMenu.id, true); setReasoningMenu(null) }}
            >
              Show reasoning
            </button>
            <button
              type="button"
              role="menuitemradio"
              aria-checked={!reasoning[reasoningMenu.id]}
              className={!reasoning[reasoningMenu.id] ? 'on' : ''}
              onClick={() => { onReasoning(reasoningMenu.id, false); setReasoningMenu(null) }}
            >
              Hide reasoning
            </button>
          </div>
        ) : null,
        document.body
      )}
      {draggingSessionGhost && createPortal(
        <div
          className={draggingSessionGhost.overComposer ? 'session-drag-ghost over-composer' : 'session-drag-ghost'}
          style={{ left: draggingSessionGhost.x + 14, top: draggingSessionGhost.y - 14 }}
          aria-hidden="true"
        >
          <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" />
          </svg>
          <span>{draggingSessionGhost.title}</span>
        </div>,
        document.body
      )}
    </aside>
  )
})

function Paperclip() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true" width="18" height="18">
      <path d="M8.5 12.5l6.2-6.2a3.4 3.4 0 0 1 4.8 4.8l-7.4 7.4a5.2 5.2 0 0 1-7.4-7.4l7-7" fill="none" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
    </svg>
  )
}

function readBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => {
      const result = String(reader.result || '')
      resolve(result.includes(',') ? result.slice(result.indexOf(',') + 1) : result)
    }
    reader.onerror = () => reject(reader.error ?? new Error('Could not read the file.'))
    reader.readAsDataURL(file)
  })
}
