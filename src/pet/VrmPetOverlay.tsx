import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react'
import * as THREE from 'three'
import { GLTFLoader } from 'three/examples/jsm/loaders/GLTFLoader.js'
import { VRMLoaderPlugin, VRMUtils, type VRM } from '@pixiv/three-vrm'
import { loadPetAnimBuffer, loadVrmBuffer, setPetSettings, type PetPosition, type PetState } from './petStore'
import { retargetMixamoBuffer } from './mixamoRetarget'

const STATE_LABELS: Record<PetState, string> = {
  idle: 'Idle',
  review: 'Thinking',
  run: 'Working',
  wave: 'Done!',
  jump: 'Plan complete!',
  failed: 'Oops…',
}

export default function VrmPetOverlay({
  state,
  fileName,
  scale,
  position,
  x,
  y,
  animKey,
}: {
  state: PetState
  fileName: string
  scale: number
  position: PetPosition
  x: number | null
  y: number | null
  animKey?: string
}) {
  const wrapRef = useRef<HTMLDivElement | null>(null)
  const hostRef = useRef<HTMLDivElement | null>(null)
  const rendererRef = useRef<THREE.WebGLRenderer | null>(null)
  const cameraRef = useRef<THREE.PerspectiveCamera | null>(null)
  const scaleRef = useRef<number>(scale)
  const stateRef = useRef<PetState>(state)
  const stateTimeRef = useRef<number>(0)
  const dragRef = useRef<{ pointerId: number; offsetX: number; offsetY: number } | null>(null)
  const [coords, setCoords] = useState<{ x: number; y: number } | null>(() =>
    x != null && y != null ? { x, y } : null
  )
  const [dragging, setDragging] = useState(false)
  const [error, setError] = useState('')
  const [loading, setLoading] = useState(true)

  useEffect(() => {
    scaleRef.current = scale
    const width = Math.round(210 * scale)
    const height = Math.round(270 * scale)
    if (rendererRef.current) {
      rendererRef.current.setSize(width, height)
    }
    if (cameraRef.current) {
      cameraRef.current.aspect = width / height
      cameraRef.current.updateProjectionMatrix()
    }
  }, [scale])

  useEffect(() => {
    setCoords(x != null && y != null ? { x, y } : null)
  }, [x, y])

  useEffect(() => {
    const onResize = () => {
      setCoords(prev => {
        if (!prev) return prev
        const el = wrapRef.current
        const w = el?.offsetWidth ?? Math.round(210 * scale)
        const h = el?.offsetHeight ?? Math.round(270 * scale)
        const nx = Math.min(Math.max(0, prev.x), Math.max(0, window.innerWidth - w))
        const ny = Math.min(Math.max(0, prev.y), Math.max(0, window.innerHeight - h))
        return nx === prev.x && ny === prev.y ? prev : { x: nx, y: ny }
      })
    }
    window.addEventListener('resize', onResize)
    return () => window.removeEventListener('resize', onResize)
  }, [scale])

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
    const w = el.offsetWidth || Math.round(210 * scale)
    const h = el.offsetHeight || Math.round(270 * scale)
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

  useEffect(() => {
    if (stateRef.current !== state) {
      stateRef.current = state
      stateTimeRef.current = 0
    }
  }, [state])

  useEffect(() => {
    const container = hostRef.current
    if (!container) return

    let disposed = false
    let rafId = 0
    let vrm: VRM | null = null
    let mixer: THREE.AnimationMixer | null = null
    const actions = new Map<PetState, THREE.AnimationAction>()
    let activeAction: THREE.AnimationAction | null = null
    let activeActionState: PetState | null = null
    let objectUrl: string | null = null

    const width = Math.round(210 * scaleRef.current)
    const height = Math.round(270 * scaleRef.current)

    const renderer = new THREE.WebGLRenderer({ alpha: true, antialias: true, powerPreference: 'low-power' })
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.5))
    renderer.setSize(width, height)
    renderer.outputColorSpace = THREE.SRGBColorSpace
    renderer.setClearColor(0x000000, 0)
    rendererRef.current = renderer
    container.innerHTML = ''
    container.appendChild(renderer.domElement)

    const scene = new THREE.Scene()
    const camera = new THREE.PerspectiveCamera(28, width / height, 0.1, 20)
    camera.position.set(0, 0.84, 3.75)
    camera.lookAt(0, 0.8, 0)
    cameraRef.current = camera

    const keyLight = new THREE.DirectionalLight(0xffffff, 1.35)
    keyLight.position.set(1.2, 2.2, 2.0)
    scene.add(keyLight)

    const fillLight = new THREE.DirectionalLight(0xc8dcff, 0.55)
    fillLight.position.set(-1.5, 1.2, 1.2)
    scene.add(fillLight)

    const ambient = new THREE.AmbientLight(0xffffff, 0.65)
    scene.add(ambient)

    const clock = new THREE.Clock()
    let blinkTimer = 2.8
    let blinkProgress = 0
    let baseY = 0

    const setExpr = (target: VRM, name: string, value: number) => {
      try {
        target.expressionManager?.setValue(name, value)
      } catch {
        // expression not present on this VRM
      }
    }

    const loadedOrPendingClips = new Set<PetState>()
    const ensureClip = async (stName: PetState) => {
      if (loadedOrPendingClips.has(stName) || disposed || !mixer || !vrm) return
      loadedOrPendingClips.add(stName)
      try {
        let buf = await loadPetAnimBuffer(stName)
        if (!buf) {
          const res = await fetch(`./pet/${stName}.fbx`)
          if (res.ok) buf = await res.arrayBuffer()
        }
        if (!buf || disposed || !mixer || !vrm) return
        const clip = retargetMixamoBuffer(buf, vrm, stName)
        if (!clip || disposed) return
        const act = mixer.clipAction(clip)
        act.setLoop(THREE.LoopRepeat, Infinity)
        actions.set(stName, act)
        if (stateRef.current === stName && activeActionState !== stName) {
          if (activeAction) activeAction.fadeOut(0.22)
          act.reset().fadeIn(0.22).play()
          activeAction = act
          activeActionState = stName
        }
      } catch {
        // ignore individual animation load failure; procedural fallback remains
      }
    }

    let lastFrameAt = 0
    const animate = (now = performance.now()) => {
      if (disposed) return
      if (document.hidden || document.documentElement.classList.contains('app-hidden')) {
        rafId = 0
        return
      }
      rafId = window.requestAnimationFrame(animate)
      // Cap to ~30fps to keep GPU & RAM light for a desktop companion
      if (now - lastFrameAt < 32) return
      lastFrameAt = now
      const delta = Math.min(clock.getDelta(), 0.066)
      const elapsed = clock.elapsedTime
      stateTimeRef.current += delta

      if (vrm) {
        const cur = stateRef.current
        const st = stateTimeRef.current

        // Switch Mixamo AnimationAction cleanly with crossfade when state changes
        if (!actions.has(cur)) void ensureClip(cur)
        const targetAction = actions.get(cur) ?? actions.get('idle') ?? null
        if (targetAction && activeAction !== targetAction) {
          if (activeAction) activeAction.fadeOut(0.22)
          targetAction.reset().setEffectiveTimeScale(1).setEffectiveWeight(1).fadeIn(0.22).play()
          activeAction = targetAction
          activeActionState = cur
        } else if (!targetAction && activeAction) {
          activeAction.fadeOut(0.2)
          activeAction = null
          activeActionState = null
        }

        if (mixer && activeAction) {
          mixer.update(delta)
          vrm.scene.position.y = baseY
        } else {
          const h = vrm.humanoid
          const head = h?.getNormalizedBoneNode('head')
          const neck = h?.getNormalizedBoneNode('neck')
          const spine = h?.getNormalizedBoneNode('spine')
          const chest = h?.getNormalizedBoneNode('chest')
          const lArm = h?.getNormalizedBoneNode('leftUpperArm')
          const rArm = h?.getNormalizedBoneNode('rightUpperArm')
          const lFore = h?.getNormalizedBoneNode('leftLowerArm')
          const rFore = h?.getNormalizedBoneNode('rightLowerArm')

          const breath = Math.sin(elapsed * 2.1)
          if (chest) chest.rotation.x = breath * 0.025
          if (spine) spine.rotation.z = Math.sin(elapsed * 0.9) * 0.015
          if (lArm) { lArm.rotation.z = 1.26 + breath * 0.025; lArm.rotation.x = 0.05 }
          if (rArm) { rArm.rotation.z = -1.26 - breath * 0.025; rArm.rotation.x = 0.05 }
          if (lFore) lFore.rotation.z = 0.12
          if (rFore) rFore.rotation.z = -0.12
          vrm.scene.position.y = baseY

          if (cur === 'idle' && head) {
            head.rotation.y = Math.sin(elapsed * 0.65) * 0.1
            head.rotation.z = Math.sin(elapsed * 0.45) * 0.04
            head.rotation.x = Math.sin(elapsed * 0.8) * 0.03
          } else if (cur === 'review') {
            if (head) { head.rotation.z = 0.16 + Math.sin(elapsed * 1.4) * 0.04; head.rotation.x = -0.08; head.rotation.y = 0.12 }
            if (neck) neck.rotation.z = 0.05
          } else if (cur === 'run') {
            vrm.scene.position.y = baseY + Math.abs(Math.sin(elapsed * 7.5)) * 0.045
            if (lArm) lArm.rotation.x = Math.sin(elapsed * 7.5) * 0.35
            if (rArm) rArm.rotation.x = -Math.sin(elapsed * 7.5) * 0.35
          } else if (cur === 'wave') {
            if (rArm) { rArm.rotation.z = -0.35; rArm.rotation.x = -0.25 }
            if (rFore) rFore.rotation.z = -0.9 + Math.sin(st * 9) * 0.45
          } else if (cur === 'jump') {
            const hop = Math.abs(Math.sin(st * 6.5))
            vrm.scene.position.y = baseY + hop * 0.12
            if (lArm) lArm.rotation.z = 0.55 - hop * 0.3
            if (rArm) rArm.rotation.z = -0.55 + hop * 0.3
          } else if (cur === 'failed' && head) {
            head.rotation.y = Math.sin(st * 8) * 0.22 * Math.exp(-st * 0.6)
            head.rotation.x = 0.12
          }
        }

        // Auto eye blink
        blinkTimer -= delta
        if (blinkTimer <= 0) {
          blinkProgress += delta * 9
          const blinkVal = blinkProgress < 1 ? blinkProgress : Math.max(0, 2 - blinkProgress)
          setExpr(vrm, 'blink', blinkVal)
          if (blinkProgress >= 2) {
            blinkProgress = 0
            blinkTimer = 2.6 + Math.random() * 3.2
          }
        }

        // Facial expressions mapped to state
        setExpr(vrm, 'happy', cur === 'wave' || cur === 'jump' ? 0.85 : 0)
        setExpr(vrm, 'relaxed', cur === 'review' ? 0.45 : 0)
        setExpr(vrm, 'sad', cur === 'failed' ? 0.75 : 0)

        vrm.update(delta)
      }

      renderer.render(scene, camera)
    }

    const onVisibility = () => {
      if (!document.hidden && !disposed && !rafId) {
        clock.getDelta()
        animate()
      }
    }
    document.addEventListener('visibilitychange', onVisibility)

    void (async () => {
      try {
        setLoading(true)
        setError('')
        const buffer = await loadVrmBuffer()
        if (disposed) return
        if (!buffer) {
          setLoading(false)
          setError('No .vrm file loaded')
          return
        }
        const blob = new Blob([buffer], { type: 'model/gltf-binary' })
        objectUrl = URL.createObjectURL(blob)

        const loader = new GLTFLoader()
        loader.register(parser => new VRMLoaderPlugin(parser))
        const gltf = await loader.loadAsync(objectUrl)
        if (disposed) return

        const loadedVrm = gltf.userData.vrm as VRM | undefined
        if (!loadedVrm) throw new Error('Invalid VRM model')

        VRMUtils.removeUnnecessaryVertices(gltf.scene)
        VRMUtils.combineSkeletons(gltf.scene)
        VRMUtils.rotateVRM0(loadedVrm)

        // Frame model height cleanly
        const box = new THREE.Box3().setFromObject(loadedVrm.scene)
        const size = new THREE.Vector3()
        const center = new THREE.Vector3()
        box.getSize(size)
        box.getCenter(center)
        const targetHeight = 1.55
        const normScale = size.y > 0.01 ? targetHeight / size.y : 1
        loadedVrm.scene.scale.setScalar(normScale)
        loadedVrm.scene.position.set(-center.x * normScale, -box.min.y * normScale, -center.z * normScale)
        baseY = loadedVrm.scene.position.y

        scene.add(loadedVrm.scene)
        vrm = loadedVrm
        mixer = new THREE.AnimationMixer(loadedVrm.scene)
        setLoading(false)
        animate()

        // Load only the active state (usually idle) immediately; other states
        // parse on demand when entered to avoid blocking mount with 6 FBX parses.
        await ensureClip(stateRef.current)
        if (stateRef.current !== 'idle') void ensureClip('idle')
      } catch (err) {
        if (!disposed) {
          setLoading(false)
          setError(err instanceof Error ? err.message : 'Failed to load VRM')
        }
      }
    })()

    return () => {
      disposed = true
      if (rafId) window.cancelAnimationFrame(rafId)
      document.removeEventListener('visibilitychange', onVisibility)
      if (objectUrl) URL.revokeObjectURL(objectUrl)
      if (mixer) {
        mixer.stopAllAction()
        if (vrm) mixer.uncacheRoot(vrm.scene)
      }
      if (vrm) {
        scene.remove(vrm.scene)
        VRMUtils.deepDispose(vrm.scene)
      }
      renderer.forceContextLoss()
      renderer.dispose()
      if (rendererRef.current === renderer) rendererRef.current = null
      if (cameraRef.current === camera) cameraRef.current = null
      if (container) container.innerHTML = ''
    }
  }, [fileName, animKey])

  return (
    <div
      ref={wrapRef}
      className={`vrm-pet-overlay ${position}${dragging ? ' dragging' : ''}`}
      style={coords ? { left: coords.x, top: coords.y, right: 'auto', bottom: 'auto' } : undefined}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerUp}
      onDoubleClick={onDoubleClick}
      aria-label={`3D Pet: ${STATE_LABELS[state]}`}
      title={`${fileName || 'VRM Pet'} · ${STATE_LABELS[state]} (drag to move, double-click to reset)`}
    >
      <div className="vrm-pet-canvas" ref={hostRef} />
      {loading && <span className="vrm-pet-badge">Loading VRM…</span>}
      {error && <span className="vrm-pet-badge error">{error}</span>}
    </div>
  )
}
