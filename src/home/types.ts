export type RoomId = 'bedroom' | 'bathroom' | 'living' | 'kitchen' | 'study' | 'garden'
export type TimeOfDay = 'morning' | 'afternoon' | 'evening' | 'night' | 'late'
export type HomeTabId = 'house' | 'diary' | 'feed' | 'wallet' | 'lists' | 'works' | 'travel' | 'tetris'

export interface Outfit {
  id: string
  name: string
  cost: number
  top: string
  lining: string
  bottom: string
  accent: string
  desc: string
}

export const OUTFITS: Outfit[] = [
  {
    id: 'ineffa',
    name: 'Ineffa Frame',
    cost: 0,
    top: '#1d5394',
    lining: '#8f2d24',
    bottom: '#e2e8f0',
    accent: '#d4a84f',
    desc: 'Icy’s signature cobalt capelet, crimson lining, and gold trim.',
  },
  {
    id: 'frost-maid',
    name: 'Frost Maid',
    cost: 5,
    top: '#38bdf8',
    lining: '#1e3a5f',
    bottom: '#f8fafc',
    accent: '#e0f2fe',
    desc: 'Crisp glacier-blue apron and silver ribbons.',
  },
  {
    id: 'starlight',
    name: 'Starlight Coat',
    cost: 8,
    top: '#4f46e5',
    lining: '#312e81',
    bottom: '#f1f5f9',
    accent: '#ffd76a',
    desc: 'Indigo cloak accented with warm gold stars.',
  },
  {
    id: 'midnight',
    name: 'Midnight Hoodie',
    cost: 8,
    top: '#334155',
    lining: '#1e293b',
    bottom: '#cbd5e1',
    accent: '#38bdf8',
    desc: 'Cozy dark-slate loungewear for late-night sessions.',
  },
  {
    id: 'sakura',
    name: 'Sakura Kimono',
    cost: 12,
    top: '#f472b6',
    lining: '#9d174d',
    bottom: '#fdf2f8',
    accent: '#ffd76a',
    desc: 'Blossom-pink kimono with gold obi trim.',
  },
  {
    id: 'sailor',
    name: 'Academy Sailor',
    cost: 10,
    top: '#2563eb',
    lining: '#1d4ed8',
    bottom: '#ffffff',
    accent: '#f43f5e',
    desc: 'Classic navy-and-white uniform with a crimson bow.',
  },
]

export interface RoomDef {
  id: RoomId
  name: string
  floor: number
  desc: string
  doing: string
}

export const ROOMS: RoomDef[] = [
  { id: 'bedroom', name: 'Bedroom', floor: 3, desc: 'Soft bed, bedside lamp, and plushies. Icy’s recharge spot.', doing: 'resting on the bed, scrolling quietly' },
  { id: 'bathroom', name: 'Bathroom', floor: 3, desc: 'Warm tub and vanity mirror. Time to freshen up.', doing: 'polishing her headpiece in front of the mirror' },
  { id: 'living', name: 'Living Room', floor: 2, desc: 'Comfy sofa, TV, and tea table.', doing: 'lounging on the sofa with a warm drink' },
  { id: 'study', name: 'Study', floor: 2, desc: 'Desk, books, and terminal. Where Icy writes her logs.', doing: 'typing notes at the study desk' },
  { id: 'kitchen', name: 'Kitchen', floor: 1, desc: 'Stove, fridge, and dining counter.', doing: 'brewing tea and preparing snacks' },
  { id: 'garden', name: 'Garden', floor: 1, desc: 'Blossom tree, flowers, and a quiet bench.', doing: 'sitting under the blossoms in the breeze' },
]

export function roomById(id: RoomId): RoomDef {
  return ROOMS.find(r => r.id === id) ?? ROOMS[0]
}

export function outfitById(id: string): Outfit {
  return OUTFITS.find(o => o.id === id) ?? OUTFITS[0]
}

export interface DialogueLine {
  id: string
  speaker: 'Icy' | 'You'
  text: string
  time: string
}

export interface DiaryEntry {
  id: string
  date: string
  text: string
  mood: string
}

export interface FeedPost {
  id: string
  date: string
  text: string
  kind: 'note' | 'photo'
}

export interface Bookmark {
  id: string
  title: string
  url: string
  category: string
}

export interface Expense {
  id: string
  date: string
  label: string
  amount: number
  category: string
}

export interface ListItem {
  id: string
  text: string
  category: 'To-Do' | 'Wishlist' | 'Watch / Read'
  done: boolean
}

export interface WorkItem {
  id: string
  title: string
  kind: 'Code' | 'Art' | 'Writing' | 'Music'
  status: 'In Progress' | 'Completed' | 'Idea'
  note: string
}

export interface TravelItem {
  id: string
  place: string
  date: string
  status: 'Visited' | 'Dream'
  note: string
}

export const EXPENSE_CATEGORIES = ['Food', 'Transport', 'Snacks', 'Shopping', 'Fun', 'Other'] as const
export const BOOKMARK_CATEGORIES = ['Hobby', 'Spot', 'Recipe', 'Event', 'Other'] as const
export const MOODS = ['Happy', 'Calm', 'Energized', 'Tired', 'Blue'] as const

export interface IcyHomeState {
  coins: number
  energy: number
  mood: number
  room: RoomId
  outfitId: string
  unlocked: string[]
  lastDaily: string
  dailyGranted: boolean
  dialogue: DialogueLine[]
  diary: DiaryEntry[]
  posts: FeedPost[]
  bookmarks: Bookmark[]
  expenses: Expense[]
  lists: ListItem[]
  works: WorkItem[]
  travels: TravelItem[]
  checkins: string[]
  snacksGiven: number
  plays: number
  gachaPulls: number
  sampleLoaded: boolean
}

export const emptyState: IcyHomeState = {
  coins: 12,
  energy: 70,
  mood: 85,
  room: 'living',
  outfitId: 'ineffa',
  unlocked: ['ineffa'],
  lastDaily: '',
  dailyGranted: false,
  dialogue: [
    { id: 'd0', speaker: 'Icy', text: 'Welcome home! Tap any room in the house to move me around.', time: '00:00' },
  ],
  diary: [],
  posts: [],
  bookmarks: [],
  expenses: [],
  lists: [],
  works: [],
  travels: [],
  checkins: [],
  snacksGiven: 0,
  plays: 0,
  gachaPulls: 0,
  sampleLoaded: false,
}

export function sampleState(): IcyHomeState {
  const today = todayStr()
  return {
    ...emptyState,
    coins: 24,
    energy: 82,
    mood: 92,
    room: 'study',
    outfitId: 'ineffa',
    unlocked: ['ineffa', 'frost-maid', 'starlight'],
    dialogue: [
      { id: 's1', speaker: 'You', text: '[SAMPLE] What are you up to?', time: '18:05' },
      { id: 's2', speaker: 'Icy', text: '[SAMPLE] Organizing today’s notes at the study desk. Want some tea?', time: '18:06' },
    ],
    diary: [
      { id: 's3', date: today, text: '[SAMPLE] Finished setting up Icy’s Pixel House inside Icyteru. Everything feels cozy and crisp.', mood: 'Happy' },
    ],
    posts: [
      { id: 's4', date: today, text: '[SAMPLE] New 3-floor pixel home is live! Cobalt capelet fits right in.', kind: 'note' },
    ],
    bookmarks: [
      { id: 's5', title: '[SAMPLE] Cozy Lo-Fi Study Playlist', url: 'https://youtube.com/', category: 'Hobby' },
    ],
    expenses: [
      { id: 's6', date: today, label: '[SAMPLE] Iced Matcha Latte', amount: 4.5, category: 'Snacks' },
    ],
    lists: [
      { id: 's7', text: '[SAMPLE] Polish Vivid UI cards', category: 'To-Do', done: true },
      { id: 's8', text: '[SAMPLE] Unlock Sakura Kimono in closet', category: 'Wishlist', done: false },
    ],
    works: [
      { id: 's9', title: '[SAMPLE] Icyteru Home Module', kind: 'Code', status: 'In Progress', note: 'Unified Pixel House & Life Log' },
    ],
    travels: [
      { id: 's10', place: '[SAMPLE] Kyoto, Japan', date: '2026-11', status: 'Dream', note: 'Autumn temples & matcha cafes' },
    ],
    checkins: [today],
    sampleLoaded: true,
  }
}

export function clamp(n: number, min = 0, max = 100): number {
  return Math.max(min, Math.min(max, n))
}

export function uid(prefix = 'id'): string {
  return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`
}

export function todayStr(d = new Date()): string {
  const y = d.getFullYear()
  const m = String(d.getMonth() + 1).padStart(2, '0')
  const day = String(d.getDate()).padStart(2, '0')
  return `${y}-${m}-${day}`
}

export function timeStr(d = new Date()): string {
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
}

export function timeOfDayFor(d = new Date()): TimeOfDay {
  const h = d.getHours()
  if (h >= 5 && h < 11) return 'morning'
  if (h >= 11 && h < 16) return 'afternoon'
  if (h >= 16 && h < 19) return 'evening'
  if (h >= 19 && h < 23) return 'night'
  return 'late'
}

export function timeLabel(t: TimeOfDay): string {
  return { morning: 'Morning', afternoon: 'Afternoon', evening: 'Evening', night: 'Night', late: 'Late Night' }[t]
}

export function formatMoney(n: number): string {
  return `$${n.toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`
}
