/**
 * Tactile UI & typing sound effects powered by osu!lazer samples.
 * Uses Web Audio API (AudioBuffer cache) for zero-latency polyphonic playback
 * across desktop (Tauri), web, and Android WebView.
 */

export type UiSoundId =
  | 'key-press-1'
  | 'key-press-2'
  | 'key-press-3'
  | 'key-press-4'
  | 'key-delete'
  | 'key-confirm'
  | 'key-caps'
  | 'default-hover'
  | 'default-select'
  | 'button-sidebar-select'
  | 'tabselect-select'
  | 'check-on'
  | 'check-off'
  | 'dropdown-open'
  | 'overlay-pop-in'
  | 'overlay-pop-out'
  | 'submit-select'
  | 'screen-back'
  | 'notification-done'
  | 'notification-error'

export interface UiSoundsSettings {
  enabled: boolean
  /** Master volume 0..100 */
  volume: number
  clicks: boolean
  typing: boolean
  hover: boolean
  notifications: boolean
}

const STORAGE_KEY = 'icyteru.ui-sounds.v1'
export const UI_SOUNDS_EVENT = 'icyteru:ui-sounds-changed'

const DEFAULT_SETTINGS: UiSoundsSettings = {
  enabled: true,
  volume: 55,
  clicks: true,
  typing: true,
  hover: true,
  notifications: true,
}

const KEY_PRESS_SOUNDS: readonly UiSoundId[] = [
  'key-press-1',
  'key-press-2',
  'key-press-3',
  'key-press-4',
]

const PRELOAD_IDS: readonly UiSoundId[] = [
  'key-press-1',
  'key-press-2',
  'key-press-3',
  'key-press-4',
  'key-delete',
  'key-confirm',
  'default-hover',
  'default-select',
  'button-sidebar-select',
  'tabselect-select',
  'check-on',
  'check-off',
  'submit-select',
]

const INTERACTIVE_SELECTOR = [
  'button',
  'a[href]',
  '[role="button"]',
  '[role="tab"]',
  '[role="switch"]',
  '[role="menuitem"]',
  'summary',
  'select',
  'input[type="checkbox"]',
  'input[type="radio"]',
  '.session-row',
  '.profile-row',
  '.inbox-item',
].join(',')

const TEXT_INPUT_TYPES = new Set([
  '',
  'text',
  'search',
  'url',
  'email',
  'password',
  'tel',
  'number',
])

let cachedSettings: UiSoundsSettings | null = null
let audioCtx: AudioContext | null = null
let masterGain: GainNode | null = null
const bufferCache = new Map<UiSoundId, AudioBuffer>()
const inflightLoads = new Map<UiSoundId, Promise<AudioBuffer | null>>()
let initialized = false
let preloaded = false
let lastKeyPressIndex = -1
let lastKeySoundAt = 0
let lastHoverSoundAt = 0
let lastHoveredEl: Element | null = null

export function getUiSoundsSettings(): UiSoundsSettings {
  if (cachedSettings) return { ...cachedSettings }
  if (typeof localStorage === 'undefined') return { ...DEFAULT_SETTINGS }
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) {
      cachedSettings = { ...DEFAULT_SETTINGS }
      return { ...cachedSettings }
    }
    const parsed = JSON.parse(raw) as Partial<UiSoundsSettings>
    cachedSettings = {
      enabled: typeof parsed.enabled === 'boolean' ? parsed.enabled : DEFAULT_SETTINGS.enabled,
      volume: typeof parsed.volume === 'number' && Number.isFinite(parsed.volume)
        ? Math.min(100, Math.max(0, Math.round(parsed.volume)))
        : DEFAULT_SETTINGS.volume,
      clicks: typeof parsed.clicks === 'boolean' ? parsed.clicks : DEFAULT_SETTINGS.clicks,
      typing: typeof parsed.typing === 'boolean' ? parsed.typing : DEFAULT_SETTINGS.typing,
      hover: typeof parsed.hover === 'boolean' ? parsed.hover : DEFAULT_SETTINGS.hover,
      notifications: typeof parsed.notifications === 'boolean' ? parsed.notifications : DEFAULT_SETTINGS.notifications,
    }
    return { ...cachedSettings }
  } catch {
    cachedSettings = { ...DEFAULT_SETTINGS }
    return { ...cachedSettings }
  }
}

export function setUiSoundsSettings(patch: Partial<UiSoundsSettings>): UiSoundsSettings {
  const next: UiSoundsSettings = {
    ...getUiSoundsSettings(),
    ...patch,
  }
  next.volume = Math.min(100, Math.max(0, Math.round(next.volume)))
  cachedSettings = next
  syncMasterGain(next.volume)
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next))
  } catch {
    // ignore storage errors
  }
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new CustomEvent(UI_SOUNDS_EVENT, { detail: next }))
  }
  if (next.enabled && !preloaded) {
    preloadCoreSounds()
  }
  return { ...next }
}

function getBaseUrl(): string {
  try {
    const base = (import.meta as unknown as { env?: { BASE_URL?: string } }).env?.BASE_URL
    if (typeof base === 'string' && base.length > 0) {
      return base.endsWith('/') ? base : `${base}/`
    }
  } catch {
    // ignore
  }
  return './'
}

function ensureAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null
  const Ctx = window.AudioContext || (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext
  if (!Ctx) return null
  if (!audioCtx) {
    try {
      audioCtx = new Ctx()
      masterGain = audioCtx.createGain()
      masterGain.gain.value = (getUiSoundsSettings().volume / 100) * 0.85
      masterGain.connect(audioCtx.destination)
    } catch {
      return null
    }
  }
  if (audioCtx.state === 'suspended') {
    void audioCtx.resume().catch(() => undefined)
  }
  return audioCtx
}

function syncMasterGain(volume: number): void {
  if (!masterGain || !audioCtx) return
  const target = Math.min(1, Math.max(0, volume / 100)) * 0.85
  try {
    masterGain.gain.setTargetAtTime(target, audioCtx.currentTime, 0.015)
  } catch {
    masterGain.gain.value = target
  }
}

function loadBuffer(id: UiSoundId): Promise<AudioBuffer | null> {
  const cached = bufferCache.get(id)
  if (cached) return Promise.resolve(cached)
  const pending = inflightLoads.get(id)
  if (pending) return pending

  const ctx = ensureAudioContext()
  if (!ctx) return Promise.resolve(null)

  const url = `${getBaseUrl()}sfx/osu/${id}.mp3`
  const promise = fetch(url)
    .then(res => (res.ok ? res.arrayBuffer() : null))
    .then(raw => (raw ? ctx.decodeAudioData(raw.slice(0)) : null))
    .then(decoded => {
      if (decoded) bufferCache.set(id, decoded)
      return decoded
    })
    .catch(() => null)
    .finally(() => {
      inflightLoads.delete(id)
    })

  inflightLoads.set(id, promise)
  return promise
}

function preloadCoreSounds(): void {
  if (preloaded || typeof window === 'undefined') return
  preloaded = true
  for (const id of PRELOAD_IDS) {
    void loadBuffer(id)
  }
}

export function playUiSound(
  id: UiSoundId,
  opts?: { gain?: number; pitchJitter?: number; bypassEnabled?: boolean }
): void {
  const settings = getUiSoundsSettings()
  if (!opts?.bypassEnabled && !settings.enabled) return
  if (settings.volume <= 0) return

  const ctx = ensureAudioContext()
  if (!ctx || !masterGain) return

  const playDecoded = (buffer: AudioBuffer | null) => {
    if (!buffer || !audioCtx || !masterGain) return
    try {
      const source = audioCtx.createBufferSource()
      source.buffer = buffer
      if (opts?.pitchJitter && opts.pitchJitter > 0) {
        const delta = (Math.random() * 2 - 1) * opts.pitchJitter
        source.playbackRate.value = Math.max(0.75, Math.min(1.25, 1 + delta))
      }
      const relativeGain = opts?.gain ?? 1
      if (relativeGain !== 1) {
        const g = audioCtx.createGain()
        g.gain.value = relativeGain
        source.connect(g)
        g.connect(masterGain)
      } else {
        source.connect(masterGain)
      }
      source.start(0)
    } catch {
      // ignore playback errors
    }
  }

  const cached = bufferCache.get(id)
  if (cached) {
    playDecoded(cached)
  } else {
    void loadBuffer(id).then(playDecoded)
  }
}

export function playUiNotification(kind: 'done' | 'error' = 'done'): void {
  const settings = getUiSoundsSettings()
  if (!settings.enabled || !settings.notifications) return
  playUiSound(kind === 'error' ? 'notification-error' : 'notification-done', { gain: 0.9 })
}

export function playUiOverlay(open: boolean): void {
  const settings = getUiSoundsSettings()
  if (!settings.enabled || !settings.clicks) return
  playUiSound(open ? 'overlay-pop-in' : 'overlay-pop-out', { gain: 0.85 })
}

function isEditableElement(target: EventTarget | null, path?: EventTarget[]): boolean {
  const candidates = path && path.length > 0 ? path : (target ? [target] : [])
  for (const node of candidates) {
    if (!(node instanceof HTMLElement)) continue
    if (node.isContentEditable) return true
    const tag = node.tagName
    if (tag === 'TEXTAREA' || tag === 'SAKUGA-TEXTAREA' || tag === 'SAKUGA-INPUT') return true
    if (tag === 'INPUT') {
      const type = (node as HTMLInputElement).type?.toLowerCase() || ''
      if (TEXT_INPUT_TYPES.has(type)) return true
    }
  }
  return false
}

function isDisabled(el: Element): boolean {
  if ((el as HTMLButtonElement).disabled) return true
  if (el.getAttribute('aria-disabled') === 'true') return true
  return false
}

function pickKeyPressSound(): UiSoundId {
  let idx = Math.floor(Math.random() * KEY_PRESS_SOUNDS.length)
  if (idx === lastKeyPressIndex) {
    idx = (idx + 1) % KEY_PRESS_SOUNDS.length
  }
  lastKeyPressIndex = idx
  return KEY_PRESS_SOUNDS[idx]
}

function classifyClickSound(el: Element): { id: UiSoundId; gain?: number; pitchJitter?: number } {
  const role = el.getAttribute('role')
  const tag = el.tagName
  const cls = typeof el.className === 'string' ? el.className : ''
  const label = (el.getAttribute('aria-label') || el.getAttribute('title') || '').toLowerCase()

  // Toggle / checkbox / switch
  if (role === 'switch' || (tag === 'INPUT' && (el as HTMLInputElement).type === 'checkbox')) {
    const currentlyOn = role === 'switch'
      ? el.getAttribute('aria-checked') === 'true'
      : (el as HTMLInputElement).checked
    return { id: currentlyOn ? 'check-off' : 'check-on', gain: 0.9 }
  }
  if (el.hasAttribute('aria-pressed')) {
    const currentlyOn = el.getAttribute('aria-pressed') === 'true'
    return { id: currentlyOn ? 'check-off' : 'check-on', gain: 0.88 }
  }

  // Send / submit
  if ((tag === 'BUTTON' && (el as HTMLButtonElement).type === 'submit') || /\b(send|composer-send)\b/.test(cls)) {
    return { id: 'submit-select', gain: 0.95 }
  }

  // Back / close
  if (/\b(close|back|modal-close|dismiss)\b/.test(cls) || label.includes('close') || label.includes('back')) {
    return { id: 'screen-back', gain: 0.85 }
  }

  // Tabs
  if (role === 'tab' || /\b(tab|home-tab|wiki-tab|subagent-tab)\b/.test(cls)) {
    return { id: 'tabselect-select', gain: 0.9 }
  }

  // Dropdown / select / pickers
  if (tag === 'SELECT' || el.hasAttribute('aria-haspopup') || /\b(picker|dropdown|model-pill|reasoning-pill)\b/.test(cls)) {
    return { id: 'dropdown-open', gain: 0.85 }
  }

  // Sidebar / session / profile / inbox list items
  if (
    /\b(session-row|profile-row|inbox-item|nav-btn|sidebar)\b/.test(cls) ||
    Boolean(el.closest('.left, .sessions, .profiles, .inbox-list'))
  ) {
    return { id: 'button-sidebar-select', gain: 0.85, pitchJitter: 0.02 }
  }

  return { id: 'default-select', gain: 0.9, pitchJitter: 0.02 }
}

type BookSoundKind = 'open' | 'close' | 'page-turn' | 'page-rustle' | 'paper-tick'

let noiseBuffer: AudioBuffer | null = null

function getPaperNoiseBuffer(ctx: AudioContext): AudioBuffer {
  if (noiseBuffer && noiseBuffer.sampleRate === ctx.sampleRate) return noiseBuffer
  const len = Math.floor(ctx.sampleRate * 0.45)
  const buf = ctx.createBuffer(1, len, ctx.sampleRate)
  const data = buf.getChannelData(0)
  // Soft pink-ish filtered noise for organic paper grain
  let b0 = 0
  let b1 = 0
  let b2 = 0
  for (let i = 0; i < len; i++) {
    const white = Math.random() * 2 - 1
    b0 = 0.997 * b0 + white * 0.029
    b1 = 0.985 * b1 + white * 0.032
    b2 = 0.950 * b2 + white * 0.048
    data[i] = (b0 + b1 + b2 + white * 0.14) * 0.55
  }
  noiseBuffer = buf
  return buf
}

export function playBookSound(kind: BookSoundKind): void {
  const settings = getUiSoundsSettings()
  if (!settings.enabled || settings.volume <= 0) return
  const ctx = ensureAudioContext()
  if (!ctx || !masterGain) return
  if (ctx.state === 'suspended') {
    ctx.resume().catch(() => {})
  }

  const now = ctx.currentTime
  const jitter = 0.94 + Math.random() * 0.12

  if (kind === 'open' || kind === 'close') {
    const isOpen = kind === 'open'
    // 1. Warm hardcover thud
    const osc = ctx.createOscillator()
    const oscGain = ctx.createGain()
    osc.type = 'triangle'
    osc.frequency.setValueAtTime((isOpen ? 108 : 92) * jitter, now)
    osc.frequency.exponentialRampToValueAtTime(isOpen ? 44 : 34, now + (isOpen ? 0.11 : 0.13))
    oscGain.gain.setValueAtTime(0.001, now)
    oscGain.gain.linearRampToValueAtTime(isOpen ? 0.34 : 0.42, now + 0.012)
    oscGain.gain.exponentialRampToValueAtTime(0.001, now + (isOpen ? 0.14 : 0.16))
    osc.connect(oscGain)
    oscGain.connect(masterGain)
    osc.start(now)
    osc.stop(now + 0.18)

    // 2. Layered paper fan swoosh
    const src = ctx.createBufferSource()
    src.buffer = getPaperNoiseBuffer(ctx)
    const bp = ctx.createBiquadFilter()
    bp.type = 'bandpass'
    bp.Q.value = 1.15
    bp.frequency.setValueAtTime((isOpen ? 750 : 2300) * jitter, now + 0.015)
    bp.frequency.exponentialRampToValueAtTime((isOpen ? 2600 : 620) * jitter, now + (isOpen ? 0.24 : 0.17))

    const nGain = ctx.createGain()
    nGain.gain.setValueAtTime(0.001, now + 0.01)
    nGain.gain.linearRampToValueAtTime(isOpen ? 0.48 : 0.38, now + (isOpen ? 0.08 : 0.045))
    nGain.gain.exponentialRampToValueAtTime(0.001, now + (isOpen ? 0.28 : 0.19))

    src.connect(bp)
    bp.connect(nGain)
    nGain.connect(masterGain)
    src.start(now + 0.01)
    src.stop(now + 0.30)
    return
  }

  if (kind === 'page-turn') {
    const src = ctx.createBufferSource()
    src.buffer = getPaperNoiseBuffer(ctx)
    const bp = ctx.createBiquadFilter()
    bp.type = 'bandpass'
    bp.Q.value = 1.4
    bp.frequency.setValueAtTime(1150 * jitter, now)
    bp.frequency.exponentialRampToValueAtTime(3200 * jitter, now + 0.07)
    bp.frequency.exponentialRampToValueAtTime(1400 * jitter, now + 0.17)

    const gain = ctx.createGain()
    gain.gain.setValueAtTime(0.001, now)
    gain.gain.linearRampToValueAtTime(0.46, now + 0.032)
    gain.gain.exponentialRampToValueAtTime(0.18, now + 0.095)
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.18)

    src.connect(bp)
    bp.connect(gain)
    gain.connect(masterGain)
    src.start(now)
    src.stop(now + 0.19)
    return
  }

  if (kind === 'page-rustle') {
    const src = ctx.createBufferSource()
    src.buffer = getPaperNoiseBuffer(ctx)
    const bp = ctx.createBiquadFilter()
    bp.type = 'bandpass'
    bp.Q.value = 2.0
    bp.frequency.setValueAtTime(2400 * jitter, now)

    const gain = ctx.createGain()
    gain.gain.setValueAtTime(0.001, now)
    gain.gain.linearRampToValueAtTime(0.14, now + 0.015)
    gain.gain.exponentialRampToValueAtTime(0.001, now + 0.06)

    src.connect(bp)
    bp.connect(gain)
    gain.connect(masterGain)
    src.start(now)
    src.stop(now + 0.065)
    return
  }

  // 'paper-tick': subtle pencil/paper tap while searching inside Memory Wiki
  const src = ctx.createBufferSource()
  src.buffer = getPaperNoiseBuffer(ctx)
  const bp = ctx.createBiquadFilter()
  bp.type = 'bandpass'
  bp.Q.value = 2.6
  bp.frequency.setValueAtTime(1650 * jitter, now)

  const gain = ctx.createGain()
  gain.gain.setValueAtTime(0.001, now)
  gain.gain.linearRampToValueAtTime(0.22, now + 0.006)
  gain.gain.exponentialRampToValueAtTime(0.001, now + 0.036)

  src.connect(bp)
  bp.connect(gain)
  gain.connect(masterGain)
  src.start(now)
  src.stop(now + 0.04)
}

function isWikiToggleButton(el: Element): boolean {
  const label = (el.getAttribute('aria-label') || el.getAttribute('title') || '').toLowerCase()
  return label === 'memory wiki'
}

function isInsideWiki(el: Element | EventTarget | null): boolean {
  return el instanceof Element && Boolean(el.closest('.wiki-stage, [data-sound-scope="wiki"]'))
}

function handleKeyDown(event: KeyboardEvent): void {
  const settings = getUiSoundsSettings()
  if (!settings.enabled || !settings.typing) return
  if (event.ctrlKey || event.metaKey || event.altKey || event.isComposing) return
  if (!isEditableElement(event.target, event.composedPath?.())) return

  const now = performance.now()
  const minGap = event.repeat ? 45 : 14
  if (now - lastKeySoundAt < minGap) return

  if (isInsideWiki(event.target)) {
    const key = event.key
    if (key === 'Enter' || key === 'Backspace' || key === 'Delete' || key.length === 1) {
      lastKeySoundAt = now
      playBookSound(key === 'Enter' ? 'page-turn' : 'paper-tick')
    }
    return
  }

  const key = event.key
  if (key === 'Backspace' || key === 'Delete') {
    lastKeySoundAt = now
    playUiSound('key-delete', { gain: event.repeat ? 0.55 : 0.82, pitchJitter: 0.035 })
    return
  }
  if (key === 'Enter') {
    lastKeySoundAt = now
    if (!event.shiftKey) {
      playUiSound('key-confirm', { gain: 0.88 })
    } else {
      playUiSound(pickKeyPressSound(), { gain: 0.72, pitchJitter: 0.035 })
    }
    return
  }
  if (key === 'CapsLock') {
    lastKeySoundAt = now
    playUiSound('key-caps', { gain: 0.72 })
    return
  }
  if (key.length === 1) {
    lastKeySoundAt = now
    playUiSound(pickKeyPressSound(), { gain: event.repeat ? 0.48 : 0.72, pitchJitter: 0.04 })
  }
}

function handlePointerDown(event: PointerEvent): void {
  if (event.button !== 0) return
  const settings = getUiSoundsSettings()
  if (!settings.enabled) return
  if (!preloaded) preloadCoreSounds()
  if (!settings.clicks) return

  const target = event.target instanceof Element ? event.target.closest(INTERACTIVE_SELECTOR) : null
  if (!target || isDisabled(target) || target.closest('[data-no-ui-sound]')) return
  // Don't double-fire click sound on range sliders or text inputs
  if (target.tagName === 'INPUT' && (target as HTMLInputElement).type === 'range') return

  // Dedicated book sounds for Memory Wiki toggle & all interactions inside the Wiki book
  if (isWikiToggleButton(target)) {
    const currentlyOpen = target.getAttribute('aria-pressed') === 'true'
    playBookSound(currentlyOpen ? 'close' : 'open')
    return
  }
  if (isInsideWiki(target)) {
    const cls = typeof target.className === 'string' ? target.className : ''
    const label = (target.getAttribute('aria-label') || target.getAttribute('title') || '').toLowerCase()
    const isClose = /\b(close|back)\b/.test(cls) || label.includes('close') || label.includes('back')
    playBookSound(isClose ? 'close' : 'page-turn')
    return
  }

  const picked = classifyClickSound(target)
  playUiSound(picked.id, { gain: picked.gain, pitchJitter: picked.pitchJitter })
}

function handlePointerOver(event: PointerEvent): void {
  if (event.pointerType !== 'mouse') return
  const settings = getUiSoundsSettings()
  if (!settings.enabled || !settings.hover) return
  // Wait until AudioContext is unlocked by a user gesture so we don't trigger autoplay warnings
  if (!audioCtx || audioCtx.state !== 'running') return

  const target = event.target instanceof Element ? event.target.closest(INTERACTIVE_SELECTOR) : null
  if (!target) {
    lastHoveredEl = null
    return
  }
  if (target === lastHoveredEl || isDisabled(target)) return
  lastHoveredEl = target

  const now = performance.now()
  if (now - lastHoverSoundAt < 55) return
  lastHoverSoundAt = now
  if (isWikiToggleButton(target) || isInsideWiki(target)) {
    playBookSound('page-rustle')
    return
  }
  playUiSound('default-hover', { gain: 0.38, pitchJitter: 0.025 })
}

export function initUiSounds(): void {
  if (initialized || typeof window === 'undefined') return
  initialized = true
  window.addEventListener('keydown', handleKeyDown, true)
  window.addEventListener('pointerdown', handlePointerDown, true)
  window.addEventListener('pointerover', handlePointerOver, true)
}
