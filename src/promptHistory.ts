const STORAGE_KEY = 'icyteru-prompt-history-v1'
const MAX_ENTRIES = 100

export function loadPromptHistory(): string[] {
  try {
    const raw = JSON.parse(localStorage.getItem(STORAGE_KEY) || '[]')
    if (!Array.isArray(raw)) return []
    return raw.filter((item): item is string => typeof item === 'string' && item.trim().length > 0).slice(0, MAX_ENTRIES)
  } catch {
    return []
  }
}

export function recordPromptHistory(text: string): string[] {
  const trimmed = text.trim()
  if (!trimmed) return loadPromptHistory()
  const existing = loadPromptHistory().filter(item => item !== trimmed)
  const next = [trimmed, ...existing].slice(0, MAX_ENTRIES)
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next))
  } catch {
    // Ignore storage quota errors.
  }
  return next
}
