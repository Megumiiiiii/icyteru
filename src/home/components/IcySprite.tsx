import { outfitById, type RoomId } from '../types'

export type ChibiPose = 'idle' | 'lying' | 'sitting' | 'study' | 'cooking'

export function poseForRoom(room: RoomId): ChibiPose {
  if (room === 'bedroom') return 'lying'
  if (room === 'living') return 'sitting'
  if (room === 'study') return 'study'
  if (room === 'kitchen') return 'cooking'
  return 'idle'
}

const POSE_SRC: Record<ChibiPose, string> = {
  idle: '/home/icy-idle.png',
  lying: '/home/icy-lying.png',
  sitting: '/home/icy-sitting.png',
  study: '/home/icy-study.png',
  cooking: '/home/icy-cooking.png',
}

const OUTFIT_FILTER: Record<string, string> = {
  ineffa: 'none',
  'frost-maid': 'brightness(1.04) saturate(1.08) drop-shadow(0 0 5px rgba(56, 189, 248, 0.55))',
  starlight: 'contrast(1.04) saturate(1.1) drop-shadow(0 0 6px rgba(255, 215, 106, 0.6))',
  midnight: 'brightness(0.92) contrast(1.08) drop-shadow(0 0 6px rgba(99, 102, 241, 0.55))',
  sakura: 'brightness(1.04) saturate(1.08) drop-shadow(0 0 6px rgba(244, 114, 182, 0.65))',
  sailor: 'contrast(1.06) saturate(1.06) drop-shadow(0 0 5px rgba(59, 130, 246, 0.55))',
}

/**
 * Kawaii pixel-art chibi sprite for Icy (Ineffa-inspired).
 * Switches between dedicated pixel-art poses per room with smooth CSS idle bob.
 */
export default function IcySprite({
  outfitId,
  size = 72,
  pose = 'idle',
}: {
  outfitId: string
  size?: number
  pose?: ChibiPose
}) {
  const o = outfitById(outfitId)
  const src = POSE_SRC[pose]
  const width = pose === 'lying' ? Math.round(size * 1.45) : Math.round(size * 0.85)
  const filter = OUTFIT_FILTER[outfitId] || 'none'

  return (
    <img
      className={`icy-chibi-img pose-${pose}`}
      src={src}
      alt={`Icy wearing ${o.name} (${pose})`}
      draggable={false}
      style={{
        width: `${width}px`,
        height: 'auto',
        filter,
      }}
    />
  )
}
