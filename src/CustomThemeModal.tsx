import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from 'react'
import { createPortal } from 'react-dom'
import {
  DEFAULT_CUSTOM_THEME,
  hexToRgb,
  hsvToRgb,
  normalizeHex,
  rgbToCmyk,
  rgbToHex,
  rgbToHsl,
  rgbToHsv,
  type CustomImageSource,
  type CustomSurface,
  type CustomTextScheme,
  type CustomThemeConfig,
} from './customTheme'

interface Props {
  config: CustomThemeConfig
  hasLightImage: boolean
  hasDarkImage: boolean
  onChange: (next: CustomThemeConfig) => void
  onClose: () => void
}

export function CustomThemeModal({ config, hasLightImage, hasDarkImage, onChange, onClose }: Props) {
  const [hsv, setHsv] = useState(() => rgbToHsv(hexToRgb(config.accent)))
  const [hexDraft, setHexDraft] = useState(config.accent)
  const [copied, setCopied] = useState(false)
  const svRef = useRef<HTMLDivElement | null>(null)
  const hueRef = useRef<HTMLDivElement | null>(null)
  const modalRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    setHexDraft(config.accent)
  }, [config.accent])

  useEffect(() => {
    const prevFocus = document.activeElement as HTMLElement | null
    const modal = modalRef.current
    const focusables = () => modal
      ? Array.from(modal.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])'))
      : []
    const first = focusables()[0]
    first?.focus()
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault()
        onClose()
        return
      }
      if (event.key === 'Tab') {
        const list = focusables()
        if (list.length === 0) return
        const head = list[0]
        const tail = list[list.length - 1]
        if (event.shiftKey && document.activeElement === head) {
          event.preventDefault()
          tail.focus()
        } else if (!event.shiftKey && document.activeElement === tail) {
          event.preventDefault()
          head.focus()
        }
      }
    }
    window.addEventListener('keydown', onKey)
    return () => {
      window.removeEventListener('keydown', onKey)
      prevFocus?.focus?.()
    }
  }, [onClose])

  const rgb = hsvToRgb(hsv)
  const hex = rgbToHex(rgb)
  const hsl = rgbToHsl(rgb)
  const cmyk = rgbToCmyk(rgb)
  const pureHueHex = rgbToHex(hsvToRgb({ h: hsv.h, s: 100, v: 100 }))

  function commitHsv(nextHsv: { h: number; s: number; v: number }) {
    setHsv(nextHsv)
    const nextHex = rgbToHex(hsvToRgb(nextHsv))
    setHexDraft(nextHex)
    onChange({ ...config, accent: nextHex })
  }

  function updateSvFromClient(clientX: number, clientY: number) {
    const box = svRef.current?.getBoundingClientRect()
    if (!box || box.width <= 0 || box.height <= 0) return
    const s = Math.max(0, Math.min(100, Math.round(((clientX - box.left) / box.width) * 100)))
    const v = Math.max(0, Math.min(100, Math.round((1 - (clientY - box.top) / box.height) * 100)))
    commitHsv({ h: hsv.h, s, v })
  }

  function updateHueFromClient(clientX: number) {
    const box = hueRef.current?.getBoundingClientRect()
    if (!box || box.width <= 0) return
    const h = Math.max(0, Math.min(359, Math.round(((clientX - box.left) / box.width) * 359)))
    commitHsv({ h, s: hsv.s, v: hsv.v })
  }

  function handleSvPointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    event.currentTarget.setPointerCapture(event.pointerId)
    updateSvFromClient(event.clientX, event.clientY)
  }

  function handleSvPointerMove(event: ReactPointerEvent<HTMLDivElement>) {
    if ((event.buttons & 1) === 0 && event.pointerType === 'mouse') return
    if (!event.currentTarget.hasPointerCapture(event.pointerId)) return
    updateSvFromClient(event.clientX, event.clientY)
  }

  function handleHuePointerDown(event: ReactPointerEvent<HTMLDivElement>) {
    event.currentTarget.setPointerCapture(event.pointerId)
    updateHueFromClient(event.clientX)
  }

  function handleHuePointerMove(event: ReactPointerEvent<HTMLDivElement>) {
    if ((event.buttons & 1) === 0 && event.pointerType === 'mouse') return
    if (!event.currentTarget.hasPointerCapture(event.pointerId)) return
    updateHueFromClient(event.clientX)
  }

  function handleSvKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    const step = event.shiftKey ? 10 : 2
    let nextS = hsv.s
    let nextV = hsv.v
    if (event.key === 'ArrowRight') nextS = Math.min(100, hsv.s + step)
    else if (event.key === 'ArrowLeft') nextS = Math.max(0, hsv.s - step)
    else if (event.key === 'ArrowUp') nextV = Math.min(100, hsv.v + step)
    else if (event.key === 'ArrowDown') nextV = Math.max(0, hsv.v - step)
    else if (event.key === 'Home') nextS = 0
    else if (event.key === 'End') nextS = 100
    else return
    event.preventDefault()
    commitHsv({ h: hsv.h, s: nextS, v: nextV })
  }

  function handleHueKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    const step = event.shiftKey ? 15 : 3
    let nextH = hsv.h
    if (event.key === 'ArrowRight' || event.key === 'ArrowUp') nextH = Math.min(359, hsv.h + step)
    else if (event.key === 'ArrowLeft' || event.key === 'ArrowDown') nextH = Math.max(0, hsv.h - step)
    else if (event.key === 'Home') nextH = 0
    else if (event.key === 'End') nextH = 359
    else return
    event.preventDefault()
    commitHsv({ h: nextH, s: hsv.s, v: hsv.v })
  }

  function handleHexInput(raw: string) {
    setHexDraft(raw)
    const stripped = raw.trim().replace(/^#/, '')
    if (/^[0-9a-fA-F]{6}$/.test(stripped) || /^[0-9a-fA-F]{3}$/.test(stripped)) {
      const normalized = normalizeHex(stripped)
      setHsv(rgbToHsv(hexToRgb(normalized)))
      onChange({ ...config, accent: normalized })
    }
  }

  function copyHex() {
    void navigator.clipboard?.writeText(hex).then(() => {
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1400)
    }).catch(() => undefined)
  }

  function setSurface(surface: CustomSurface) {
    onChange({ ...config, surface })
  }

  function setImageSource(imageSource: CustomImageSource) {
    onChange({ ...config, imageSource })
  }

  function setTextScheme(textScheme: CustomTextScheme) {
    onChange({ ...config, textScheme })
  }

  function resetAll() {
    setHsv(rgbToHsv(hexToRgb(DEFAULT_CUSTOM_THEME.accent)))
    setHexDraft(DEFAULT_CUSTOM_THEME.accent)
    onChange({ ...DEFAULT_CUSTOM_THEME })
  }

  return createPortal(
    <div className="custom-theme-backdrop" role="dialog" aria-modal="true" aria-label="Custom theme" onClick={onClose}>
      <div ref={modalRef} className="custom-theme-modal" onClick={event => event.stopPropagation()}>
        <header className="custom-theme-head">
          <div>
            <h3>Custom theme</h3>
            <p className="hint">Mix Liquid Glass or Solid panels, accent colour, background image, and text tone.</p>
          </div>
          <button type="button" className="ghost tiny" onClick={onClose} aria-label="Close">Close</button>
        </header>

        <div className="custom-theme-options">
          <div className="custom-option-row">
            <span className="custom-option-label">Panel style</span>
            <div className="custom-seg" role="group" aria-label="Panel style">
              <button
                type="button"
                aria-pressed={config.surface === 'liquid'}
                className={config.surface === 'liquid' ? 'solid' : 'ghost'}
                onClick={() => setSurface('liquid')}
              >
                Liquid Glass
              </button>
              <button
                type="button"
                aria-pressed={config.surface === 'solid'}
                className={config.surface === 'solid' ? 'solid' : 'ghost'}
                onClick={() => setSurface('solid')}
              >
                Solid
              </button>
            </div>
          </div>

          <div className="custom-option-row">
            <span className="custom-option-label">Background image</span>
            <div className="custom-seg" role="group" aria-label="Background image">
              <button
                type="button"
                aria-pressed={config.imageSource === 'dark'}
                className={config.imageSource === 'dark' ? 'solid' : 'ghost'}
                onClick={() => setImageSource('dark')}
              >
                Dark{hasDarkImage ? '' : ' (empty)'}
              </button>
              <button
                type="button"
                aria-pressed={config.imageSource === 'light'}
                className={config.imageSource === 'light' ? 'solid' : 'ghost'}
                onClick={() => setImageSource('light')}
              >
                Light{hasLightImage ? '' : ' (empty)'}
              </button>
              <button
                type="button"
                aria-pressed={config.imageSource === 'none'}
                className={config.imageSource === 'none' ? 'solid' : 'ghost'}
                onClick={() => setImageSource('none')}
              >
                None
              </button>
            </div>
          </div>

          <div className="custom-option-row">
            <span className="custom-option-label">Text colour</span>
            <div className="custom-seg" role="group" aria-label="Text colour">
              <button
                type="button"
                aria-pressed={config.textScheme === 'light'}
                className={config.textScheme === 'light' ? 'solid' : 'ghost'}
                onClick={() => setTextScheme('light')}
              >
                Light text
              </button>
              <button
                type="button"
                aria-pressed={config.textScheme === 'dark'}
                className={config.textScheme === 'dark' ? 'solid' : 'ghost'}
                onClick={() => setTextScheme('dark')}
              >
                Dark text
              </button>
            </div>
          </div>
        </div>

        <div className="cp-card">
          <div className="cp-head">
            <span>Colour picker</span>
            <span className="cp-hint">Accent</span>
          </div>

          <div className="cp-stage">
            <div className="cp-swatch" style={{ background: hex }} aria-label={`Selected colour ${hex}`} />
            <div
              ref={svRef}
              className="cp-sv"
              style={{ backgroundColor: pureHueHex }}
              onPointerDown={handleSvPointerDown}
              onPointerMove={handleSvPointerMove}
              onKeyDown={handleSvKeyDown}
              role="slider"
              aria-label="Saturation and brightness"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={hsv.s}
              aria-valuetext={`Saturation ${hsv.s}%, brightness ${hsv.v}%`}
              tabIndex={0}
            >
              <div className="cp-sv-white" />
              <div className="cp-sv-black" />
              <span
                className="cp-reticle"
                style={{ left: `${hsv.s}%`, top: `${100 - hsv.v}%`, backgroundColor: hex }}
              />
            </div>
          </div>

          <div
            ref={hueRef}
            className="cp-hue"
            onPointerDown={handleHuePointerDown}
            onPointerMove={handleHuePointerMove}
            onKeyDown={handleHueKeyDown}
            role="slider"
            aria-label="Hue"
            aria-valuemin={0}
            aria-valuemax={359}
            aria-valuenow={hsv.h}
            tabIndex={0}
          >
            <div className="cp-hue-track" aria-hidden="true" />
            <span
              className="cp-hue-thumb"
              style={{ left: `${(hsv.h / 359) * 100}%`, backgroundColor: pureHueHex }}
            />
          </div>

          <div className="cp-hex-box">
            <span className="cp-box-label cp-box-label-center">HEX</span>
            <input
              className="cp-hex-input"
              value={hexDraft}
              onChange={event => handleHexInput(event.target.value)}
              onBlur={() => setHexDraft(hex)}
              spellCheck={false}
              aria-label="HEX colour code"
            />
            <button type="button" className="cp-copy-btn" onClick={copyHex} title={copied ? 'Copied' : 'Copy HEX'}>
              {copied ? 'Copied' : (
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <rect x="9" y="9" width="13" height="13" rx="2" />
                  <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
                </svg>
              )}
            </button>
          </div>

          <div className="cp-grid">
            <div className="cp-field">
              <span className="cp-box-label">RGB</span>
              <span>{rgb.r}, {rgb.g}, {rgb.b}</span>
            </div>
            <div className="cp-field">
              <span className="cp-box-label">CMYK</span>
              <span>{cmyk.c}%, {cmyk.m}%, {cmyk.y}%, {cmyk.k}%</span>
            </div>
            <div className="cp-field">
              <span className="cp-box-label">HSV</span>
              <span>{hsv.h}°, {hsv.s}%, {hsv.v}%</span>
            </div>
            <div className="cp-field">
              <span className="cp-box-label">HSL</span>
              <span>{hsl.h}°, {hsl.s}%, {hsl.l}%</span>
            </div>
          </div>
        </div>

        <footer className="custom-theme-foot">
          <button type="button" className="ghost tiny" onClick={resetAll}>Reset default</button>
          <button type="button" className="solid tiny" onClick={onClose}>Done</button>
        </footer>
      </div>
    </div>,
    document.body
  )
}
