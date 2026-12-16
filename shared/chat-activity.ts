export type ChatActivityState = {
  /** The parent agent is still handling the current turn. */
  turnRunning: boolean
  /** Delegated children may continue after the parent turn has finished. */
  backgroundSubagentsRunning: boolean
}

/**
 * Keep foreground turn controls independent from background delegation.
 * A live child remains visible, but it must not turn Send into Stop or route a
 * new message through the foreground steer/queue menu after the parent ends.
 */
export function chatActivityState(
  transcriptStreaming: boolean,
  hasLiveSubagent: boolean
): ChatActivityState {
  return {
    turnRunning: transcriptStreaming,
    backgroundSubagentsRunning: hasLiveSubagent
  }
}

const TOOL_ACTIVITY_LABELS: Record<string, string> = {
  write_file: 'Writing file…',
  read_file: 'Reading file…',
  patch: 'Editing file…',
  edit_file: 'Editing file…',
  search_files: 'Searching files…',
  grep: 'Searching files…',
  find_by_name: 'Searching files…',
  terminal: 'Using terminal…',
  bash: 'Using terminal…',
  run_command: 'Using terminal…',
  execute_code: 'Running code…',
  process: 'Checking background task…',
  web_search: 'Searching web…',
  web_extract: 'Reading web page…',
  delegate_task: 'Running subagents…',
  memory: 'Updating memory…',
  session_search: 'Searching history…',
  todo: 'Updating tasks…',
  cronjob: 'Managing schedule…',
  skill_manage: 'Managing skills…',
  skill_view: 'Reading skill…',
  skills_list: 'Checking skills…',
  vision_analyze: 'Analyzing image…',
  image_generate: 'Generating image…',
  text_to_speech: 'Generating speech…',
  send_message: 'Sending message…',
  clarify: 'Waiting for your answer…',
  manage_connections: 'Checking connections…',
}

/** Turn a raw Hermes tool name (e.g. `write_file`, `terminal`) into a natural live status label. */
export function formatToolActivity(toolName: string): string {
  const raw = (toolName || '').trim()
  if (!raw) return 'Working…'
  const key = raw.toLowerCase()
  if (TOOL_ACTIVITY_LABELS[key]) return TOOL_ACTIVITY_LABELS[key]
  if (key.startsWith('browser_')) return 'Using browser…'
  if (key.startsWith('mcp_')) {
    const cleanMcp = raw.slice(4).replace(/[_-]+/g, ' ').trim()
    return cleanMcp ? `Using ${cleanMcp}…` : 'Using tool…'
  }
  const clean = raw.replace(/[_-]+/g, ' ').trim()
  return clean ? `Using ${clean}…` : 'Working…'
}
