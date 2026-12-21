const RUNNING_KEY = 'icyteru-session-alive-v1'
const LAST_ERROR_KEY = 'icyteru-last-crash-error-v1'

export interface CrashRecoveryNotice {
  detail: string
}

let cachedNotice: CrashRecoveryNotice | null = null
let initialized = false

/**
 * Mark this tab/window as alive and detect whether the previous launch ended
 * without firing `pagehide`/`beforeunload` (crash, OOM, or force close).
 */
export function initCrashRecovery(): CrashRecoveryNotice | null {
  if (typeof window === 'undefined') return null
  if (initialized) return cachedNotice
  initialized = true

  try {
    const wasAlive = localStorage.getItem(RUNNING_KEY) === '1'
    const lastError = localStorage.getItem(LAST_ERROR_KEY) || ''
    if (wasAlive) {
      cachedNotice = { detail: lastError.trim() }
    }
    localStorage.setItem(RUNNING_KEY, '1')
    localStorage.removeItem(LAST_ERROR_KEY)
  } catch {
    return null
  }

  const clearAlive = () => {
    try {
      localStorage.removeItem(RUNNING_KEY)
    } catch {
      // Ignore storage errors during unload.
    }
  }
  window.addEventListener('pagehide', clearAlive)
  window.addEventListener('beforeunload', clearAlive)

  window.addEventListener('error', event => {
    try {
      const msg = event.message || (event.error instanceof Error ? event.error.message : '')
      if (msg) localStorage.setItem(LAST_ERROR_KEY, msg.slice(0, 220))
    } catch {
      // Ignore storage errors.
    }
  })
  window.addEventListener('unhandledrejection', event => {
    try {
      const reason = event.reason
      const msg = reason instanceof Error ? reason.message : typeof reason === 'string' ? reason : ''
      if (msg) localStorage.setItem(LAST_ERROR_KEY, msg.slice(0, 220))
    } catch {
      // Ignore storage errors.
    }
  })

  return cachedNotice
}

export function clearCrashRecoveryNotice(): void {
  cachedNotice = null
}
