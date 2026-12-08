import { useEffect, useState } from 'react'
import { clamp, emptyState, todayStr, type IcyHomeState } from './types'

const KEY = 'icy-home-v1'
export const DAILY_COINS = 10
export const DAILY_ENERGY = 25

export function useIcyHomeState() {
  const [state, setState] = useState<IcyHomeState>(() => {
    try {
      const raw = localStorage.getItem(KEY)
      const base: IcyHomeState = raw
        ? { ...emptyState, ...(JSON.parse(raw) as Partial<IcyHomeState>) }
        : emptyState
      const today = todayStr()
      if (base.lastDaily === today) return { ...base, dailyGranted: false }
      return {
        ...base,
        coins: base.coins + DAILY_COINS,
        energy: clamp(base.energy + DAILY_ENERGY),
        mood: clamp(base.mood + 5),
        lastDaily: today,
        dailyGranted: true,
      }
    } catch {
      return emptyState
    }
  })

  useEffect(() => {
    try {
      localStorage.setItem(KEY, JSON.stringify(state))
    } catch { /* ignore */ }
  }, [state])

  return { state, setState }
}

export function clearAllIcyHome(setState: (s: IcyHomeState) => void) {
  try { localStorage.removeItem(KEY) } catch { /* ignore */ }
  setState({ ...emptyState, lastDaily: todayStr() })
}
