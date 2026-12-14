export type CustomSurface = 'liquid' | 'solid'
export type CustomImageSource = 'dark' | 'light' | 'none'
export type CustomTextScheme = 'light' | 'dark'

export interface CustomThemeConfig {
  surface: CustomSurface
  accent: string
  imageSource: CustomImageSource
  textScheme: CustomTextScheme
}

export const CUSTOM_THEME_EVENT = 'icyteru:custom-theme'
const STORAGE_KEY = 'icyteru-custom-theme-v1'

export const DEFAULT_CUSTOM_THEME: CustomThemeConfig = {
  surface: 'liquid',
  accent: '#eb3480',
  imageSource: 'dark',
  textScheme: 'light',
}

export function normalizeHex(input: string, fallback = DEFAULT_CUSTOM_THEME.accent): string {
  const cleaned = input.trim().replace(/^#/, '')
  if (/^[0-9a-fA-F]{3}$/.test(cleaned)) {
    const [r, g, b] = cleaned.split('')
    return `#${r}${r}${g}${g}${b}${b}`.toLowerCase()
  }
  if (/^[0-9a-fA-F]{6}$/.test(cleaned)) {
    return `#${cleaned}`.toLowerCase()
  }
  return fallback
}

export function getCustomTheme(): CustomThemeConfig {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return { ...DEFAULT_CUSTOM_THEME }
    const parsed = JSON.parse(raw) as Partial<CustomThemeConfig>
    return {
      surface: parsed.surface === 'solid' ? 'solid' : 'liquid',
      accent: typeof parsed.accent === 'string' ? normalizeHex(parsed.accent) : DEFAULT_CUSTOM_THEME.accent,
      imageSource: parsed.imageSource === 'light' || parsed.imageSource === 'none' ? parsed.imageSource : 'dark',
      textScheme: parsed.textScheme === 'dark' ? 'dark' : 'light',
    }
  } catch {
    return { ...DEFAULT_CUSTOM_THEME }
  }
}

export function setCustomTheme(next: CustomThemeConfig): CustomThemeConfig {
  const clean: CustomThemeConfig = {
    surface: next.surface === 'solid' ? 'solid' : 'liquid',
    accent: normalizeHex(next.accent),
    imageSource: next.imageSource === 'light' || next.imageSource === 'none' ? next.imageSource : 'dark',
    textScheme: next.textScheme === 'dark' ? 'dark' : 'light',
  }
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(clean))
  } catch {
    // ignore storage quota errors
  }
  window.dispatchEvent(new CustomEvent(CUSTOM_THEME_EVENT, { detail: clean }))
  return clean
}

export function resolveCustomBaseTheme(cfg: CustomThemeConfig): 'liquid-dark' | 'liquid-light' | 'github-dark' | 'github-light' {
  if (cfg.surface === 'liquid') {
    return cfg.textScheme === 'dark' ? 'liquid-light' : 'liquid-dark'
  }
  return cfg.textScheme === 'dark' ? 'github-light' : 'github-dark'
}

export interface RgbColor { r: number; g: number; b: number }
export interface HsvColor { h: number; s: number; v: number }
export interface HslColor { h: number; s: number; l: number }
export interface CmykColor { c: number; m: number; y: number; k: number }

export function hexToRgb(hex: string): RgbColor {
  const norm = normalizeHex(hex).slice(1)
  return {
    r: parseInt(norm.slice(0, 2), 16),
    g: parseInt(norm.slice(2, 4), 16),
    b: parseInt(norm.slice(4, 6), 16),
  }
}

export function rgbToHex({ r, g, b }: RgbColor): string {
  const clamp = (n: number) => Math.max(0, Math.min(255, Math.round(n)))
  return `#${[clamp(r), clamp(g), clamp(b)].map(v => v.toString(16).padStart(2, '0')).join('')}`
}

export function rgbToHsv({ r, g, b }: RgbColor): HsvColor {
  const rn = r / 255, gn = g / 255, bn = b / 255
  const max = Math.max(rn, gn, bn)
  const min = Math.min(rn, gn, bn)
  const d = max - min
  let h = 0
  if (d !== 0) {
    if (max === rn) h = ((gn - bn) / d) % 6
    else if (max === gn) h = (bn - rn) / d + 2
    else h = (rn - gn) / d + 4
    h *= 60
    if (h < 0) h += 360
  }
  const s = max === 0 ? 0 : (d / max) * 100
  const v = max * 100
  return { h: Math.round(h), s: Math.round(s), v: Math.round(v) }
}

export function hsvToRgb({ h, s, v }: HsvColor): RgbColor {
  const hn = ((h % 360) + 360) % 360
  const sn = Math.max(0, Math.min(100, s)) / 100
  const vn = Math.max(0, Math.min(100, v)) / 100
  const c = vn * sn
  const x = c * (1 - Math.abs(((hn / 60) % 2) - 1))
  const m = vn - c
  let rn = 0, gn = 0, bn = 0
  if (hn < 60) { rn = c; gn = x }
  else if (hn < 120) { rn = x; gn = c }
  else if (hn < 180) { gn = c; bn = x }
  else if (hn < 240) { gn = x; bn = c }
  else if (hn < 300) { rn = x; bn = c }
  else { rn = c; bn = x }
  return {
    r: Math.round((rn + m) * 255),
    g: Math.round((gn + m) * 255),
    b: Math.round((bn + m) * 255),
  }
}

export function rgbToHsl({ r, g, b }: RgbColor): HslColor {
  const rn = r / 255, gn = g / 255, bn = b / 255
  const max = Math.max(rn, gn, bn)
  const min = Math.min(rn, gn, bn)
  const l = (max + min) / 2
  const d = max - min
  let h = 0
  let s = 0
  if (d !== 0) {
    s = d / (1 - Math.abs(2 * l - 1))
    if (max === rn) h = ((gn - bn) / d) % 6
    else if (max === gn) h = (bn - rn) / d + 2
    else h = (rn - gn) / d + 4
    h *= 60
    if (h < 0) h += 360
  }
  return { h: Math.round(h), s: Math.round(s * 100), l: Math.round(l * 100) }
}

export function rgbToCmyk({ r, g, b }: RgbColor): CmykColor {
  const rn = r / 255, gn = g / 255, bn = b / 255
  const k = 1 - Math.max(rn, gn, bn)
  if (k >= 1) return { c: 0, m: 0, y: 0, k: 100 }
  return {
    c: Math.round(((1 - rn - k) / (1 - k)) * 100),
    m: Math.round(((1 - gn - k) / (1 - k)) * 100),
    y: Math.round(((1 - bn - k) / (1 - k)) * 100),
    k: Math.round(k * 100),
  }
}

function srgbChannelToLinear(c: number): number {
  const s = c / 255
  return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4)
}

function relativeLuminance(hex: string): number {
  const { r, g, b } = hexToRgb(hex)
  return 0.2126 * srgbChannelToLinear(r) + 0.7152 * srgbChannelToLinear(g) + 0.0722 * srgbChannelToLinear(b)
}

function contrastRatio(lumA: number, lumB: number): number {
  const lighter = Math.max(lumA, lumB)
  const darker = Math.min(lumA, lumB)
  return (lighter + 0.05) / (darker + 0.05)
}

const DARK_INK = '#0f172a'
const LIGHT_INK = '#ffffff'
const DARK_INK_LUM = relativeLuminance(DARK_INK)
const LIGHT_INK_LUM = 1

export function contrastInkForHex(hex: string): string {
  const bgLum = relativeLuminance(hex)
  return contrastRatio(bgLum, DARK_INK_LUM) >= contrastRatio(bgLum, LIGHT_INK_LUM) ? DARK_INK : LIGHT_INK
}

const CUSTOM_CSS_VARS = ['--accent', '--accent-ink', '--liquid-base', '--user', '--bubble-user'] as const

export function applyCustomThemeOverrides(active: boolean, cfg: CustomThemeConfig): void {
  if (typeof document === 'undefined') return
  const root = document.documentElement
  if (!active) {
    for (const prop of CUSTOM_CSS_VARS) root.style.removeProperty(prop)
    return
  }
  const hex = normalizeHex(cfg.accent)
  const { r, g, b } = hexToRgb(hex)
  root.style.setProperty('--accent', hex)
  root.style.setProperty('--accent-ink', contrastInkForHex(hex))
  root.style.setProperty('--liquid-base', hex)
  if (cfg.surface === 'liquid') {
    root.style.setProperty('--user', `rgba(${r}, ${g}, ${b}, calc(0.16 + var(--liquid-tint, 0.15) * 0.28))`)
    root.style.setProperty('--bubble-user', `rgba(${r}, ${g}, ${b}, calc(0.20 + var(--liquid-tint, 0.15) * 0.34))`)
  } else {
    root.style.setProperty('--user', `rgba(${r}, ${g}, ${b}, ${cfg.textScheme === 'dark' ? 0.14 : 0.22})`)
    root.style.setProperty('--bubble-user', `rgba(${r}, ${g}, ${b}, ${cfg.textScheme === 'dark' ? 0.18 : 0.28})`)
  }
}
