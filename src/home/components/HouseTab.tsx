import { useEffect, useMemo, useState } from 'react'
import type { Snapshot } from '../../../shared/snapshot'
import houseRoomMalam from '../assets/house-room.webp'
import houseRoomBgMalam from '../assets/house-room-bg.webp'
import houseRoomPagi from '../assets/house-room-pagi.webp'
import houseRoomBgPagi from '../assets/house-room-bg-pagi.webp'
import houseRoomSiang from '../assets/house-room-siang.webp'
import houseRoomBgSiang from '../assets/house-room-bg-siang.webp'
import houseRoomSore from '../assets/house-room-sore.webp'
import houseRoomBgSore from '../assets/house-room-bg-sore.webp'
import {
  dayPartFor,
  houseBubbles,
  useHouseState,
  type DayPart,
  type HousePanelId,
} from '../houseStore'
import HousePanels from './HousePanels'

const ROOM_ART: Record<DayPart, { full: string; empty: string }> = {
  pagi: { full: houseRoomPagi, empty: houseRoomBgPagi },
  siang: { full: houseRoomSiang, empty: houseRoomBgSiang },
  sore: { full: houseRoomSore, empty: houseRoomBgSore },
  malam: { full: houseRoomMalam, empty: houseRoomBgMalam },
}

const LEFT_BUTTONS: { id: HousePanelId; label: string; icon: string }[] = [
  { id: 'sesi', label: 'Sesi', icon: 'M4 6h11M4 12h7M4 18h13M18 15l2 2 3-4' },
  { id: 'jadwal', label: 'Jadwal', icon: 'M5 6h14M5 6v13h14V6M5 6l2-2h10l2 2M8 3v4M16 3v4M8 11h3M8 15h5' },
  { id: 'berita', label: 'Berita', icon: 'M5 4h11v16H5zM16 8h3v10a2 2 0 0 1-2 2M8 8h5M8 12h5M8 16h3' },
  { id: 'request', label: 'Kirim', icon: 'M21 3L10 14M21 3l-7 18-4-7-7-4z' },
]

const RIGHT_BUTTONS: { id: HousePanelId; label: string; icon: string }[] = [
  { id: 'cuaca', label: 'Cuaca', icon: 'M7 18a4 4 0 1 1 .6-7.96A5.5 5.5 0 0 1 18.3 12 3.5 3.5 0 0 1 17.5 18zM12 3v2M5.6 5.6l1.4 1.4M18.4 5.6L17 7' },
  { id: 'hermes', label: 'Hermes', icon: 'M12 3l8 4.5v9L12 21l-8-4.5v-9L12 3zM12 12l8-4.5M12 12v9M12 12L4 7.5' },
  { id: 'pengaturan', label: 'Tampilan', icon: 'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M19.1 4.9L17 7M7 17l-2.1 2.1' },
]

function SideButton({
  label,
  icon,
  active,
  badge,
  onClick,
}: {
  label: string
  icon: string
  active: boolean
  badge?: number
  onClick: () => void
}) {
  return (
    <button
      type="button"
      className={`house-side-btn${active ? ' active' : ''}`}
      onClick={onClick}
    >
      <span className="house-side-icon">
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.8"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d={icon} />
        </svg>
        {badge != null && badge > 0 && <span className="house-badge">{badge}</span>}
      </span>
      <span className="house-side-label">{label}</span>
    </button>
  )
}

export default function HouseTab({
  snapshot,
  onOpenSession,
  onBackToChat,
}: {
  snapshot: Snapshot
  onOpenSession: (id: string) => void
  onBackToChat: () => void
}) {
  const [houseState, setHouseState] = useHouseState()
  const [panel, setPanel] = useState<HousePanelId | null>(null)
  const [now, setNow] = useState(() => new Date())
  const [bubbleIdx, setBubbleIdx] = useState(0)

  useEffect(() => {
    const t = window.setInterval(() => setNow(new Date()), 1000)
    return () => window.clearInterval(t)
  }, [])

  const part = dayPartFor(now)
  useEffect(() => {
    setBubbleIdx(0)
  }, [part])

  const runningCount = useMemo(
    () => snapshot.sessions.filter((s) => s.running).length,
    [snapshot.sessions],
  )

  const messages = useMemo(() => {
    const base = houseBubbles[part]
    if (runningCount > 0) {
      return [
        `Ada ${runningCount} sesi Hermes sedang berjalan — tap Sesi untuk memantau ~`,
        ...base,
      ]
    }
    return base
  }, [part, runningCount])

  const bubble = messages[bubbleIdx % messages.length]

  const clock = useMemo(() => {
    const hh = String(now.getHours()).padStart(2, '0')
    const mm = String(now.getMinutes()).padStart(2, '0')
    const ss = String(now.getSeconds()).padStart(2, '0')
    const date = now.toLocaleDateString('id-ID', {
      weekday: 'long',
      day: 'numeric',
      month: 'long',
      year: 'numeric',
    })
    return { hh, mm, ss, date }
  }, [now])

  const activePart: DayPart =
    houseState.settings.timeMode && houseState.settings.timeMode !== 'auto'
      ? houseState.settings.timeMode
      : part
  const roomArt = ROOM_ART[activePart]
  const customChar = houseState.settings.customCharacter
  const bgSrc = !customChar
    ? roomArt.full
    : customChar.mode === 'full'
      ? customChar.dataUrl
      : roomArt.empty

  return (
    <div className="house-stage-shell" data-house-accent={houseState.settings.accent}>
      <div className={`house-bg${houseState.settings.animation ? ' house-bg-animated' : ''}`}>
        <img
          src={bgSrc}
          alt="Kamar Ineffa"
          style={
            customChar && customChar.mode === 'full'
              ? {
                  transform: `translate(${customChar.offsetX ?? 0}%, ${customChar.offsetY ?? 0}%) scale(${(customChar.scale ?? 100) / 100})`,
                }
              : undefined
          }
        />
      </div>

      {customChar && customChar.mode === 'overlay' && (
        <div
          className={`house-char-layer${houseState.settings.animation ? ' house-char-animated' : ''}`}
          style={{
            transform: `translate(calc(-50% + ${customChar.offsetX ?? 0}%), ${customChar.offsetY ?? 0}%) scale(${(customChar.scale ?? 100) / 100})`,
          }}
        >
          <img src={customChar.dataUrl} alt="Karakter kustom" />
        </div>
      )}

      <button
        type="button"
        className={`house-char-btn${panel === 'karakter' ? ' active' : ''}`}
        onClick={() => setPanel(panel === 'karakter' ? null : 'karakter')}
        title="Ganti karakter"
        aria-label="Ganti karakter"
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <circle cx="12" cy="8" r="4" />
          <path d="M5 20a7 7 0 0 1 14 0" />
        </svg>
      </button>

      <div className="house-clock-card">
        <div className="house-clock-row">
          <div className="house-clock-time">
            {clock.hh}:{clock.mm}
            <span className="house-clock-sec">{clock.ss}</span>
          </div>
          {houseState.weather && (
            <button
              type="button"
              className="house-clock-weather"
              onClick={() => setPanel('cuaca')}
              title={houseState.weather.place}
            >
              {houseState.weather.temp}°
            </button>
          )}
        </div>
        <div className="house-clock-date">{clock.date}</div>
      </div>

      <button
        type="button"
        className="house-bubble"
        onClick={() => setBubbleIdx((i) => i + 1)}
        title="Tap untuk ganti pesan"
      >
        {bubble}
        <span className="house-bubble-tail" aria-hidden="true" />
      </button>

      <nav className="house-side house-side-left" aria-label="Menu kiri">
        {LEFT_BUTTONS.map((b) => (
          <SideButton
            key={b.id}
            label={b.label}
            icon={b.icon}
            active={panel === b.id}
            badge={b.id === 'sesi' ? runningCount : undefined}
            onClick={() => setPanel(panel === b.id ? null : b.id)}
          />
        ))}
      </nav>

      <nav className="house-side house-side-right" aria-label="Menu kanan">
        {RIGHT_BUTTONS.map((b) => (
          <SideButton
            key={b.id}
            label={b.label}
            icon={b.icon}
            active={panel === b.id}
            onClick={() => setPanel(panel === b.id ? null : b.id)}
          />
        ))}
      </nav>

      {panel && (
        <HousePanels
          panel={panel}
          state={houseState}
          setState={setHouseState}
          snapshot={snapshot}
          onClose={() => setPanel(null)}
          onOpenSession={onOpenSession}
          onBackToChat={onBackToChat}
        />
      )}
    </div>
  )
}
