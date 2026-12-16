import { useEffect, useState, useSyncExternalStore } from 'react'
import { api, type AgentKind } from './api'

export type AgentId = AgentKind
export type NamingAgentId = AgentKind
export type ThemeMode = 'dark' | 'light'

export const EFFORT_LABELS = {
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  xhigh: 'XHigh',
  max: 'Max',
  ultra: 'Ultra',
} as const

export type Effort = keyof typeof EFFORT_LABELS
export type EffortSelection = Effort

export const DEFAULT_EFFORT: EffortSelection = 'high'

export type AgentModelSelection = {
  model: string
  effort: EffortSelection
}

export type ModelOption = {
  id: string
  label: string
  effortLevels?: readonly Effort[]
}

type SessionMode = {
  id: string
  label: string
}

export type AgentDef = {
  id: AgentId
  label: string
  color: string
  models: ModelOption[]
  effortLevels: readonly Effort[]
  modes: readonly SessionMode[]
}

const standardEfforts = ['low', 'medium', 'high', 'xhigh', 'max'] as const
const codexEfforts = [...standardEfforts, 'ultra'] as const

const STANDARD_MODES: readonly SessionMode[] = [
  { id: 'read', label: 'Read' },
  { id: 'auto', label: 'Auto' },
  { id: 'unrestricted', label: 'Unrestricted' },
]

export const AGENTS: AgentDef[] = [
  {
    id: 'claude',
    label: 'Claude',
    color: '#e59956',
    effortLevels: standardEfforts,
    modes: STANDARD_MODES,
    models: [
      { id: 'opus', label: 'Opus 5.5' },
      { id: 'sonnet', label: 'Sonnet 5.5' },
      { id: 'haiku', label: 'Haiku 5.5' },
    ],
  },
  {
    id: 'agy',
    label: 'Agy',
    color: '#7aa7ff',
    effortLevels: standardEfforts,
    modes: STANDARD_MODES,
    models: [
      { id: 'gemini-4-neon', label: 'Gemini 4 Neon', effortLevels: ['low', 'medium', 'high', 'xhigh'] },
      { id: 'gemini-4-carbon', label: 'Gemini 4 Carbon', effortLevels: ['low', 'medium', 'high'] },
      { id: 'gemini-4-hydrogen', label: 'Gemini 4 Hydrogen', effortLevels: ['low', 'medium', 'high', 'xhigh'] },
      { id: 'claude-opus-5-5', label: 'Claude Opus 5.5', effortLevels: ['low', 'medium', 'high'] },
      { id: 'claude-sonnet-5-5', label: 'Claude Sonnet 5.5', effortLevels: ['low', 'medium', 'high'] },
      { id: 'gemini-pro-orchestrator-neon', label: 'Orchestrator (Neon)', effortLevels: [] },
      { id: 'gemini-pro-orchestrator', label: 'Orchestrator (Carbon)', effortLevels: [] },
      { id: 'gemini-pro-orchestrator-argon', label: 'Orchestrator (Argon)', effortLevels: [] },
    ],
  },
  {
    id: 'codex',
    label: 'Codex',
    color: '#5cc98f',
    effortLevels: codexEfforts,
    modes: STANDARD_MODES,
    models: [
      { id: 'gpt-6.3-astra', label: 'GPT-6.3-Astra' },
      { id: 'gpt-6.2-sol', label: 'GPT-6.2-Sol' },
      { id: 'gpt-6.2-astra', label: 'GPT-6.2-Astra' },
      { id: 'gpt-6.1-terra', label: 'GPT-6.1 Terra' },
      { id: 'gpt-6.1-sol', label: 'GPT-6.1-Sol' },
      { id: 'gpt-6-astra', label: 'GPT-6-Astra' },
      { id: 'gpt-6-sol', label: 'GPT-6-Sol' },
      { id: 'gpt-6-luna', label: 'GPT-6-Luna', effortLevels: standardEfforts },
      { id: 'gpt-5.6-luna', label: 'GPT-5.6-Luna', effortLevels: standardEfforts },
    ],
  },
]

export type EnabledProviders = Record<AgentId, boolean>

export const DEFAULT_ENABLED_PROVIDERS: EnabledProviders = {
  claude: true,
  agy: true,
  codex: true,
}

export function isProviderEnabled(
  agent: AgentId,
  settings: Pick<LemonSettings, 'enabledProviders'>,
): boolean {
  return settings.enabledProviders[agent] !== false
}

export function getEnabledAgents(settings: Pick<LemonSettings, 'enabledProviders'>): AgentDef[] {
  return AGENTS.filter((a) => isProviderEnabled(a.id, settings))
}

export function getAgentDef(agent: AgentId | string | null | undefined): AgentDef {
  return AGENTS.find((a) => a.id === agent) ?? AGENTS[0]
}

export function getVisibleModels(agent: AgentDef, settings: Pick<LemonSettings, 'hiddenModels'>) {
  const hidden = settings.hiddenModels[agent.id] ?? []
  const models = agent.models.filter((model) => !hidden.includes(model.id))
  return models.length > 0 ? models : agent.models.slice(0, 1)
}

export function getEffortLevels(agent: AgentDef, model?: ModelOption) {
  return model?.effortLevels ?? agent.effortLevels
}

export function resolveEffort(agent: AgentDef, model: ModelOption | undefined, effort: unknown): EffortSelection {
  const levels = getEffortLevels(agent, model)
  if (levels.length === 0) return DEFAULT_EFFORT
  const matched = levels.find((level) => level === effort)
  if (matched) return matched
  return levels.includes(DEFAULT_EFFORT) ? DEFAULT_EFFORT : levels[0]
}

function normalizeModeId(value: unknown): string {
  if (value === 'read' || value === 'plan' || value === 'read-only' || value === 'manual' || value === 'sandbox') {
    return 'read'
  }
  if (value === 'unrestricted') return 'unrestricted'
  return 'auto'
}

export function resolveMode(agent: AgentDef, value: unknown): SessionMode {
  if (agent.modes.length === 0) return { id: 'auto', label: 'Auto' }
  const id = normalizeModeId(value)
  return agent.modes.find((mode) => mode.id === id) ?? agent.modes.find((mode) => mode.id === 'auto') ?? agent.modes[0]
}

export function resolveAgentSelection(
  agent: AgentDef,
  settings: Pick<LemonSettings, 'defaultAgent' | 'defaultModel' | 'defaultEffort' | 'agentModels' | 'hiddenModels'>,
): AgentModelSelection {
  const visible = getVisibleModels(agent, settings)
  const saved = settings.agentModels[agent.id]
  const candidateModelId = saved?.model ?? (settings.defaultAgent === agent.id ? settings.defaultModel : undefined)
  const candidateEffort = saved?.effort ?? (settings.defaultAgent === agent.id ? settings.defaultEffort : DEFAULT_EFFORT)
  const matched = candidateModelId ? visible.find((m) => m.id === candidateModelId) : undefined
  const model = matched ?? visible[0]
  return {
    model: model?.id ?? '',
    effort: resolveEffort(agent, model, matched ? candidateEffort : DEFAULT_EFFORT),
  }
}

export const NAMING_MODELS: Record<NamingAgentId, { id: string; label: string; hint: string }[]> = {
  claude: [
    { id: 'haiku', label: 'Claude Haiku', hint: 'Fastest one-shot naming via claude -p' },
    { id: 'sonnet', label: 'Claude Sonnet 5.5', hint: 'Higher accuracy, slightly slower' },
  ],
  agy: [
    { id: 'gemini-4-carbon-low', label: 'Gemini 4 Carbon (Low)', hint: 'Fastest Gemini 4 naming via agy -p' },
    { id: 'gemini-4-neon-low', label: 'Gemini 4 Neon (Low)', hint: 'Balanced naming via agy -p' },
    { id: 'claude-sonnet-5-5-low', label: 'Claude Sonnet 5.5 (Low)', hint: 'Claude via agy -p' },
  ],
  codex: [
    { id: 'gpt-6.2-mini', label: 'GPT-6.2 Mini', hint: 'Fast one-shot naming via codex exec' },
    { id: 'gpt-6.2-codex', label: 'GPT-6.2 Codex', hint: 'Codex coding model via codex exec' },
  ],
}

export type NamingSettings = {
  enabled: boolean
  agent: NamingAgentId
  model: string
  instructions: string
}

export type LemonSettings = {
  theme: ThemeMode
  defaultAgent: AgentId
  defaultModel: string
  defaultEffort: EffortSelection
  agentModels: Partial<Record<AgentId, AgentModelSelection>>
  defaultModes: Partial<Record<AgentId, string>>
  hiddenModels: Partial<Record<AgentId, string[]>>
  enabledProviders: EnabledProviders
  providersAutoDetected: boolean
  defaultWorktree: boolean
  archiveRemoveWorktree: boolean
  archiveForceRemoveWorktree: boolean
  naming: NamingSettings
}

export const DEFAULT_SETTINGS: LemonSettings = {
  theme: 'dark',
  defaultAgent: 'claude',
  defaultModel: 'sonnet',
  defaultEffort: DEFAULT_EFFORT,
  agentModels: {},
  defaultModes: {},
  hiddenModels: {},
  enabledProviders: { ...DEFAULT_ENABLED_PROVIDERS },
  providersAutoDetected: false,
  defaultWorktree: true,
  archiveRemoveWorktree: false,
  archiveForceRemoveWorktree: false,
  naming: {
    enabled: true,
    agent: 'claude',
    model: 'haiku',
    instructions: '',
  },
}

const STORAGE_KEY = 'lemon.settings.v1'
const listeners = new Set<() => void>()

export type SettingsSyncStatus = {
  state: 'local' | 'loading' | 'saving' | 'synced' | 'error'
  updatedAt: number | null
  error: string | null
}

let syncStatus: SettingsSyncStatus = { state: 'local', updatedAt: null, error: null }
const syncListeners = new Set<() => void>()
let saveTimer: number | undefined
let hydrated = false
let hydrationPromise: Promise<void> | null = null

function setSyncStatus(next: SettingsSyncStatus) {
  syncStatus = next
  for (const fn of syncListeners) fn()
}

function subscribeSync(fn: () => void) {
  syncListeners.add(fn)
  return () => {
    syncListeners.delete(fn)
  }
}

export function useSettingsSync(): SettingsSyncStatus {
  return useSyncExternalStore(
    subscribeSync,
    () => syncStatus,
    () => syncStatus,
  )
}

export function normalizeSettings(parsed: Partial<LemonSettings> | null | undefined): LemonSettings {
  if (!parsed || typeof parsed !== 'object') return DEFAULT_SETTINGS
  const enabledProviders: EnabledProviders = { ...DEFAULT_ENABLED_PROVIDERS }
  const hasExplicitProviders = Boolean(
    parsed.enabledProviders && typeof parsed.enabledProviders === 'object',
  )
  if (hasExplicitProviders) {
    for (const item of AGENTS) {
      const val = parsed.enabledProviders?.[item.id]
      if (typeof val === 'boolean') {
        enabledProviders[item.id] = val
      }
    }
  }
  const providersAutoDetected =
    typeof parsed.providersAutoDetected === 'boolean'
      ? parsed.providersAutoDetected
      : hasExplicitProviders
  const enabledAgents = AGENTS.filter((a) => enabledProviders[a.id] !== false)
  const requestedAgent =
    parsed.defaultAgent && AGENTS.some((a) => a.id === parsed.defaultAgent)
      ? parsed.defaultAgent
      : DEFAULT_SETTINGS.defaultAgent
  const defaultAgent =
    enabledAgents.length === 0 || enabledAgents.some((a) => a.id === requestedAgent)
      ? requestedAgent
      : enabledAgents[0].id
  const agent = AGENTS.find((a) => a.id === defaultAgent)!
  const hiddenModels: LemonSettings['hiddenModels'] = {}
  const defaultModes: LemonSettings['defaultModes'] = {}
  const agentModels: LemonSettings['agentModels'] = {}
  for (const item of AGENTS) {
    const { id, models } = item
    const hidden = parsed.hiddenModels?.[id]
    if (Array.isArray(hidden)) {
      const filtered = models.filter((model) => hidden.includes(model.id)).map((model) => model.id)
      hiddenModels[id] = filtered.length < models.length ? filtered : filtered.slice(1)
    }
    const savedMode = parsed.defaultModes?.[id]
    if (savedMode !== undefined) {
      defaultModes[id] = resolveMode(item, savedMode).id
    }
    const savedSel = parsed.agentModels?.[id]
    if (savedSel && typeof savedSel.model === 'string') {
      const visible = getVisibleModels(item, { hiddenModels })
      const matched = visible.find((m) => m.id === savedSel.model)
      if (matched) {
        agentModels[id] = {
          model: matched.id,
          effort: resolveEffort(item, matched, savedSel.effort),
        }
      }
    }
  }
  const agentSwitched = defaultAgent !== requestedAgent
  const savedModel = agentSwitched
    ? (agentModels[defaultAgent]?.model ?? getVisibleModels(agent, { hiddenModels })[0].id)
    : (parsed.defaultModel ?? DEFAULT_SETTINGS.defaultModel)
  let model = agent.models.find((m) => m.id === savedModel)
  let effort = agentSwitched ? (agentModels[defaultAgent]?.effort ?? DEFAULT_EFFORT) : parsed.defaultEffort
  if (!model && defaultAgent === 'agy') {
    for (const candidate of agent.models) {
      const variant = candidate.effortLevels?.find((level) => savedModel === `${candidate.id}-${level}`)
      if (variant) {
        model = candidate
        effort = variant
        break
      }
    }
  }
  const visibleModels = getVisibleModels(agent, { hiddenModels })
  if (!model || !visibleModels.includes(model)) {
    model = visibleModels[0]
    effort = DEFAULT_EFFORT
  }
  const requestedNamingAgent: NamingAgentId =
    parsed.naming?.agent && parsed.naming.agent in NAMING_MODELS
      ? parsed.naming.agent
      : DEFAULT_SETTINGS.naming.agent
  const theme: ThemeMode = parsed.theme === 'light' ? 'light' : 'dark'
  const namingAgent: NamingAgentId =
    enabledAgents.length === 0 || enabledAgents.some((a) => a.id === requestedNamingAgent)
      ? requestedNamingAgent
      : enabledAgents[0].id
  const namingAgentSwitched = namingAgent !== requestedNamingAgent
  return {
    theme,
    defaultAgent,
    defaultModel: model?.id ?? visibleModels[0].id,
    defaultEffort: resolveEffort(agent, model, effort),
    agentModels,
    defaultModes,
    hiddenModels,
    enabledProviders,
    providersAutoDetected,
    defaultWorktree:
      typeof parsed.defaultWorktree === 'boolean' ? parsed.defaultWorktree : DEFAULT_SETTINGS.defaultWorktree,
    archiveRemoveWorktree:
      typeof parsed.archiveRemoveWorktree === 'boolean'
        ? parsed.archiveRemoveWorktree
        : DEFAULT_SETTINGS.archiveRemoveWorktree,
    archiveForceRemoveWorktree:
      typeof parsed.archiveForceRemoveWorktree === 'boolean'
        ? parsed.archiveForceRemoveWorktree
        : DEFAULT_SETTINGS.archiveForceRemoveWorktree,
    naming: {
      enabled: typeof parsed.naming?.enabled === 'boolean' ? parsed.naming.enabled : DEFAULT_SETTINGS.naming.enabled,
      agent: namingAgent,
      model:
        !namingAgentSwitched && typeof parsed.naming?.model === 'string' && parsed.naming.model.trim()
          ? parsed.naming.model
          : NAMING_MODELS[namingAgent][0].id,
      instructions: typeof parsed.naming?.instructions === 'string' ? parsed.naming.instructions : '',
    },
  }
}

export function loadSettings(): LemonSettings {
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return DEFAULT_SETTINGS
    return normalizeSettings(JSON.parse(raw) as Partial<LemonSettings>)
  } catch {
    return DEFAULT_SETTINGS
  }
}

export function applyTheme(theme: ThemeMode) {
  if (typeof document === 'undefined') return
  const root = document.documentElement
  root.dataset.theme = theme
  root.style.colorScheme = theme
}

export function getCurrentTheme(): ThemeMode {
  return loadSettings().theme
}

function persistLocal(next: LemonSettings) {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next))
  } catch {
  }
  applyTheme(next.theme)
  for (const fn of listeners) fn()
}

function scheduleServerSave(next: LemonSettings) {
  window.clearTimeout(saveTimer)
  setSyncStatus({ state: 'saving', updatedAt: syncStatus.updatedAt, error: null })
  saveTimer = window.setTimeout(() => {
    api
      .saveSettings(next)
      .then((res) => {
        setSyncStatus({ state: 'synced', updatedAt: res.updated_at ?? Date.now(), error: null })
      })
      .catch((e: unknown) => {
        setSyncStatus({
          state: 'error',
          updatedAt: syncStatus.updatedAt,
          error: e instanceof Error ? e.message : 'Failed to sync settings',
        })
      })
  }, 220)
}

export function whenSettingsHydrated(): Promise<void> {
  return hydrationPromise ?? Promise.resolve()
}

export function hydrateSettingsFromServer() {
  if (hydrated) return
  hydrated = true
  setSyncStatus({ state: 'loading', updatedAt: syncStatus.updatedAt, error: null })
  hydrationPromise = api
    .getSettings()
    .then((res) => {
      if (res.settings) {
        const normalized = normalizeSettings(res.settings as Partial<LemonSettings>)
        persistLocal(normalized)
        setSyncStatus({ state: 'synced', updatedAt: res.updated_at, error: null })
        return
      }
      const hasLocal = (() => {
        try {
          return Boolean(localStorage.getItem(STORAGE_KEY))
        } catch {
          return false
        }
      })()
      if (hasLocal) {
        const current = loadSettings()
        api
          .saveSettings(current)
          .then((saved) => setSyncStatus({ state: 'synced', updatedAt: saved.updated_at ?? Date.now(), error: null }))
          .catch(() => setSyncStatus({ state: 'local', updatedAt: null, error: null }))
      } else {
        setSyncStatus({ state: 'synced', updatedAt: null, error: null })
      }
    })
    .catch((e: unknown) => {
      hydrated = false
      setSyncStatus({
        state: 'error',
        updatedAt: syncStatus.updatedAt,
        error: e instanceof Error ? e.message : 'Failed to load server settings',
      })
    })
}

export function saveSettings(next: LemonSettings) {
  const normalized = normalizeSettings({
    ...next,
    agentModels: {
      ...next.agentModels,
      [next.defaultAgent]: { model: next.defaultModel, effort: next.defaultEffort },
    },
  })
  persistLocal(normalized)
  scheduleServerSave(normalized)
}

export function updateSettings(patch: Partial<LemonSettings>) {
  saveSettings({ ...loadSettings(), ...patch })
}

export function setProviderEnabled(agent: AgentId, enabled: boolean) {
  const current = loadSettings()
  saveSettings({
    ...current,
    enabledProviders: {
      ...current.enabledProviders,
      [agent]: enabled,
    },
    providersAutoDetected: true,
  })
}

export function applyDetectedProviders(
  installed: Partial<Record<AgentId, boolean>>,
  opts: { onlyIfUninitialized?: boolean } = {},
): boolean {
  const current = loadSettings()
  if (opts.onlyIfUninitialized && current.providersAutoDetected) {
    return false
  }
  const anyInstalled = AGENTS.some((a) => Boolean(installed[a.id]))
  if (!anyInstalled && opts.onlyIfUninitialized) {
    return false
  }
  const nextEnabled: EnabledProviders = {
    claude: Boolean(installed.claude),
    agy: Boolean(installed.agy),
    codex: Boolean(installed.codex),
  }
  saveSettings({
    ...current,
    enabledProviders: nextEnabled,
    providersAutoDetected: true,
  })
  return true
}

export function useSettings(): [LemonSettings, (next: LemonSettings) => void] {
  const [settings, setSettings] = useState<LemonSettings>(() => loadSettings())

  useEffect(() => {
    const sync = () => {
      const next = loadSettings()
      applyTheme(next.theme)
      setSettings(next)
    }
    listeners.add(sync)
    window.addEventListener('storage', sync)
    return () => {
      listeners.delete(sync)
      window.removeEventListener('storage', sync)
    }
  }, [])

  return [settings, saveSettings]
}

export function useTheme(): ThemeMode {
  const [settings] = useSettings()
  return settings.theme
}
