import { useEffect, useState } from 'react'

export type HousePanelId =
  | 'sesi'
  | 'jadwal'
  | 'berita'
  | 'request'
  | 'cuaca'
  | 'hermes'
  | 'pengaturan'
  | 'karakter'

export type HouseAccent = 'sky' | 'rose' | 'lavender' | 'mint' | 'amber'

export interface HouseScheduleItem {
  id: string
  title: string
  time: string
  done: boolean
}

export type HouseNewsCategory = 'ai' | 'hn' | 'crypto'

export interface HouseNewsItem {
  title: string
  link: string
  source: string
  category?: HouseNewsCategory
}

export interface HouseWeatherDaily {
  date: string
  code: number
  max: number
  min: number
}

export interface HouseWeatherData {
  place: string
  lat: number
  lon: number
  temp: number
  feelsLike: number
  humidity: number
  wind: number
  code: number
  max: number
  min: number
  daily: HouseWeatherDaily[]
  updatedAt: string
}

export type HouseCharacterMode = 'overlay' | 'full'

export interface HouseCustomCharacter {
  dataUrl: string
  mode: HouseCharacterMode
  scale: number
  offsetX: number
  offsetY: number
}

export type HouseTimeMode = 'auto' | DayPart

export interface HouseSettings {
  city: string
  coords: { lat: number; lon: number; label: string } | null
  accent: HouseAccent
  animation: boolean
  timeMode: HouseTimeMode
  customCharacter: HouseCustomCharacter | null
}

export interface HouseState {
  schedule: HouseScheduleItem[]
  news: HouseNewsItem[]
  newsUpdatedAt: string | null
  weather: HouseWeatherData | null
  settings: HouseSettings
}

const HOUSE_STORAGE_KEY = 'icy-house-v2'

export const defaultHouseState: HouseState = {
  schedule: [],
  news: [],
  newsUpdatedAt: null,
  weather: null,
  settings: {
    city: 'Jakarta',
    coords: null,
    accent: 'sky',
    animation: true,
    timeMode: 'auto',
    customCharacter: null,
  },
}

export function houseUid(): string {
  return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`
}

export type DayPart = 'pagi' | 'siang' | 'sore' | 'malam'

export function dayPartFor(now: Date): DayPart {
  const h = now.getHours()
  if (h >= 5 && h < 11) return 'pagi'
  if (h >= 11 && h < 15) return 'siang'
  if (h >= 15 && h < 18) return 'sore'
  return 'malam'
}

export const houseBubbles: Record<DayPart, string[]> = {
  pagi: [
    'Pagi, sayang~ Mau cek jadwal atau mulai sesi baru hari ini?',
    'Kamar sudah rapi, Hermes juga sudah siap nemenin kamu.',
    'Jangan lupa minum air dulu sebelum mulai kerja ya ♡',
  ],
  siang: [
    'Siang~ Sudah makan belum? Aku jagain sesi kamu di sini.',
    'Kalau ada yang mau dicek cepat, tap Kirim aja biar langsung jalan.',
    'Istirahat sebentar juga nggak apa-apa kok, aku tungguin ~',
  ],
  sore: [
    'Sore, sayang~ Gimana progres hari ini? Mau kita rekap?',
    'Cahaya sorenya enak buat beresin sisa tugas sebelum malam.',
    'Tap Cuaca di kanan kalau mau lihat kondisi di luar ~',
  ],
  malam: [
    'Malam, sayang~ Kamar tenang, lampu hangat, aku siap nemenin kamu.',
    'Kalau capek tinggal bilang, sisanya biar aku dan Hermes yang urus ♡',
    'Jangan begadang terlalu larut ya, istirahat juga penting ~',
  ],
}

export function useHouseState() {
  const [state, setState] = useState<HouseState>(() => {
    try {
      const raw = localStorage.getItem(HOUSE_STORAGE_KEY)
      if (!raw) return defaultHouseState
      const parsed = JSON.parse(raw) as Partial<HouseState>
      return {
        ...defaultHouseState,
        ...parsed,
        settings: {
          ...defaultHouseState.settings,
          ...(parsed.settings ?? {}),
        },
      }
    } catch {
      return defaultHouseState
    }
  })

  useEffect(() => {
    try {
      localStorage.setItem(HOUSE_STORAGE_KEY, JSON.stringify(state))
    } catch {
      /* ignore storage quota errors */
    }
  }, [state])

  return [state, setState] as const
}
