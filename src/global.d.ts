import type { AuthDiscovery, FallbackModelEntry, MemwikiData, NotificationPayload, OutgoingAttachment, ProfileInsights, SessionInfo, Transcript } from '../shared/protocol'
import type { AppScreen, Snapshot, TestResult, ThemePreference } from '../shared/snapshot'

export interface ConnectionInput {
  url?: string
  token?: string
  username?: string
  password?: string
  method?: 'password' | 'token'
}

declare global {
  interface Window {
    icyteru: {
      getSnapshot: () => Promise<Snapshot>
      testConnection: (input: ConnectionInput) => Promise<TestResult>
      probeAuth: (input: ConnectionInput) => Promise<AuthDiscovery>
      saveConnection: (input: ConnectionInput) => Promise<Snapshot>
      forgetConnection: () => Promise<Snapshot>
      setTheme: (theme: ThemePreference) => Promise<Snapshot>
      showScreen: (screen: AppScreen) => Promise<Snapshot>
      reconnect: () => Promise<void>
      refreshSessions: () => Promise<void>
      openSession: (id: string) => Promise<void>
      setSessionPinned: (id: string, pinned: boolean) => Promise<void>
      renameSession: (id: string, title: string) => Promise<void>
      sessionInfo: (id: string) => Promise<SessionInfo>
      profileInsights: (gatewayId: string, name: string, days: number) => Promise<ProfileInsights>
      getMemwiki: (profileName: string) => Promise<MemwikiData>
      readSessionTranscript: (id: string) => Promise<Transcript>
      exportSessionMarkdown: (id: string) => Promise<{ filename: string; markdown: string }>
      newChat: () => Promise<void>
      sendMessage: (text: string, attachments?: OutgoingAttachment[], replyTo?: { author: 'assistant' | 'user'; excerpt: string; message_id?: string; row_id?: number }) => Promise<void>
      interruptAndSend?: (text: string, attachments?: OutgoingAttachment[], replyTo?: { author: 'assistant' | 'user'; excerpt: string; message_id?: string; row_id?: number }) => Promise<void>
      steer: (text: string) => Promise<string>
      redirect?: (text: string) => Promise<string>
      queue: (text: string, attachments?: OutgoingAttachment[]) => Promise<void>
      resumeQueue?: () => Promise<boolean>
      deleteQueued: (id: string) => Promise<void>
      editQueued?: (id: string, text: string) => Promise<void>
      sendQueuedNow?: (id: string) => Promise<string | null>
      handsStart?: (url: string, token: string, readOnly?: boolean) => Promise<string>
      handsStop?: () => Promise<string>
      handsStatus?: () => Promise<{ running: boolean; lines: string[] }>
      handsUpdateClient?: () => Promise<string>
      mediaUrl: (path: string) => Promise<string>
      mediaData: (path: string) => Promise<string>
      synthesizeSpeech?: (text: string, options?: { provider?: string; voiceId?: string; speed?: number; language?: 'original' | 'japanese' }) => Promise<string | null>
      translateSpeech?: (text: string, target?: 'ja') => Promise<string>
      listIrodoriVoices?: () => Promise<Array<{ name: string; path: string }>>
      saveDownload: (name: string, dataUrl: string) => Promise<string>
      compress: () => Promise<string>
      slash: (command: string) => Promise<string>
      enableNotifications: () => Promise<boolean>
      notify: (payload: NotificationPayload) => Promise<void>
      testApproval: () => Promise<{ ok: boolean; session_id: string }>
      interrupt: () => Promise<void>
      answer: (id: string, result: unknown) => Promise<void>
      refreshConnectionCard: (opId: string) => Promise<void>
      dismissConnectionCard: (opId: string) => void
      respondConnection: (opId: string, targets: Array<{ name: string; status: 'approved' | 'skipped'; env?: Record<string, string> }>, settledBy?: 'continue') => Promise<void>
      openExternal: (url: string) => Promise<void>
      answerRemoteClarify: (clarifyId: string, answer: string) => Promise<void>
      answerRemoteApproval: (sessionKey: string, requestId: string, choice: string, reason?: string, commandDigest?: string) => Promise<void>
      setModel: (model: string, provider: string, confirm?: boolean) => Promise<string>
      setFallbackModels: (entries: FallbackModelEntry[]) => Promise<string>
      setSessionModel: (model: string, provider: string, confirm?: boolean) => Promise<string | { confirmationRequired: true; message: string; model: string; provider: string }>
      cancelSessionModel: () => void
      setReasoning: (value: string) => Promise<string>
      setGlobalReasoning: (value: string) => Promise<string>
      setReasoningVisible: (enabled: boolean) => Promise<void>
      listProcesses: () => Promise<Array<{ id: string; label: string; status: 'running' | 'done' | 'failed'; exitCode?: number | null; rawStatus?: string; detail?: string; pid?: number; startedAt?: number }> | null>
      listCronJobs?: () => Promise<Array<{ id: string; name: string; schedule: string; nextRunAt: string | null; lastStatus: string | null; enabled: boolean; state: string }>>
      triggerCronJob?: (jobId: string) => Promise<boolean>
      loadEarlierHistory?: () => Promise<boolean>
      listInbox?: (limit?: number) => Promise<{ items: Array<{ session_id: string; job_id: string; job_name: string; delivered_at: number; preview: string; unread: boolean; running: boolean }>; unreadCount: number }>
      markInboxRead?: (sessionId: string, read?: boolean) => Promise<boolean>
      refreshGroups?: () => Promise<void>
      createGroup?: (name: string, members: string[]) => Promise<string>
      openGroup?: (roomId: string) => Promise<void>
      closeGroup?: () => void
      sendGroupMessage?: (text: string) => Promise<void>
      disbandGroup?: (roomId: string) => Promise<void>
      openDesktopPreview?: (url: string, label?: string) => void
      closeDesktopPreview?: () => void
      readPreviewFile?: (path: string, mode?: 'text' | 'dataUrl') => Promise<{
        dataUrl?: string
        text?: string
        mimeType?: string
        language?: string
        binary?: boolean
        truncated?: boolean
        byteSize?: number
        path?: string
      }>
      displayStatus?: () => Promise<Record<string, unknown> | null>
      displayStart?: () => Promise<Record<string, unknown> | null>
      displayStop?: (force?: boolean) => Promise<Record<string, unknown> | null>
      displayObserve?: (viewerId?: string) => Promise<Record<string, unknown> | null>
      displayLeaseAcquire?: (viewerId: string, reason?: string) => Promise<Record<string, unknown> | null>
      displayLeaseRelease?: (viewerId: string, force?: boolean) => Promise<Record<string, unknown> | null>
      getProviderQuotas?: () => Promise<Record<string, { remainingPercent: number; resetsAt: string | null; label: string }>>
      selectProfile: (gatewayId: string, name: string) => Promise<void>
      setPinned: (gatewayId: string, name: string, pinned: boolean) => Promise<void>
      setProfileHidden: (gatewayId: string, name: string, hidden: boolean) => Promise<void>
      createProfile: (label: string) => Promise<void>
      getAppearance: () => Promise<{ dim: number; blur: number; light: string | null; dark: string | null }>
      setBackground: (mode: 'light' | 'dark', image: string) => Promise<{ dim: number; blur: number; light: string | null; dark: string | null }>
      clearBackground: (mode: 'light' | 'dark') => Promise<{ dim: number; blur: number; light: string | null; dark: string | null }>
      setBackdrop: (dim: number, blur: number) => Promise<{ dim: number; blur: number; light: string | null; dark: string | null }>
      getCloseBehavior?: () => Promise<'quit' | 'tray'>
      setCloseBehavior?: (value: 'quit' | 'tray') => Promise<'quit' | 'tray'>
      takePendingFiles?: () => Promise<Array<{ name: string; mime: string; base64?: string; error?: string }>>
      getExplorerContextMenu?: () => Promise<boolean>
      setExplorerContextMenu?: (enabled: boolean) => Promise<boolean>
      /** Desktop only: settings that must survive a reinstall. */
      workspaceLoad?: () => Promise<string>
      workspaceSave?: (json: string) => Promise<void>
      renameProfile: (gatewayId: string, name: string, title: string) => Promise<string>
      setProfileAvatar: (gatewayId: string, name: string, dataUrl: string | null) => Promise<string>
      getBackgroundConnection?: () => Promise<boolean>
      setBackgroundConnection?: (enabled: boolean) => Promise<boolean>
      addGateway: (input: ConnectionInput) => Promise<Snapshot>
      removeGateway: (id: string) => Promise<Snapshot>
      onSnapshot: (listener: (snapshot: Snapshot) => void) => () => void
    }
  }
}

export {}

declare module '*.webp' {
  const src: string
  export default src
}
