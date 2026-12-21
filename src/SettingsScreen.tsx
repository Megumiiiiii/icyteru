import { lazy, Suspense, useContext, useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import { Capacitor } from '@capacitor/core'
import { PhoneNav } from './phone'
import { SakugaField } from './SakugaField'
import { isSakugaEnabled, setSakugaEnabled } from './sakuga'
import { SakugaProgressBar, useSakugaEnabled } from './SakugaProgressBar'
import { loadWorkspaceSettings, normalizeWorkspaceUrl, saveWorkspaceSettings, withVncSocketPath } from './workspace-config'
import { errorText } from '../shared/protocol'
import { APP_VERSION } from './version'
import { getCustomTheme, setCustomTheme, type CustomThemeConfig } from './customTheme'
import { isNextPromptEnabled, setNextPromptEnabled } from './nextPrompt'

const CustomThemeModal = lazy(() => import('./CustomThemeModal').then(m => ({ default: m.CustomThemeModal })))
import { clearPetAnimFile, clearVrmFile, getPetSettings, PET_STATES, savePetAnimFile, saveVrmFile, setPetSettings, subscribePetSettings, type PetMode, type PetPosition, type PetSettings, type PetState } from './pet/petStore'
import {
  getSpokenProgressSettings,
  listAvailableVoices,
  listLocalIrodoriVoices,
  setSpokenProgressSettings,
  SPOKEN_PROGRESS_EVENT,
  spokenProgress,
  type SpokenProgressSettings,
} from './spokenProgress'
import {
  getUiSoundsSettings,
  playUiSound,
  setUiSoundsSettings,
  UI_SOUNDS_EVENT,
  type UiSoundsSettings,
} from './uiSounds'
import { autoFocusSearch, findModelChoiceIndex } from '../shared/model-choice'
import type { AuthMode, FallbackModelEntry, ModelChoice } from '../shared/protocol'
import type { Snapshot, ThemePreference } from '../shared/snapshot'
import { THEME_PREFERENCES } from '../shared/snapshot'
import {
  FONT_OPTIONS,
  TEXT_ZOOM_PRESETS,
  getChatLayout,
  getFontProfile,
  getLinkPreviews,
  getMemoryUpdates,
  getResponseStyle,
  getTextZoom,
  setChatLayout,
  setFontProfile,
  setLinkPreviews,
  setMemoryUpdates,
  setResponseStyle,
  setTextZoom,
  type ChatLayout,
  type FontProfile,
  type ResponseStyle,
} from './presentation'

type Appearance = { dim: number; blur: number; light: string | null; dark: string | null }
type Method = 'password' | 'token'
type SettingsTab = 'general' | 'appearance' | 'companion' | 'system'

const SETTINGS_TABS: Array<{ id: SettingsTab; label: string; hint: string; keywords: string }> = [
  { id: 'general', label: 'Connection & Models', hint: 'Gateway, defaults', keywords: 'connection gateway url password token login model reasoning fallback default' },
  { id: 'appearance', label: 'Appearance', hint: 'Theme, layout, fonts', keywords: 'appearance theme dark light liquid galaxy sea sakura custom chat bubble vivid rich plain font zoom text preview memory background wallpaper blur dim sakuga vfx' },
  { id: 'companion', label: 'Companion & Audio', hint: 'Pet, voice, SFX', keywords: 'companion pet fairy vrm fbx avatar spoken progress tts voice irodori speech ui sound osu lazer click typing chime volume audio' },
  { id: 'system', label: 'Workspace & System', hint: 'Window, alerts, about', keywords: 'layout title panel window tray close explorer context menu send to workspace terminal ttyd vnc screen background notification approval update version about' },
]

function SettingsTabIcon({ id }: { id: SettingsTab }) {
  if (id === 'general') {
    return (
      <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M12 2v4M12 18v4M4.93 4.93l2.83 2.83M16.24 16.24l2.83 2.83M2 12h4M18 12h4M4.93 19.07l2.83-2.83M16.24 7.76l2.83-2.83" />
      </svg>
    )
  }
  if (id === 'appearance') {
    return (
      <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <circle cx="13.5" cy="6.5" r="0.8" fill="currentColor" />
        <circle cx="17.5" cy="10.5" r="0.8" fill="currentColor" />
        <circle cx="8.5" cy="7.5" r="0.8" fill="currentColor" />
        <circle cx="6.5" cy="12.5" r="0.8" fill="currentColor" />
        <path d="M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.93 0 1.5-.75 1.5-1.5 0-.39-.15-.74-.39-1.01-.23-.26-.38-.61-.38-.99 0-.83.67-1.5 1.5-1.5H16c3.31 0 6-2.69 6-6 0-4.96-4.49-9-10-9Z" />
      </svg>
    )
  }
  if (id === 'companion') {
    return (
      <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
        <path d="M11 5 6 9H2v6h4l5 4V5Z" />
        <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
        <path d="M19.07 4.93a10 10 0 0 1 0 14.14" />
      </svg>
    )
  }
  return (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="3" y="4" width="18" height="13" rx="2" />
      <path d="M8 21h8M12 17v4" />
    </svg>
  )
}

export function SettingsScreen({ snapshot, appearance, onAppearance, leftTitle, onLeftTitle }: {
  snapshot: Snapshot
  appearance: Appearance | null
  onAppearance: (appearance: Appearance) => void
  leftTitle: string
  onLeftTitle: (value: string) => void
}) {
  const [activeTab, setActiveTab] = useState<SettingsTab>('general')
  const [settingsSearch, setSettingsSearch] = useState('')
  const searchNeedle = settingsSearch.trim().toLowerCase()
  const filteredTabs = useMemo(
    () => (searchNeedle
      ? SETTINGS_TABS.filter(tab => `${tab.label} ${tab.hint} ${tab.keywords}`.toLowerCase().includes(searchNeedle))
      : SETTINGS_TABS),
    [searchNeedle]
  )
  const visibleTab: SettingsTab = filteredTabs.some(t => t.id === activeTab)
    ? activeTab
    : (filteredTabs[0]?.id ?? activeTab)
  const phone = useContext(PhoneNav)
  const [url, setUrl] = useState(snapshot.connection.url)
  const [token, setToken] = useState<string | undefined>(undefined)
  const [username, setUsername] = useState<string | undefined>(undefined)
  const [password, setPassword] = useState<string | undefined>(undefined)
  const [mode, setMode] = useState<AuthMode>(snapshot.connection.authMode)
  const [method, setMethod] = useState<Method>(snapshot.connection.method || (snapshot.connection.authMode === 'token' ? 'token' : 'password'))
  const [message, setMessage] = useState('')
  const [notifyNote, setNotifyNote] = useState('')
  const [approvalNote, setApprovalNote] = useState('')
  const [globalNote, setGlobalNote] = useState('')
  const [appearanceNote, setAppearanceNote] = useState('')
  const [busy, setBusy] = useState(false)
  const [confirmForget, setConfirmForget] = useState(false)
  const [sakugaOn, setSakugaOn] = useState(isSakugaEnabled)
  const [chatLayout, setChatLayoutState] = useState<ChatLayout>(getChatLayout)
  const [responseStyle, setResponseStyleState] = useState<ResponseStyle>(getResponseStyle)
  const [fontProfile, setFontProfileState] = useState<FontProfile>(getFontProfile)
  const [textZoom, setTextZoomState] = useState<number>(getTextZoom)
  const [linkPreviews, setLinkPreviewsState] = useState<boolean>(getLinkPreviews)
  const [memoryUpdates, setMemoryUpdatesState] = useState<boolean>(getMemoryUpdates)
  const [liquidTint, setLiquidTint] = useState(() => {
    try {
      const raw = Number(localStorage.getItem('icyteru-liquid-tint'))
      return Number.isFinite(raw) ? Math.min(1, Math.max(0, raw)) : 0.15
    } catch {
      return 0.15
    }
  })
  const [customTheme, setCustomThemeState] = useState<CustomThemeConfig>(getCustomTheme)
  const [customModalOpen, setCustomModalOpen] = useState(false)
  const [nextPromptOn, setNextPromptOn] = useState(() => isNextPromptEnabled())
  const [accentBgTint, setAccentBgTint] = useState(() => {
    try { return localStorage.getItem('icyteru-accent-bg-tint') === '1' } catch { return false }
  })
  const isLiquid = snapshot.connection.theme === 'liquid-light'
    || snapshot.connection.theme === 'liquid-dark'
    || snapshot.connection.theme === 'transparent'
    || snapshot.connection.theme === 'galaxy'
    || snapshot.connection.theme === 'sea'
    || (snapshot.connection.theme === 'custom' && customTheme.surface === 'liquid')
  function changeLiquidTint(next: number) {
    const clamped = Math.min(1, Math.max(0, next))
    setLiquidTint(clamped)
    try { localStorage.setItem('icyteru-liquid-tint', String(clamped)) } catch { /* ignore */ }
    document.documentElement.style.setProperty('--liquid-tint', String(clamped))
    window.dispatchEvent(new Event('icyteru:liquid-tint'))
  }
  const [globalModelIndex, setGlobalModelIndex] = useState(() =>
    findModelChoiceIndex(snapshot.models, snapshot.globalModel, snapshot.globalProvider)
  )
  const [globalReasoningLevel, setGlobalReasoningLevel] = useState(snapshot.globalReasoning || 'medium')
  const [fallbackRows, setFallbackRows] = useState<FallbackModelEntry[]>(() => snapshot.fallbackModels)
  const picked = useRef(false)

  useEffect(() => {
    const target = url.trim()
    picked.current = false
    if (!/^https?:\/\//i.test(target)) return
    let cancelled = false
    const timer = setTimeout(async () => {
      try {
        const found = await window.icyteru.probeAuth({ url: target })
        if (found.ok && !cancelled) {
          setMode(found.mode)
          if (!picked.current) {
            if (found.mode === 'token') setMethod('token')
            else if (found.mode === 'password') setMethod('password')
          }
        }
      } catch {
        // Keep the last known mode; saving still tests the credentials directly.
      }
    }, 500)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [url])

  useEffect(() => {
    setGlobalModelIndex(findModelChoiceIndex(snapshot.models, snapshot.globalModel, snapshot.globalProvider))
  }, [snapshot.globalModel, snapshot.globalProvider, snapshot.models])

  useEffect(() => {
    setGlobalReasoningLevel(snapshot.globalReasoning || 'medium')
  }, [snapshot.globalReasoning, snapshot.activeProfile, snapshot.activeGatewayId])

  useEffect(() => {
    setFallbackRows(snapshot.fallbackModels)
  }, [snapshot.fallbackModels, snapshot.activeProfile, snapshot.activeGatewayId])

  function choose(next: Method) {
    picked.current = true
    setMethod(next)
  }

  const payload = {
    url,
    method,
    ...(method === 'password'
      ? {
        ...(username === undefined ? {} : { username }),
        ...(password === undefined ? {} : { password }),
        token: ''
      }
      : {
        ...(token === undefined ? {} : { token }),
        username: '',
        password: ''
      })
  }

  async function save() {
    setBusy(true)
    setMessage('')
    try {
      await window.icyteru.saveConnection(payload)
      setToken(undefined)
      setUsername(undefined)
      setPassword(undefined)
      setMessage('Saved. Icyteru is using this gateway.')
    } catch (error) {
      setMessage(errorText(error, 'Could not save.'))
    } finally {
      setBusy(false)
    }
  }

  async function saveGlobalDefaults() {
    setBusy(true)
    setGlobalNote('')
    try {
      const model = snapshot.models[globalModelIndex]
      if (model) {
        await window.icyteru.setModel(model.id, model.providerId || model.provider)
      }
      // Only write the reasoning level when it actually changed: an unconditional
      // config.set carries this.live's session id, which the gateway refuses with
      // not_found after a profile switch — the model saved, the screen said "not found".
      // Skip when the snapshot has not loaded the profile's level yet: the
      // dropdown defaults to 'medium', so comparing against an empty snapshot
      // would write 'medium' over a level the user never touched.
      const currentReasoning = (snapshot.globalReasoning || '').trim().toLowerCase()
      if (currentReasoning && globalReasoningLevel.trim().toLowerCase() !== currentReasoning) {
        await window.icyteru.setGlobalReasoning(globalReasoningLevel)
      }
      const cleanedFallbacks = fallbackRows.filter(entry => entry.provider.trim() && entry.model.trim())
      if (JSON.stringify(cleanedFallbacks) !== JSON.stringify(snapshot.fallbackModels)) {
        await window.icyteru.setFallbackModels(cleanedFallbacks)
      }
      setGlobalNote('Global defaults saved. New chats use them.')
    } catch (error) {
      setGlobalNote(errorText(error, 'Could not save the global defaults.'))
    } finally {
      setBusy(false)
    }
  }

  return (
    <main className="settings">
      <header className="chat-bar">
        <div>
          <h1>Settings</h1>
          <p>{snapshot.hermesVersion ? `Hermes ${snapshot.hermesVersion}` : 'Gateway'}</p>
        </div>
        <div className="bar-actions">
          <button className="top-action tiny phone-only" onClick={() => { phone.setView('roster'); void window.icyteru.showScreen('chat') }} type="button">Bots</button>
          <button className="top-action tiny" onClick={() => { phone.setView('chat'); void window.icyteru.showScreen('chat') }} type="button">Back to chat</button>
        </div>
      </header>
      <div className="settings-layout">
        <nav className="settings-nav" aria-label="Settings categories">
          <div className="settings-search-wrap">
            <input
              type="search"
              className="settings-search"
              value={settingsSearch}
              onChange={event => setSettingsSearch(event.target.value)}
              placeholder="Find setting…"
              aria-label="Find a setting"
            />
          </div>
          {filteredTabs.map(tab => (
            <button
              key={tab.id}
              type="button"
              className={visibleTab === tab.id ? 'settings-nav-item active' : 'settings-nav-item'}
              aria-current={visibleTab === tab.id ? 'page' : undefined}
              onClick={() => setActiveTab(tab.id)}
            >
              <SettingsTabIcon id={tab.id} />
              <span className="settings-nav-copy">
                <strong>{tab.label}</strong>
                <small>{tab.hint}</small>
              </span>
            </button>
          ))}
          {filteredTabs.length === 0 && (
            <p className="hint" style={{ padding: '6px 8px', margin: 0 }}>No matching category.</p>
          )}
        </nav>
        <div className="settings-body">
          {visibleTab === 'general' && (
            <>
              <section>
                <h2>Connection</h2>
          <label>
            Gateway URL
            <SakugaField value={url} onChange={setUrl} label="Gateway URL" />
          </label>
          <div className="auth-tabs" role="tablist" aria-label="Sign in method">
            <button
              className={method === 'password' ? 'auth-tab selected' : 'auth-tab'}
              role="tab"
              aria-selected={method === 'password'}
              onClick={() => choose('password')}
              type="button"
            >
              Password
            </button>
            <button
              className={method === 'token' ? 'auth-tab selected' : 'auth-tab'}
              role="tab"
              aria-selected={method === 'token'}
              onClick={() => choose('token')}
              type="button"
            >
              Token
            </button>
          </div>
          {mode === 'none' && <p className="hint">This gateway is open. No login is needed.</p>}
          {method === 'password' ? (
            <>
              <label>
                Username
                <input
                  value={username ?? ''}
                  onChange={event => setUsername(event.target.value)}
                  placeholder={snapshot.connection.hasPassword ? 'Saved on this computer.' : 'Your dashboard username'}
                  autoComplete="username"
                  spellCheck={false}
                />
              </label>
              <label>
                Password
                <input
                  type="password"
                  value={password ?? ''}
                  onChange={event => setPassword(event.target.value)}
                  placeholder={snapshot.connection.hasPassword ? 'Saved on this computer. Type to replace it.' : 'Your dashboard password'}
                  autoComplete="current-password"
                />
              </label>
            </>
          ) : (
            <label>
              Session token
              <input
                type="password"
                value={token ?? ''}
                onChange={event => setToken(event.target.value)}
                placeholder={snapshot.connection.hasToken ? 'Saved on this computer. Type to replace it.' : "Paste your gateway's session token"}
                spellCheck={false}
              />
            </label>
          )}
          <p className="hint">
            Pick how this gateway signs you in. Leave a field blank to keep the credential already saved on this computer.
          </p>
          <div className="row">
            <button className="solid" disabled={busy} onClick={() => void save()} type="button">Test and save</button>
            <button className="ghost" onClick={() => void window.icyteru.reconnect()} type="button">Reconnect</button>
            {confirmForget ? (
              <>
                <button
                  className="ghost danger"
                  disabled={busy}
                  onClick={() => {
                    setBusy(true)
                    void window.icyteru.forgetConnection().finally(() => setBusy(false))
                  }}
                  type="button"
                >
                  Forget gateway?
                </button>
                <button className="ghost" onClick={() => setConfirmForget(false)} type="button">Keep</button>
              </>
            ) : (
              <button className="ghost danger" onClick={() => setConfirmForget(true)} type="button">Forget gateway</button>
            )}
          </div>
          {message && <p className="hint">{message}</p>}
        </section>
        <section>
          <h2>Global defaults</h2>
          <div className="settings-model-field">
            <span className="settings-field-label">Default model</span>
            <GlobalModelPicker models={snapshot.models} value={globalModelIndex} onChange={setGlobalModelIndex} />
          </div>
          <div className="settings-model-field">
            <span className="settings-field-label">Default reasoning</span>
            <GlobalReasoningPicker value={globalReasoningLevel} onChange={setGlobalReasoningLevel} />
          </div>
          <FallbackModelsField
            models={snapshot.models}
            rows={fallbackRows}
            onChange={setFallbackRows}
          />
          <p className="hint">New chats use these defaults, and fallback models are tried in order if the primary model fails. You can still switch model or reasoning per chat.</p>
          <div className="row">
            <button className="solid" disabled={busy} onClick={() => void saveGlobalDefaults()} type="button">Save global defaults</button>
          </div>
          {globalNote && <p className="hint">{globalNote}</p>}
        </section>
            </>
          )}
          {visibleTab === 'system' && (
            <div className="settings-row-2">
              <section>
                <h2>Layout</h2>
                <label>
                  Left panel title
                  <input value={leftTitle} onChange={event => onLeftTitle(event.target.value)} placeholder="Agents" spellCheck={false} />
                </label>
                <p className="hint">Drag the divider between panels to resize them. Widths and this title are remembered on this device.</p>
              </section>
              <WindowCloseCard />
            </div>
          )}
          {visibleTab === 'appearance' && (
            <section>
              <h2>Appearance</h2>
          <div className="theme-choices theme-grid">
            {THEME_PREFERENCES.filter(theme => theme !== 'custom').map(theme => (
              <button
                key={theme}
                className={snapshot.connection.theme === theme ? 'solid' : 'ghost'}
                onClick={() => void window.icyteru.setTheme(theme)}
                type="button"
              >
                {themeLabel(theme)}
              </button>
            ))}
          </div>
          <div className="row sakuga-toggle-row centered custom-theme-trigger-row">
            <button
              className={snapshot.connection.theme === 'custom' ? 'solid custom-theme-trigger' : 'ghost custom-theme-trigger'}
              type="button"
              onClick={() => {
                if (snapshot.connection.theme !== 'custom') {
                  void window.icyteru.setTheme('custom')
                }
                setCustomModalOpen(true)
              }}
            >
              <span className="custom-theme-dot" style={{ background: customTheme.accent }} aria-hidden="true" />
              Custom
            </button>
          </div>
          {customModalOpen && (
            <Suspense fallback={null}>
              <CustomThemeModal
                config={customTheme}
                hasLightImage={Boolean(appearance?.light)}
                hasDarkImage={Boolean(appearance?.dark)}
                onChange={next => {
                  const saved = setCustomTheme(next)
                  setCustomThemeState(saved)
                  if (snapshot.connection.theme !== 'custom') {
                    void window.icyteru.setTheme('custom')
                  }
                }}
                onClose={() => setCustomModalOpen(false)}
              />
            </Suspense>
          )}
          <div className="presentation-section">
            <h3 className="presentation-heading">Chat layout</h3>
            <p className="hint">Where your messages and replies sit.</p>
            <div className="presentation-grid two-col" role="radiogroup" aria-label="Chat layout">
              <button
                type="button"
                role="radio"
                aria-checked={chatLayout === 'bubbles'}
                className={`presentation-card${chatLayout === 'bubbles' ? ' selected' : ''}`}
                onClick={() => setChatLayoutState(setChatLayout('bubbles'))}
              >
                <div className="presentation-wireframe layout-bubbles" aria-hidden="true">
                  <span className="wf-user" />
                  <span className="wf-bot-bubble" />
                  <span className="wf-user short" />
                </div>
                <div className="presentation-meta">
                  <strong>Bubbles both sides</strong>
                  <span className="presentation-radio" aria-hidden="true" />
                </div>
                <small>Both your messages and replies sit in bubbles.</small>
              </button>
              <button
                type="button"
                role="radio"
                aria-checked={chatLayout === 'user-bubble'}
                className={`presentation-card${chatLayout === 'user-bubble' ? ' selected' : ''}`}
                onClick={() => setChatLayoutState(setChatLayout('user-bubble'))}
              >
                <div className="presentation-wireframe layout-user-only" aria-hidden="true">
                  <span className="wf-user" />
                  <span className="wf-line" />
                  <span className="wf-line wide" />
                  <span className="wf-line mid" />
                  <span className="wf-user short" />
                </div>
                <div className="presentation-meta">
                  <strong>User bubble only</strong>
                  <span className="presentation-radio" aria-hidden="true" />
                </div>
                <small>Your messages in a bubble, replies as flowing text.</small>
              </button>
            </div>
          </div>
          <div className="presentation-section">
            <h3 className="presentation-heading">Response style</h3>
            <p className="hint">How replies are drawn.</p>
            <div className="presentation-grid three-col" role="radiogroup" aria-label="Response style">
              <button
                type="button"
                role="radio"
                aria-checked={responseStyle === 'vivid'}
                className={`presentation-card${responseStyle === 'vivid' ? ' selected' : ''}`}
                onClick={() => setResponseStyleState(setResponseStyle('vivid'))}
              >
                <div className="presentation-wireframe style-vivid" aria-hidden="true">
                  <div className="wf-cards">
                    <span className="wf-stat-box" />
                    <span className="wf-stat-box" />
                  </div>
                  <div className="wf-bars">
                    <i style={{ height: '42%' }} />
                    <i style={{ height: '68%' }} />
                    <i style={{ height: '54%' }} />
                    <i style={{ height: '90%' }} />
                  </div>
                </div>
                <div className="presentation-meta">
                  <strong>Vivid UI</strong>
                  <span className="presentation-radio" aria-hidden="true" />
                </div>
                <small>Cards, tables, and charts when they help.</small>
              </button>
              <button
                type="button"
                role="radio"
                aria-checked={responseStyle === 'rich'}
                className={`presentation-card${responseStyle === 'rich' ? ' selected' : ''}`}
                onClick={() => setResponseStyleState(setResponseStyle('rich'))}
              >
                <div className="presentation-wireframe style-rich" aria-hidden="true">
                  <span className="wf-line title" />
                  <span className="wf-line wide" />
                  <span className="wf-code-box" />
                </div>
                <div className="presentation-meta">
                  <strong>Rich text</strong>
                  <span className="presentation-radio" aria-hidden="true" />
                </div>
                <small>Standard Markdown headings, lists, and code.</small>
              </button>
              <button
                type="button"
                role="radio"
                aria-checked={responseStyle === 'plain'}
                className={`presentation-card${responseStyle === 'plain' ? ' selected' : ''}`}
                onClick={() => setResponseStyleState(setResponseStyle('plain'))}
              >
                <div className="presentation-wireframe style-plain" aria-hidden="true">
                  <span className="wf-line wide" />
                  <span className="wf-line wide" />
                  <span className="wf-line mid" />
                </div>
                <div className="presentation-meta">
                  <strong>Plain text</strong>
                  <span className="presentation-radio" aria-hidden="true" />
                </div>
                <small>Clean text without Markdown formatting.</small>
              </button>
            </div>
          </div>
          {isLiquid && (
            <div className="liquid-glass-control">
              <div className="liquid-slider-pill">
                <span className="liquid-icon" aria-hidden="true" title="Clear">
                  <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinejoin="round">
                    <rect x="3.5" y="4.5" width="11" height="11" rx="3" />
                    <rect x="9.5" y="8.5" width="11" height="11" rx="3" />
                  </svg>
                </span>
                <div className="liquid-range-wrap">
                  <input
                    className="liquid-range"
                    type="range"
                    min={0}
                    max={1}
                    step={0.02}
                    aria-label="Liquid Glass clarity and tint"
                    value={liquidTint}
                    onChange={event => changeLiquidTint(Number(event.target.value))}
                  />
                  <div className="liquid-ticks" aria-hidden="true">
                    <span /><span /><span />
                  </div>
                </div>
                <span className="liquid-icon" aria-hidden="true" title="Tinted">
                  <svg width="22" height="22" viewBox="0 0 24 24" fill="currentColor">
                    <rect x="3.5" y="4.5" width="11" height="11" rx="3" opacity="0.55" />
                    <rect x="9.5" y="8.5" width="11" height="11" rx="3" />
                  </svg>
                </span>
              </div>
              <p className="hint liquid-caption">Clear is more transparent and tinted increases opacity, adding contrast to content and controls.</p>
            </div>
          )}
          <div className="presentation-section">
            <h3 className="presentation-heading">Font &amp; text size</h3>
            <p className="hint">Choose a typeface and scale chat text across the app.</p>
            <div className="font-grid" role="radiogroup" aria-label="Font family">
              {FONT_OPTIONS.map(opt => (
                <button
                  key={opt.id}
                  type="button"
                  role="radio"
                  aria-checked={fontProfile === opt.id}
                  className={`font-card${fontProfile === opt.id ? ' selected' : ''}`}
                  onClick={() => setFontProfileState(setFontProfile(opt.id))}
                >
                  <strong style={{ fontFamily: opt.family }}>{opt.label}</strong>
                  <small style={{ fontFamily: opt.family }}>{opt.sample}</small>
                </button>
              ))}
            </div>
            <div className="zoom-bar">
              <span className="settings-field-label">Text zoom ({textZoom}%)</span>
              <div className="zoom-presets">
                {TEXT_ZOOM_PRESETS.map(pct => (
                  <button
                    key={pct}
                    type="button"
                    className={textZoom === pct ? 'solid tiny' : 'ghost tiny'}
                    onClick={() => setTextZoomState(setTextZoom(pct))}
                  >
                    {pct}%
                  </button>
                ))}
              </div>
              <input
                type="range"
                min={75}
                max={200}
                step={5}
                aria-label="Text zoom percentage"
                value={textZoom}
                onChange={event => setTextZoomState(setTextZoom(Number(event.target.value)))}
              />
            </div>
          </div>
          <div className="appearance-toggles">
            <div className="toggle-row">
              <div className="toggle-info">
                <span className="toggle-icon" aria-hidden="true">
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" aria-hidden="true">
                    <path d="M6.6 9.4a2.8 2.8 0 0 0 4 0l2-2a2.8 2.8 0 0 0-4-4l-1 1" />
                    <path d="M9.4 6.6a2.8 2.8 0 0 0-4 0l-2 2a2.8 2.8 0 0 0 4 4l1-1" />
                  </svg>
                </span>
                <div>
                  <strong>Link previews</strong>
                  <small>Rich embeds from sites like YouTube and X.</small>
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={linkPreviews}
                aria-label="Link previews"
                className={`toggle-switch${linkPreviews ? ' on' : ''}`}
                onClick={() => setLinkPreviewsState(setLinkPreviews(!linkPreviews))}
              >
                <span className="toggle-thumb" />
              </button>
            </div>
            <div className="toggle-row">
              <div className="toggle-info">
                <span className="toggle-icon" aria-hidden="true">
                  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" aria-hidden="true">
                    <rect x="3.5" y="3.5" width="9" height="9" rx="1.5" />
                    <rect x="6.3" y="6.3" width="3.4" height="3.4" rx="0.6" />
                    <path d="M6.5 3.5V1.8M9.5 3.5V1.8M6.5 14.2v-1.7M9.5 14.2v-1.7M3.5 6.5H1.8M3.5 9.5H1.8M14.2 6.5h-1.7M14.2 9.5h-1.7" />
                  </svg>
                </span>
                <div>
                  <strong>Memory updates</strong>
                  <small>A note when Hermes updates its memory or skills after a turn.</small>
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={memoryUpdates}
                aria-label="Memory updates"
                className={`toggle-switch${memoryUpdates ? ' on' : ''}`}
                onClick={() => setMemoryUpdatesState(setMemoryUpdates(!memoryUpdates))}
              >
                <span className="toggle-thumb" />
              </button>
            </div>
          </div>
          <div className="appearance-row-2">
            <BackgroundCard
              title="Light background (GitHub & Liquid)"
              image={appearance?.light ?? null}
              onPick={file => {
                setAppearanceNote('')
                void pick('light', file, onAppearance).catch((error: unknown) => {
                  setAppearanceNote(error instanceof Error ? error.message : 'Could not set that background.')
                })
              }}
              onReset={() => {
                setAppearanceNote('')
                void window.icyteru.clearBackground('light').then(onAppearance).catch((error: unknown) => {
                  setAppearanceNote(error instanceof Error ? error.message : 'Could not clear that background.')
                })
              }}
            />
            <BackgroundCard
              title="Dark background (GitHub & Liquid)"
              image={appearance?.dark ?? null}
              onPick={file => {
                setAppearanceNote('')
                void pick('dark', file, onAppearance).catch((error: unknown) => {
                  setAppearanceNote(error instanceof Error ? error.message : 'Could not set that background.')
                })
              }}
              onReset={() => {
                setAppearanceNote('')
                void window.icyteru.clearBackground('dark').then(onAppearance).catch((error: unknown) => {
                  setAppearanceNote(error instanceof Error ? error.message : 'Could not clear that background.')
                })
              }}
            />
          </div>
          {appearanceNote && <p className="hint">{appearanceNote}</p>}
          <div className="appearance-row-2">
            <label>
              Dim the picture ({Math.round((appearance?.dim ?? 0.4) * 100)}%)
              <input
                type="range" min={0} max={0.75} step={0.05}
                value={appearance?.dim ?? 0.4}
                onChange={event => void window.icyteru.setBackdrop(Number(event.target.value), appearance?.blur ?? 12).then(onAppearance)}
              />
            </label>
            <label>
              {isLiquid ? `Glass blur (${Math.round(appearance?.blur ?? 12)} px)` : `Frost the panels (${Math.round(appearance?.blur ?? 12)} px)`}
              <input
                type="range" min={0} max={32} step={1}
                value={appearance?.blur ?? 12}
                onChange={event => void window.icyteru.setBackdrop(appearance?.dim ?? 0.4, Number(event.target.value)).then(onAppearance)}
              />
            </label>
          </div>
          <div className="row sakuga-toggle-row centered">
            <button
              className={sakugaOn ? 'solid' : 'ghost'}
              type="button"
              role="switch"
              aria-checked={sakugaOn}
              onClick={event => {
                const next = !sakugaOn
                setSakugaOn(next)
                void setSakugaEnabled(next, event.currentTarget)
              }}
            >
              Sakuga VFX: {sakugaOn ? 'On' : 'Off'}
            </button>
            <button
              className={accentBgTint ? 'solid' : 'ghost'}
              type="button"
              role="switch"
              aria-checked={accentBgTint}
              onClick={() => {
                const next = !accentBgTint
                setAccentBgTint(next)
                try { localStorage.setItem('icyteru-accent-bg-tint', next ? '1' : '0') } catch { /* ignore */ }
                document.documentElement.dataset.accentTint = next ? 'on' : 'off'
              }}
            >
              Accent background tint: {accentBgTint ? 'On' : 'Off'}
            </button>
            <button
              className={nextPromptOn ? 'solid' : 'ghost'}
              type="button"
              role="switch"
              aria-checked={nextPromptOn}
              onClick={() => {
                const next = !nextPromptOn
                setNextPromptOn(next)
                setNextPromptEnabled(next)
              }}
            >
              Next-prompt suggestions: {nextPromptOn ? 'On' : 'Off'}
            </button>
          </div>
          <p className="hint sakuga-hint-centered">Optional anime/manga impact bursts, subtle ambient accent tint on the background, and Tab-to-accept next-prompt suggestions in the composer.</p>
        </section>
          )}
          {visibleTab === 'companion' && (
            <>
              <VrmPetCard />
              <SpokenProgressCard />
              <UiSoundsCard />
            </>
          )}
          {visibleTab === 'system' && (
            <>
              <WorkspaceCard />
              <BackgroundConnectionCard />
              <div className="settings-row-3">
                <section>
                  <h2>Notifications</h2>
            <p className="hint">The bell in the Agents panel asks the system for permission. Use this button to check that a native notification reaches this device.</p>
            <div className="row">
              <button
                className="ghost"
                onClick={async () => {
                  setNotifyNote('')
                  const granted = await window.icyteru.enableNotifications()
                  if (!granted) {
                    setNotifyNote('Notifications are blocked. Allow Icyteru in the system notification settings, then try again.')
                    return
                  }
                  await window.icyteru.notify({ title: 'Icyteru test', body: 'If you can see this, notifications are working.' })
                  setNotifyNote('Test notification sent. Check your notification shade or toast.')
                }}
                type="button"
              >
                Send test notification
              </button>
            </div>
            {notifyNote && <p className="hint">{notifyNote}</p>}
            <div className="row">
              <button
                className="ghost"
                onClick={async () => {
                  setApprovalNote('')
                  try {
                    const result = await window.icyteru.testApproval()
                    setApprovalNote(result.ok ? 'Test approval card published to the connected session.' : 'The gateway did not accept the test approval.')
                  } catch (error) {
                    setApprovalNote(error instanceof Error ? error.message : 'Could not publish the test approval.')
                  }
                }}
                type="button"
              >
                Test approval card
              </button>
            </div>
            {approvalNote && <p className="hint">{approvalNote}</p>}
          </section>
          <UpdateCard />
          <section>
            <h2>About</h2>
            <p>
              Icyteru {appVersion()} talks to the Hermes gateway the same way Hermes Desktop does: HTTP <code>/api/status</code> and the <code>/api/ws</code> JSON-RPC chat socket. Models, memory, tools, skills, and chat history stay on your Hermes.
            </p>
          </section>
        </div>
            </>
          )}
        </div>
      </div>
    </main>
  )
}


type UpdateView =
  | { kind: 'idle' }
  | { kind: 'checking' }
  | { kind: 'current' }
  | { kind: 'available'; version: string }
  | { kind: 'downloading'; version: string; percent: number }
  | { kind: 'installing'; version: string }
  | { kind: 'error'; message: string }


function WorkspaceCard() {
  const [form, setForm] = useState(() => loadWorkspaceSettings())
  const [note, setNote] = useState('')

  const update = (key: 'terminalUrl' | 'screenUrl' | 'username' | 'password' | 'accessToken') =>
    (event: { target: { value: string } }) => {
      setForm(current => ({ ...current, [key]: event.target.value }))
      setNote('')
    }

  const save = () => {
    const next = {
      terminalUrl: normalizeWorkspaceUrl(form.terminalUrl),
      screenUrl: withVncSocketPath(form.screenUrl),
      username: '',
      password: '',
      accessToken: form.accessToken.trim()
    }
    saveWorkspaceSettings(next)
    // An already-mounted Workspace pane re-reads this instead of waiting for a remount.
    window.dispatchEvent(new Event('icyteru-workspace-settings-changed'))
    setForm(next)
    setNote('Saved. Reopen the Workspace tab to use it.')
  }

  return (
    <section>
      <h2>Workspace</h2>
      <p className="hint">
        Terminal (ttyd) and bot screen (noVNC) endpoints. An embedded frame cannot answer a sign-in prompt, so the
        access token from <code>~/.config/icyteru/workspace.env</code> authenticates it instead. Stored on this
        computer only.
      </p>
      <label className="field">
        <span>Terminal URL</span>
        <input value={form.terminalUrl} onChange={update('terminalUrl')} placeholder="https://hermes.example.com/ttyd/" spellCheck={false} />
      </label>
      <label className="field">
        <span>Bot screen URL</span>
        <input value={form.screenUrl} onChange={update('screenUrl')} placeholder="https://hermes.example.com/vnc/vnc.html" spellCheck={false} />
      </label>
      <label className="field">
        <span>Access token</span>
        <input value={form.accessToken} onChange={update('accessToken')} placeholder="from ~/.config/icyteru/workspace.env" autoComplete="off" spellCheck={false} />
      </label>
      <div className="row">
        <button className="solid" type="button" onClick={save}>Save workspace</button>
        {note && <span className="hint">{note}</span>}
      </div>
    </section>
  )
}

function SpokenProgressCard() {
  const [settings, setSettings] = useState<SpokenProgressSettings>(() => getSpokenProgressSettings())
  const [voices, setVoices] = useState<SpeechSynthesisVoice[]>(() => listAvailableVoices())
  const [irodoriVoices, setIrodoriVoices] = useState<Array<{ name: string; path: string }>>([])
  const [note, setNote] = useState('')
  const [testing, setTesting] = useState(false)

  useEffect(() => {
    let cancelled = false
    const localUrl = settings.irodoriUrl.trim()
    const loader = localUrl
      ? listLocalIrodoriVoices(localUrl)
      : (window.icyteru.listIrodoriVoices?.() ?? Promise.resolve([]))
    void loader.then(list => {
      if (!cancelled && Array.isArray(list)) setIrodoriVoices(list)
    }).catch(() => undefined)
    return () => { cancelled = true }
  }, [settings.irodoriUrl])

  useEffect(() => {
    const sync = () => setSettings(getSpokenProgressSettings())
    window.addEventListener(SPOKEN_PROGRESS_EVENT, sync)
    const refreshVoices = () => setVoices(listAvailableVoices())
    refreshVoices()
    if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
      window.speechSynthesis.onvoiceschanged = refreshVoices
    }
    const timer = window.setTimeout(refreshVoices, 500)
    return () => {
      window.removeEventListener(SPOKEN_PROGRESS_EVENT, sync)
      window.clearTimeout(timer)
    }
  }, [])

  const update = (patch: Partial<SpokenProgressSettings>) => {
    const next = setSpokenProgressSettings(patch)
    setSettings(next)
    if (patch.enabled === false) spokenProgress.stop()
  }

  return (
    <section>
      <h2>Spoken Progress</h2>
      <p className="hint">
        Reads Hermes&apos;s live progress lines (preambles) and a concise summary of the final reply out loud in normal text chat.
      </p>
      <div className="row">
        <button
          type="button"
          className={settings.enabled ? 'solid' : 'ghost'}
          aria-pressed={settings.enabled}
          onClick={() => update({ enabled: !settings.enabled })}
        >
          Spoken Progress: {settings.enabled ? 'On' : 'Off'}
        </button>
        <button
          type="button"
          className={settings.engine === 'local' ? 'solid' : 'ghost'}
          aria-pressed={settings.engine === 'local'}
          onClick={() => update({ engine: 'local' })}
        >
          Local / Edge Natural
        </button>
        <button
          type="button"
          className={settings.engine === 'gateway' ? 'solid' : 'ghost'}
          aria-pressed={settings.engine === 'gateway'}
          onClick={() => update({ engine: 'gateway' })}
        >
          Gateway TTS
        </button>
        <button
          type="button"
          className={settings.engine === 'irodori' ? 'solid' : 'ghost'}
          aria-pressed={settings.engine === 'irodori'}
          onClick={() => update({ engine: 'irodori' })}
        >
          Irodori (JP)
        </button>
      </div>
      <div className="row" role="group" aria-label="TTS text language">
        <span className="hint" style={{ margin: 0, alignSelf: 'center' }}>TTS text:</span>
        <button
          type="button"
          className={settings.language === 'original' ? 'solid' : 'ghost'}
          aria-pressed={settings.language === 'original'}
          onClick={() => update({ language: 'original' })}
        >
          Reply text
        </button>
        <button
          type="button"
          className={settings.language === 'japanese' ? 'solid' : 'ghost'}
          aria-pressed={settings.language === 'japanese'}
          onClick={() => update({ language: 'japanese' })}
        >
          Japanese
        </button>
      </div>
      {settings.engine === 'irodori' && (
        <div className="spoken-settings-grid">
          <label className="field">
            <span>Irodori voice</span>
            <select
              value={settings.irodoriVoice}
              onChange={e => update({ irodoriVoice: e.target.value })}
            >
              <option value="">Auto (random voice)</option>
              {irodoriVoices.map(v => (
                <option key={v.path} value={v.path}>{v.name}</option>
              ))}
              {settings.irodoriVoice && !irodoriVoices.some(v => v.path === settings.irodoriVoice) && (
                <option value={settings.irodoriVoice}>{settings.irodoriVoice}</option>
              )}
            </select>
          </label>
          <label className="field">
            <span>Local Irodori URL (opsional)</span>
            <input
              type="url"
              autoComplete="off"
              spellCheck={false}
              placeholder="http://127.0.0.1:8795 (kosong = pakai VPS)"
              value={settings.irodoriUrl}
              onChange={e => update({ irodoriUrl: e.target.value })}
            />
          </label>
        </div>
      )}
      {settings.engine === 'gateway' && (
        <div className="spoken-settings-grid">
          <label className="field">
            <span>Gateway TTS provider</span>
            <select
              value={settings.gatewayProvider}
              onChange={e => update({ gatewayProvider: e.target.value })}
            >
              <option value="">Auto (gateway config.yaml)</option>
              <option value="fish-audio">Fish Audio (fish-audio)</option>
              <option value="elevenlabs">ElevenLabs (elevenlabs)</option>
              <option value="openai">OpenAI (openai)</option>
              <option value="edge">Edge TTS (edge)</option>
              <option value="xai">xAI (xai)</option>
              <option value="minimax">MiniMax (minimax)</option>
            </select>
          </label>
          <label className="field">
            <span>Voice ID (opsional)</span>
            <input
              type="text"
              autoComplete="off"
              spellCheck={false}
              placeholder={
                settings.gatewayProvider === 'fish-audio'
                  ? 'Fish Audio reference ID (kosong = default)'
                  : settings.gatewayProvider === 'elevenlabs'
                    ? 'ElevenLabs voice ID (kosong = default)'
                    : settings.gatewayProvider === 'openai'
                      ? 'alloy, nova, shimmer…'
                      : settings.gatewayProvider === 'edge'
                        ? 'id-ID-GadisNeural…'
                        : 'Voice / reference ID (kosong = default)'
              }
              value={settings.gatewayVoiceId}
              onChange={e => update({ gatewayVoiceId: e.target.value })}
            />
          </label>
        </div>
      )}
      <div className="spoken-settings-grid">
        <label className="field">
          <span>{settings.engine !== 'local' ? 'Fallback local voice' : 'Voice'}</span>
          <select
            value={settings.voiceUri}
            onChange={e => update({ voiceUri: e.target.value })}
          >
            <option value="">Auto (prefer Indonesian / English Natural)</option>
            {voices.map(v => (
              <option key={`${v.voiceURI}-${v.name}`} value={v.voiceURI}>
                {v.name} ({v.lang}){v.localService ? ' · offline' : ' · online'}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>Speed ({settings.rate.toFixed(2)}×)</span>
          <input
            type="range"
            min="0.75"
            max="1.45"
            step="0.05"
            value={settings.rate}
            onChange={e => update({ rate: Number(e.target.value) })}
          />
        </label>
      </div>
      <div className="row">
        <button
          type="button"
          className="ghost"
          disabled={testing}
          onClick={async () => {
            setTesting(true)
            setNote('')
            try {
              const sampleText = settings.engine === 'irodori'
                ? 'Halo, suara Irodori sudah siap.'
                : 'Halo, aku lagi cek file dan jalanin test dulu ya, sebentar lagi beres.'
              const res = await spokenProgress.speakNow(
                sampleText,
                settings
              )
              if (res.fallback) {
                setNote('Remote TTS route not available on this server — played using Local voice.')
              } else if (res.engineUsed === 'irodori') {
                setNote('Played via Irodori CPU TTS.')
              } else {
                setNote(res.engineUsed === 'gateway' ? 'Played via Gateway TTS.' : 'Played via Local voice.')
              }
            } finally {
              setTesting(false)
            }
          }}
        >
          {testing ? 'Speaking…' : 'Test voice'}
        </button>
        <button
          type="button"
          className="ghost"
          onClick={() => {
            spokenProgress.stop()
            setNote('')
          }}
        >
          Stop
        </button>
      </div>
      {note && <p className="hint">{note}</p>}
    </section>
  )
}

function UiSoundsCard() {
  const [sfx, setSfx] = useState<UiSoundsSettings>(getUiSoundsSettings)

  useEffect(() => {
    const sync = () => setSfx(getUiSoundsSettings())
    window.addEventListener(UI_SOUNDS_EVENT, sync)
    return () => window.removeEventListener(UI_SOUNDS_EVENT, sync)
  }, [])

  function update(patch: Partial<UiSoundsSettings>) {
    setSfx(setUiSoundsSettings(patch))
  }

  return (
    <section>
      <h2>UI Sounds (osu!lazer)</h2>
      <p className="hint">
        Tactile menu clicks, hover ticks, keyboard typing sounds, and reply chimes from osu!lazer.
      </p>
      <div className="row">
        <button
          type="button"
          className={sfx.enabled ? 'solid' : 'ghost'}
          role="switch"
          aria-checked={sfx.enabled}
          onClick={() => update({ enabled: !sfx.enabled })}
        >
          UI Sounds: {sfx.enabled ? 'On' : 'Off'}
        </button>
        <button
          type="button"
          className={sfx.clicks ? 'solid' : 'ghost'}
          aria-pressed={sfx.clicks}
          disabled={!sfx.enabled}
          onClick={() => update({ clicks: !sfx.clicks })}
        >
          Clicks &amp; Menu
        </button>
        <button
          type="button"
          className={sfx.typing ? 'solid' : 'ghost'}
          aria-pressed={sfx.typing}
          disabled={!sfx.enabled}
          onClick={() => update({ typing: !sfx.typing })}
        >
          Typing
        </button>
        <button
          type="button"
          className={sfx.hover ? 'solid' : 'ghost'}
          aria-pressed={sfx.hover}
          disabled={!sfx.enabled}
          onClick={() => update({ hover: !sfx.hover })}
        >
          Hover
        </button>
        <button
          type="button"
          className={sfx.notifications ? 'solid' : 'ghost'}
          aria-pressed={sfx.notifications}
          disabled={!sfx.enabled}
          onClick={() => update({ notifications: !sfx.notifications })}
        >
          Reply Chime
        </button>
      </div>
      <div className="spoken-settings-grid">
        <label className="field">
          <span>Volume ({sfx.volume}%)</span>
          <input
            type="range"
            min="0"
            max="100"
            step="5"
            disabled={!sfx.enabled}
            value={sfx.volume}
            onChange={e => update({ volume: Number(e.target.value) })}
          />
        </label>
      </div>
      <div className="row">
        <button
          type="button"
          className="ghost"
          data-no-ui-sound="1"
          onClick={() => playUiSound('default-select', { bypassEnabled: true })}
        >
          Test click
        </button>
        <button
          type="button"
          className="ghost"
          data-no-ui-sound="1"
          onClick={() => {
            playUiSound('key-press-1', { bypassEnabled: true })
            window.setTimeout(() => playUiSound('key-press-2', { bypassEnabled: true }), 90)
            window.setTimeout(() => playUiSound('key-press-3', { bypassEnabled: true }), 180)
            window.setTimeout(() => playUiSound('key-confirm', { bypassEnabled: true }), 290)
          }}
        >
          Test typing
        </button>
        <button
          type="button"
          className="ghost"
          data-no-ui-sound="1"
          onClick={() => playUiSound('notification-done', { bypassEnabled: true })}
        >
          Test chime
        </button>
      </div>
    </section>
  )
}

function VrmPetCard() {
  const [pet, setPet] = useState<PetSettings>(() => getPetSettings())
  const [note, setNote] = useState('')
  const [busy, setBusy] = useState(false)
  const fileRef = useRef<HTMLInputElement | null>(null)

  useEffect(() => subscribePetSettings(setPet), [])

  async function onPickFile(file: File | undefined) {
    if (!file) return
    if (!file.name.toLowerCase().endsWith('.vrm')) {
      setNote('Please choose a .vrm file (VRM 0.0 or VRM 1.0, such as your HermesMate avatar).')
      return
    }
    setBusy(true)
    setNote('')
    try {
      const next = await saveVrmFile(file)
      setPet(next)
      setNote(`Loaded ${file.name}.`)
    } catch (err) {
      setNote(errorText(err, 'Could not save the VRM file.'))
    } finally {
      setBusy(false)
    }
  }

  const customAnimCount = Object.keys(pet.customAnims).length

  function selectMode(mode: PetMode) {
    setNote('')
    setPet(setPetSettings({ mode }))
  }

  return (
    <section className="pet-settings-card">
      <div className="pet-card-head">
        <div>
          <h2>Companion Pet</h2>
          <p className="hint">
            Reacts live to agent states, tracks your cursor, syncs with TTS, and pauses in the tray.
          </p>
        </div>
        <div className="pet-mode-seg" role="radiogroup" aria-label="Companion pet mode">
          <button
            type="button"
            role="radio"
            aria-checked={pet.mode === 'off'}
            className={pet.mode === 'off' ? 'active' : ''}
            onClick={() => selectMode('off')}
          >
            Off
          </button>
          <button
            type="button"
            role="radio"
            aria-checked={pet.mode === 'fairy'}
            className={pet.mode === 'fairy' ? 'active' : ''}
            onClick={() => selectMode('fairy')}
          >
            Fairy (Light)
          </button>
          <button
            type="button"
            role="radio"
            aria-checked={pet.mode === 'vrm'}
            className={pet.mode === 'vrm' ? 'active' : ''}
            onClick={() => selectMode('vrm')}
          >
            3D VRM
          </button>
        </div>
      </div>

      {pet.mode === 'fairy' && (
        <p className="hint" style={{ margin: 0 }}>
          Starlight Fairy · Full-body floating chibi (&lt;1 MB RAM). Click to pet, drag to move, double-click to reset corner.
        </p>
      )}

      {pet.mode === 'vrm' && (
        <div className="pet-vrm-bar">
          <input
            ref={fileRef}
            type="file"
            accept=".vrm,.glb,application/octet-stream,*/*"
            style={{ display: 'none' }}
            onChange={event => {
              const f = event.target.files?.[0]
              event.target.value = ''
              void onPickFile(f)
            }}
          />
          <span className="pet-vrm-file" title={pet.fileName || 'No .vrm avatar selected'}>
            {pet.fileName || 'No .vrm avatar selected'}
          </span>
          <div className="row">
            <button className="ghost tiny" type="button" disabled={busy} onClick={() => fileRef.current?.click()}>
              {busy ? 'Saving…' : pet.fileName ? 'Change .vrm' : 'Choose .vrm'}
            </button>
            {pet.fileName && (
              <button
                className="ghost tiny"
                type="button"
                disabled={busy}
                onClick={() => void clearVrmFile().then(next => { setPet(next); setNote('Removed 3D pet avatar.') })}
              >
                Remove
              </button>
            )}
          </div>
        </div>
      )}

      {pet.mode !== 'off' && (
        <div className="pet-compact-grid">
          <div className="field">
            <span>Corner</span>
            <div className="pet-corner-row">
              {(['bottom-right', 'bottom-left'] as PetPosition[]).map(pos => (
                <button
                  key={pos}
                  type="button"
                  className={pet.position === pos && pet.x == null ? 'solid tiny' : 'ghost tiny'}
                  onClick={() => setPet(setPetSettings({ position: pos, x: null, y: null }))}
                >
                  {pos === 'bottom-right' ? 'Bottom right' : 'Bottom left'}
                </button>
              ))}
            </div>
          </div>
          <label className="field">
            <span>Size ({Math.round(pet.scale * 100)}%)</span>
            <input
              type="range"
              min={0.6}
              max={1.6}
              step={0.05}
              value={pet.scale}
              onChange={event => setPet(setPetSettings({ scale: Number(event.target.value) }))}
            />
          </label>
        </div>
      )}

      {pet.mode === 'vrm' && (
        <details className="pet-anim-details">
          <summary>
            Custom animations (.fbx){customAnimCount > 0 ? ` · ${customAnimCount} custom` : ''}
          </summary>
          <div className="pet-anim-grid">
            {PET_STATES.map(st => {
              const customName = pet.customAnims[st]
              const labels: Record<PetState, string> = {
                idle: 'Idle',
                review: 'Thinking',
                run: 'Working',
                wave: 'Turn done',
                jump: 'Todo done',
                failed: 'Failed',
              }
              return (
                <div className="pet-anim-slot" key={st}>
                  <span className="pet-anim-label">{labels[st]}</span>
                  <span className="pet-anim-file">{customName || `Built-in (${st}.fbx)`}</span>
                  <div className="pet-anim-actions">
                    <label className="ghost tiny pet-anim-pick">
                      Change .fbx
                      <input
                        type="file"
                        accept=".fbx,application/octet-stream,*/*"
                        style={{ display: 'none' }}
                        onChange={event => {
                          const f = event.target.files?.[0]
                          event.target.value = ''
                          if (!f) return
                          void savePetAnimFile(st, f).then(next => { setPet(next); setNote(`Updated ${labels[st]} animation (${f.name}).`) })
                        }}
                      />
                    </label>
                    {customName && (
                      <button
                        className="ghost tiny"
                        type="button"
                        onClick={() => void clearPetAnimFile(st).then(next => { setPet(next); setNote(`Reset ${labels[st]} to built-in animation.`) })}
                      >
                        Reset
                      </button>
                    )}
                  </div>
                </div>
              )
            })}
          </div>
        </details>
      )}
      {note && <p className="hint">{note}</p>}
    </section>
  )
}

function UpdateCard() {
  const desktop = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
  const sakuga = useSakugaEnabled()
  const [view, setView] = useState<UpdateView>({ kind: 'idle' })
  const [note, setNote] = useState('')

  useEffect(() => {
    if (!desktop) return
    let cancelled = false
    let unsubscribe: (() => void) | null = null
    void import('./updater').then(mod => {
      if (cancelled) return
      const cached = mod.getCachedUpdate()
      if (cached) setView(current => (current.kind === 'idle' ? { kind: 'available', version: cached.version } : current))
      unsubscribe = mod.subscribeUpdate(next => {
        if (cancelled) return
        if (next) setView(current => (current.kind === 'idle' || current.kind === 'current' ? { kind: 'available', version: next.version } : current))
      })
    }).catch(() => undefined)
    return () => {
      cancelled = true
      unsubscribe?.()
    }
  }, [desktop])

  if (!desktop) return null

  const checkNow = () => {
    setNote('')
    setView({ kind: 'checking' })
    void (async () => {
      const mod = await import('./updater')
      const next = await mod.checkForUpdate()
      if (next.kind === 'available') setView({ kind: 'available', version: next.version })
      else if (next.kind === 'current') setView({ kind: 'current' })
      else if (next.kind === 'error') setView({ kind: 'error', message: next.message })
      else setView({ kind: 'idle' })
    })().catch(() => setView({ kind: 'error', message: 'Could not check for updates.' }))
  }

  const install = () => {
    const version = view.kind === 'available' ? view.version : ''
    setView({ kind: 'downloading', version, percent: 0 })
    void (async () => {
      const mod = await import('./updater')
      const ok = await mod.installUpdate(percent => setView({ kind: 'downloading', version, percent }))
      if (!ok) {
        setView({ kind: 'error', message: 'The update did not install. Try again in a moment.' })
        return
      }
      setView({ kind: 'installing', version })
      setNote('Restarting into the new version…')
      await mod.restartIntoUpdate()
    })().catch(() => setView({ kind: 'error', message: 'The update did not install.' }))
  }

  return (
    <section>
      <h2>Updates</h2>
      <p className="hint">
        Desktop only. Updates are signed by Icyteru's own key and downloaded from the GitHub release page.
      </p>
      <div className="row">
        <button className="ghost" type="button" disabled={view.kind === 'checking' || view.kind === 'downloading' || view.kind === 'installing'} onClick={checkNow}>
          {view.kind === 'checking' ? 'Checking…' : 'Check for updates'}
        </button>
        {view.kind === 'available' && (
          <button className="solid" type="button" onClick={install}>Install {view.version}</button>
        )}
      </div>
      {view.kind === 'current' && <p className="hint">You are on the latest version.</p>}
      {view.kind === 'available' && <p className="hint">Version {view.version} is available.</p>}
      {view.kind === 'downloading' && (
        sakuga ? (
          <SakugaProgressBar value={view.percent / 100} label={`Downloading ${view.version}`} />
        ) : (
          <div
            className="update-progress"
            role="progressbar"
            aria-label={`Downloading ${view.version}`}
            aria-valuenow={view.percent}
            aria-valuemin={0}
            aria-valuemax={100}
          >
            <span style={{ width: `${view.percent}%` }} />
          </div>
        )
      )}
      {view.kind === 'downloading' && <p className="hint">Downloading {view.version}… {view.percent}%</p>}
      {view.kind === 'installing' && <p className="hint">Installing {view.version}…</p>}
      {view.kind === 'error' && <p className="hint">{view.message}</p>}
      {note && <p className="hint">{note}</p>}
    </section>
  )
}

function WindowCloseCard() {
  const api = typeof window.icyteru.getCloseBehavior === 'function' ? window.icyteru : null
  const isWindows = typeof navigator !== 'undefined' && /Windows/i.test(navigator.userAgent)
  const [behavior, setBehavior] = useState<'quit' | 'tray' | null>(null)
  const [explorerMenu, setExplorerMenu] = useState<boolean | null>(null)
  const [explorerBusy, setExplorerBusy] = useState(false)
  const [note, setNote] = useState('')

  useEffect(() => {
    if (!api?.getCloseBehavior) return
    let cancelled = false
    void api.getCloseBehavior()
      .then(value => {
        if (!cancelled) setBehavior(value)
      })
      .catch(() => undefined)
    if (isWindows && api.getExplorerContextMenu) {
      void api.getExplorerContextMenu()
        .then(value => {
          if (!cancelled) setExplorerMenu(value)
        })
        .catch(() => undefined)
    }
    return () => {
      cancelled = true
    }
  }, [])

  if (!api) return null

  const choose = (value: 'quit' | 'tray') => {
    setNote('')
    void api.setCloseBehavior?.(value)
      .then(next => setBehavior(next))
      .catch((error: unknown) => {
        setNote(error instanceof Error ? error.message : 'Could not save that choice.')
      })
  }

  const toggleExplorerMenu = (nextEnabled: boolean) => {
    if (!api.setExplorerContextMenu || explorerBusy) return
    setNote('')
    setExplorerBusy(true)
    void api.setExplorerContextMenu(nextEnabled)
      .then(next => {
        setExplorerMenu(next)
        setNote(next
          ? 'Added "Send to Icyteru" to Windows Explorer right-click menu.'
          : 'Removed "Send to Icyteru" from Windows Explorer right-click menu.')
      })
      .catch((error: unknown) => {
        setNote(error instanceof Error ? error.message : 'Could not update Windows Explorer menu.')
      })
      .finally(() => setExplorerBusy(false))
  }

  return (
    <section>
      <h2>Window</h2>
      <span className="settings-field-label">When I close the window</span>
      <div className="theme-choices">
        <button className={behavior === 'quit' ? 'solid' : 'ghost'} onClick={() => choose('quit')} type="button">
          Quit Icyteru
        </button>
        <button className={behavior === 'tray' ? 'solid' : 'ghost'} onClick={() => choose('tray')} type="button">
          Keep running in the tray
        </button>
      </div>
      <p className="hint">
        Keeping Icyteru in the tray leaves the chat connection and notifications alive after you press X. Reopen it from the
        tray icon, or choose Quit from that menu to close it for real.
      </p>
      {isWindows && api.setExplorerContextMenu && (
        <>
          <span className="settings-field-label" style={{ marginTop: 12 }}>Windows Explorer</span>
          <div className="row">
            <button
              className={explorerMenu ? 'solid' : 'ghost'}
              type="button"
              role="switch"
              aria-checked={Boolean(explorerMenu)}
              disabled={explorerBusy}
              onClick={() => toggleExplorerMenu(!explorerMenu)}
            >
              Send to Icyteru: {explorerMenu ? 'On' : 'Off'}
            </button>
          </div>
          <p className="hint">
            Adds a right-click &ldquo;Send to Icyteru&rdquo; menu item for any file (images, docs, code, audio, video) using your user registry (no Admin required).
          </p>
        </>
      )}
      {note && <p className="hint">{note}</p>}
    </section>
  )
}

function BackgroundConnectionCard() {
  const api = typeof window.icyteru.getBackgroundConnection === 'function' ? window.icyteru : null
  const [enabled, setEnabled] = useState<boolean | null>(null)

  useEffect(() => {
    if (!api?.getBackgroundConnection) return
    let cancelled = false
    void api.getBackgroundConnection()
      .then(value => {
        if (!cancelled) setEnabled(value)
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
    }
  }, [])

  if (!api || enabled === null) return null

  const toggle = () => {
    const next = !enabled
    setEnabled(next)
    void api.setBackgroundConnection?.(next).then(saved => setEnabled(saved)).catch(() => setEnabled(!next))
  }

  return (
    <section>
      <h2>Background connection</h2>
      <div className="row">
        <button
          className={enabled ? 'solid' : 'ghost'}
          type="button"
          role="switch"
          aria-checked={enabled}
          onClick={toggle}
        >
          Keep socket alive in background: {enabled ? 'On' : 'Off'}
        </button>
      </div>
      <p className="hint">
        Shows a quiet ongoing notification so Android does not freeze your live chat socket when you switch apps. Turn off to save battery and rely on push notifications instead.
      </p>
    </section>
  )
}

function FallbackModelsField({ models, rows, onChange }: {
  models: ModelChoice[]
  rows: FallbackModelEntry[]
  onChange: (next: FallbackModelEntry[]) => void
}) {
  const [adding, setAdding] = useState(false)

  function updateRow(index: number, modelIndex: number) {
    const choice = models[modelIndex]
    if (!choice) return
    const nextProvider = choice.providerId || choice.provider
    onChange(rows.map((entry, at) => {
      if (at !== index) return entry
      const sameProvider = entry.provider.toLowerCase() === nextProvider.toLowerCase()
      return sameProvider
        ? { ...entry, provider: nextProvider, model: choice.id }
        : { provider: nextProvider, model: choice.id }
    }))
  }

  function moveRow(index: number, delta: -1 | 1) {
    const target = index + delta
    if (target < 0 || target >= rows.length) return
    const next = [...rows]
    const [moved] = next.splice(index, 1)
    next.splice(target, 0, moved)
    onChange(next)
  }

  function removeRow(index: number) {
    onChange(rows.filter((_, at) => at !== index))
  }

  return (
    <div className="settings-model-field fallback-models-field">
      <div className="fallback-models-head">
        <span className="settings-field-label">Fallback models</span>
        <button
          className="ghost tiny"
          type="button"
          disabled={models.length === 0 || adding}
          onClick={() => setAdding(true)}
        >
          + Add fallback
        </button>
      </div>
      {rows.length === 0 && !adding ? (
        <p className="hint fallback-empty">No fallback models yet. Add one to fail over automatically when the primary model is unavailable.</p>
      ) : (
        <div className="fallback-list">
          {rows.map((entry, index) => {
            const matched = models.findIndex(choice => {
              const choiceProvider = (choice.providerId || choice.provider).toLowerCase()
              const entryProvider = entry.provider.toLowerCase()
              const sameModel = choice.id.toLowerCase() === entry.model.toLowerCase()
              if (!sameModel) return false
              return !entryProvider || choiceProvider === entryProvider || choice.provider.toLowerCase() === entryProvider
            })
            return (
              <div className="fallback-row" key={`${index}:${entry.provider}:${entry.model}`}>
                <span className="fallback-rank" aria-label={`Fallback ${index + 1}`}>{index + 1}</span>
                <GlobalModelPicker
                  models={models}
                  value={matched}
                  fallbackLabel={entry.model ? { label: entry.model, provider: entry.provider || 'custom' } : undefined}
                  onChange={nextIndex => updateRow(index, nextIndex)}
                />
                {rows.length > 1 && (
                  <div className="fallback-reorder">
                    <button
                      className="ghost tiny fallback-icon"
                      type="button"
                      disabled={index === 0}
                      title="Move up"
                      aria-label={`Move fallback ${index + 1} up`}
                      onClick={() => moveRow(index, -1)}
                    >
                      ↑
                    </button>
                    <button
                      className="ghost tiny fallback-icon"
                      type="button"
                      disabled={index === rows.length - 1}
                      title="Move down"
                      aria-label={`Move fallback ${index + 1} down`}
                      onClick={() => moveRow(index, 1)}
                    >
                      ↓
                    </button>
                  </div>
                )}
                <button
                  className="ghost tiny fallback-icon"
                  type="button"
                  title="Remove fallback"
                  aria-label={`Remove fallback ${index + 1}`}
                  onClick={() => removeRow(index)}
                >
                  ×
                </button>
              </div>
            )
          })}
          {adding && (
            <div className="fallback-row fallback-add-row">
              <span className="fallback-rank" aria-hidden="true">{rows.length + 1}</span>
              <GlobalModelPicker
                models={models}
                value={-1}
                placeholder="Choose a model…"
                onChange={nextIndex => {
                  const choice = models[nextIndex]
                  if (!choice) return
                  onChange([...rows, { provider: choice.providerId || choice.provider, model: choice.id }])
                  setAdding(false)
                }}
              />
              <button
                className="ghost tiny fallback-icon"
                type="button"
                title="Cancel"
                aria-label="Cancel adding a fallback model"
                onClick={() => setAdding(false)}
              >
                ×
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  )
}

const REASONING_LEVELS: ReadonlyArray<{ id: string; desc: string }> = [
  { id: 'none', desc: 'Direct answer, no reasoning trace' },
  { id: 'minimal', desc: 'Very brief internal check' },
  { id: 'low', desc: 'Fast thinking for routine tasks' },
  { id: 'medium', desc: 'Balanced depth and speed' },
  { id: 'high', desc: 'Thorough multi-step reasoning' },
  { id: 'xhigh', desc: 'Deep analysis for hard problems' },
  { id: 'max', desc: 'Maximum reasoning budget' },
  { id: 'ultra', desc: 'Unrestricted reasoning effort' },
]

function GlobalReasoningPicker({ value, onChange }: { value: string; onChange: (next: string) => void }) {
  const [open, setOpen] = useState(false)
  const [dropUp, setDropUp] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  const selected = REASONING_LEVELS.find(item => item.id === value) ?? { id: value || 'medium', desc: 'Reasoning effort' }

  useEffect(() => {
    if (!open) return
    const onDown = (event: PointerEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false)
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setOpen(false)
    }
    document.addEventListener('pointerdown', onDown)
    document.addEventListener('keydown', onKey)
    return () => {
      document.removeEventListener('pointerdown', onDown)
      document.removeEventListener('keydown', onKey)
    }
  }, [open])

  function toggle() {
    if (open) { setOpen(false); return }
    const box = root.current?.getBoundingClientRect()
    const below = box ? window.innerHeight - box.bottom : 0
    const above = box ? box.top : 0
    setDropUp(below < 280 && above > below)
    setOpen(true)
  }

  return (
    <div className="global-model-picker" ref={root}>
      <button
        className="global-model-trigger"
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={toggle}
      >
        <span className="model-label">
          <strong>{selected.id}</strong>
          <em>{selected.desc}</em>
        </span>
        <span aria-hidden="true">⌄</span>
      </button>
      {open && (
        <div className={dropUp ? 'model-menu reasoning-menu up' : 'model-menu reasoning-menu'} role="listbox" aria-label="Default reasoning">
          <div className="model-list">
            {REASONING_LEVELS.map(level => (
              <button
                key={level.id}
                type="button"
                role="option"
                aria-selected={level.id === value}
                className={level.id === value ? 'model-option active' : 'model-option'}
                onClick={() => { onChange(level.id); setOpen(false) }}
              >
                <strong>{level.id}</strong>
                <span>{level.desc}</span>
              </button>
            ))}
          </div>
        </div>
      )}
    </div>
  )
}

function GlobalModelPicker({ models, value, onChange, fallbackLabel, placeholder }: {
  models: ModelChoice[]
  value: number
  onChange: (index: number) => void
  fallbackLabel?: { label: string; provider: string }
  placeholder?: string
}) {
  const [open, setOpen] = useState(false)
  const [filter, setFilter] = useState('')
  const [provider, setProvider] = useState('all')
  const [dropUp, setDropUp] = useState(false)
  const root = useRef<HTMLDivElement>(null)
  const dragged = useRef(false)
  const matched = value >= 0 ? models[value] : undefined
  const selected = matched ?? (fallbackLabel
    ? { id: fallbackLabel.label, label: fallbackLabel.label, provider: fallbackLabel.provider, providerId: fallbackLabel.provider }
    : placeholder ? undefined : models[0])
  const selectedProvider = selected ? selected.providerId || selected.provider || 'other' : ''

  function openPicker() {
    const box = root.current?.getBoundingClientRect()
    const below = box ? window.innerHeight - box.bottom : 0
    const above = box ? box.top : 0
    const needed = Math.min(window.innerHeight * 0.7, 420)
    setDropUp(below < needed && above > below)
    setOpen(true)
  }

  function close() {
    setOpen(false)
    setFilter('')
    setProvider('all')
  }

  function chooseProvider(name: string) {
    if (dragged.current) {
      dragged.current = false
      return
    }
    setProvider(name)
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
      if (!root.current?.contains(event.target as Node)) close()
    }
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') close()
    }
    const onBack = (event: Event) => {
      event.preventDefault()
      close()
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

  const providers = useMemo(() => {
    const labels = new Map<string, string>()
    for (const model of models) {
      const id = model.providerId || model.provider || 'other'
      if (!labels.has(id)) labels.set(id, model.provider || id)
    }
    return [...labels].map(([id, label]) => ({ id, label }))
  }, [models])

  const visible = useMemo(() => {
    const needle = filter.trim().toLowerCase()
    return models.map((model, index) => ({ model, index })).filter(({ model }) => {
      if (provider !== 'all' && (model.providerId || model.provider || 'other') !== provider) return false
      return `${model.label} ${model.provider} ${model.id}`.toLowerCase().includes(needle)
    })
  }, [filter, models, provider])

  if (models.length === 0) return <p className="hint">No models available.</p>

  return (
    <div className="global-model-picker" ref={root}>
      <button
        className="global-model-trigger"
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => open ? close() : openPicker()}
      >
        <span className="model-label">
          {selected ? (
            <>
              <strong>{selected.label}</strong>
              <em>{selected.provider}</em>
            </>
          ) : (
            <strong className="model-placeholder">{placeholder}</strong>
          )}
        </span>
        <span aria-hidden="true">⌄</span>
      </button>
      {open && (
        <div className={`model-pop global-model-pop${dropUp ? ' drop-up' : ''}`} role="dialog" aria-label="Choose default model">
          <input
            autoFocus={autoFocusSearch(Capacitor.getPlatform())}
            value={filter}
            onChange={event => setFilter(event.target.value)}
            placeholder="Search models"
          />
          {providers.length > 1 && (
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
              <button className={provider === 'all' ? 'active' : ''} onClick={() => chooseProvider('all')} type="button" role="tab" aria-selected={provider === 'all'}>All</button>
              {providers.map(item => (
                <button
                  key={item.id}
                  className={provider === item.id ? 'active' : ''}
                  onClick={() => chooseProvider(item.id)}
                  type="button"
                  role="tab"
                  aria-selected={provider === item.id}
                >
                  {item.label}
                  {item.id === selectedProvider && <span className="provider-inuse" aria-label="selected provider">•</span>}
                </button>
              ))}
            </div>
          )}
          <div className="model-list">
            {visible.map(({ model, index }) => (
              <button
                key={`${model.providerId || model.provider}:${model.id}`}
                className={index === value ? 'active' : ''}
                onClick={() => {
                  onChange(index)
                  close()
                }}
                type="button"
              >
                <span className="model-label">
                  <strong>{model.label}</strong>
                  <em>{model.provider}</em>
                </span>
                {index === value && <span className="model-check" aria-label="Selected model">✓</span>}
              </button>
            ))}
            {visible.length === 0 && <p className="hint">No matching models.</p>}
          </div>
        </div>
      )}
    </div>
  )
}

function appVersion(): string {
  return APP_VERSION
}

function BackgroundCard({ title, image, onPick, onReset }: {
  title: string
  image: string | null
  onPick: (file: File) => void
  onReset: () => void
}) {
  return (
    <div className="bg-card">
      <strong>{title}</strong>
      <div className="bg-preview" style={image ? { backgroundImage: `url("${image}")` } : undefined}>
        {image ? '' : 'Default'}
      </div>
      <div className="row">
        <label className="ghost tiny file-button">
          Choose image
          <input
            type="file"
            accept="image/png,image/jpeg,image/webp"
            onChange={event => {
              const file = event.target.files?.[0]
              event.target.value = ''
              if (file) onPick(file)
            }}
          />
        </label>
        <button className="ghost tiny" type="button" disabled={!image} onClick={onReset}>Reset to default</button>
      </div>
    </div>
  )
}

function themeLabel(theme: ThemePreference): string {
  const labels: Record<ThemePreference, string> = {
    light: 'Paper',
    sakura: 'Sakura',
    antartika: 'Antartika',
    kraft: 'Kraft',
    dark: 'Stars',
    abyss: 'Abyss',
    'github-light': 'GitHub Light',
    'github-dark': 'GitHub Dark',
    'liquid-light': 'Liquid Light',
    'liquid-dark': 'Liquid Dark',
    transparent: 'Transparent',
    galaxy: 'Galaxy',
    sea: 'Sea',
    nous: 'Nous',
    custom: 'Custom',
    system: 'System'
  }
  return labels[theme]
}

async function pick(mode: 'light' | 'dark', file: File, onAppearance: (appearance: Appearance) => void) {
  if (file.type && !['image/png', 'image/jpeg', 'image/jpg', 'image/webp'].includes(file.type)) throw new Error('Use a PNG, JPEG, or WebP image.')
  if (file.size > 8 * 1024 * 1024) throw new Error('That image is larger than 8 MB.')
  const image = (await readFile(file)).replace(/^data:image\/jpg;/i, 'data:image/jpeg;')
  onAppearance(await window.icyteru.setBackground(mode, image))
}

function readFile(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result || ''))
    reader.onerror = () => reject(reader.error)
    reader.readAsDataURL(file)
  })
}
