import { useEffect, useRef } from 'react'

interface Plankton {
  x: number
  y: number
  r: number
  vy: number
  vx: number
  phase: number
  bubble: boolean
}

interface Ripple {
  x: number
  y: number
  r: number
  alpha: number
}

/** Animated midnight ocean waves, underwater caustic rays, and bioluminescent particles. */
export function SeaBackdrop() {
  const canvasRef = useRef<HTMLCanvasElement>(null)

  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas) return
    const ctx = canvas.getContext('2d')
    if (!ctx) return

    let width = 0
    let height = 0
    let raf = 0
    let particles: Plankton[] = []
    const ripples: Ripple[] = []

    const seed = () => {
      const count = Math.min(90, Math.max(36, Math.floor((width * height) / 18000)))
      particles = Array.from({ length: count }, (_, i) => ({
        x: Math.random() * width,
        y: Math.random() * height,
        r: i % 4 === 0 ? 2.2 + Math.random() * 2.2 : 1.0 + Math.random() * 1.4,
        vy: -(0.18 + Math.random() * 0.35),
        vx: (Math.random() - 0.5) * 0.25,
        phase: Math.random() * Math.PI * 2,
        bubble: i % 4 === 0
      }))
    }

    const resize = () => {
      const dpr = Math.min(window.devicePixelRatio || 1, 1.5)
      width = window.innerWidth
      height = window.innerHeight
      canvas.width = Math.floor(width * dpr)
      canvas.height = Math.floor(height * dpr)
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      seed()
    }

    const onPointerDown = (event: PointerEvent) => {
      if (document.hidden) return
      ripples.push({ x: event.clientX, y: event.clientY, r: 6, alpha: 0.55 })
    }

    let lastFrame = 0
    const draw = (now: number) => {
      if (document.hidden) {
        raf = 0
        return
      }
      if (now - lastFrame < 33) {
        raf = window.requestAnimationFrame(draw)
        return
      }
      lastFrame = now
      const t = now * 0.001

      // Deep midnight ocean gradient
      const bg = ctx.createLinearGradient(0, 0, 0, height)
      bg.addColorStop(0, '#030b16')
      bg.addColorStop(0.45, '#061b30')
      bg.addColorStop(1, '#082940')
      ctx.fillStyle = bg
      ctx.fillRect(0, 0, width, height)

      // Subtle underwater caustic light rays from above
      ctx.save()
      ctx.globalCompositeOperation = 'screen'
      for (let i = 0; i < 4; i++) {
        const sway = Math.sin(t * 0.35 + i * 1.4) * 55
        const topX = width * (0.18 + i * 0.22) + sway
        const rayGrad = ctx.createLinearGradient(topX, 0, topX + 90, height * 0.85)
        rayGrad.addColorStop(0, 'rgba(56, 189, 248, 0.10)')
        rayGrad.addColorStop(0.5, 'rgba(34, 211, 238, 0.04)')
        rayGrad.addColorStop(1, 'rgba(34, 211, 238, 0)')
        ctx.fillStyle = rayGrad
        ctx.beginPath()
        ctx.moveTo(topX - 35, 0)
        ctx.lineTo(topX + 45, 0)
        ctx.lineTo(topX + 190, height)
        ctx.lineTo(topX - 40, height)
        ctx.closePath()
        ctx.fill()
      }
      ctx.restore()

      // Layered slow ocean waves
      const waveSpecs = [
        { y: 0.66, amp: 14, freq: 0.0045, speed: 0.55, fill: 'rgba(14, 116, 144, 0.16)', stroke: 'rgba(103, 232, 249, 0.18)' },
        { y: 0.74, amp: 18, freq: 0.0038, speed: -0.42, fill: 'rgba(8, 145, 178, 0.14)', stroke: 'rgba(56, 189, 248, 0.15)' },
        { y: 0.83, amp: 12, freq: 0.0052, speed: 0.68, fill: 'rgba(6, 78, 112, 0.22)', stroke: 'rgba(34, 211, 238, 0.12)' }
      ]
      for (const w of waveSpecs) {
        ctx.beginPath()
        ctx.moveTo(0, height)
        for (let x = 0; x <= width; x += 28) {
          const y = height * w.y + Math.sin(x * w.freq + t * w.speed) * w.amp
          ctx.lineTo(x, y)
        }
        ctx.lineTo(width, height)
        ctx.closePath()
        ctx.fillStyle = w.fill
        ctx.fill()
        ctx.strokeStyle = w.stroke
        ctx.lineWidth = 1.2
        ctx.stroke()
      }

      // Bioluminescent plankton & rising bubbles
      for (const p of particles) {
        p.y += p.vy
        p.x += p.vx + Math.sin(t + p.phase) * 0.12
        if (p.y < -10) {
          p.y = height + 10
          p.x = Math.random() * width
        }
        if (p.x < -10) p.x = width + 10
        if (p.x > width + 10) p.x = -10

        const glow = 0.35 + 0.45 * (0.5 + 0.5 * Math.sin(t * 1.4 + p.phase))
        if (p.bubble) {
          ctx.strokeStyle = `rgba(165, 243, 252, ${(glow * 0.55).toFixed(3)})`
          ctx.lineWidth = 1
          ctx.beginPath()
          ctx.arc(p.x, p.y, p.r, 0, Math.PI * 2)
          ctx.stroke()
        } else {
          ctx.fillStyle = `rgba(34, 211, 238, ${glow.toFixed(3)})`
          ctx.beginPath()
          ctx.arc(p.x, p.y, p.r, 0, Math.PI * 2)
          ctx.fill()
        }
      }

      // Interactive bioluminescent ripples
      for (let i = ripples.length - 1; i >= 0; i--) {
        const rip = ripples[i]
        rip.r += 2.2
        rip.alpha *= 0.95
        if (rip.alpha < 0.02) {
          ripples.splice(i, 1)
          continue
        }
        ctx.strokeStyle = `rgba(103, 232, 249, ${rip.alpha.toFixed(3)})`
        ctx.lineWidth = 1.5
        ctx.beginPath()
        ctx.arc(rip.x, rip.y, rip.r, 0, Math.PI * 2)
        ctx.stroke()
      }

      raf = window.requestAnimationFrame(draw)
    }

    const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)')
    const onVisibility = () => {
      if (!document.hidden && !raf && !reducedMotion.matches) {
        raf = window.requestAnimationFrame(draw)
      }
    }

    resize()
    window.addEventListener('resize', resize)
    window.addEventListener('pointerdown', onPointerDown, { passive: true })
    document.addEventListener('visibilitychange', onVisibility)
    if (reducedMotion.matches) {
      draw(performance.now())
      if (raf) { window.cancelAnimationFrame(raf); raf = 0 }
    } else {
      raf = window.requestAnimationFrame(draw)
    }

    return () => {
      if (raf) window.cancelAnimationFrame(raf)
      window.removeEventListener('resize', resize)
      window.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('visibilitychange', onVisibility)
    }
  }, [])

  return <canvas ref={canvasRef} className="sky-canvas" />
}
