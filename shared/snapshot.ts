import type { AgentProfile, AuthMode, FallbackModelEntry, MemoryView, ModelChoice, PendingQuestion, RemoteApproval, RemoteClarify, SessionRow, SkillRow, StoredSubagentRow, SubagentProgress, Transcript } from './protocol'
import type { ConnectionCard } from './connectionCard'

export type ThemePreference =
  | 'light'
  | 'sakura'
  | 'antartika'
  | 'kraft'
  | 'dark'
  | 'abyss'
  | 'github-light'
  | 'github-dark'
  | 'liquid-light'
  | 'liquid-dark'
  | 'transparent'
  | 'galaxy'
  | 'sea'
  | 'nous'
  | 'custom'
  | 'system'

export const THEME_PREFERENCES: readonly ThemePreference[] = [
  'light', 'sakura', 'antartika', 'kraft', 'dark', 'abyss', 'github-light', 'github-dark', 'liquid-light', 'liquid-dark', 'transparent', 'galaxy', 'sea', 'nous', 'custom', 'system'
]

export function isThemePreference(value: unknown): value is ThemePreference {
  return typeof value === 'string' && (THEME_PREFERENCES as readonly string[]).includes(value)
}

export type AppScreen = 'connect' | 'chat' | 'settings'

export interface GatewayInfo {
  id: string
  url: string
  label: string
}

export interface ConnectionInfo {
  url: string
  hasToken: boolean
  hasPassword: boolean
  authMode: AuthMode
  method?: 'password' | 'token'
  theme: ThemePreference
  gateways: GatewayInfo[]
}

export interface TestResult {
  ok: boolean
  message: string
  version?: string
  mode?: AuthMode
}

export interface QueuedMessage {
  id: string
  sessionId: string
  text: string
  status: 'queued' | 'unknown' | 'failed'
  attachmentNames?: string[]
  createdAt: number
  admissionId?: string
  error?: string
}

export interface GroupMemberView {
  memberId: string
  profile: string
  handle: string
  label: string
}

export interface GroupSummary {
  id: string
  name: string
  members: GroupMemberView[]
  revision: number
  updatedAt: number
  latestSeq: number
}

export interface GroupEventView {
  id: string
  seq: number
  kind: string
  actorId: string
  actorKind: string
  actorName: string
  text: string
  createdAt: number
}

export interface GroupDetail {
  id: string
  name: string
  members: GroupMemberView[]
  events: GroupEventView[]
  cursor: number
  hasMore: boolean
  running: boolean
  working: boolean
  blocked: boolean
  loading: boolean
  error?: string
}

export interface DesktopPreviewState {
  url: string
  label: string
  sessionId: string
  openedAt: number
}

export interface Snapshot {
  screen: AppScreen
  connection: ConnectionInfo
  phase: 'idle' | 'connecting' | 'ready' | 'error'
  status: string
  error: string
  hermesVersion: string
  profileName: string
  avatar: string
  profiles: AgentProfile[]
  activeProfile: string
  activeGatewayId: string
  sessions: SessionRow[]
  activeSessionId: string
  transcript: Transcript
  /** A deferred resume is still paging its transcript in. */
  hydratingHistory?: boolean
  /** True when older transcript pages exist and can be loaded on demand. */
  hasMoreHistory?: boolean
  /** True while an older page is being prepended. */
  loadingEarlierHistory?: boolean
  models: ModelChoice[]
  currentModel: string
  currentProvider: string
  globalModel: string
  globalProvider: string
  fallbackModels: FallbackModelEntry[]
  currentReasoning: string
  globalReasoning: string
  tokensPerSecond: number | null
  skills: SkillRow[]
  skillsNote: string
  memory: MemoryView
  instructionsNote: string
  question: PendingQuestion | null
  connectionCard?: ConnectionCard | null
  remoteClarifies: RemoteClarify[]
  remoteApprovals: RemoteApproval[]
  subagents: SubagentProgress[]
  storedSubagents?: StoredSubagentRow[]
  queued: QueuedMessage[]
  groups: GroupSummary[]
  groupsError?: string
  activeGroupId: string
  activeGroup: GroupDetail | null
  groupSending?: boolean
  desktopPreview?: DesktopPreviewState | null
}

export function emptySnapshot(connection: ConnectionInfo): Snapshot {
  return {
    screen: connection.url ? 'chat' : 'connect',
    connection,
    phase: 'idle',
    status: '',
    error: '',
    hermesVersion: '',
    profileName: 'Hermes',
    avatar: '',
    profiles: [],
    activeProfile: 'default',
    activeGatewayId: 'primary',
    sessions: [],
    activeSessionId: '',
    transcript: { messages: [], streaming: false },
    models: [],
    currentModel: '',
    currentProvider: '',
    globalModel: '',
    globalProvider: '',
    fallbackModels: [],
    currentReasoning: '',
    globalReasoning: '',
    tokensPerSecond: null,
    skills: [],
    skillsNote: '',
    memory: { available: false, summary: '', notes: '', user: '', instructions: '' },
    instructionsNote: 'Instructions live in SOUL.md on the Hermes machine. Chats on Telegram, Discord, and here all use that same file.',
    question: null,
    connectionCard: null,
    remoteClarifies: [],
    remoteApprovals: [],
    subagents: [],
    queued: [],
    groups: [],
    groupsError: '',
    activeGroupId: '',
    activeGroup: null,
    groupSending: false,
    desktopPreview: null
  }
}
