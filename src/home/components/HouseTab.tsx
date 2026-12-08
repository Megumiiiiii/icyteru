import { useState, type Dispatch, type SetStateAction } from 'react'
import {
  ROOMS,
  clamp,
  roomById,
  timeStr,
  uid,
  type IcyHomeState,
  type RoomId,
} from '../types'
import PixelHouse from './PixelHouse'

const TALK_LINES = [
  'All systems nominal! Ready whenever you want to chat.',
  'I brewed some iced tea in the kitchen. Take a short break too, okay?',
  'This cobalt capelet is super comfy, even indoors.',
  'Want to write a quick diary entry or check your to-do list?',
  'Tap any room in the house and I’ll walk right over!',
]

export default function HouseTab({
  state,
  setState,
}: {
  state: IcyHomeState
  setState: Dispatch<SetStateAction<IcyHomeState>>
}) {
  const [zoomed, setZoomed] = useState(false)
  const [replyInput, setReplyInput] = useState('')
  const currentRoom = roomById(state.room)

  function moveRoom(r: RoomId) {
    const info = roomById(r)
    setState(s => ({
      ...s,
      room: r,
      dialogue: [
        ...s.dialogue.slice(-14),
        { id: uid('d'), speaker: 'Icy', text: `Moved to ${info.name} — ${info.doing}.`, time: timeStr() },
      ],
    }))
  }

  function giveSnack() {
    if (state.coins < 2) return
    setState(s => ({
      ...s,
      coins: s.coins - 2,
      energy: clamp(s.energy + 18),
      mood: clamp(s.mood + 10),
      snacksGiven: s.snacksGiven + 1,
      dialogue: [
        ...s.dialogue.slice(-14),
        { id: uid('d'), speaker: 'Icy', text: 'Yum! Energy recharged +18 and mood +10.', time: timeStr() },
      ],
    }))
  }

  function playTogether() {
    if (state.energy < 10) return
    setState(s => ({
      ...s,
      energy: clamp(s.energy - 10),
      mood: clamp(s.mood + 16),
      coins: s.coins + 3,
      plays: s.plays + 1,
      dialogue: [
        ...s.dialogue.slice(-14),
        { id: uid('d'), speaker: 'Icy', text: 'That was fun! Earned +3 coins and mood +16.', time: timeStr() },
      ],
    }))
  }

  function talkToIcy() {
    const line = TALK_LINES[Math.floor(Math.random() * TALK_LINES.length)]
    setState(s => ({
      ...s,
      mood: clamp(s.mood + 4),
      dialogue: [
        ...s.dialogue.slice(-14),
        { id: uid('d'), speaker: 'Icy', text: line, time: timeStr() },
      ],
    }))
  }

  function sendChat() {
    const clean = replyInput.trim()
    if (!clean) return
    const reply = TALK_LINES[clean.length % TALK_LINES.length]
    setReplyInput('')
    setState(s => ({
      ...s,
      mood: clamp(s.mood + 5),
      dialogue: [
        ...s.dialogue.slice(-12),
        { id: uid('u'), speaker: 'You', text: clean, time: timeStr() },
        { id: uid('d'), speaker: 'Icy', text: reply, time: timeStr() },
      ],
    }))
  }

  return (
    <>
      {state.dailyGranted && (
        <div className="banner">
          Daily refresh bonus: +10 coins &amp; +25 energy granted!
        </div>
      )}

      <PixelHouse
        room={state.room}
        outfitId={state.outfitId}
        zoomed={zoomed}
        onSelectRoom={moveRoom}
        onToggleZoom={() => setZoomed(z => !z)}
      />

      <div className="card">
        <div className="right-now-label">RIGHT NOW</div>
        <div className="right-now-title">Icy is in the {currentRoom.name}</div>
        <p className="muted">Currently {currentRoom.doing}.</p>

        <div className="meter">
          <span>Energy</span>
          <div className="meter-bar"><div className="meter-fill" style={{ width: `${state.energy}%`, background: '#38bdf8' }} /></div>
          <strong>{state.energy}%</strong>
        </div>
        <div className="meter">
          <span>Mood</span>
          <div className="meter-bar"><div className="meter-fill" style={{ width: `${state.mood}%`, background: '#ffd76a' }} /></div>
          <strong>{state.mood}%</strong>
        </div>

        <div className="actions" style={{ marginTop: 12 }}>
          <button className="btn small" type="button" disabled={state.coins < 2} onClick={giveSnack}>
            🍰 Snack (-2 coins)
          </button>
          <button className="btn small" type="button" disabled={state.energy < 10} onClick={playTogether}>
            🎮 Play (+3 coins)
          </button>
          <button className="btn small" type="button" onClick={talkToIcy}>
            💬 Talk
          </button>
          <button className="btn small" type="button" onClick={() => setZoomed(z => !z)}>
            {zoomed ? '🏠 Full House' : '🔍 Zoom Room'}
          </button>
        </div>

        <div className="dialogue">
          {state.dialogue.map(d => (
            <p key={d.id}>
              <strong className={d.speaker === 'Icy' ? 'icy-name' : 'you-name'}>{d.speaker}</strong>{' '}
              <span className="muted">[{d.time}]</span>: {d.text}
            </p>
          ))}
        </div>
        <div className="row">
          <input
            value={replyInput}
            onChange={e => setReplyInput(e.target.value)}
            onKeyDown={e => { if (e.key === 'Enter') sendChat() }}
            placeholder="Say something to Icy…"
          />
          <button className="btn small" type="button" onClick={sendChat}>Send</button>
        </div>
      </div>

      <div className="card">
        <h3>Rooms</h3>
        <div className="rooms-grid">
          {ROOMS.map(r => (
            <button
              key={r.id}
              type="button"
              className={`room-btn${state.room === r.id ? ' active' : ''}`}
              onClick={() => moveRoom(r.id)}
            >
              <strong>{r.floor}F · {r.name}</strong>
              <small>{r.desc}</small>
            </button>
          ))}
        </div>
      </div>
    </>
  )
}
