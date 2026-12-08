import { useState } from 'react'
import { roomById, type RoomId } from '../types'
import IcySprite, { poseForRoom } from './IcySprite'

interface RoomSpot {
  id: RoomId
  // Hot-zone box in percentage of the 1:1 dollhouse image
  x: number
  y: number
  w: number
  h: number
  // Icy's anchor point inside the room (%)
  icyX: number
  icyY: number
}

const ROOM_SPOTS: readonly RoomSpot[] = [
  { id: 'bedroom',  x: 13, y: 18, w: 37, h: 25, icyX: 30, icyY: 34 },
  { id: 'study',    x: 50, y: 18, w: 37, h: 25, icyX: 67, icyY: 33 },
  { id: 'bathroom', x: 13, y: 44, w: 32, h: 25, icyX: 28, icyY: 59 },
  { id: 'living',   x: 46, y: 44, w: 41, h: 25, icyX: 66, icyY: 59 },
  { id: 'kitchen',  x: 13, y: 70, w: 33, h: 26, icyX: 29, icyY: 85 },
  { id: 'garden',   x: 52, y: 70, w: 36, h: 26, icyX: 69, icyY: 84 },
]

export default function PixelHouse({
  room,
  outfitId,
  zoomed,
  onSelectRoom,
  onToggleZoom,
}: {
  room: RoomId
  outfitId: string
  zoomed: boolean
  onSelectRoom: (r: RoomId) => void
  onToggleZoom: () => void
}) {
  const [zoom, setZoom] = useState(1)
  const effectiveZoom = zoomed ? Math.max(zoom, 1.85) : zoom
  const spot = ROOM_SPOTS.find(s => s.id === room) ?? ROOM_SPOTS[0]
  const info = roomById(room)
  const pose = poseForRoom(room)

  // Center the zoomed viewport smoothly on Icy's room
  const tx = effectiveZoom > 1 ? Math.max(-28, Math.min(28, 50 - spot.icyX)) : 0
  const ty = effectiveZoom > 1 ? Math.max(-28, Math.min(28, 50 - spot.icyY)) : 0

  return (
    <div className="house-viewport">
      <div className="house-controls" aria-label="House zoom controls">
        <button
          type="button"
          className="hc-btn"
          title="Zoom out"
          aria-label="Zoom out"
          onClick={() => {
            if (zoomed) onToggleZoom()
            setZoom(z => Math.max(1, Number((z - 0.35).toFixed(2))))
          }}
        >
          −
        </button>
        <button
          type="button"
          className="hc-btn"
          title="Zoom in"
          aria-label="Zoom in"
          onClick={() => setZoom(z => Math.min(2.2, Number((z + 0.35).toFixed(2))))}
        >
          +
        </button>
        <button
          type="button"
          className={`hc-btn focus${zoomed || effectiveZoom > 1 ? ' active' : ''}`}
          title={zoomed ? 'Show full house' : 'Focus on Icy'}
          aria-label={zoomed ? 'Show full house' : 'Focus on Icy'}
          onClick={() => {
            if (zoomed || zoom > 1) {
              if (zoomed) onToggleZoom()
              setZoom(1)
            } else {
              onToggleZoom()
            }
          }}
        >
          ⌖
        </button>
      </div>

      <span className="house-room-badge">{info.name.toUpperCase()}</span>

      <div
        className="house-stage"
        style={{
          transform: `scale(${effectiveZoom}) translate(${tx}%, ${ty}%)`,
        }}
      >
        <img
          className="house-art"
          src="/home/house-bg.jpg"
          alt="Icy's 3-floor pixel dollhouse"
          draggable={false}
        />

        {ROOM_SPOTS.map(s => (
          <button
            key={s.id}
            type="button"
            className={`room-hotspot${s.id === room ? ' active' : ''}`}
            style={{ left: `${s.x}%`, top: `${s.y}%`, width: `${s.w}%`, height: `${s.h}%` }}
            title={`Move Icy to ${roomById(s.id).name}`}
            aria-label={`Move Icy to ${roomById(s.id).name}`}
            onClick={() => onSelectRoom(s.id)}
          />
        ))}

        <div
          className="icy-actor"
          style={{ left: `${spot.icyX}%`, top: `${spot.icyY}%` }}
        >
          <IcySprite outfitId={outfitId} size={62} pose={pose} />
        </div>
      </div>
    </div>
  )
}
