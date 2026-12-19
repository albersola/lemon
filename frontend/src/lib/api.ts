export type Status = 'working' | 'idle' | 'done' | 'failed'

export type AgentKind = 'claude' | 'codex' | 'agy'

export type SessionInfo = {
  id: string
  agent: AgentKind
  name: string
  command: string
  cwd: string
  project: string | null
  repo: string | null
  branch: string | null
  worktree: string | null
  base_ref: string | null
  status: Status
  running: boolean
  exit_code: number | null
  started_at: number
  last_activity_at: number
  ended_at: number | null
  archived_at: number | null
  external_session_id: string | null
  chat_model: string | null
  chat_effort: string | null
  chat_mode: string | null
}

export type TurnUsage = {
  input_tokens: number
  output_tokens: number
  thinking_tokens: number
  cache_read_tokens: number
  total_tokens: number
}

export type DeniedAction = {
  action: string
  display_name?: string | null
}

export type ChatImageRef = {
  id: string
  media_type: string
}

export type ChatEvent =
  | {
      type: 'user_message'
      turn_id: string
      text: string
      images?: ChatImageRef[]
      model?: string | null
      effort?: string | null
      mode?: string | null
    }
  | {
      type: 'turn_started'
      turn_id: string
      agent: string
      model?: string | null
      effort?: string | null
      mode?: string | null
    }
  | {
      type: 'init'
      turn_id: string
      conversation_id: string
      model?: string | null
      permission_mode?: string | null
    }
  | {
      type: 'thinking_delta'
      turn_id: string
      step_index: number
      text: string
    }
  | {
      type: 'text_delta'
      turn_id: string
      step_index: number
      text: string
    }
  | {
      type: 'tool_call'
      turn_id: string
      step_index: number
      tool_name: string
      parameters: unknown
    }
  | {
      type: 'tool_result'
      turn_id: string
      step_index: number
      tool_name: string
      output?: string | null
      error?: string | null
      duration_seconds?: number | null
    }
  | {
      type: 'turn_done'
      turn_id: string
      status: string
      conversation_id?: string | null
      duration_seconds?: number | null
      usage?: TurnUsage | null
      denied_actions?: DeniedAction[]
    }
  | {
      type: 'error'
      turn_id?: string | null
      message: string
    }

export type StoredChatEvent = {
  seq: number
  ts: number
  event: ChatEvent
}

export type ChatConfig = {
  model: string | null
  effort: string | null
  mode: string | null
  external_session_id: string | null
}

export type ChatWsOut =
  | { type: 'snapshot'; events: StoredChatEvent[]; busy: boolean; config: ChatConfig }
  | { type: 'event'; event: StoredChatEvent }
  | { type: 'status'; busy: boolean; config: ChatConfig }

export type AppEvent =
  | { type: 'snapshot'; sessions: SessionInfo[] }
  | { type: 'created' | 'updated' | 'exited'; session: SessionInfo }
  | { type: 'removed'; id: string }

export type Project = {
  name: string
  path: string
  branch: string | null
  modified: number
}

export type ProjectsResponse = {
  projects: Project[]
  roots: string[]
  home: string
}

export type TreeEntry = {
  name: string
  path: string
  dir: boolean
  symlink: boolean
  size: number
  ignored: boolean
}

export type Tree = { path: string; entries: TreeEntry[]; truncated: boolean }
export type FileKind = 'text' | 'image' | 'pdf' | 'video' | 'audio' | 'binary'
export type FileContent = {
  path: string
  in_cwd: boolean
  size: number
  mime: string
  kind: FileKind
  text: string | null
  too_large: boolean
}

export type QuotaWindow = {
  used_percent: number
  resets_at: number | null
}

export type AgentQuota = {
  agent: AgentKind
  five_hour: QuotaWindow | null
  weekly: QuotaWindow | null
  loading: boolean
  error: string | null
  updated_at: number | null
}

export type SessionContext = {
  agent: AgentKind
  model: string | null
  context_tokens: number
  context_window: number | null
  messages: number
  input_tokens: number
  output_tokens: number
  cache_creation_input_tokens: number
  cache_read_input_tokens: number
  transcript: string
}

export type UsageResponse = {
  agent: AgentKind | null
  session: SessionContext | null
  quotas: AgentQuota[]
}

export type SessionUsageSummary = {
  id: string
  name: string
  project: string | null
  branch: string | null
  status: Status
  running: boolean
  started_at: number
  agent: AgentKind | null
  context: SessionContext | null
}

export type GlobalUsageResponse = {
  quotas: AgentQuota[]
  sessions: SessionUsageSummary[]
}

export type StatsRange = 'today' | '7d' | '30d' | 'all'

export type TokenTotals = {
  sessions: number
  messages: number
  input_tokens: number
  output_tokens: number
  cache_creation_tokens: number
  cache_read_tokens: number
  total_tokens: number
  cache_hit_ratio: number
}

export type AgentStats = {
  agent: AgentKind
  totals: TokenTotals
}

export type ModelStats = {
  agent: AgentKind
  model: string
  totals: TokenTotals
}

export type DayStats = {
  day: string
  total_tokens: number
  input_tokens: number
  output_tokens: number
  cache_tokens: number
  cache_read_tokens: number
  cache_creation_tokens: number
  messages: number
  sessions: number
  by_agent: {
    claude: number
    codex: number
    agy: number
  }
}

export type ProjectStats = {
  project: string
  path: string | null
  totals: TokenTotals
}

export type StatsResponse = {
  range: StatsRange
  generated_at: number
  totals: TokenTotals
  by_agent: AgentStats[]
  by_model: ModelStats[]
  by_day: DayStats[]
  by_project: ProjectStats[]
  lemon_sessions: {
    active: number
    running: number
    archived: number
    total: number
  }
}

export type ChangeStatus = 'A' | 'M' | 'D' | 'R' | '?'
export type Change = {
  path: string
  old_path?: string
  status: ChangeStatus
  additions: number
  deletions: number
  binary: boolean
}
export type DiffBase = 'head' | 'fork'
export type FileDiff = { path: string; diff: string | null; binary: boolean; too_large: boolean }

export type CommandSource = 'builtin' | 'session' | 'project' | 'user' | 'skill'

export type SlashCommand = {
  name: string
  description: string
  argument_hint?: string | null
  source: CommandSource
  takes_args: boolean
}

export type CommandsResponse = {
  agent: AgentKind
  commands: SlashCommand[]
}

export type Health = { version: string; running: number }

export type LemonUpdateJob = { state: 'running' | 'failed'; log: string | null }

export type LemonUpdateStatus = {
  enabled: boolean
  current_version: string
  latest_version: string | null
  update_available: boolean
  release_url: string | null
  published_at: string | null
  checked_at: number | null
  error: string | null
  can_self_update: boolean
  manual_command: string
  job: LemonUpdateJob | null
}

export type ProviderInfo = {
  id: AgentKind
  installed: boolean
  path: string | null
  install_method: string | null
  version: string | null
  raw_version: string | null
  latest_version: string | null
  update_available: boolean
  busy: boolean
  error: string | null
  checked_at: number | null
}

export type ProvidersResponse = {
  providers: ProviderInfo[]
  updates_available: number
  checked_at: number | null
}

export type ProviderActionResponse = {
  provider: ProviderInfo
  action: string
  previous_version: string | null
  output: string
}

export class ApiError extends Error {
  status: number
  constructor(status: number, message: string) {
    super(message)
    this.status = status
  }
}

export type AuthProblem = 'login' | 'unconfigured'

let onAuthProblem: (problem: AuthProblem) => void = () => {}
export function setAuthProblemHandler(fn: (problem: AuthProblem) => void) {
  onAuthProblem = fn
}

/** The server answers 503 + `x-lemon-auth: not-configured` while LEMON_TOKEN is unset. */
export function isAuthNotConfigured(res: Response): boolean {
  return res.status === 503 && res.headers.get('x-lemon-auth') === 'not-configured'
}

async function request<T>(method: string, url: string, body?: unknown): Promise<T> {
  const res = await fetch(url, {
    method,
    headers: body === undefined ? undefined : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  if (!res.ok) {
    if (isAuthNotConfigured(res)) onAuthProblem('unconfigured')
    else if (res.status === 401 && url !== '/api/login') onAuthProblem('login')
    throw new ApiError(res.status, (await res.text()) || res.statusText)
  }
  if (res.status === 204) return undefined as T
  return res.json()
}

const q = (path: string) => `path=${encodeURIComponent(path)}`

export const api = {
  me: () => request<{ auth_required: boolean }>('GET', '/api/me'),
  health: () => request<Health>('GET', '/api/health'),
  lemonUpdate: (refresh = false) =>
    request<LemonUpdateStatus>('GET', `/api/update${refresh ? '?refresh=true' : ''}`),
  startLemonUpdate: () => request<LemonUpdateStatus>('POST', '/api/update'),
  login: (token: string) => request<void>('POST', '/api/login', { token }),
  getSettings: () =>
    request<{ settings: Record<string, unknown> | null; updated_at: number | null }>('GET', '/api/settings'),
  saveSettings: (settings: unknown) =>
    request<{ settings: Record<string, unknown> | null; updated_at: number | null }>('PUT', '/api/settings', {
      settings,
    }),
  providers: (refresh = false) =>
    request<ProvidersResponse>('GET', `/api/providers${refresh ? '?refresh=true' : ''}`),
  installProvider: (agent: AgentKind) =>
    request<ProviderActionResponse>('POST', `/api/providers/${agent}/install`),
  updateProvider: (agent: AgentKind) =>
    request<ProviderActionResponse>('POST', `/api/providers/${agent}/update`),
  projects: () => request<ProjectsResponse>('GET', '/api/projects'),
  commands: (agent: AgentKind, cwd?: string | null) =>
    request<CommandsResponse>(
      'GET',
      `/api/commands?agent=${encodeURIComponent(agent)}${cwd ? `&cwd=${encodeURIComponent(cwd)}` : ''}`,
    ),
  sessionCommands: (id: string) => request<CommandsResponse>('GET', `/api/sessions/${id}/commands`),
  createProject: (req: { name: string; root?: string; git_init?: boolean }) =>
    request<Project>('POST', '/api/projects', req),
  createSession: (req: {
    agent: AgentKind
    chat_model?: string
    chat_effort?: string
    chat_mode?: string
    project?: string
    worktree?: string
    auto_worktree?: boolean
    name?: string
    prompt?: string
    images?: { media_type: string; data: string }[]
    naming?: {
      enabled: boolean
      agent: string
      model?: string
      effort?: string
      instructions?: string
    }
  }) => request<SessionInfo>('POST', '/api/sessions', req),
  renameSession: (id: string, name: string) => request<SessionInfo>('PATCH', `/api/sessions/${id}`, { name }),
  archiveSession: (id: string, opts: { worktree?: boolean; force?: boolean } = {}) =>
    request<SessionInfo>(
      'POST',
      `/api/sessions/${id}/archive?worktree=${!!opts.worktree}&force=${!!opts.force}`,
    ),
  unarchiveSession: (id: string) => request<SessionInfo>('POST', `/api/sessions/${id}/unarchive`),
  deleteSession: (id: string, opts: { worktree?: boolean; force?: boolean } = {}) =>
    request<void>(
      'DELETE',
      `/api/sessions/${id}?worktree=${!!opts.worktree}&force=${!!opts.force}`,
    ),
  tree: (id: string, path: string) => request<Tree>('GET', `/api/sessions/${id}/tree?${q(path)}`),
  file: (id: string, path: string) => request<FileContent>('GET', `/api/sessions/${id}/file?${q(path)}`),
  usage: (id: string, refresh = false) =>
    request<UsageResponse>('GET', `/api/sessions/${id}/usage${refresh ? '?refresh=true' : ''}`),
  globalUsage: (refresh = false) =>
    request<GlobalUsageResponse>('GET', `/api/usage${refresh ? '?refresh=true' : ''}`),
  stats: (range: StatsRange = '7d') => {
    const tz = new Date().getTimezoneOffset()
    return request<StatsResponse>('GET', `/api/stats?range=${encodeURIComponent(range)}&tz=${tz}`)
  },
  changes: (id: string, base: DiffBase) => request<Change[]>('GET', `/api/sessions/${id}/changes?base=${base}`),
  diff: (id: string, c: Pick<Change, 'path' | 'old_path'>, base: DiffBase) =>
    request<FileDiff>(
      'GET',
      `/api/sessions/${id}/diff?${q(c.path)}&base=${base}${c.old_path ? `&old_path=${encodeURIComponent(c.old_path)}` : ''}`,
    ),
}

export function formatSize(n: number) {
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`
  return `${(n / 1024 / 1024).toFixed(1)} MB`
}

export function rawFileUrl(id: string, path: string, download = false) {
  return `/api/sessions/${id}/raw?${q(path)}${download ? '&download=1' : ''}`
}

export function attachmentUrl(sessionId: string, imageId: string) {
  return `/api/sessions/${sessionId}/attachments/${encodeURIComponent(imageId)}`
}

export function wsUrl(path: string) {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws'
  return `${proto}://${location.host}${path}`
}
