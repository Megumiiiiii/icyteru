export type SpokenEngine = 'local' | 'gateway' | 'irodori'
export type SpokenLanguage = 'original' | 'japanese'

export interface SpokenProgressSettings {
  enabled: boolean
  engine: SpokenEngine
  language: SpokenLanguage
  voiceUri: string
  rate: number
  /** Optional gateway TTS provider override (e.g. 'fish-audio', 'elevenlabs', 'openai', 'edge'). Empty = gateway config.yaml default. */
  gatewayProvider: string
  /** Optional gateway TTS voice / reference ID override (e.g. Fish Audio reference ID, ElevenLabs voice_id, OpenAI/Edge voice). */
  gatewayVoiceId: string
  /** Optional path to a .voice.gguf file on the VPS for irodori-cpu. Empty = auto voice. */
  irodoriVoice: string
}

const STORAGE_KEY = 'icyteru.spoken-progress.v1'
export const SPOKEN_PROGRESS_EVENT = 'icyteru:spoken-progress-changed'

const DEFAULT_SETTINGS: SpokenProgressSettings = {
  enabled: false,
  engine: 'local',
  language: 'original',
  voiceUri: '',
  rate: 1.05,
  gatewayProvider: '',
  gatewayVoiceId: '',
  irodoriVoice: '',
}

export function getSpokenProgressSettings(): SpokenProgressSettings {
  if (typeof localStorage === 'undefined') return { ...DEFAULT_SETTINGS }
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return { ...DEFAULT_SETTINGS }
    const parsed = JSON.parse(raw) as Partial<SpokenProgressSettings>
    const engine: SpokenEngine = parsed.engine === 'gateway'
      ? 'gateway'
      : parsed.engine === 'irodori'
        ? 'irodori'
        : 'local'
    return {
      enabled: Boolean(parsed.enabled),
      engine,
      language: parsed.language === 'japanese' ? 'japanese' : 'original',
      voiceUri: typeof parsed.voiceUri === 'string' ? parsed.voiceUri : '',
      rate: typeof parsed.rate === 'number' && Number.isFinite(parsed.rate)
        ? Math.min(1.5, Math.max(0.7, parsed.rate))
        : DEFAULT_SETTINGS.rate,
      gatewayProvider: typeof parsed.gatewayProvider === 'string' ? parsed.gatewayProvider.trim() : '',
      gatewayVoiceId: typeof parsed.gatewayVoiceId === 'string' ? parsed.gatewayVoiceId.trim() : '',
      irodoriVoice: typeof parsed.irodoriVoice === 'string' ? parsed.irodoriVoice.trim() : '',
    }
  } catch {
    return { ...DEFAULT_SETTINGS }
  }
}

export function setSpokenProgressSettings(patch: Partial<SpokenProgressSettings>): SpokenProgressSettings {
  const next: SpokenProgressSettings = {
    ...getSpokenProgressSettings(),
    ...patch,
  }
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next))
  } catch {
    // ignore storage errors
  }
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new CustomEvent(SPOKEN_PROGRESS_EVENT, { detail: next }))
  }
  return next
}

/**
 * Turn an assistant preamble or reply into clean, natural spoken text:
 * takes only the first non-empty line/paragraph (stopping at the first newline /
 * Shift+Enter break so bullet lists, tables and config details below are skipped),
 * then strips markdown, code, URLs, paths, CLI --flags and emoji/symbols.
 */
export function cleanTextForSpeech(raw: string, maxChars = 600): string {
  if (!raw) return ''
  // Remove fenced code blocks, media directives and markdown tables first,
  // then pick the first non-empty line (stops at the first Shift+Enter / newline).
  const strippedBlocks = raw
    .replace(/\r\n?/g, '\n')
    .replace(/```[\s\S]*?```/g, '\n')
    .replace(/\[MEDIA:[^\]]+\]/gi, '\n')
    .replace(/^\s*\|.*\|\s*$/gm, '\n')

  const firstLine = strippedBlocks
    .split('\n')
    .map(line => line.trim())
    .find(line => line.length > 0) ?? ''

  if (!firstLine) return ''

  let text = firstLine
    // Replace markdown links [label](url) with label
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    // Remove bare URLs
    .replace(/https?:\/\/\S+/g, ' ')
    // Drop long Unix/Windows file paths
    .replace(/(?:[A-Za-z]:\\|\/(?:home|usr|var|etc|tmp|Users)\/)\S+/g, ' ')
    // Unwrap short inline code, drop long hashes/snippets
    .replace(/`([^`]+)`/g, (_, inner: string) => (inner.length <= 28 && !/[{}[\]=;<>]/.test(inner) ? inner : ' '))
    // Drop CLI flags like --json, --no-cache, --yes (including the word attached to --)
    .replace(/(?:^|\s)--[A-Za-z0-9][A-Za-z0-9._=-]*/g, ' ')
    // Strip markdown formatting symbols
    .replace(/^[#>*\-\d.]+\s+/gm, '')
    .replace(/[*_~]+/g, '')
    // Strip emoji, pictographs, dingbats, arrows, checkmarks, variation selectors & ZWJ
    .replace(/[\p{Extended_Pictographic}\p{Emoji_Presentation}\u200d\ufe0e\ufe0f]/gu, ' ')
    .replace(/[✓✔✗✘✕•·●○◆◇■□▪▫►▻▸→←↑↓↔⇒⇐⇔—–―|\\/()[\]{}<>]+/g, ' ')
    // Turn standalone hyphens/dashes (and double dashes) into natural pauses, not "dash"
    .replace(/\s+-+\s+/g, ', ')
    .replace(/--+/g, ', ')
    // Collapse whitespace and stray punctuation
    .replace(/\s*,\s*,+/g, ', ')
    .replace(/\s+/g, ' ')
    .replace(/^[,.\s]+|[,.\s]+$/g, '')
    .trim()

  if (!text) return ''
  // Safety cap only for unusually long single-line paragraphs; normal first-line
  // replies are spoken whole without mid-sentence chopping.
  const limit = Math.max(maxChars, 600)
  if (text.length <= limit) return text
  const slice = text.slice(0, limit)
  const sentenceEnd = Math.max(slice.lastIndexOf('. '), slice.lastIndexOf('! '), slice.lastIndexOf('? '))
  if (sentenceEnd >= Math.floor(limit * 0.45)) {
    return slice.slice(0, sentenceEnd + 1).trim()
  }
  const lastSpace = slice.lastIndexOf(' ')
  return (lastSpace > 40 ? slice.slice(0, lastSpace) : slice).trim()
}

export function listAvailableVoices(): SpeechSynthesisVoice[] {
  if (typeof window === 'undefined' || !('speechSynthesis' in window)) return []
  const raw = window.speechSynthesis.getVoices() || []
  return [...raw].sort((a, b) => {
    const score = (v: SpeechSynthesisVoice) => {
      const n = `${v.name} ${v.lang}`.toLowerCase()
      if (n.includes('id-id') && n.includes('natural')) return 0
      if (n.includes('id-id') || n.includes('indonesia')) return 1
      if (n.includes('en-') && n.includes('natural')) return 2
      if (n.includes('en-')) return 3
      return 4
    }
    return score(a) - score(b) || a.name.localeCompare(b.name)
  })
}

function pickVoice(preferredUri: string): SpeechSynthesisVoice | null {
  const voices = listAvailableVoices()
  if (!voices.length) return null
  if (preferredUri) {
    const exact = voices.find(v => v.voiceURI === preferredUri || v.name === preferredUri)
    if (exact) return exact
  }
  return voices[0] ?? null
}

class SpokenProgressPlayer {
  private queue: string[] = []
  private busy = false
  private currentAudio: HTMLAudioElement | null = null
  private generation = 0

  enqueue(rawText: string, maxChars = 240): void {
    const settings = getSpokenProgressSettings()
    if (!settings.enabled) return
    const cleaned = cleanTextForSpeech(rawText, maxChars)
    if (!cleaned || cleaned.length < 3) return
    // Keep queue bounded so spoken progress stays fresh and never lags behind
    if (this.queue.length >= 2) this.queue.shift()
    this.queue.push(cleaned)
    if (!this.busy) void this.drain()
  }

  async speakNow(rawText: string, override?: Partial<SpokenProgressSettings>): Promise<{ engineUsed: SpokenEngine; fallback?: boolean }> {
    this.stop()
    const cleaned = cleanTextForSpeech(rawText, 260)
    if (!cleaned) return { engineUsed: 'local' }
    const settings = { ...getSpokenProgressSettings(), ...override }
    const gen = this.generation
    return this.playSingle(cleaned, settings, gen)
  }

  stop(): void {
    this.generation += 1
    this.queue = []
    this.busy = false
    if (this.currentAudio) {
      try {
        this.currentAudio.pause()
        this.currentAudio.src = ''
      } catch {
        // ignore
      }
      this.currentAudio = null
    }
    if (typeof window !== 'undefined' && 'speechSynthesis' in window) {
      try {
        window.speechSynthesis.cancel()
      } catch {
        // ignore
      }
    }
  }

  private async drain(): Promise<void> {
    if (this.busy) return
    this.busy = true
    const gen = this.generation
    try {
      while (this.queue.length > 0 && gen === this.generation) {
        const text = this.queue.shift()!
        const settings = getSpokenProgressSettings()
        if (!settings.enabled) break
        await this.playSingle(text, settings, gen)
      }
    } finally {
      if (gen === this.generation) this.busy = false
    }
  }

  private async playSingle(
    text: string,
    settings: SpokenProgressSettings,
    gen: number
  ): Promise<{ engineUsed: SpokenEngine; fallback?: boolean }> {
    const isRemote = settings.engine === 'gateway' || settings.engine === 'irodori'
    if (isRemote && typeof window !== 'undefined' && window.icyteru?.synthesizeSpeech) {
      try {
        const audioUrl = await window.icyteru.synthesizeSpeech(text, {
          provider: settings.engine === 'irodori' ? 'irodori' : (settings.gatewayProvider || undefined),
          voiceId: settings.engine === 'irodori' ? (settings.irodoriVoice || undefined) : (settings.gatewayVoiceId || undefined),
          speed: settings.rate,
          language: settings.language,
        })
        if (gen !== this.generation) return { engineUsed: settings.engine }
        if (audioUrl) {
          await this.playAudioUrl(audioUrl, settings.rate, gen)
          return { engineUsed: settings.engine }
        }
      } catch {
        // Fall back to local speechSynthesis if remote TTS is unavailable
      }
      if (gen !== this.generation) return { engineUsed: 'local', fallback: true }
      await this.playLocalSpeech(text, settings, gen)
      return { engineUsed: 'local', fallback: true }
    }
    let spoken = text
    if (settings.language === 'japanese' && typeof window !== 'undefined' && window.icyteru?.translateSpeech) {
      try {
        spoken = await window.icyteru.translateSpeech(text, 'ja')
      } catch {
        // fall back to original text
      }
      if (gen !== this.generation) return { engineUsed: 'local' }
    }
    await this.playLocalSpeech(spoken, settings, gen)
    return { engineUsed: 'local' }
  }

  private playAudioUrl(url: string, rate: number, gen: number): Promise<void> {
    return new Promise(resolve => {
      if (gen !== this.generation || typeof Audio === 'undefined') {
        resolve()
        return
      }
      const audio = new Audio(url)
      audio.playbackRate = Math.min(1.5, Math.max(0.7, rate))
      this.currentAudio = audio
      const done = () => {
        if (this.currentAudio === audio) this.currentAudio = null
        resolve()
      }
      audio.onended = done
      audio.onerror = done
      void audio.play().catch(done)
    })
  }

  private playLocalSpeech(text: string, settings: SpokenProgressSettings, gen: number): Promise<void> {
    return new Promise(resolve => {
      if (gen !== this.generation || typeof window === 'undefined' || !('speechSynthesis' in window)) {
        resolve()
        return
      }
      try {
        const u = new SpeechSynthesisUtterance(text)
        const voice = pickVoice(settings.voiceUri)
        if (voice) {
          u.voice = voice
          u.lang = voice.lang
        }
        u.rate = settings.rate
        let settled = false
        const finish = () => {
          if (settled) return
          settled = true
          resolve()
        }
        u.onend = finish
        u.onerror = finish
        // Guard against WebView2 occasionally dropping onend
        window.setTimeout(finish, Math.max(4000, text.length * 140))
        window.speechSynthesis.speak(u)
      } catch {
        resolve()
      }
    })
  }
}

export const spokenProgress = new SpokenProgressPlayer()
