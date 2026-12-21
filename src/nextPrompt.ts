const PREF_KEY = 'icyteru-next-prompt-suggestions'
export const NEXT_PROMPT_EVENT = 'icyteru:next-prompt-pref'

export function isNextPromptEnabled(): boolean {
  try {
    const raw = localStorage.getItem(PREF_KEY)
    return raw !== '0'
  } catch {
    return true
  }
}

export function setNextPromptEnabled(enabled: boolean): void {
  try {
    localStorage.setItem(PREF_KEY, enabled ? '1' : '0')
  } catch {
    // Ignore storage quota errors.
  }
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new Event(NEXT_PROMPT_EVENT))
  }
}

/**
 * Lightweight, zero-network next-prompt ghost suggestion derived from the latest
 * assistant message (Tab to accept).
 */
export function suggestNextPrompt(lastAssistantText: string): string {
  const text = (lastAssistantText || '').trim().toLowerCase()
  if (!text) return ''
  if (/mau (kubikinkan|langsung|digas|kulanjutkan|lanjut|kubantu|kuperbaiki)|mau.*?\?|gas\?/.test(text)) {
    return 'Gas, lanjutkan'
  }
  if (/\b(canary|in_progress|workflow|actions|build)\b/.test(text) && /\b(push|commit|beta)\b/.test(text)) {
    return 'Cek status build terbarunya'
  }
  if (/\b(error|gagal|failed|exception|traceback|conflict)\b/.test(text)) {
    return 'Tolong cek akar masalah dan perbaiki'
  }
  if (/\b(release|rilis)\b/.test(text) && /\b(draft|belum|siap)\b/.test(text)) {
    return 'Lanjutkan proses rilisnya'
  }
  if (/\b(restart|gw-devfix\.sh)\b/.test(text)) {
    return 'Sudah kurestart, coba cek lagi'
  }
  return ''
}
