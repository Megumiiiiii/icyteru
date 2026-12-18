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
  /** Optional path to a .voice.gguf file on the VPS (or voice name on local Irodori server). Empty = auto voice. */
  irodoriVoice: string
  /** Optional local Irodori HTTP server URL on the user's PC (e.g. http://127.0.0.1:8765). Empty = use Hermes VPS gateway. */
  irodoriUrl: string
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
  irodoriUrl: '',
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
      irodoriUrl: typeof parsed.irodoriUrl === 'string' ? parsed.irodoriUrl.trim() : '',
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

export async function listLocalIrodoriVoices(baseUrl: string): Promise<Array<{ name: string; path: string }>> {
  const base = baseUrl.trim().replace(/\/+$/, '')
  if (!base) return []
  try {
    const res = await fetch(`${base}/v1/models`)
    if (!res.ok) return []
    const json = (await res.json()) as { data?: Array<{ id?: string; speech?: { voices?: unknown } }> }
    const first = Array.isArray(json?.data) ? json.data[0] : undefined
    const rawVoices = first?.speech?.voices
    if (!Array.isArray(rawVoices)) return []
    const out: Array<{ name: string; path: string }> = []
    for (const item of rawVoices) {
      const name = typeof item === 'string'
        ? item.trim()
        : (item && typeof item === 'object' && typeof (item as { name?: unknown }).name === 'string'
          ? String((item as { name: string }).name).trim()
          : '')
      if (name && name !== 'none') out.push({ name, path: name })
    }
    return out
  } catch {
    return []
  }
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

export interface SpeechActivityEvent {
  speaking: boolean
  /** 0..1 real-time loudness for Audio/Blob playback, or null for speechSynthesis built-in rhythm. */
  level: number | null
  /** True on a word/sentence beat while speaking. */
  beat?: boolean
}

type SpeechListener = (event: SpeechActivityEvent) => void

class SpokenProgressPlayer {
  private queue: string[] = []
  private busy = false
  private currentAudio: HTMLAudioElement | null = null
  private cancelPlayback: (() => void) | null = null
  private generation = 0
  private listeners = new Set<SpeechListener>()
  private speakingNow = false
  private meterCtx: AudioContext | null = null

  subscribeSpeech(listener: SpeechListener): () => void {
    this.listeners.add(listener)
    if (this.speakingNow) {
      try { listener({ speaking: true, level: null }) } catch { /* ignore */ }
    }
    return () => {
      this.listeners.delete(listener)
    }
  }

  private emitSpeech(event: SpeechActivityEvent): void {
    this.speakingNow = event.speaking
    for (const listener of this.listeners) {
      try { listener(event) } catch { /* ignore */ }
    }
  }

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
    const cancel = this.cancelPlayback
    this.cancelPlayback = null
    if (cancel) {
      try { cancel() } catch { /* ignore */ }
    }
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
    if (this.speakingNow) {
      this.emitSpeech({ speaking: false, level: null })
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

  private async synthesizeLocalIrodori(text: string, settings: SpokenProgressSettings): Promise<string | null> {
    const base = settings.irodoriUrl.trim().replace(/\/+$/, '')
    if (!base) return null
    let spoken = text
    if (settings.language === 'japanese') {
      if (typeof window !== 'undefined' && window.icyteru?.translateSpeech) {
        try {
          spoken = await window.icyteru.translateSpeech(text, 'ja')
        } catch {
          // fall back below
        }
      }
      if (spoken === text) {
        try {
          const gtx = `https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl=ja&dt=t&q=${encodeURIComponent(text.slice(0, 600))}`
          const tr = await fetch(gtx)
          if (tr.ok) {
            const payload = (await tr.json()) as unknown[]
            if (Array.isArray(payload?.[0])) {
              const joined = (payload[0] as unknown[])
                .map(seg => (Array.isArray(seg) && typeof seg[0] === 'string' ? seg[0] : ''))
                .join('')
                .trim()
              if (joined) spoken = joined
            }
          }
        } catch {
          // keep original text
        }
      }
    }
    // Extract bare voice name if the stored value was a VPS .voice.gguf path
    const rawVoice = settings.irodoriVoice.trim()
    const voiceName = rawVoice
      ? rawVoice.replace(/^.*[/\\]/, '').replace(/\.voice\.gguf$/i, '').replace(/\.wav$/i, '') || 'none'
      : 'none'

    // Support both speech.cpp OpenAI-compatible (/v1/audio/speech) and custom /tts servers
    if (base.endsWith('/tts')) {
      const response = await fetch(base, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          text: spoken,
          voice_id: voiceName === 'none' ? undefined : voiceName,
          speed: settings.rate,
          language: settings.language,
        }),
      })
      if (!response.ok) return null
      const ctype = (response.headers.get('content-type') || '').toLowerCase()
      if (ctype.includes('application/json')) {
        const data = (await response.json()) as { audio_base64?: string; mime?: string }
        return data.audio_base64 ? `data:${data.mime || 'audio/wav'};base64,${data.audio_base64}` : null
      }
      const blob = await response.blob()
      return blob.size ? URL.createObjectURL(blob) : null
    }

    let modelId = 'Irodori-TTS-v4.1-Small-MF'
    try {
      const mRes = await fetch(`${base}/v1/models`)
      if (mRes.ok) {
        const mJson = (await mRes.json()) as { data?: Array<{ id?: string }> }
        const firstId = Array.isArray(mJson?.data) ? mJson.data[0]?.id : undefined
        if (firstId) modelId = firstId
      }
    } catch {
      // use fallback model id
    }
    const response = await fetch(`${base}/v1/audio/speech`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        model: modelId,
        input: spoken,
        voice: voiceName,
        response_format: 'wav',
        speed: settings.rate,
      }),
    })
    if (!response.ok) return null
    const blob = await response.blob()
    if (!blob.size) return null
    return URL.createObjectURL(blob)
  }

  private async playSingle(
    text: string,
    settings: SpokenProgressSettings,
    gen: number
  ): Promise<{ engineUsed: SpokenEngine; fallback?: boolean }> {
    if (settings.engine === 'irodori' && settings.irodoriUrl.trim()) {
      for (let attempt = 0; attempt < 2; attempt++) {
        try {
          const audioUrl = await this.synthesizeLocalIrodori(text, settings)
          if (gen !== this.generation) return { engineUsed: 'irodori' }
          if (audioUrl) {
            await this.playAudioUrl(audioUrl, settings.rate, gen)
            return { engineUsed: 'irodori' }
          }
        } catch {
          // Retry once after a short backoff (e.g. if speech.cpp was finishing a keep-warm ping)
        }
        if (attempt === 0 && gen === this.generation) {
          await new Promise(r => window.setTimeout(r, 450))
        }
      }
      if (gen !== this.generation) return { engineUsed: 'local', fallback: true }
      await this.playLocalSpeech(text, settings, gen)
      return { engineUsed: 'local', fallback: true }
    }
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
      let objectUrl: string | null = null
      let src = url
      // Convert data: URLs to compact Blob URLs so WebView2 / Chromium never stalls on large audio payloads
      if (url.startsWith('data:')) {
        try {
          const comma = url.indexOf(',')
          if (comma > 0) {
            const meta = url.slice(5, comma)
            const mime = meta.split(';')[0] || 'audio/mpeg'
            const bin = atob(url.slice(comma + 1))
            const bytes = new Uint8Array(bin.length)
            for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i)
            objectUrl = URL.createObjectURL(new Blob([bytes], { type: mime }))
            src = objectUrl
          }
        } catch {
          // keep original data URL
        }
      } else if (url.startsWith('blob:')) {
        objectUrl = url
      }
      const audio = new Audio(src)
      audio.playbackRate = Math.min(1.5, Math.max(0.7, rate))
      this.currentAudio = audio
      let settled = false
      let meterStarted = false
      let rafId: number | null = null
      let sourceNode: MediaElementAudioSourceNode | null = null
      let analyser: AnalyserNode | null = null

      const startMeter = () => {
        if (settled || meterStarted) return
        meterStarted = true
        this.emitSpeech({ speaking: true, level: null })
        if (this.listeners.size === 0 || typeof window === 'undefined') return
        const Ctx = window.AudioContext || (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext
        if (!Ctx) return
        try {
          if (!this.meterCtx) this.meterCtx = new Ctx()
          if (this.meterCtx.state === 'suspended') {
            void this.meterCtx.resume().catch(() => undefined)
          }
          sourceNode = this.meterCtx.createMediaElementSource(audio)
          analyser = this.meterCtx.createAnalyser()
          analyser.fftSize = 256
          analyser.smoothingTimeConstant = 0.65
          sourceNode.connect(analyser)
          analyser.connect(this.meterCtx.destination)
          const buf = new Uint8Array(analyser.fftSize)
          let lastEmit = 0
          const tick = (now: number) => {
            if (settled || !analyser) return
            if (now - lastEmit >= 33) {
              lastEmit = now
              analyser.getByteTimeDomainData(buf)
              let sumSq = 0
              for (let i = 0; i < buf.length; i++) {
                const v = (buf[i] - 128) / 128
                sumSq += v * v
              }
              const rms = Math.sqrt(sumSq / buf.length)
              // Map typical speech RMS (0.02..0.28) cleanly into 0..1
              const level = Math.min(1, Math.max(0, (rms - 0.015) * 4.2))
              this.emitSpeech({ speaking: true, level })
            }
            rafId = window.requestAnimationFrame(tick)
          }
          rafId = window.requestAnimationFrame(tick)
        } catch {
          // If Web Audio meter is unavailable, Visi falls back to built-in speech rhythm (level: null)
        }
      }

      const done = () => {
        if (settled) return
        settled = true
        window.clearTimeout(safetyTimer)
        if (rafId != null) {
          window.cancelAnimationFrame(rafId)
          rafId = null
        }
        try { sourceNode?.disconnect() } catch { /* ignore */ }
        try { analyser?.disconnect() } catch { /* ignore */ }
        sourceNode = null
        analyser = null
        if (this.currentAudio === audio) this.currentAudio = null
        if (this.cancelPlayback === done) this.cancelPlayback = null
        try {
          audio.pause()
          audio.src = ''
        } catch {
          // ignore
        }
        if (objectUrl) {
          try { URL.revokeObjectURL(objectUrl) } catch { /* ignore */ }
        }
        this.emitSpeech({ speaking: false, level: null })
        resolve()
      }
      const safetyTimer = window.setTimeout(done, 45_000)
      this.cancelPlayback = done
      audio.onplaying = startMeter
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
          this.emitSpeech({ speaking: false, level: null })
          resolve()
        }
        u.onstart = () => {
          if (!settled) this.emitSpeech({ speaking: true, level: null })
        }
        let lastBeat = 0
        u.onboundary = () => {
          if (settled) return
          const now = performance.now()
          if (now - lastBeat > 750) {
            lastBeat = now
            this.emitSpeech({ speaking: true, level: null, beat: true })
          }
        }
        u.onend = finish
        u.onerror = finish
        // Guard against WebView2 occasionally dropping onend
        window.setTimeout(finish, Math.max(4000, text.length * 140))
        this.emitSpeech({ speaking: true, level: null })
        window.speechSynthesis.speak(u)
      } catch {
        this.emitSpeech({ speaking: false, level: null })
        resolve()
      }
    })
  }
}

export const spokenProgress = new SpokenProgressPlayer()
