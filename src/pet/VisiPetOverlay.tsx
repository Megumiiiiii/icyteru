import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import { createVisi, FIGURE_NAMES, FEELING_NAMES, Visi, type FeelingName, type FigureName } from 'visi-react'
import { setPetSettings, type PetPosition, type PetState } from './petStore'
import { spokenProgress } from '../spokenProgress'

const STATE_LABELS: Record<PetState, string> = {
  idle: 'Idle',
  review: 'Thinking',
  run: 'Working',
  wave: 'Done!',
  jump: 'Plan complete!',
  failed: 'Oops…',
}

function asFigure(name: string): FigureName {
  return (FIGURE_NAMES as readonly string[]).includes(name) ? (name as FigureName) : 'visitor'
}

function asFeeling(name: string): FeelingName {
  return (FEELING_NAMES as readonly string[]).includes(name) ? (name as FeelingName) : 'warm'
}

export default function VisiPetOverlay({
  state,
  figure,
  restingMood,
  scale,
  position,
  x,
  y,
}: {
  state: PetState
  figure: string
  restingMood: string
  scale: number
  position: PetPosition
  x: number | null
  y: number | null
}) {
  const [visi] = useState(() =>
    createVisi({
      figure: asFigure(figure),
      restingMood: asFeeling(restingMood),
      followPointer: true,
      ballWhileWorking: true,
    })
  )
  const wrapRef = useRef<HTMLDivElement | null>(null)
  const dragRef = useRef<{ pointerId: number; offsetX: number; offsetY: number } | null>(null)
  const [coords, setCoords] = useState<{ x: number; y: number } | null>(() =>
    x != null && y != null ? { x, y } : null
  )
  const [dragging, setDragging] = useState(false)
  const [speaking, setSpeaking] = useState(false)
  const speakingRef = useRef(false)

  const size = Math.round(164 * scale)

  useEffect(() => {
    try {
      visi.character({ figure: asFigure(figure) })
    } catch {
      // ignore invalid figure
    }
  }, [visi, figure])

  useEffect(() => {
    try {
      visi.setRestingMood(asFeeling(restingMood))
    } catch {
      // ignore invalid mood
    }
  }, [visi, restingMood])

  useEffect(() => {
    if (speaking) return
    try {
      switch (state) {
        case 'review':
          visi.think()
          visi.feel('curious', { over: 0.45 })
          break
        case 'run':
          visi.work()
          visi.feel('curious', { over: 0.4 })
          break
        case 'wave':
          visi.listen()
          visi.feel('warm', { hold: 2.5, over: 0.35 })
          visi.accent('soft-nod')
          break
        case 'jump':
          visi.listen()
          visi.feel('delighted', { hold: 3, over: 0.3 })
          visi.accent('soft-nod')
          break
        case 'failed':
          visi.idle()
          visi.feel('deflated', { hold: 3, over: 0.4 })
          break
        case 'idle':
        default:
          visi.idle()
          visi.feel(null, { over: 0.6 })
          break
      }
    } catch {
      // keep overlay resilient
    }
  }, [visi, state, speaking])

  useEffect(() => {
    return spokenProgress.subscribeSpeech(event => {
      try {
        if (event.speaking) {
          if (!speakingRef.current) {
            speakingRef.current = true
            setSpeaking(true)
            visi.speak()
            visi.feel('warm', { over: 0.35 })
          }
          visi.voice(event.level)
          if (event.beat) {
            visi.accent()
          }
        } else if (speakingRef.current) {
          speakingRef.current = false
          visi.voice(null)
          setSpeaking(false)
        }
      } catch {
        // ignore animation errors
      }
    })
  }, [visi])

  useEffect(() => {
    setCoords(x != null && y != null ? { x, y } : null)
  }, [x, y])

  useEffect(() => {
    const onResize = () => {
      setCoords(prev => {
        if (!prev) return prev
        const el = wrapRef.current
        const w = el?.offsetWidth ?? size
        const h = el?.offsetHeight ?? size
        const nx = Math.min(Math.max(0, prev.x), Math.max(0, window.innerWidth - w))
        const ny = Math.min(Math.max(0, prev.y), Math.max(0, window.innerHeight - h))
        return nx === prev.x && ny === prev.y ? prev : { x: nx, y: ny }
      })
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [size])

  const onPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return
    const el = wrapRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    dragRef.current = {
      pointerId: event.pointerId,
      offsetX: event.clientX - rect.left,
      offsetY: event.clientY - rect.top,
    }
    setDragging(true)
    try { el.setPointerCapture(event.pointerId) } catch { /* ignore */ }
  }

  const onPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current
    const el = wrapRef.current
    if (!drag || !el || drag.pointerId !== event.pointerId) return
    const w = el.offsetWidth || size
    const h = el.offsetHeight || size
    const nx = Math.min(Math.max(0, event.clientX - drag.offsetX), Math.max(0, window.innerWidth - w))
    const ny = Math.min(Math.max(0, event.clientY - drag.offsetY), Math.max(0, window.innerHeight - h))
    setCoords({ x: Math.round(nx), y: Math.round(ny) })
  }

  const onPointerUp = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current
    const el = wrapRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    dragRef.current = null
    setDragging(false)
    if (el) {
      try { el.releasePointerCapture(event.pointerId) } catch { /* ignore */ }
      const rect = el.getBoundingClientRect()
      setPetSettings({ x: Math.round(rect.left), y: Math.round(rect.top) })
    }
  }

  const onDoubleClick = () => {
    setCoords(null)
    setPetSettings({ x: null, y: null })
  }

  const style = coords
    ? { left: `${coords.x}px`, top: `${coords.y}px`, right: 'auto', bottom: 'auto' }
    : undefined

  return (
    <div
      ref={wrapRef}
      className={`vrm-pet-overlay visi-pet-overlay pos-${position}${coords ? ' is-free' : ''}${dragging ? ' is-dragging' : ''}`}
      style={style}
      title="Drag to move · Double-click to reset corner"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDoubleClick={onDoubleClick}
    >
      <div className="visi-pet-stage" style={{ width: size, height: size }}>
        <Visi visi={visi} />
      </div>
      {(speaking || state !== 'idle') && (
        <span className={`vrm-pet-badge state-${speaking ? 'wave' : state}`}>
          {speaking ? 'Speaking' : STATE_LABELS[state]}
        </span>
      )}
    </div>
  )
}
