import { useEffect, useRef } from 'react'

interface Star {
  x: number
  y: number
  r: number
  phase: number
  speed: number
  sparkle: boolean
}

interface ShootingStar {
  x: number
  y: number
  vx: number
  vy: number
  life: number
  maxLife: number
}

interface CityLight {
  angle: number
  offset: number
  size: number
  alpha: number
}

/** Animated deep-space nebula, Earth horizon, aurora, and twinkling starfield. */
export function GalaxyBackdrop() {
  const canvasRef = useRef<HTMLCanvasElement>(null)

  useEffect(() => {
    const canvas = canvasRef.current
    if (!canvas) return
    const ctx = canvas.getContext('2d')
    if (!ctx) return

    let width = 0
    let height = 0
    let raf = 0
    let stars: Star[] = []
    let cityLights: CityLight[] = []
    const meteors: ShootingStar[] = []

    const seed = () => {
      const count = Math.min(180, Math.max(70, Math.floor((width * height) / 11000)))
      stars = Array.from({ length: count }, (_, i) => ({
        x: Math.random() * width,
        y: Math.random() * height * 0.82,
        r: Math.random() * 1.35 + 0.4,
        phase: Math.random() * Math.PI * 2,
        speed: 0.6 + Math.random() * 1.4,
        sparkle: i % 19 === 0
      }))
      cityLights = Array.from({ length: 65 }, () => ({
        angle: -Math.PI * 0.82 + Math.random() * Math.PI * 0.64,
        offset: Math.random() * 0.08 + 0.015,
        size: Math.random() * 1.5 + 0.6,
        alpha: Math.random() * 0.45 + 0.2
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
      meteors.push({
        x: event.clientX,
        y: event.clientY,
        vx: 7 + Math.random() * 4,
        vy: 3.5 + Math.random() * 2.5,
        life: 0,
        maxLife: 28
      })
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

      // Deep space background
      const bg = ctx.createLinearGradient(0, 0, 0, height)
      bg.addColorStop(0, '#040611')
      bg.addColorStop(0.55, '#0b1026')
      bg.addColorStop(1, '#071224')
      ctx.fillStyle = bg
      ctx.fillRect(0, 0, width, height)

      // Soft nebula clouds
      const neb1 = ctx.createRadialGradient(width * 0.22, height * 0.28, 10, width * 0.22, height * 0.28, width * 0.48)
      neb1.addColorStop(0, 'rgba(109, 40, 217, 0.24)')
      neb1.addColorStop(0.5, 'rgba(56, 189, 248, 0.08)')
      neb1.addColorStop(1, 'rgba(0, 0, 0, 0)')
      ctx.fillStyle = neb1
      ctx.fillRect(0, 0, width, height)

      const neb2 = ctx.createRadialGradient(width * 0.78, height * 0.22, 10, width * 0.78, height * 0.22, width * 0.42)
      neb2.addColorStop(0, 'rgba(192, 132, 252, 0.18)')
      neb2.addColorStop(0.55, 'rgba(14, 165, 233, 0.07)')
      neb2.addColorStop(1, 'rgba(0, 0, 0, 0)')
      ctx.fillStyle = neb2
      ctx.fillRect(0, 0, width, height)

      // Twinkling stars
      for (const star of stars) {
        const alpha = 0.35 + 0.65 * (0.5 + 0.5 * Math.sin(t * star.speed + star.phase))
        ctx.fillStyle = `rgba(241, 245, 255, ${alpha.toFixed(3)})`
        ctx.beginPath()
        ctx.arc(star.x, star.y, star.r, 0, Math.PI * 2)
        ctx.fill()
        if (star.sparkle && alpha > 0.78) {
          const arm = star.r * 4.2
          ctx.strokeStyle = `rgba(224, 242, 254, ${(alpha * 0.55).toFixed(3)})`
          ctx.lineWidth = 0.8
          ctx.beginPath()
          ctx.moveTo(star.x - arm, star.y)
          ctx.lineTo(star.x + arm, star.y)
          ctx.moveTo(star.x, star.y - arm)
          ctx.lineTo(star.x, star.y + arm)
          ctx.stroke()
        }
      }

      // Shooting stars
      for (let i = meteors.length - 1; i >= 0; i--) {
        const m = meteors[i]
        m.x += m.vx
        m.y += m.vy
        m.life += 1
        const p = 1 - m.life / m.maxLife
        if (p <= 0) {
          meteors.splice(i, 1)
          continue
        }
        ctx.strokeStyle = `rgba(186, 230, 253, ${(p * 0.85).toFixed(3)})`
        ctx.lineWidth = 1.6
        ctx.beginPath()
        ctx.moveTo(m.x, m.y)
        ctx.lineTo(m.x - m.vx * 3.5, m.y - m.vy * 3.5)
        ctx.stroke()
      }

      // Aurora ribbons above Earth horizon
      const earthR = Math.max(width, height) * 1.15
      const earthCx = width * 0.5
      const earthCy = height + earthR * 0.78

      ctx.save()
      ctx.globalCompositeOperation = 'screen'
      for (let band = 0; band < 2; band++) {
        const grad = ctx.createLinearGradient(width * 0.15, height * 0.45, width * 0.85, height * 0.72)
        grad.addColorStop(0, 'rgba(16, 185, 129, 0)')
        grad.addColorStop(0.35, band === 0 ? 'rgba(52, 211, 153, 0.16)' : 'rgba(56, 189, 248, 0.14)')
        grad.addColorStop(0.65, 'rgba(34, 211, 238, 0.14)')
        grad.addColorStop(1, 'rgba(16, 185, 129, 0)')
        ctx.fillStyle = grad
        ctx.beginPath()
        const baseY = height * (0.62 + band * 0.04)
        ctx.moveTo(0, height)
        for (let x = 0; x <= width; x += 36) {
          const wave = Math.sin(x * 0.0045 + t * (0.55 + band * 0.2) + band) * 24
          ctx.lineTo(x, baseY + wave)
        }
        ctx.lineTo(width, height)
        ctx.closePath()
        ctx.fill()
      }
      ctx.restore()

      // Earth globe
      const earthGrad = ctx.createRadialGradient(earthCx, earthCy - earthR * 0.75, earthR * 0.1, earthCx, earthCy, earthR)
      earthGrad.addColorStop(0, '#0f2847')
      earthGrad.addColorStop(0.75, '#071326')
      earthGrad.addColorStop(1, '#030814')
      ctx.fillStyle = earthGrad
      ctx.beginPath()
      ctx.arc(earthCx, earthCy, earthR, 0, Math.PI * 2)
      ctx.fill()

      // Subtle city lights on the dark globe
      for (const light of cityLights) {
        const r = earthR * (1 - light.offset)
        const lx = earthCx + Math.cos(light.angle) * r
        const ly = earthCy + Math.sin(light.angle) * r
        if (ly < height && ly > height * 0.65) {
          ctx.fillStyle = `rgba(253, 224, 138, ${light.alpha})`
          ctx.beginPath()
          ctx.arc(lx, ly, light.size, 0, Math.PI * 2)
          ctx.fill()
        }
      }

      // Atmospheric cyan rim glow
      ctx.strokeStyle = 'rgba(125, 211, 252, 0.55)'
      ctx.lineWidth = 3
      ctx.beginPath()
      ctx.arc(earthCx, earthCy, earthR, Math.PI * 1.15, Math.PI * 1.85)
      ctx.stroke()

      // Sunrise lens flare on right horizon
      const flareAngle = -Math.PI * 0.36
      const flareX = earthCx + Math.cos(flareAngle) * earthR
      const flareY = earthCy + Math.sin(flareAngle) * earthR
      if (flareY > 0 && flareY < height) {
        const flare = ctx.createRadialGradient(flareX, flareY, 1, flareX, flareY, 130)
        flare.addColorStop(0, 'rgba(255, 255, 255, 0.92)')
        flare.addColorStop(0.18, 'rgba(186, 230, 253, 0.55)')
        flare.addColorStop(0.5, 'rgba(56, 189, 248, 0.14)')
        flare.addColorStop(1, 'rgba(56, 189, 248, 0)')
        ctx.fillStyle = flare
        ctx.beginPath()
        ctx.arc(flareX, flareY, 130, 0, Math.PI * 2)
        ctx.fill()
      }

      raf = window.requestAnimationFrame(draw)
    }

    const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)')
    const drawFrame = (now: number) => {
      draw(now)
    }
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
      drawFrame(performance.now())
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
