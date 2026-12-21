const MAX_DIMENSION = 2048
const SIZE_THRESHOLD_BYTES = 900 * 1024 // ~900 KB
const COMPRESS_QUALITY = 0.86

function canCompressMime(mime: string): boolean {
  const m = mime.trim().toLowerCase()
  return m === 'image/png' || m === 'image/jpeg' || m === 'image/jpg' || m === 'image/webp'
}

function estimateBase64Bytes(dataUrl: string): number {
  const comma = dataUrl.indexOf(',')
  if (comma === -1) return 0
  const b64 = dataUrl.slice(comma + 1)
  return Math.floor((b64.length * 3) / 4)
}

function renameExt(name: string, ext: string): string {
  if (!name) return `image.${ext}`
  const dot = name.lastIndexOf('.')
  if (dot <= 0) return `${name}.${ext}`
  return `${name.slice(0, dot)}.${ext}`
}

function loadImageElement(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image()
    img.onload = () => resolve(img)
    img.onerror = () => reject(new Error('Could not decode image'))
    img.src = src
  })
}

export interface CompressedImageResult {
  dataUrl: string
  mime: string
  name: string
  compressed: boolean
}

/**
 * Downscale oversized inline image attachments (PNG/JPEG/WebP > ~900 KB or > 2048 px)
 * before sending over WebSocket/HTTP. Skips GIF/SVG so animations and vectors stay intact.
 * Returns the original payload if compression does not make it smaller.
 */
export async function compressImageDataUrl(
  dataUrl: string,
  mime: string,
  name: string,
  originalSize?: number
): Promise<CompressedImageResult> {
  if (!canCompressMime(mime) || typeof document === 'undefined') {
    return { dataUrl, mime, name, compressed: false }
  }
  const bytes = originalSize ?? estimateBase64Bytes(dataUrl)
  let img: HTMLImageElement
  try {
    img = await loadImageElement(dataUrl)
  } catch {
    return { dataUrl, mime, name, compressed: false }
  }
  const w = img.naturalWidth || img.width
  const h = img.naturalHeight || img.height
  if (!w || !h) return { dataUrl, mime, name, compressed: false }

  const needsResize = w > MAX_DIMENSION || h > MAX_DIMENSION
  const needsShrink = bytes > SIZE_THRESHOLD_BYTES
  if (!needsResize && !needsShrink) {
    return { dataUrl, mime, name, compressed: false }
  }

  const scale = needsResize ? Math.min(1, MAX_DIMENSION / Math.max(w, h)) : 1
  const outW = Math.max(1, Math.round(w * scale))
  const outH = Math.max(1, Math.round(h * scale))

  const canvas = document.createElement('canvas')
  canvas.width = outW
  canvas.height = outH
  const ctx = canvas.getContext('2d')
  if (!ctx) return { dataUrl, mime, name, compressed: false }
  ctx.drawImage(img, 0, 0, outW, outH)

  let outMime = 'image/webp'
  let outExt = 'webp'
  let outDataUrl = canvas.toDataURL('image/webp', COMPRESS_QUALITY)
  if (!outDataUrl.startsWith('data:image/webp')) {
    outMime = 'image/jpeg'
    outExt = 'jpg'
    outDataUrl = canvas.toDataURL('image/jpeg', COMPRESS_QUALITY)
  }

  const outBytes = estimateBase64Bytes(outDataUrl)
  if (!outBytes || outBytes >= bytes) {
    return { dataUrl, mime, name, compressed: false }
  }
  return {
    dataUrl: outDataUrl,
    mime: outMime,
    name: renameExt(name, outExt),
    compressed: true
  }
}
