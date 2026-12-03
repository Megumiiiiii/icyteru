/**
 * Square crop + zoom for an agent picture.
 *
 * The gateway stores whatever image it receives, so a portrait that is taller than
 * it is wide used to be squeezed into the round avatar. Here the user frames the
 * square themselves (drag to pan, slider to zoom) and the canvas bakes exactly the
 * pixels that will be shown, at 512×512.
 */
import { useEffect, useRef, useState } from 'react'

const VIEW = 240
const OUTPUT = 512
const MAX_ZOOM = 3

export function AvatarCrop({ src, onCancel, onDone }: {
  src: string
  onCancel: () => void
  onDone: (dataUrl: string) => void
}) {
  const [image, setImage] = useState<HTMLImageElement | null>(null)
  const [zoom, setZoom] = useState(1)
  const [offset, setOffset] = useState({ x: 0, y: 0 })
  const drag = useRef<{ startX: number; startY: number; originX: number; originY: number } | null>(null)

  useEffect(() => {
    const element = new Image()
    element.onload = () => setImage(element)
    element.src = src
    return () => { element.onload = null }
  }, [src])

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onCancel()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onCancel])

  const base = image ? VIEW / Math.min(image.naturalWidth, image.naturalHeight) : 1
  const scale = base * zoom
  const width = image ? image.naturalWidth * scale : VIEW
  const height = image ? image.naturalHeight * scale : VIEW

  const clamp = (next: { x: number; y: number }) => ({
    x: Math.min(0, Math.max(VIEW - width, next.x)),
    y: Math.min(0, Math.max(VIEW - height, next.y))
  })

  // Keep the frame covered whenever the zoom changes.
  useEffect(() => {
    setOffset(current => clamp(current))
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [zoom, width, height])

  function save() {
    if (!image) return
    const canvas = document.createElement('canvas')
    canvas.width = OUTPUT
    canvas.height = OUTPUT
    const context = canvas.getContext('2d')
    if (!context) return
    const ratio = OUTPUT / VIEW
    context.drawImage(image, offset.x * ratio, offset.y * ratio, width * ratio, height * ratio)
    onDone(canvas.toDataURL('image/png'))
  }

  return (
    <div className="avatar-crop" role="dialog" aria-modal="true" aria-label="Adjust the picture">
      <div className="avatar-crop-card">
        <strong>Adjust picture</strong>
        <div
          className="avatar-crop-view"
          style={{ width: VIEW, height: VIEW }}
          onPointerDown={event => {
            drag.current = { startX: event.clientX, startY: event.clientY, originX: offset.x, originY: offset.y }
            ;(event.target as HTMLElement).setPointerCapture(event.pointerId)
          }}
          onPointerMove={event => {
            const state = drag.current
            if (!state) return
            setOffset(clamp({
              x: state.originX + (event.clientX - state.startX),
              y: state.originY + (event.clientY - state.startY)
            }))
          }}
          onPointerUp={() => { drag.current = null }}
          onPointerCancel={() => { drag.current = null }}
        >
          {image && (
            <img
              src={src}
              alt=""
              draggable={false}
              style={{ width, height, transform: `translate(${offset.x}px, ${offset.y}px)` }}
            />
          )}
          <span className="avatar-crop-ring" aria-hidden="true" />
        </div>
        <label className="avatar-crop-zoom">
          <span aria-hidden="true">−</span>
          <input
            type="range"
            min={1}
            max={MAX_ZOOM}
            step={0.01}
            value={zoom}
            onChange={event => setZoom(Number(event.target.value))}
            aria-label="Zoom"
          />
          <span aria-hidden="true">+</span>
        </label>
        <div className="avatar-crop-actions">
          <button className="solid tiny" type="button" onClick={save} disabled={!image}>Use picture</button>
          <button className="ghost tiny" type="button" onClick={onCancel}>Cancel</button>
        </div>
        <p className="hint">Drag to move, slide to zoom. The circle shows what the avatar will look like.</p>
      </div>
    </div>
  )
}
