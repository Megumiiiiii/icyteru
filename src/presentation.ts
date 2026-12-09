export type ChatLayout = 'bubbles' | 'user-bubble'
export type ResponseStyle = 'vivid' | 'rich' | 'plain'
export type FontProfile =
  | 'default'
  | 'create-your-lifestyle'
  | 'binghold'
  | 'script-notes'
  | 'system-sans'
  | 'serif'
  | 'mono'

export interface FontOption {
  id: FontProfile
  label: string
  family: string
  sample: string
}

export const FONT_OPTIONS: readonly FontOption[] = [
  { id: 'default', label: 'Default (Inter)', family: '"Inter", "Segoe UI", "Helvetica Neue", sans-serif', sample: 'Clean & balanced' },
  { id: 'create-your-lifestyle', label: 'Create Your Lifestyle', family: '"Create Your Lifestyle", "Inter", sans-serif', sample: 'Expressive script' },
  { id: 'binghold', label: 'Binghold', family: '"Binghold", "Inter", sans-serif', sample: 'Bold display' },
  { id: 'script-notes', label: 'Script Notes', family: '"Script Notes", "Inter", sans-serif', sample: 'Handwritten notes' },
  { id: 'system-sans', label: 'System Sans', family: '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif', sample: 'Native OS UI' },
  { id: 'serif', label: 'Serif', family: 'Georgia, "Times New Roman", serif', sample: 'Editorial reading' },
  { id: 'mono', label: 'Monospace', family: 'ui-monospace, "Cascadia Code", "Fira Code", Consolas, monospace', sample: 'Code & terminal' },
]

export const TEXT_ZOOM_PRESETS = [90, 100, 110, 125, 150] as const

const CHAT_LAYOUT_KEY = 'icyteru-chat-layout'
const RESPONSE_STYLE_KEY = 'icyteru-response-style'
const FONT_PROFILE_KEY = 'icyteru-font-profile'
const TEXT_ZOOM_KEY = 'icyteru-text-zoom'
const LINK_PREVIEWS_KEY = 'icyteru-link-previews'
const MEMORY_UPDATES_KEY = 'icyteru-memory-updates'

export const CHAT_LAYOUT_EVENT = 'icyteru:chat-layout'
export const RESPONSE_STYLE_EVENT = 'icyteru:response-style'
export const FONT_PROFILE_EVENT = 'icyteru:font-profile'
export const TEXT_ZOOM_EVENT = 'icyteru:text-zoom'
export const LINK_PREVIEWS_EVENT = 'icyteru:link-previews'
export const MEMORY_UPDATES_EVENT = 'icyteru:memory-updates'

export function normalizeChatLayout(value: unknown): ChatLayout {
  return value === 'user-bubble' ? 'user-bubble' : 'bubbles'
}

export function normalizeResponseStyle(value: unknown): ResponseStyle {
  if (value === 'vivid' || value === 'plain' || value === 'rich') return value
  return 'rich'
}

export function normalizeFontProfile(value: unknown): FontProfile {
  const raw = String(value || '')
  return FONT_OPTIONS.some(opt => opt.id === raw) ? (raw as FontProfile) : 'default'
}

export function normalizeTextZoom(value: unknown): number {
  const num = Number(value)
  if (!Number.isFinite(num)) return 100
  return Math.min(200, Math.max(75, Math.round(num)))
}

export function getChatLayout(): ChatLayout {
  try { return normalizeChatLayout(localStorage.getItem(CHAT_LAYOUT_KEY)) } catch { return 'bubbles' }
}

export function setChatLayout(layout: ChatLayout): ChatLayout {
  const next = normalizeChatLayout(layout)
  try { localStorage.setItem(CHAT_LAYOUT_KEY, next) } catch { /* ignore */ }
  document.documentElement.dataset.chatLayout = next
  window.dispatchEvent(new Event(CHAT_LAYOUT_EVENT))
  return next
}

export function getResponseStyle(): ResponseStyle {
  try { return normalizeResponseStyle(localStorage.getItem(RESPONSE_STYLE_KEY)) } catch { return 'rich' }
}

export function setResponseStyle(style: ResponseStyle): ResponseStyle {
  const next = normalizeResponseStyle(style)
  try { localStorage.setItem(RESPONSE_STYLE_KEY, next) } catch { /* ignore */ }
  document.documentElement.dataset.responseStyle = next
  window.dispatchEvent(new Event(RESPONSE_STYLE_EVENT))
  return next
}

export function getFontProfile(): FontProfile {
  try { return normalizeFontProfile(localStorage.getItem(FONT_PROFILE_KEY)) } catch { return 'default' }
}

export function setFontProfile(profile: FontProfile): FontProfile {
  const next = normalizeFontProfile(profile)
  try { localStorage.setItem(FONT_PROFILE_KEY, next) } catch { /* ignore */ }
  const opt = FONT_OPTIONS.find(o => o.id === next) || FONT_OPTIONS[0]
  document.documentElement.dataset.fontProfile = next
  document.documentElement.style.setProperty('--font', opt.family)
  window.dispatchEvent(new Event(FONT_PROFILE_EVENT))
  return next
}

export function getTextZoom(): number {
  try {
    const raw = localStorage.getItem(TEXT_ZOOM_KEY)
    return raw == null ? 100 : normalizeTextZoom(raw)
  } catch {
    return 100
  }
}

export function setTextZoom(percent: number): number {
  const next = normalizeTextZoom(percent)
  try { localStorage.setItem(TEXT_ZOOM_KEY, String(next)) } catch { /* ignore */ }
  document.documentElement.style.setProperty('--text-zoom', String(next / 100))
  window.dispatchEvent(new Event(TEXT_ZOOM_EVENT))
  return next
}

export function getLinkPreviews(): boolean {
  try { return localStorage.getItem(LINK_PREVIEWS_KEY) !== '0' } catch { return true }
}

export function setLinkPreviews(enabled: boolean): boolean {
  const next = Boolean(enabled)
  try { localStorage.setItem(LINK_PREVIEWS_KEY, next ? '1' : '0') } catch { /* ignore */ }
  window.dispatchEvent(new Event(LINK_PREVIEWS_EVENT))
  return next
}

export function getMemoryUpdates(): boolean {
  try { return localStorage.getItem(MEMORY_UPDATES_KEY) !== '0' } catch { return true }
}

export function setMemoryUpdates(enabled: boolean): boolean {
  const next = Boolean(enabled)
  try { localStorage.setItem(MEMORY_UPDATES_KEY, next ? '1' : '0') } catch { /* ignore */ }
  window.dispatchEvent(new Event(MEMORY_UPDATES_EVENT))
  return next
}

export function applyPresentation(): { chatLayout: ChatLayout; responseStyle: ResponseStyle; fontProfile: FontProfile; textZoom: number } {
  const chatLayout = getChatLayout()
  const responseStyle = getResponseStyle()
  const fontProfile = getFontProfile()
  const textZoom = getTextZoom()
  const opt = FONT_OPTIONS.find(o => o.id === fontProfile) || FONT_OPTIONS[0]
  document.documentElement.dataset.chatLayout = chatLayout
  document.documentElement.dataset.responseStyle = responseStyle
  document.documentElement.dataset.fontProfile = fontProfile
  document.documentElement.style.setProperty('--font', opt.family)
  document.documentElement.style.setProperty('--text-zoom', String(textZoom / 100))
  return { chatLayout, responseStyle, fontProfile, textZoom }
}
