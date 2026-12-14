import { useEffect, useState, type FormEvent } from 'react'
import type { Snapshot } from '../../../shared/snapshot'
import {
  houseUid,
  type HouseAccent,
  type HousePanelId,
  type HouseState,
  type HouseWeatherData,
} from '../houseStore'

type SetHouseState = (updater: (prev: HouseState) => HouseState) => void

interface HousePanelsProps {
  panel: HousePanelId
  state: HouseState
  setState: SetHouseState
  snapshot: Snapshot
  onClose: () => void
  onOpenSession: (id: string) => void
  onBackToChat: () => void
}

const PANEL_TITLES: Record<HousePanelId, string> = {
  sesi: 'Sesi & Proses Hermes',
  jadwal: 'Jadwal & Agenda',
  berita: 'Berita Hari Ini',
  request: 'Kirim ke Hermes',
  cuaca: 'Cuaca',
  hermes: 'Status Hermes',
  pengaturan: 'Tampilan House',
  karakter: 'Ganti Karakter',
}

const WEATHER_TEXT: Record<number, string> = {
  0: 'Cerah',
  1: 'Cerah berawan',
  2: 'Berawan sebagian',
  3: 'Mendung',
  45: 'Berkabut',
  48: 'Berkabut',
  51: 'Gerimis ringan',
  53: 'Gerimis',
  55: 'Gerimis lebat',
  61: 'Hujan ringan',
  63: 'Hujan',
  65: 'Hujan lebat',
  71: 'Salju ringan',
  73: 'Salju',
  75: 'Salju lebat',
  80: 'Hujan lokal ringan',
  81: 'Hujan lokal',
  82: 'Hujan lokal lebat',
  95: 'Badai petir',
  96: 'Badai petir + es',
  99: 'Badai petir + es',
}

export default function HousePanels({
  panel,
  state,
  setState,
  snapshot,
  onClose,
  onOpenSession,
  onBackToChat,
}: HousePanelsProps) {
  async function sendToHermes(prompt: string, startNewChat = false) {
    const clean = prompt.trim()
    if (!clean) return
    onClose()
    onBackToChat()
    if (startNewChat) {
      await window.icyteru.newChat()
    }
    await window.icyteru.sendMessage(clean)
  }

  return (
    <div className="house-sheet-backdrop" onClick={onClose}>
      <section
        className="house-sheet"
        aria-label={PANEL_TITLES[panel]}
        onClick={(e) => e.stopPropagation()}
      >
        <header className="house-sheet-head">
          <h2>{PANEL_TITLES[panel]}</h2>
          <button
            className="house-sheet-close"
            type="button"
            onClick={onClose}
            aria-label="Tutup panel"
          >
            ×
          </button>
        </header>

        <div className="house-sheet-body">
          {panel === 'sesi' && (
            <SessionsPanel
              snapshot={snapshot}
              onOpenSession={(id) => {
                onClose()
                onOpenSession(id)
              }}
              onNewChat={async () => {
                onClose()
                onBackToChat()
                await window.icyteru.newChat()
              }}
            />
          )}

          {panel === 'jadwal' && (
            <SchedulePanel
              state={state}
              setState={setState}
            />
          )}

          {panel === 'berita' && (
            <NewsPanel
              state={state}
              setState={setState}
              onDiscuss={(title, link) =>
                sendToHermes(`Ringkas berita ini secara singkat dan poin penting: ${title} (${link})`, false)
              }
            />
          )}

          {panel === 'request' && (
            <RequestPanel
              snapshot={snapshot}
              onSend={(text, fresh) => sendToHermes(text, fresh)}
            />
          )}

          {panel === 'cuaca' && (
            <WeatherPanel
              state={state}
              setState={setState}
              onAskIphoneLocation={() =>
                sendToHermes(
                  'Cek lokasi iPhone-ku lewat mobile_location lalu kasih info cuaca terbaru di lokasi itu.',
                  false,
                )
              }
            />
          )}

          {panel === 'hermes' && (
            <HermesStatusPanel
              snapshot={snapshot}
              onBackToChat={() => {
                onClose()
                onBackToChat()
              }}
              onOpenSettings={async () => {
                onClose()
                await window.icyteru.showScreen('settings')
              }}
            />
          )}

          {panel === 'pengaturan' && (
            <HouseSettingsPanel state={state} setState={setState} />
          )}

          {panel === 'karakter' && (
            <CharacterPanel state={state} setState={setState} />
          )}
        </div>
      </section>
    </div>
  )
}

/* ── Sesi & Proses Hermes (LIVE) ──────────────────────────────────────────── */

function SessionsPanel({
  snapshot,
  onOpenSession,
  onNewChat,
}: {
  snapshot: Snapshot
  onOpenSession: (id: string) => void
  onNewChat: () => void
}) {
  const [procs, setProcs] = useState<
    Array<{ id: string; label: string; status: 'running' | 'done' | 'failed'; detail?: string }>
  >([])
  const [loadingProcs, setLoadingProcs] = useState(true)

  useEffect(() => {
    let alive = true
    window.icyteru
      .listProcesses()
      .then((res) => {
        if (!alive) return
        setProcs(Array.isArray(res) ? res.slice(0, 6) : [])
      })
      .catch(() => {
        if (alive) setProcs([])
      })
      .finally(() => {
        if (alive) setLoadingProcs(false)
      })
    return () => {
      alive = false
    }
  }, [])

  const running = snapshot.sessions.filter((s) => s.running)
  const recent = snapshot.sessions.slice(0, 10)

  return (
    <div className="house-stack">
      <div className="house-meta-bar">
        <span>
          {running.length > 0
            ? `${running.length} sesi sedang berjalan · ${snapshot.sessions.length} total`
            : `${snapshot.sessions.length} sesi tersimpan di ${snapshot.profileName}`}
        </span>
        <button className="house-btn small" type="button" onClick={onNewChat}>
          + Chat Baru
        </button>
      </div>

      {recent.length === 0 ? (
        <div className="house-empty">
          <p className="house-empty-title">Belum ada sesi</p>
          <p className="house-empty-hint">Mulai chat baru untuk berbicara dengan Hermes.</p>
        </div>
      ) : (
        <ul className="house-list">
          {recent.map((session) => {
            const active = session.id === snapshot.activeSessionId
            return (
              <li key={session.id}>
                <button
                  type="button"
                  className={`house-list-btn${active ? ' is-active' : ''}`}
                  onClick={() => onOpenSession(session.id)}
                >
                  <span className={`house-dot${session.running ? ' running' : ''}`} aria-hidden="true" />
                  <span className="house-list-main">
                    <span className="house-list-title">{session.title || 'Sesi tanpa judul'}</span>
                    <span className="house-list-sub">
                      {session.running ? 'Sedang membalas…' : `${session.messageCount ?? 0} pesan`}
                      {active ? ' · Aktif' : ''}
                    </span>
                  </span>
                  <span className="house-list-arrow" aria-hidden="true">→</span>
                </button>
              </li>
            )
          })}
        </ul>
      )}

      {!loadingProcs && procs.length > 0 && (
        <div className="house-subblock">
          <p className="house-subblock-title">Proses Latar Belakang</p>
          <ul className="house-list">
            {procs.map((p) => (
              <li key={p.id} className="house-row-static">
                <span className={`house-dot${p.status === 'running' ? ' running' : ''}`} />
                <span className="house-list-main">
                  <span className="house-list-title">{p.label}</span>
                  <span className="house-list-sub">{p.status}{p.detail ? ` · ${p.detail}` : ''}</span>
                </span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </div>
  )
}

/* ── Jadwal + Cron Aktif Hermes ───────────────────────────────────────────── */

function formatCronNext(iso: string | null): string {
  if (!iso) return ''
  const d = new Date(iso)
  if (Number.isNaN(d.getTime())) return ''
  return d.toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit' })
}

function SchedulePanel({
  state,
  setState,
}: {
  state: HouseState
  setState: SetHouseState
}) {
  const [title, setTitle] = useState('')
  const [time, setTime] = useState('')
  const [crons, setCrons] = useState<
    Array<{ id: string; name: string; schedule: string; nextRunAt: string | null; lastStatus: string | null }>
  >([])
  const [loadingCrons, setLoadingCrons] = useState(true)

  useEffect(() => {
    let alive = true
    const loader = window.icyteru.listCronJobs
    if (!loader) {
      setLoadingCrons(false)
      return
    }
    loader()
      .then((rows) => {
        if (!alive) return
        const active = rows
          .filter((r) => r.enabled && r.state !== 'paused' && r.state !== 'completed')
          .sort((a, b) => (a.nextRunAt || 'z').localeCompare(b.nextRunAt || 'z'))
        setCrons(active)
      })
      .catch(() => {
        if (alive) setCrons([])
      })
      .finally(() => {
        if (alive) setLoadingCrons(false)
      })
    return () => {
      alive = false
    }
  }, [])

  function add(e: FormEvent) {
    e.preventDefault()
    const clean = title.trim()
    if (!clean) return
    setState((prev) => ({
      ...prev,
      schedule: [...prev.schedule, { id: houseUid(), title: clean, time: time.trim(), done: false }],
    }))
    setTitle('')
    setTime('')
  }

  return (
    <div className="house-stack">
      <div className="house-subblock">
        <p className="house-subblock-title">
          Cron Aktif Hermes {!loadingCrons ? `(${crons.length})` : ''}
        </p>
        {loadingCrons ? (
          <p className="house-hint">Memuat cron aktif…</p>
        ) : crons.length === 0 ? (
          <p className="house-hint">Tidak ada cron aktif di profil ini.</p>
        ) : (
          <ul className="house-list">
            {crons.map((c) => {
              const nextTime = formatCronNext(c.nextRunAt)
              return (
                <li key={c.id} className="house-row-static">
                  <span className="house-dot running" aria-hidden="true" />
                  <span className="house-list-main">
                    <span className="house-list-title">{c.name}</span>
                    <span className="house-list-sub">
                      {c.schedule || 'terjadwal'}
                      {nextTime ? ` · next ${nextTime}` : ''}
                      {c.lastStatus ? ` · ${c.lastStatus}` : ''}
                    </span>
                  </span>
                </li>
              )
            })}
          </ul>
        )}
      </div>

      <div className="house-subblock">
        <p className="house-subblock-title">Agenda Pribadi</p>
        {state.schedule.length === 0 ? (
          <div className="house-empty">
            <p className="house-empty-title">Belum ada agenda pribadi</p>
            <p className="house-empty-hint">Tambahkan catatan atau jadwal cepat di bawah.</p>
          </div>
        ) : (
          <ul className="house-list">
            {state.schedule.map((item) => (
              <li key={item.id} className="house-row-static">
                <label className="house-check">
                  <input
                    type="checkbox"
                    checked={item.done}
                    onChange={() =>
                      setState((prev) => ({
                        ...prev,
                        schedule: prev.schedule.map((s) =>
                          s.id === item.id ? { ...s, done: !s.done } : s,
                        ),
                      }))
                    }
                  />
                  <span className={item.done ? 'is-done' : ''}>
                    {item.time && <strong>{item.time} · </strong>}
                    {item.title}
                  </span>
                </label>
                <button
                  type="button"
                  className="house-del"
                  aria-label={`Hapus ${item.title}`}
                  onClick={() =>
                    setState((prev) => ({
                      ...prev,
                      schedule: prev.schedule.filter((s) => s.id !== item.id),
                    }))
                  }
                >
                  ×
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>

      <form className="house-form" onSubmit={add}>
        <input
          value={time}
          onChange={(e) => setTime(e.target.value)}
          placeholder="Jam"
          className="house-input house-input-time"
         aria-label="Jam"/>
        <input
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          placeholder="Agenda baru…"
          className="house-input"
         aria-label="Agenda baru…"/>
        <button className="house-btn" type="submit">
          Tambah
        </button>
      </form>
    </div>
  )
}

/* ── Berita (AI · Hacker News · Crypto + Bahas di Hermes) ─────────────────── */

type NewsTab = 'all' | 'ai' | 'hn' | 'crypto'

interface HnHit {
  title?: string
  url?: string
  objectID?: string
  points?: number
}

interface CryptoCompareNewsItem {
  title?: string
  url?: string
  source?: string
}

const GATEWAY_NEWS_FILE = '/home/ubuntu/.hermes/cache/icyteru-media/house-news.json'
const GATEWAY_WEATHER_FILE = '/home/ubuntu/.hermes/cache/icyteru-media/house-weather.json'

async function readGatewayJson<T>(filePath: string): Promise<T | null> {
  try {
    const dataUrl = await window.icyteru.mediaData(filePath)
    if (!dataUrl || !dataUrl.includes(',')) return null
    const base64 = dataUrl.slice(dataUrl.indexOf(',') + 1)
    const bin = atob(base64)
    const bytes = new Uint8Array(bin.length)
    for (let i = 0; i < bin.length; i += 1) bytes[i] = bin.charCodeAt(i)
    const text = new TextDecoder('utf-8').decode(bytes)
    return JSON.parse(text) as T
  } catch {
    return null
  }
}

async function fetchTopicNews(): Promise<{ items: HouseState['news']; updatedAt: string }> {
  // Primary: server-side cron feed (updated every 6h on VPS — zero CORS/CSP issues).
  const cached = await readGatewayJson<{ updatedAt?: string; items?: HouseState['news'] }>(GATEWAY_NEWS_FILE)
  if (cached && Array.isArray(cached.items) && cached.items.length > 0) {
    return {
      items: cached.items,
      updatedAt: cached.updatedAt || new Date().toISOString(),
    }
  }

  // Fallback: direct client fetch if running outside the VPS gateway.
  const [aiRes, hnRes, cryptoRes] = await Promise.allSettled([
    fetch(
      'https://hn.algolia.com/api/v1/search_by_date?query=AI&tags=story&numericFilters=points%3E15&hitsPerPage=6',
    ).then((r) => (r.ok ? r.json() : null)),
    fetch('https://hn.algolia.com/api/v1/search?tags=front_page&hitsPerPage=6').then((r) =>
      r.ok ? r.json() : null,
    ),
    fetch('https://min-api.cryptocompare.com/data/v2/news/?lang=EN').then((r) =>
      r.ok ? r.json() : null,
    ),
  ])

  const items: HouseState['news'] = []
  const seen = new Set<string>()

  const pushUnique = (item: HouseState['news'][number]) => {
    if (!item.title || !item.link || seen.has(item.link)) return
    seen.add(item.link)
    items.push(item)
  }

  if (aiRes.status === 'fulfilled' && aiRes.value) {
    const hits = (aiRes.value as { hits?: HnHit[] }).hits ?? []
    for (const h of hits) {
      if (!h.title) continue
      pushUnique({
        title: h.title,
        link: h.url || `https://news.ycombinator.com/item?id=${h.objectID ?? ''}`,
        source: `AI · ${h.points ?? 0} pts`,
        category: 'ai',
      })
    }
  }

  if (hnRes.status === 'fulfilled' && hnRes.value) {
    const hits = (hnRes.value as { hits?: HnHit[] }).hits ?? []
    for (const h of hits) {
      if (!h.title) continue
      pushUnique({
        title: h.title,
        link: h.url || `https://news.ycombinator.com/item?id=${h.objectID ?? ''}`,
        source: `HN · ${h.points ?? 0} pts`,
        category: 'hn',
      })
    }
  }

  if (cryptoRes.status === 'fulfilled' && cryptoRes.value) {
    const rows = ((cryptoRes.value as { Data?: CryptoCompareNewsItem[] }).Data ?? []).slice(0, 6)
    for (const c of rows) {
      if (!c.title || !c.url) continue
      pushUnique({
        title: c.title,
        link: c.url,
        source: c.source ? `Crypto · ${c.source}` : 'Crypto',
        category: 'crypto',
      })
    }
  }

  if (!items.length) throw new Error('Feed berita belum tersedia dari gateway maupun browser')
  return { items, updatedAt: new Date().toISOString() }
}

function NewsPanel({
  state,
  setState,
  onDiscuss,
}: {
  state: HouseState
  setState: SetHouseState
  onDiscuss: (title: string, link: string) => void
}) {
  const [topic, setTopic] = useState<NewsTab>('all')
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function refresh(triggerLive = false) {
    setLoading(true)
    setError(null)
    try {
      if (triggerLive && window.icyteru.listCronJobs && window.icyteru.triggerCronJob) {
        const jobs = await window.icyteru.listCronJobs().catch(() => [])
        const newsJob = jobs.find((j) => /house news/i.test(j.name))
        if (newsJob) {
          const ok = await window.icyteru.triggerCronJob(newsJob.id).catch(() => false)
          if (ok) {
            await new Promise((r) => window.setTimeout(r, 2500))
          }
        }
      }
      const { items, updatedAt } = await fetchTopicNews()
      setState((prev) => ({ ...prev, news: items, newsUpdatedAt: updatedAt }))
    } catch (err) {
      setError(err instanceof Error ? `Gagal ambil berita: ${err.message}` : 'Gagal ambil berita.')
    } finally {
      setLoading(false)
    }
  }

  useEffect(() => {
    void refresh(false)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const filtered = topic === 'all'
    ? state.news
    : state.news.filter((n) => n.category === topic)

  return (
    <div className="house-stack">
      <div className="house-meta-bar">
        <span>
          {state.newsUpdatedAt
            ? `Diperbarui ${new Date(state.newsUpdatedAt).toLocaleTimeString('id-ID', { hour: '2-digit', minute: '2-digit' })}`
            : 'AI · Hacker News · Crypto'}
        </span>
        <button className="house-btn small" type="button" onClick={() => void refresh(true)} disabled={loading}>
          {loading ? 'Mengambil…' : 'Perbarui'}
        </button>
      </div>

      <div className="house-chips">
        {([
          ['all', 'Semua'],
          ['ai', 'AI'],
          ['hn', 'Hacker News'],
          ['crypto', 'Crypto'],
        ] as const).map(([id, label]) => (
          <button
            key={id}
            type="button"
            className={`house-chip${topic === id ? ' active' : ''}`}
            onClick={() => setTopic(id)}
          >
            {label}
          </button>
        ))}
      </div>

      {error && <p className="house-notice error">{error}</p>}

      {filtered.length === 0 ? (
        <div className="house-empty">
          <p className="house-empty-title">Belum ada berita</p>
          <p className="house-empty-hint">Tekan Perbarui untuk mengambil headline AI, Hacker News, dan Crypto terbaru — lalu tap Bahas untuk diskusi di Hermes.</p>
        </div>
      ) : (
        <ul className="house-list">
          {filtered.map((item) => (
            <li key={item.link} className="house-news-item">
              <button
                type="button"
                className="house-news-title"
                onClick={() => window.icyteru.openExternal(item.link)}
              >
                {item.title}
                {item.source && <span className="house-news-source"> — {item.source}</span>}
              </button>
              <button
                type="button"
                className="house-btn tiny ghost"
                onClick={() => onDiscuss(item.title, item.link)}
              >
                Bahas
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}

/* ── Kirim Prompt Cepat ke Hermes ─────────────────────────────────────────── */

const QUICK_PROMPTS = [
  'Ringkas email masuk terbaru dari Gmail-ku.',
  'Cek status semua cron job yang aktif sekarang.',
  'Cek lokasi iPhone-ku dan laporkan cuaca di sana.',
  'Berikan ringkasan singkat aktivitas hari ini.',
]

function RequestPanel({
  snapshot,
  onSend,
}: {
  snapshot: Snapshot
  onSend: (text: string, startNewChat: boolean) => void
}) {
  const [text, setText] = useState('')
  const [startNew, setStartNew] = useState(false)

  function submit(e: FormEvent) {
    e.preventDefault()
    if (!text.trim()) return
    onSend(text, startNew)
    setText('')
  }

  return (
    <form className="house-stack" onSubmit={submit}>
      <p className="house-hint">
        Kirim instruksi langsung ke <strong>{snapshot.profileName}</strong> ({snapshot.currentModel || 'default'}).
      </p>

      <div className="house-chips">
        {QUICK_PROMPTS.map((preset) => (
          <button
            key={preset}
            type="button"
            className="house-chip"
            onClick={() => setText(preset)}
          >
            {preset}
          </button>
        ))}
      </div>

      <textarea
        className="house-textarea"
        rows={3}
        value={text}
        onChange={(e) => setText(e.target.value)}
        placeholder="Tulis perintah atau pertanyaan untuk Hermes…"
       aria-label="Tulis perintah atau pertanyaan untuk Hermes…"/>

      <div className="house-meta-bar">
        <label className="house-check">
          <input
            type="checkbox"
            checked={startNew}
            onChange={(e) => setStartNew(e.target.checked)}
          />
          <span>Mulai di sesi chat baru</span>
        </label>
        <button className="house-btn" type="submit" disabled={!text.trim()}>
          Kirim ke Hermes
        </button>
      </div>
    </form>
  )
}

/* ── Cuaca (Open-Meteo + GPS + iPhone via Hermes) ─────────────────────────── */

async function fetchOpenMeteo(lat: number, lon: number, placeLabel: string): Promise<HouseWeatherData> {
  const url =
    `https://api.open-meteo.com/v1/forecast?latitude=${lat}&longitude=${lon}` +
    `&current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m` +
    `&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=4`
  const res = await fetch(url)
  if (!res.ok) throw new Error(`Cuaca HTTP ${res.status}`)
  const json = (await res.json()) as {
    current?: {
      temperature_2m?: number
      apparent_temperature?: number
      relative_humidity_2m?: number
      weather_code?: number
      wind_speed_10m?: number
    }
    daily?: {
      time?: string[]
      weather_code?: number[]
      temperature_2m_max?: number[]
      temperature_2m_min?: number[]
    }
  }
  const cur = json.current
  if (!cur || typeof cur.temperature_2m !== 'number') {
    throw new Error('Data cuaca tidak lengkap')
  }
  const times = json.daily?.time ?? []
  const codes = json.daily?.weather_code ?? []
  const maxs = json.daily?.temperature_2m_max ?? []
  const mins = json.daily?.temperature_2m_min ?? []
  const daily = times.slice(1, 4).map((date, idx) => ({
    date,
    code: codes[idx + 1] ?? 0,
    max: Math.round(maxs[idx + 1] ?? cur.temperature_2m ?? 0),
    min: Math.round(mins[idx + 1] ?? cur.temperature_2m ?? 0),
  }))

  return {
    place: placeLabel,
    lat,
    lon,
    temp: Math.round(cur.temperature_2m),
    feelsLike: Math.round(cur.apparent_temperature ?? cur.temperature_2m),
    humidity: Math.round(cur.relative_humidity_2m ?? 0),
    wind: Math.round(cur.wind_speed_10m ?? 0),
    code: cur.weather_code ?? 0,
    max: Math.round(maxs[0] ?? cur.temperature_2m),
    min: Math.round(mins[0] ?? cur.temperature_2m),
    daily,
    updatedAt: new Date().toISOString(),
  }
}

function WeatherPanel({
  state,
  setState,
  onAskIphoneLocation,
}: {
  state: HouseState
  setState: SetHouseState
  onAskIphoneLocation: () => void
}) {
  const [cityInput, setCityInput] = useState(state.settings.city)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function loadByCity(cityQuery: string) {
    const clean = cityQuery.trim()
    if (!clean) return
    setLoading(true)
    setError(null)
    try {
      const geoRes = await fetch(
        `https://geocoding-api.open-meteo.com/v1/search?name=${encodeURIComponent(clean)}&count=1&language=id&format=json`,
      )
      if (!geoRes.ok) throw new Error(`Geocoding HTTP ${geoRes.status}`)
      const geo = (await geoRes.json()) as {
        results?: Array<{ name: string; country?: string; latitude: number; longitude: number }>
      }
      const hit = geo.results?.[0]
      if (!hit) throw new Error(`Kota "${clean}" tidak ditemukan`)
      const label = [hit.name, hit.country].filter(Boolean).join(', ')
      const weather = await fetchOpenMeteo(hit.latitude, hit.longitude, label)
      setState((prev) => ({
        ...prev,
        weather,
        settings: {
          ...prev.settings,
          city: hit.name,
          coords: { lat: hit.latitude, lon: hit.longitude, label },
        },
      }))
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal memuat cuaca.')
    } finally {
      setLoading(false)
    }
  }

  function loadByGps() {
    if (!navigator.geolocation) {
      setError('Perangkat ini tidak mendukung geolocation browser.')
      return
    }
    setLoading(true)
    setError(null)
    navigator.geolocation.getCurrentPosition(
      async (pos) => {
        try {
          const lat = pos.coords.latitude
          const lon = pos.coords.longitude
          const weather = await fetchOpenMeteo(lat, lon, 'Lokasi Perangkat')
          setState((prev) => ({
            ...prev,
            weather,
            settings: {
              ...prev.settings,
              coords: { lat, lon, label: 'Lokasi Perangkat' },
            },
          }))
        } catch (err) {
          setError(err instanceof Error ? err.message : 'Gagal memuat cuaca GPS.')
        } finally {
          setLoading(false)
        }
      },
      (geoErr) => {
        setLoading(false)
        setError(`Izin lokasi perangkat ditolak/gagal (${geoErr.message}). Pakai nama kota atau ambil dari iPhone via Hermes.`)
      },
      { timeout: 10000 },
    )
  }

  useEffect(() => {
    let alive = true
    readGatewayJson<HouseWeatherData>(GATEWAY_WEATHER_FILE)
      .then((gw) => {
        if (!alive) return
        if (gw && typeof gw.temp === 'number') {
          setState((prev) => ({
            ...prev,
            weather: gw,
            settings: {
              ...prev.settings,
              city: prev.settings.city === 'Jakarta' ? gw.place : prev.settings.city,
            },
          }))
        } else if (!state.weather && state.settings.city.trim()) {
          void loadByCity(state.settings.city)
        }
      })
      .catch(() => {
        if (alive && !state.weather && state.settings.city.trim()) {
          void loadByCity(state.settings.city)
        }
      })
    return () => {
      alive = false
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const w = state.weather

  return (
    <div className="house-stack">
      <form
        className="house-form"
        onSubmit={(e) => {
          e.preventDefault()
          void loadByCity(cityInput)
        }}
      >
        <input
          className="house-input"
          value={cityInput}
          onChange={(e) => setCityInput(e.target.value)}
          placeholder="Cari kota (mis. Jakarta, Bandung)…"
         aria-label="Cari kota (mis. Jakarta, Bandung)…"/>
        <button className="house-btn" type="submit" disabled={loading || !cityInput.trim()}>
          {loading ? '…' : 'Cek'}
        </button>
      </form>

      <div className="house-actions-row">
        <button className="house-btn small ghost" type="button" onClick={loadByGps} disabled={loading}>
          GPS Perangkat
        </button>
        <button className="house-btn small ghost" type="button" onClick={onAskIphoneLocation}>
          Lokasi iPhone (via Hermes)
        </button>
      </div>

      {error && <p className="house-notice error">{error}</p>}

      {w && (
        <div className="house-weather-card">
          <div className="house-weather-top">
            <div>
              <p className="house-weather-place">{w.place}</p>
              <p className="house-weather-desc">{WEATHER_TEXT[w.code] ?? `Kode ${w.code}`}</p>
            </div>
            <div className="house-weather-temp">{w.temp}°</div>
          </div>

          <div className="house-weather-stats">
            <span>Terasa {w.feelsLike}°</span>
            <span>Min/Maks {w.min}° / {w.max}°</span>
            <span>Lembap {w.humidity}%</span>
            <span>Angin {w.wind} km/j</span>
          </div>

          {w.daily.length > 0 && (
            <div className="house-weather-daily">
              {w.daily.map((d) => (
                <div key={d.date} className="house-weather-day">
                  <span>
                    {new Date(d.date).toLocaleDateString('id-ID', { weekday: 'short' })}
                  </span>
                  <small>{WEATHER_TEXT[d.code] ?? '—'}</small>
                  <strong>{d.min}° / {d.max}°</strong>
                </div>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  )
}

/* ── Status Hermes & Profile Switcher ─────────────────────────────────────── */

function HermesStatusPanel({
  snapshot,
  onBackToChat,
  onOpenSettings,
}: {
  snapshot: Snapshot
  onBackToChat: () => void
  onOpenSettings: () => void
}) {
  const runningCount = snapshot.sessions.filter((s) => s.running).length
  const gatewayId = snapshot.activeGatewayId

  return (
    <div className="house-stack">
      <div className="house-kv-grid">
        <div className="house-kv">
          <span>Profil Aktif</span>
          <strong>{snapshot.profileName}</strong>
        </div>
        <div className="house-kv">
          <span>Status</span>
          <strong>{snapshot.phase === 'ready' ? 'Terhubung' : snapshot.phase}</strong>
        </div>
        <div className="house-kv">
          <span>Model</span>
          <strong>{snapshot.currentModel || 'default'}</strong>
        </div>
        <div className="house-kv">
          <span>Sesi Berjalan</span>
          <strong>{runningCount} / {snapshot.sessions.length}</strong>
        </div>
      </div>

      {snapshot.profiles.length > 1 && (
        <div className="house-subblock">
          <p className="house-subblock-title">Ganti Profil Hermes</p>
          <div className="house-chips">
            {snapshot.profiles
              .filter((p) => !p.hidden)
              .map((p) => {
                const isCurrent = p.name === snapshot.activeProfile && p.gatewayId === gatewayId
                return (
                  <button
                    key={`${p.gatewayId}:${p.name}`}
                    type="button"
                    className={`house-chip${isCurrent ? ' active' : ''}`}
                    onClick={() => {
                      if (!isCurrent) void window.icyteru.selectProfile(p.gatewayId, p.name)
                    }}
                  >
                    {p.label || p.name}
                  </button>
                )
              })}
          </div>
        </div>
      )}

      <div className="house-actions-row">
        <button className="house-btn" type="button" onClick={onBackToChat}>
          Kembali ke Chat
        </button>
        <button className="house-btn ghost" type="button" onClick={onOpenSettings}>
          Pengaturan Icyteru
        </button>
      </div>
    </div>
  )
}

/* ── Pengaturan Tampilan House ────────────────────────────────────────────── */

const ACCENTS: { id: HouseAccent; label: string; color: string }[] = [
  { id: 'sky', label: 'Sky', color: '#38bdf8' },
  { id: 'rose', label: 'Rose', color: '#e5638f' },
  { id: 'lavender', label: 'Lavender', color: '#8b6fd8' },
  { id: 'mint', label: 'Mint', color: '#2fae8f' },
  { id: 'amber', label: 'Amber', color: '#e8a24f' },
]

function HouseSettingsPanel({
  state,
  setState,
}: {
  state: HouseState
  setState: SetHouseState
}) {
  return (
    <div className="house-stack">
      <div className="house-subblock">
        <p className="house-subblock-title">Aksen Kamar</p>
        <div className="house-chips">
          {ACCENTS.map((a) => (
            <button
              key={a.id}
              type="button"
              className={`house-chip${state.settings.accent === a.id ? ' active' : ''}`}
              onClick={() =>
                setState((prev) => ({
                  ...prev,
                  settings: { ...prev.settings, accent: a.id },
                }))
              }
            >
              <span className="house-swatch" style={{ background: a.color }} />
              {a.label}
            </button>
          ))}
        </div>
      </div>

      <div className="house-subblock">
        <p className="house-subblock-title">Suasana Kamar (Otomatis Ikut Jam)</p>
        <div className="house-chips">
          {([
            ['auto', 'Auto'],
            ['pagi', 'Pagi'],
            ['siang', 'Siang'],
            ['sore', 'Sore'],
            ['malam', 'Malam'],
          ] as const).map(([id, label]) => (
            <button
              key={id}
              type="button"
              className={`house-chip${(state.settings.timeMode ?? 'auto') === id ? ' active' : ''}`}
              onClick={() =>
                setState((prev) => ({
                  ...prev,
                  settings: { ...prev.settings, timeMode: id },
                }))
              }
            >
              {label}
            </button>
          ))}
        </div>
      </div>

      <label className="house-check house-row-static">
        <input
          type="checkbox"
          checked={state.settings.animation}
          onChange={(e) =>
            setState((prev) => ({
              ...prev,
              settings: { ...prev.settings, animation: e.target.checked },
            }))
          }
        />
        <span>Animasi napas halus pada ilustrasi kamar</span>
      </label>

      <div className="house-subblock">
        <p className="house-subblock-title">Kota Default Cuaca</p>
        <input
          className="house-input"
          value={state.settings.city}
          onChange={(e) =>
            setState((prev) => ({
              ...prev,
              settings: { ...prev.settings, city: e.target.value },
            }))
          }
          placeholder="Jakarta"
         aria-label="Jakarta"/>
      </div>
    </div>
  )
}

/* ── Ganti Karakter Kustom ────────────────────────────────────────────────── */

function resizeCharacterFile(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onerror = () => reject(new Error('Gagal membaca file gambar.'))
    reader.onload = () => {
      const src = typeof reader.result === 'string' ? reader.result : ''
      if (!src) return reject(new Error('Gambar kosong.'))
      const img = new Image()
      img.onerror = () => reject(new Error('Format gambar tidak didukung.'))
      img.onload = () => {
        const maxSide = 1200
        const ratio = Math.min(1, maxSide / Math.max(img.width, img.height))
        const w = Math.max(1, Math.round(img.width * ratio))
        const h = Math.max(1, Math.round(img.height * ratio))
        const canvas = document.createElement('canvas')
        canvas.width = w
        canvas.height = h
        const ctx = canvas.getContext('2d')
        if (!ctx) return resolve(src)
        ctx.drawImage(img, 0, 0, w, h)
        // WebP supports alpha transparency and stays compact for localStorage.
        const out = canvas.toDataURL('image/webp', 0.88)
        resolve(out.startsWith('data:image/webp') ? out : canvas.toDataURL('image/png'))
      }
      img.src = src
    }
    reader.readAsDataURL(file)
  })
}

function CharacterPanel({
  state,
  setState,
}: {
  state: HouseState
  setState: SetHouseState
}) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const custom = state.settings.customCharacter

  async function onPickFile(file: File | null) {
    if (!file) return
    setBusy(true)
    setError(null)
    try {
      const dataUrl = await resizeCharacterFile(file)
      const isTransparentType = /png|webp/i.test(file.type) || /\.(png|webp)$/i.test(file.name)
      setState((prev) => ({
        ...prev,
        settings: {
          ...prev.settings,
          customCharacter: {
            dataUrl,
            mode: prev.settings.customCharacter?.mode ?? (isTransparentType ? 'overlay' : 'full'),
            scale: prev.settings.customCharacter?.scale ?? 100,
            offsetX: prev.settings.customCharacter?.offsetX ?? 0,
            offsetY: prev.settings.customCharacter?.offsetY ?? 0,
          },
        },
      }))
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Gagal memuat gambar karakter.')
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="house-stack">
      <p className="house-hint">
        Upload PNG/WebP transparan untuk menaruh karaktermu sendiri di dalam kamar ini, atau pilih mode penuh untuk mengganti seluruh latar.
      </p>

      <div className="house-actions-row">
        <label className="house-btn" style={{ cursor: busy ? 'wait' : 'pointer' }}>
          {busy ? 'Memproses…' : custom ? 'Ganti Gambar' : 'Pilih Gambar Karakter'}
          <input
            type="file"
            accept="image/png,image/webp,image/jpeg"
            style={{ display: 'none' }}
            disabled={busy}
            onChange={(e) => {
              const file = e.target.files?.[0] ?? null
              e.target.value = ''
              void onPickFile(file)
            }}
          />
        </label>
        {custom && (
          <button
            type="button"
            className="house-btn ghost"
            onClick={() =>
              setState((prev) => ({
                ...prev,
                settings: { ...prev.settings, customCharacter: null },
              }))
            }
          >
            Reset ke Default
          </button>
        )}
      </div>

      {error && <p className="house-notice error">{error}</p>}

      {custom && (
        <>
          <div className="house-subblock">
            <p className="house-subblock-title">Mode Tampilan</p>
            <div className="house-chips">
              <button
                type="button"
                className={`house-chip${custom.mode === 'overlay' ? ' active' : ''}`}
                onClick={() =>
                  setState((prev) => ({
                    ...prev,
                    settings: {
                      ...prev.settings,
                      customCharacter: prev.settings.customCharacter
                        ? { ...prev.settings.customCharacter, mode: 'overlay' }
                        : null,
                    },
                  }))
                }
              >
                Sprite di atas kamar
              </button>
              <button
                type="button"
                className={`house-chip${custom.mode === 'full' ? ' active' : ''}`}
                onClick={() =>
                  setState((prev) => ({
                    ...prev,
                    settings: {
                      ...prev.settings,
                      customCharacter: prev.settings.customCharacter
                        ? { ...prev.settings.customCharacter, mode: 'full' }
                        : null,
                    },
                  }))
                }
              >
                Gambar penuh
              </button>
            </div>
          </div>

          <div className="house-stack">
            <label className="house-subblock">
              <span className="house-subblock-title">Zoom ({custom.scale}%)</span>
              <input
                type="range"
                min={50}
                max={200}
                step={2}
                value={custom.scale}
                onChange={(e) => {
                  const scale = Number(e.target.value)
                  setState((prev) => ({
                    ...prev,
                    settings: {
                      ...prev.settings,
                      customCharacter: prev.settings.customCharacter
                        ? { ...prev.settings.customCharacter, scale }
                        : null,
                    },
                  }))
                }}
              />
            </label>

            <label className="house-subblock">
              <span className="house-subblock-title">Geser Kiri / Kanan ({custom.offsetX ?? 0}%)</span>
              <input
                type="range"
                min={-35}
                max={35}
                step={1}
                value={custom.offsetX ?? 0}
                onChange={(e) => {
                  const offsetX = Number(e.target.value)
                  setState((prev) => ({
                    ...prev,
                    settings: {
                      ...prev.settings,
                      customCharacter: prev.settings.customCharacter
                        ? { ...prev.settings.customCharacter, offsetX }
                        : null,
                    },
                  }))
                }}
              />
            </label>

            <label className="house-subblock">
              <span className="house-subblock-title">Geser Atas / Bawah ({custom.offsetY}%)</span>
              <input
                type="range"
                min={-35}
                max={35}
                step={1}
                value={custom.offsetY}
                onChange={(e) => {
                  const offsetY = Number(e.target.value)
                  setState((prev) => ({
                    ...prev,
                    settings: {
                      ...prev.settings,
                      customCharacter: prev.settings.customCharacter
                        ? { ...prev.settings.customCharacter, offsetY }
                        : null,
                    },
                  }))
                }}
              />
            </label>

            <div className="house-actions-row">
              <button
                type="button"
                className="house-btn small ghost"
                onClick={() =>
                  setState((prev) => ({
                    ...prev,
                    settings: {
                      ...prev.settings,
                      customCharacter: prev.settings.customCharacter
                        ? { ...prev.settings.customCharacter, scale: 100, offsetX: 0, offsetY: 0 }
                        : null,
                    },
                  }))
                }
              >
                Reset Zoom &amp; Posisi
              </button>
            </div>
          </div>
        </>
      )}
    </div>
  )
}
