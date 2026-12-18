export type PetPosition = 'bottom-right' | 'bottom-left'
export type PetState = 'idle' | 'review' | 'run' | 'wave' | 'jump' | 'failed'
export type PetMode = 'off' | 'visi' | 'vrm'

export const PET_STATES: readonly PetState[] = ['idle', 'review', 'run', 'wave', 'jump', 'failed'] as const

export interface PetSettings {
  mode: PetMode
  enabled: boolean
  fileName: string
  visiFigure: string
  visiMood: string
  scale: number
  position: PetPosition
  x: number | null
  y: number | null
  customAnims: Partial<Record<PetState, string>>
}

const SETTINGS_KEY = 'icyteru.vrmPet.v1'
const DB_NAME = 'icyteru-vrm-pet'
const STORE_NAME = 'models'
const MODEL_KEY = 'active'
const EVENT_NAME = 'icyteru:pet-change'

const DEFAULT_SETTINGS: PetSettings = {
  mode: 'off',
  enabled: false,
  fileName: '',
  visiFigure: 'visitor',
  visiMood: 'warm',
  scale: 1,
  position: 'bottom-right',
  x: null,
  y: null,
  customAnims: {},
}

export function getPetSettings(): PetSettings {
  try {
    const raw = localStorage.getItem(SETTINGS_KEY)
    if (!raw) return { ...DEFAULT_SETTINGS, customAnims: {} }
    const parsed = JSON.parse(raw) as Partial<PetSettings>
    const customAnims: Partial<Record<PetState, string>> = {}
    if (parsed.customAnims && typeof parsed.customAnims === 'object') {
      for (const st of PET_STATES) {
        const val = (parsed.customAnims as Record<string, unknown>)[st]
        if (typeof val === 'string' && val) customAnims[st] = val
      }
    }
    const fileName = typeof parsed.fileName === 'string' ? parsed.fileName : ''
    const mode: PetMode = parsed.mode === 'visi' || parsed.mode === 'vrm' || parsed.mode === 'off'
      ? parsed.mode
      : (parsed.enabled && fileName ? 'vrm' : 'off')
    return {
      mode,
      enabled: mode !== 'off',
      fileName,
      visiFigure: typeof parsed.visiFigure === 'string' && parsed.visiFigure ? parsed.visiFigure : 'visitor',
      visiMood: typeof parsed.visiMood === 'string' && parsed.visiMood ? parsed.visiMood : 'warm',
      scale: typeof parsed.scale === 'number' && Number.isFinite(parsed.scale)
        ? Math.min(1.6, Math.max(0.6, parsed.scale))
        : 1,
      position: parsed.position === 'bottom-left' ? 'bottom-left' : 'bottom-right',
      x: typeof parsed.x === 'number' && Number.isFinite(parsed.x) ? parsed.x : null,
      y: typeof parsed.y === 'number' && Number.isFinite(parsed.y) ? parsed.y : null,
      customAnims,
    }
  } catch {
    return { ...DEFAULT_SETTINGS, customAnims: {} }
  }
}

export function setPetSettings(patch: Partial<PetSettings>): PetSettings {
  const cur = getPetSettings()
  const next: PetSettings = {
    ...cur,
    ...patch,
  }
  if (patch.mode !== undefined) {
    next.enabled = patch.mode !== 'off'
  } else if (patch.enabled !== undefined) {
    next.mode = patch.enabled ? (cur.mode === 'off' ? (next.fileName ? 'vrm' : 'visi') : cur.mode) : 'off'
  }
  next.scale = Math.min(1.6, Math.max(0.6, next.scale))
  try {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(next))
  } catch {
    // ignore storage quota
  }
  window.dispatchEvent(new CustomEvent(EVENT_NAME, { detail: next }))
  return next
}

export function subscribePetSettings(cb: (settings: PetSettings) => void): () => void {
  const handler = () => cb(getPetSettings())
  window.addEventListener(EVENT_NAME, handler)
  window.addEventListener('storage', handler)
  return () => {
    window.removeEventListener(EVENT_NAME, handler)
    window.removeEventListener('storage', handler)
  }
}

function openDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1)
    req.onupgradeneeded = () => {
      const db = req.result
      if (!db.objectStoreNames.contains(STORE_NAME)) {
        db.createObjectStore(STORE_NAME)
      }
    }
    req.onsuccess = () => resolve(req.result)
    req.onerror = () => reject(req.error ?? new Error('Failed to open IndexedDB'))
  })
}

export async function saveVrmFile(file: File): Promise<PetSettings> {
  const buffer = await file.arrayBuffer()
  const db = await openDb()
  await new Promise<void>((resolve, reject) => {
    const tx = db.transaction(STORE_NAME, 'readwrite')
    tx.objectStore(STORE_NAME).put(buffer, MODEL_KEY)
    tx.oncomplete = () => resolve()
    tx.onerror = () => reject(tx.error ?? new Error('Failed to store VRM file'))
  })
  db.close()
  return setPetSettings({ fileName: file.name, mode: 'vrm', enabled: true })
}

export async function loadVrmBuffer(): Promise<ArrayBuffer | null> {
  try {
    const db = await openDb()
    const data = await new Promise<ArrayBuffer | null>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, 'readonly')
      const req = tx.objectStore(STORE_NAME).get(MODEL_KEY)
      req.onsuccess = () => resolve(req.result instanceof ArrayBuffer ? req.result : null)
      req.onerror = () => reject(req.error)
    })
    db.close()
    return data
  } catch {
    return null
  }
}

export async function clearVrmFile(): Promise<PetSettings> {
  try {
    const db = await openDb()
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, 'readwrite')
      tx.objectStore(STORE_NAME).delete(MODEL_KEY)
      tx.oncomplete = () => resolve()
      tx.onerror = () => reject(tx.error)
    })
    db.close()
  } catch {
    // ignore
  }
  const cur = getPetSettings()
  return setPetSettings({ fileName: '', ...(cur.mode === 'vrm' ? { mode: 'off', enabled: false } : {}) })
}

export async function savePetAnimFile(state: PetState, file: File): Promise<PetSettings> {
  const buffer = await file.arrayBuffer()
  const db = await openDb()
  await new Promise<void>((resolve, reject) => {
    const tx = db.transaction(STORE_NAME, 'readwrite')
    tx.objectStore(STORE_NAME).put(buffer, `anim:${state}`)
    tx.oncomplete = () => resolve()
    tx.onerror = () => reject(tx.error ?? new Error('Failed to store animation file'))
  })
  db.close()
  const cur = getPetSettings()
  return setPetSettings({ customAnims: { ...cur.customAnims, [state]: file.name } })
}

export async function loadPetAnimBuffer(state: PetState): Promise<ArrayBuffer | null> {
  try {
    const db = await openDb()
    const data = await new Promise<ArrayBuffer | null>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, 'readonly')
      const req = tx.objectStore(STORE_NAME).get(`anim:${state}`)
      req.onsuccess = () => resolve(req.result instanceof ArrayBuffer ? req.result : null)
      req.onerror = () => reject(req.error)
    })
    db.close()
    return data
  } catch {
    return null
  }
}

export async function clearPetAnimFile(state: PetState): Promise<PetSettings> {
  try {
    const db = await openDb()
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(STORE_NAME, 'readwrite')
      tx.objectStore(STORE_NAME).delete(`anim:${state}`)
      tx.oncomplete = () => resolve()
      tx.onerror = () => reject(tx.error)
    })
    db.close()
  } catch {
    // ignore
  }
  const cur = getPetSettings()
  const nextAnims = { ...cur.customAnims }
  delete nextAnims[state]
  return setPetSettings({ customAnims: nextAnims })
}
