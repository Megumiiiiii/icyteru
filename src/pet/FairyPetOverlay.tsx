import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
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

export default function FairyPetOverlay({
  state,
  scale,
  position,
  x,
  y,
}: {
  state: PetState
  scale: number
  position: PetPosition
  x: number | null
  y: number | null
}) {
  const wrapRef = useRef<HTMLDivElement | null>(null)
  const dragRef = useRef<{
    pointerId: number
    offsetX: number
    offsetY: number
    startX: number
    startY: number
    moved: boolean
  } | null>(null)
  const petTimerRef = useRef<number | null>(null)
  const [coords, setCoords] = useState<{ x: number; y: number } | null>(() =>
    x != null && y != null ? { x, y } : null
  )
  const [dragging, setDragging] = useState(false)
  const [petted, setPetted] = useState(false)
  const [speaking, setSpeaking] = useState(false)
  const [blinking, setBlinking] = useState(false)

  // Live animation refs driven by a single lightweight 30fps rAF loop
  const pointerRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 })
  const gazeRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 })
  const voiceLevelRef = useRef<number | null>(null)
  const speakingRef = useRef(false)
  const stateRef = useRef<PetState>(state)
  const pettedRef = useRef(false)
  stateRef.current = state
  pettedRef.current = petted

  // Direct SVG element refs for zero-React-rerender 30fps motion
  const bodyGroupRef = useRef<SVGGElement | null>(null)
  const headGroupRef = useRef<SVGGElement | null>(null)
  const haloGroupRef = useRef<SVGGElement | null>(null)
  const capeGroupRef = useRef<SVGGElement | null>(null)
  const leftArmRef = useRef<SVGGElement | null>(null)
  const rightArmRef = useRef<SVGGElement | null>(null)
  const leftLegRef = useRef<SVGGElement | null>(null)
  const rightLegRef = useRef<SVGGElement | null>(null)
  const pupilsRef = useRef<SVGGElement | null>(null)
  const mouthOpenRef = useRef<SVGEllipseElement | null>(null)
  const sparklesRef = useRef<SVGGElement | null>(null)

  const width = Math.round(166 * scale)
  const height = Math.round(196 * scale)

  // Track mouse pointer globally for eye & subtle head gaze
  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const el = wrapRef.current
      if (!el) return
      const rect = el.getBoundingClientRect()
      const cx = rect.left + rect.width * 0.5
      const cy = rect.top + rect.height * 0.36
      const dx = Math.max(-1, Math.min(1, (e.clientX - cx) / 260))
      const dy = Math.max(-1, Math.min(1, (e.clientY - cy) / 220))
      pointerRef.current = { x: dx, y: dy }
    }
    window.addEventListener('pointermove', onMove, { passive: true })
    return () => window.removeEventListener('pointermove', onMove)
  }, [])

  // Natural random blinking
  useEffect(() => {
    let closedTimer: number | null = null
    let nextTimer: number | null = null
    let alive = true
    const schedule = () => {
      if (!alive) return
      const wait = 2600 + Math.random() * 3200
      nextTimer = window.setTimeout(() => {
        if (!alive) return
        if (!document.hidden) {
          setBlinking(true)
          closedTimer = window.setTimeout(() => {
            if (alive) setBlinking(false)
            schedule()
          }, 135)
        } else {
          schedule()
        }
      }, wait)
    }
    schedule()
    return () => {
      alive = false
      if (nextTimer != null) window.clearTimeout(nextTimer)
      if (closedTimer != null) window.clearTimeout(closedTimer)
    }
  }, [])

  // Sync with Spoken Progress TTS
  useEffect(() => {
    return spokenProgress.subscribeSpeech(event => {
      speakingRef.current = event.speaking
      voiceLevelRef.current = event.level
      setSpeaking(prev => (prev === event.speaking ? prev : event.speaking))
    })
  }, [])

  // Single 30fps procedural float + limb + gaze + mouth animation loop
  useEffect(() => {
    let rafId = 0
    let lastTick = 0
    const start = performance.now()

    const tick = (now: number) => {
      rafId = window.requestAnimationFrame(tick)
      if (document.hidden) return
      if (now - lastTick < 32) return // ~30fps cap for ultra-low CPU/GPU
      lastTick = now

      const t = (now - start) / 1000
      const st = stateRef.current
      const isPet = pettedRef.current
      const isSpeak = speakingRef.current

      // Smooth spring gaze toward cursor (or upward when thinking)
      const targetGx = st === 'review' && !isPet ? 0.55 : pointerRef.current.x
      const targetGy = st === 'review' && !isPet ? -0.45 : pointerRef.current.y
      gazeRef.current.x += (targetGx - gazeRef.current.x) * 0.16
      gazeRef.current.y += (targetGy - gazeRef.current.y) * 0.16

      // Floating bobbing & tilt
      const floatSpeed = st === 'run' ? 4.4 : st === 'jump' || isPet ? 5.6 : 2.1
      const floatAmp = st === 'jump' || isPet ? 8.5 : st === 'run' ? 6.5 : 5.5
      const bobY = Math.sin(t * floatSpeed) * floatAmp
      const swayX = Math.cos(t * 1.35) * (st === 'run' ? 3.5 : 2.0)
      const bodyTilt = st === 'run'
        ? -7 + Math.sin(t * 4.4) * 3
        : st === 'failed'
          ? 6 + Math.sin(t * 2) * 1.5
          : Math.sin(t * 1.4) * 2.5

      if (bodyGroupRef.current) {
        bodyGroupRef.current.setAttribute(
          'transform',
          `translate(${swayX.toFixed(2)}, ${bobY.toFixed(2)}) rotate(${bodyTilt.toFixed(2)}, 110, 140)`
        )
      }

      // Head tilt & nod
      let headRot = gazeRef.current.x * 6
      if (st === 'review' && !isPet) headRot = -11 + Math.sin(t * 1.8) * 2.5
      else if (isPet || st === 'wave') headRot = Math.sin(t * 6.5) * 7
      else if (st === 'failed') headRot = 10 + Math.sin(t * 5) * 3
      else if (isSpeak) headRot = Math.sin(t * 4.5) * 4
      if (headGroupRef.current) {
        headGroupRef.current.setAttribute('transform', `rotate(${headRot.toFixed(2)}, 110, 108)`)
      }

      // Halo gentle counter-bob & tilt
      if (haloGroupRef.current) {
        const haloY = Math.sin(t * 2.8 + 0.9) * 3.2
        const haloTilt = Math.sin(t * 1.7) * 4.5
        haloGroupRef.current.setAttribute(
          'transform',
          `translate(0, ${haloY.toFixed(2)}) rotate(${haloTilt.toFixed(2)}, 110, 32)`
        )
      }

      // Starry cape flow
      if (capeGroupRef.current) {
        const capeWave = Math.sin(t * (st === 'run' ? 5.2 : 2.4) - 0.6) * (st === 'run' ? 8 : 4.2)
        capeGroupRef.current.setAttribute('transform', `rotate(${capeWave.toFixed(2)}, 110, 126)`)
      }

      // Arms (pivoted at shoulders: left=(86,136), right=(134,136))
      let leftArmRot = 10 + Math.sin(t * 2.3) * 7
      let rightArmRot = -10 - Math.sin(t * 2.3 + 0.5) * 7
      if (isPet || st === 'wave') {
        leftArmRot = 16 + Math.sin(t * 3) * 5
        rightArmRot = -118 + Math.sin(t * 12) * 24 // cheerful wave!
      } else if (st === 'jump') {
        leftArmRot = 128 + Math.sin(t * 10) * 14
        rightArmRot = -128 - Math.sin(t * 10) * 14
      } else if (st === 'review') {
        leftArmRot = 14 + Math.sin(t * 1.8) * 3
        rightArmRot = -86 + Math.sin(t * 2.2) * 4 // hand near chin
      } else if (st === 'run') {
        leftArmRot = 34 + Math.sin(t * 6) * 10
        rightArmRot = -42 - Math.sin(t * 6) * 10
      } else if (st === 'failed') {
        leftArmRot = -8
        rightArmRot = 8
      }
      if (leftArmRef.current) {
        leftArmRef.current.setAttribute('transform', `rotate(${leftArmRot.toFixed(2)}, 86, 136)`)
      }
      if (rightArmRef.current) {
        rightArmRef.current.setAttribute('transform', `rotate(${rightArmRot.toFixed(2)}, 134, 136)`)
      }

      // Chibi floating legs (pivoted at hips: left=(99,174), right=(121,174))
      const legSpeed = st === 'run' ? 6.5 : st === 'jump' || isPet ? 7.5 : 2.6
      const legAmp = st === 'run' ? 16 : st === 'jump' || isPet ? 14 : 9
      const leftLegRot = 6 + Math.sin(t * legSpeed) * legAmp
      const rightLegRot = -6 + Math.sin(t * legSpeed + 1.4) * legAmp
      if (leftLegRef.current) {
        leftLegRef.current.setAttribute('transform', `rotate(${leftLegRot.toFixed(2)}, 99, 174)`)
      }
      if (rightLegRef.current) {
        rightLegRef.current.setAttribute('transform', `rotate(${rightLegRot.toFixed(2)}, 121, 174)`)
      }

      // Pupils track cursor smoothly
      if (pupilsRef.current) {
        const px = gazeRef.current.x * 3.4
        const py = gazeRef.current.y * 2.4
        pupilsRef.current.setAttribute('transform', `translate(${px.toFixed(2)}, ${py.toFixed(2)})`)
      }

      // Mouth lip-sync when speaking
      if (mouthOpenRef.current) {
        if (isSpeak) {
          const rawLevel = voiceLevelRef.current
          const level = rawLevel != null
            ? rawLevel
            : 0.25 + 0.55 * Math.abs(Math.sin(t * 11.5) * Math.cos(t * 4.7))
          const ry = 1.8 + Math.min(1, Math.max(0, level)) * 5.6
          const rx = 4.2 + Math.min(1, Math.max(0, level)) * 2.0
          mouthOpenRef.current.setAttribute('rx', rx.toFixed(2))
          mouthOpenRef.current.setAttribute('ry', ry.toFixed(2))
        } else {
          mouthOpenRef.current.setAttribute('ry', '0')
        }
      }

      // Floating sparkles gentle drift
      if (sparklesRef.current) {
        const spY = Math.sin(t * 3.2) * 3.5
        sparklesRef.current.setAttribute('transform', `translate(0, ${spY.toFixed(2)})`)
      }
    }

    rafId = window.requestAnimationFrame(tick)
    return () => window.cancelAnimationFrame(rafId)
  }, [])

  useEffect(() => () => {
    if (petTimerRef.current != null) window.clearTimeout(petTimerRef.current)
  }, [])

  useEffect(() => {
    setCoords(x != null && y != null ? { x, y } : null)
  }, [x, y])

  useEffect(() => {
    const onResize = () => {
      setCoords(prev => {
        if (!prev) return prev
        const el = wrapRef.current
        const w = el?.offsetWidth ?? width
        const h = el?.offsetHeight ?? height
        const nx = Math.min(Math.max(0, prev.x), Math.max(0, window.innerWidth - w))
        const ny = Math.min(Math.max(0, prev.y), Math.max(0, window.innerHeight - h))
        return nx === prev.x && ny === prev.y ? prev : { x: nx, y: ny }
      })
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [width, height])

  const triggerPetTap = () => {
    if (petTimerRef.current != null) window.clearTimeout(petTimerRef.current)
    setPetted(true)
    petTimerRef.current = window.setTimeout(() => {
      petTimerRef.current = null
      setPetted(false)
    }, 2200)
  }

  const onPointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return
    const el = wrapRef.current
    if (!el) return
    const rect = el.getBoundingClientRect()
    dragRef.current = {
      pointerId: event.pointerId,
      offsetX: event.clientX - rect.left,
      offsetY: event.clientY - rect.top,
      startX: event.clientX,
      startY: event.clientY,
      moved: false,
    }
    setDragging(true)
    try { el.setPointerCapture(event.pointerId) } catch { /* ignore */ }
  }

  const onPointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current
    const el = wrapRef.current
    if (!drag || !el || drag.pointerId !== event.pointerId) return
    if (!drag.moved) {
      const dx = event.clientX - drag.startX
      const dy = event.clientY - drag.startY
      if (dx * dx + dy * dy < 25) return
      drag.moved = true
    }
    const w = el.offsetWidth || width
    const h = el.offsetHeight || height
    const nx = Math.min(Math.max(0, event.clientX - drag.offsetX), Math.max(0, window.innerWidth - w))
    const ny = Math.min(Math.max(0, event.clientY - drag.offsetY), Math.max(0, window.innerHeight - h))
    setCoords({ x: Math.round(nx), y: Math.round(ny) })
  }

  const onPointerUp = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current
    const el = wrapRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    const wasMoved = drag.moved
    dragRef.current = null
    setDragging(false)
    if (el) {
      try { el.releasePointerCapture(event.pointerId) } catch { /* ignore */ }
      if (wasMoved) {
        const rect = el.getBoundingClientRect()
        setPetSettings({ x: Math.round(rect.left), y: Math.round(rect.top) })
      } else {
        triggerPetTap()
      }
    }
  }

  const onDoubleClick = () => {
    setCoords(null)
    setPetSettings({ x: null, y: null })
  }

  const style = coords
    ? { left: `${coords.x}px`, top: `${coords.y}px`, right: 'auto', bottom: 'auto' }
    : undefined

  const happyEyes = petted || state === 'wave' || state === 'jump'
  const sadEyes = !petted && state === 'failed'
  const showSparkles = petted || state === 'jump' || state === 'run' || state === 'wave' || state === 'review'

  return (
    <div
      ref={wrapRef}
      className={`vrm-pet-overlay fairy-pet-overlay pos-${position}${coords ? ' is-free' : ''}${dragging ? ' is-dragging' : ''}`}
      style={style}
      title="Click to pet · Drag to move · Double-click to reset corner"
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDoubleClick={onDoubleClick}
    >
      <svg
        className="fairy-pet-svg"
        width={width}
        height={height}
        viewBox="0 0 220 260"
        role="img"
        aria-label="Starlight Fairy companion"
      >
        <defs>
          <linearGradient id="fairyCapeGrad" x1="0" y1="0" x2="0.4" y2="1">
            <stop offset="0%" stopColor="#263578" />
            <stop offset="55%" stopColor="#1b2252" />
            <stop offset="100%" stopColor="#13163b" />
          </linearGradient>
          <linearGradient id="fairyHairGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#ffffff" />
            <stop offset="65%" stopColor="#eef6ff" />
            <stop offset="100%" stopColor="#cfe3ff" />
          </linearGradient>
          <linearGradient id="fairyTunicGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#ffffff" />
            <stop offset="100%" stopColor="#e2edff" />
          </linearGradient>
          <linearGradient id="fairyGoldGrad" x1="0" y1="0" x2="1" y2="1">
            <stop offset="0%" stopColor="#fde68a" />
            <stop offset="50%" stopColor="#f59e0b" />
            <stop offset="100%" stopColor="#fbbf24" />
          </linearGradient>
          <linearGradient id="fairyIrisGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#1e3a8a" />
            <stop offset="55%" stopColor="#3b82f6" />
            <stop offset="100%" stopColor="#7dd3fc" />
          </linearGradient>
          <radialGradient id="fairyAuraGrad" cx="50%" cy="50%" r="50%">
            <stop offset="0%" stopColor="#93c5fd" stopOpacity="0.34" />
            <stop offset="100%" stopColor="#93c5fd" stopOpacity="0" />
          </radialGradient>
        </defs>

        {/* Soft ambient floating shadow & starlight aura */}
        <ellipse cx="110" cy="142" rx="74" ry="80" fill="url(#fairyAuraGrad)" />
        <ellipse cx="110" cy="242" rx="34" ry="7" fill="rgba(15, 23, 42, 0.24)" />

        <g ref={bodyGroupRef}>
          {/* Starry Flowing Cape (behind body) */}
          <g ref={capeGroupRef}>
            <path
              d="M84 128 C58 148, 46 184, 52 214 C72 206, 92 214, 110 218 C128 214, 148 206, 168 214 C174 184, 162 148, 136 128 Z"
              fill="url(#fairyCapeGrad)"
              stroke="#fbbf24"
              strokeWidth="2.2"
              strokeLinejoin="round"
            />
            {/* Tiny stars on cape */}
            <circle cx="72" cy="176" r="1.8" fill="#fde68a" opacity="0.9" />
            <circle cx="148" cy="172" r="2" fill="#93c5fd" opacity="0.9" />
            <circle cx="84" cy="196" r="1.4" fill="#e0f2fe" opacity="0.8" />
            <circle cx="136" cy="194" r="1.6" fill="#fde68a" opacity="0.85" />
            <path d="M64 192 l2.5 5 5 2.5-5 2.5-2.5 5-2.5-5-5-2.5 5-2.5z" fill="#fde68a" opacity="0.85" />
            <path d="M153 186 l2 4 4 2-4 2-2 4-2-4-4-2 4-2z" fill="#bae6fd" opacity="0.9" />
          </g>

          {/* Back Hair */}
          <path
            d="M66 94 C58 122, 62 144, 76 146 L144 146 C158 144, 162 122, 154 94 Z"
            fill="#dbeafe"
            stroke="#94a3b8"
            strokeWidth="1.6"
          />

          {/* Floating Chibi Legs */}
          <g ref={leftLegRef}>
            <path d="M95 174 L92 204 C91 210, 96 213, 101 212 L105 204 L104 174 Z" fill="#f8fafc" stroke="#94a3b8" strokeWidth="1.6" />
            {/* Left fairy boot */}
            <path d="M90 198 L105 198 L104 211 C103 216, 94 217, 90 212 Z" fill="#1e295a" stroke="#fbbf24" strokeWidth="1.6" strokeLinejoin="round" />
            <path d="M91 200 L105 200" stroke="#fbbf24" strokeWidth="2.2" />
          </g>
          <g ref={rightLegRef}>
            <path d="M116 174 L115 204 L119 212 C124 213, 129 210, 128 204 L125 174 Z" fill="#f8fafc" stroke="#94a3b8" strokeWidth="1.6" />
            {/* Right fairy boot */}
            <path d="M115 198 L130 198 L130 212 C126 217, 117 216, 116 211 Z" fill="#1e295a" stroke="#fbbf24" strokeWidth="1.6" strokeLinejoin="round" />
            <path d="M115 200 L129 200" stroke="#fbbf24" strokeWidth="2.2" />
          </g>

          {/* Left Arm */}
          <g ref={leftArmRef}>
            <path
              d="M86 135 C74 142, 66 154, 68 164 C70 169, 77 169, 80 163 C83 156, 87 148, 91 144 Z"
              fill="#fff1e6"
              stroke="#cbd5e1"
              strokeWidth="1.4"
            />
            {/* Puffy sleeve */}
            <ellipse cx="83" cy="141" rx="9" ry="8" fill="#ffffff" stroke="#93c5fd" strokeWidth="1.6" />
          </g>

          {/* Right Arm */}
          <g ref={rightArmRef}>
            <path
              d="M134 135 C146 142, 154 154, 152 164 C150 169, 143 169, 140 163 C137 156, 133 148, 129 144 Z"
              fill="#fff1e6"
              stroke="#cbd5e1"
              strokeWidth="1.4"
            />
            {/* Puffy sleeve */}
            <ellipse cx="137" cy="141" rx="9" ry="8" fill="#ffffff" stroke="#93c5fd" strokeWidth="1.6" />
          </g>

          {/* Chibi Torso / Fairy Tunic */}
          <path
            d="M88 130 C86 146, 84 166, 82 178 C96 184, 124 184, 138 178 C136 166, 134 146, 132 130 Z"
            fill="url(#fairyTunicGrad)"
            stroke="#94a3b8"
            strokeWidth="1.8"
            strokeLinejoin="round"
          />
          {/* Gold hem & blue fairy scarf/collar */}
          <path d="M84 174 C98 180, 122 180, 136 174" fill="none" stroke="#fbbf24" strokeWidth="2.6" strokeLinecap="round" />
          <path
            d="M86 128 Q110 144 134 128 L130 140 Q110 152 90 140 Z"
            fill="#38bdf8"
            stroke="#0284c7"
            strokeWidth="1.5"
            strokeLinejoin="round"
          />
          {/* Golden Star Emblem on Chest */}
          <path
            d="M110 142 L114 150 L122 153 L114 156 L110 164 L106 156 L98 153 L106 150 Z"
            fill="url(#fairyGoldGrad)"
            stroke="#b45309"
            strokeWidth="1"
          />

          {/* Head Group (tilts & nods!) */}
          <g ref={headGroupRef}>
            {/* Floating Golden Halo / Crown */}
            <g ref={haloGroupRef}>
              <ellipse
                cx="110"
                cy="33"
                rx="32"
                ry="8.5"
                fill="none"
                stroke="url(#fairyGoldGrad)"
                strokeWidth="3.6"
              />
              <ellipse
                cx="110"
                cy="33"
                rx="32"
                ry="8.5"
                fill="none"
                stroke="#fef3c7"
                strokeWidth="1.2"
                opacity="0.85"
              />
              {/* Crown mini star */}
              <path
                d="M110 17 L113 24 L120 27 L113 30 L110 37 L107 30 L100 27 L107 24 Z"
                fill="url(#fairyGoldGrad)"
                stroke="#b45309"
                strokeWidth="0.9"
              />
            </g>

            {/* Face Base */}
            <ellipse
              cx="110"
              cy="94"
              rx="41"
              ry="37"
              fill="#fff3e8"
              stroke="#cbd5e1"
              strokeWidth="1.8"
            />

            {/* Soft Rosy Blush */}
            <ellipse
              cx="84"
              cy="106"
              rx="7.5"
              ry="4.2"
              fill="#fb7185"
              opacity={petted || state === 'jump' || state === 'wave' ? 0.55 : 0.28}
            />
            <ellipse
              cx="136"
              cy="106"
              rx="7.5"
              ry="4.2"
              fill="#fb7185"
              opacity={petted || state === 'jump' || state === 'wave' ? 0.55 : 0.28}
            />

            {/* Eyes */}
            {happyEyes ? (
              <g stroke="#1e293b" strokeWidth="3" strokeLinecap="round" fill="none">
                <path d="M84 98 Q93 88 102 98" />
                <path d="M118 98 Q127 88 136 98" />
              </g>
            ) : sadEyes ? (
              <g stroke="#1e293b" strokeWidth="2.8" strokeLinecap="round" fill="none">
                <path d="M85 92 L99 98 L85 103" />
                <path d="M135 92 L121 98 L135 103" />
                {/* Cute sweatdrop */}
                <path d="M144 82 Q148 89 144 93 Q140 89 144 82 Z" fill="#7dd3fc" stroke="#0284c7" strokeWidth="1.2" />
              </g>
            ) : blinking ? (
              <g stroke="#1e293b" strokeWidth="2.8" strokeLinecap="round" fill="none">
                <path d="M84 98 Q93 102 102 98" />
                <path d="M118 98 Q127 102 136 98" />
              </g>
            ) : (
              <g>
                {/* Sclera */}
                <ellipse cx="93" cy="96" rx="10.5" ry="11.5" fill="#ffffff" stroke="#1e293b" strokeWidth="1.5" />
                <ellipse cx="127" cy="96" rx="10.5" ry="11.5" fill="#ffffff" stroke="#1e293b" strokeWidth="1.5" />
                {/* Moving Pupils + Irises */}
                <g ref={pupilsRef}>
                  <ellipse cx="93" cy="97" rx="7.2" ry="8.5" fill="url(#fairyIrisGrad)" />
                  <ellipse cx="127" cy="97" rx="7.2" ry="8.5" fill="url(#fairyIrisGrad)" />
                  <circle cx="93" cy="97.5" r="3.4" fill="#0f172a" />
                  <circle cx="127" cy="97.5" r="3.4" fill="#0f172a" />
                  {/* Anime specular catchlights */}
                  <circle cx="96" cy="93.5" r="2.6" fill="#ffffff" />
                  <circle cx="130" cy="93.5" r="2.6" fill="#ffffff" />
                  <circle cx="90.5" cy="100.5" r="1.4" fill="#e0f2fe" />
                  <circle cx="124.5" cy="100.5" r="1.4" fill="#e0f2fe" />
                </g>
                {/* Upper eyelashes */}
                <path d="M81 92 Q93 82 104 91" fill="none" stroke="#1e293b" strokeWidth="3.2" strokeLinecap="round" />
                <path d="M116 91 Q127 82 139 92" fill="none" stroke="#1e293b" strokeWidth="3.2" strokeLinecap="round" />
              </g>
            )}

            {/* Mouth (Lip-sync oval when speaking, expressive curve otherwise) */}
            <ellipse
              ref={mouthOpenRef}
              cx="110"
              cy="113"
              rx="4.5"
              ry="0"
              fill="#f43f5e"
              stroke="#881337"
              strokeWidth="1.4"
            />
            {!speaking && (
              sadEyes ? (
                <path d="M104 115 Q110 110 116 115" fill="none" stroke="#881337" strokeWidth="2.1" strokeLinecap="round" />
              ) : happyEyes ? (
                <path d="M102 110 Q110 120 118 110 Z" fill="#fb7185" stroke="#881337" strokeWidth="1.6" strokeLinejoin="round" />
              ) : state === 'review' ? (
                <circle cx="110" cy="113" r="2.2" fill="#881337" />
              ) : (
                <path d="M105 111 Q110 116 115 111" fill="none" stroke="#881337" strokeWidth="2.1" strokeLinecap="round" />
              )
            )}

            {/* Fluffy White Hair & Bangs */}
            <path
              d="M65 98 C62 64, 82 46, 110 46 C138 46, 158 64, 155 98 C153 84, 146 76, 138 72 C140 82, 136 88, 131 90 C131 79, 123 72, 115 70 C114 81, 108 87, 103 89 C104 78, 98 72, 91 71 C88 80, 82 86, 76 88 C74 82, 70 84, 65 98 Z"
              fill="url(#fairyHairGrad)"
              stroke="#94a3b8"
              strokeWidth="1.8"
              strokeLinejoin="round"
            />
            {/* Side hair locks */}
            <path d="M67 86 C61 102, 64 118, 72 126 C73 114, 72 102, 75 92 Z" fill="url(#fairyHairGrad)" stroke="#94a3b8" strokeWidth="1.5" />
            <path d="M153 86 C159 102, 156 118, 148 126 C147 114, 148 102, 145 92 Z" fill="url(#fairyHairGrad)" stroke="#94a3b8" strokeWidth="1.5" />
            {/* Cute ahoge */}
            <path d="M110 47 Q118 35 126 44 Q117 44 113 49" fill="#ffffff" stroke="#94a3b8" strokeWidth="1.5" strokeLinejoin="round" />
            {/* Side Star Hairclip */}
            <path
              d="M142 66 L145 72 L151 74 L145 76 L142 82 L139 76 L133 74 L139 72 Z"
              fill="#38bdf8"
              stroke="#fbbf24"
              strokeWidth="1.3"
            />
          </g>
        </g>

        {/* Emote Sparkles / Hearts */}
        {showSparkles && (
          <g ref={sparklesRef}>
            {petted ? (
              <path
                d="M170 68 C170 63, 177 61, 179 66 C181 61, 188 63, 188 68 C188 74, 179 80, 179 80 C179 80, 170 74, 170 68 Z"
                fill="#fb7185"
                stroke="#fff1f2"
                strokeWidth="1.4"
              />
            ) : (
              <>
                <path d="M174 62 L177 69 L184 72 L177 75 L174 82 L171 75 L164 72 L171 69 Z" fill="#fde68a" />
                <path d="M44 78 L46 83 L51 85 L46 87 L44 92 L42 87 L37 85 L42 83 Z" fill="#7dd3fc" />
              </>
            )}
          </g>
        )}
      </svg>

      {(speaking || petted || state !== 'idle') && (
        <span className={`vrm-pet-badge state-${speaking || petted ? 'wave' : state}`}>
          {speaking ? 'Speaking' : petted ? 'Hehe ♡' : STATE_LABELS[state]}
        </span>
      )}
    </div>
  )
}
