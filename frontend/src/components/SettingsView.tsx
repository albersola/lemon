import { useState, type ReactNode } from 'react'
import { AgentModelPicker } from './AgentModelPicker'
import { PermissionModeSegmented } from './PermissionModePicker'
import { ProvidersSettingsSection } from './ProvidersSettingsSection'
import { LemonUpdateSettingsSection } from './LemonUpdate'
import { useLemonUpdate } from '../hooks/useLemonUpdate'
import { UsageView } from './UsageView'
import { useProviderUpdates } from '../hooks/useProviders'
import {
  AGENTS,
  DEFAULT_EFFORT,
  DEFAULT_NAMING_EFFORT,
  EFFORT_LABELS,
  getAgentDef,
  getDefaultNamingSelection,
  getEffortLevels,
  getEnabledAgents,
  getVisibleModels,
  resolveAgentSelection,
  resolveEffort,
  resolveMode,
  useSettings,
  type AgentDef,
  type AgentId,
  type NamingAgentId,
  type ThemeMode,
} from '../lib/settings'

export type SettingsSection =
  | 'appearance'
  | 'sessions'
  | 'providers'
  | 'permissions'
  | 'naming'
  | 'models'
  | 'updates'
  | 'usage'
  | 'stats'

type NavItem = {
  id: SettingsSection
  label: string
  description: string
  icon: ReactNode
}

const NAV_GROUPS: { title: string; items: NavItem[] }[] = [
  {
    title: 'General',
    items: [
      {
        id: 'appearance',
        label: 'Appearance',
        description: 'Choose the visual theme for the workspace, code blocks, and terminal.',
        icon: <ThemeIcon />,
      },
      {
        id: 'sessions',
        label: 'Sessions',
        description: 'Default provider, model, reasoning effort, git workspace mode, and global instructions for new sessions.',
        icon: <SessionsIcon />,
      },
      {
        id: 'updates',
        label: 'Updates',
        description: 'Your Lemon version and new releases published on GitHub.',
        icon: <UpdateIcon />,
      },
    ],
  },
  {
    title: 'Agents',
    items: [
      {
        id: 'providers',
        label: 'Providers',
        description: 'Detect installed CLIs, choose which providers are enabled, and install or update them.',
        icon: <ProvidersIcon />,
      },
      {
        id: 'permissions',
        label: 'Permissions',
        description: 'Default approval and sandbox execution policy applied per CLI provider.',
        icon: <ShieldIcon />,
      },
      {
        id: 'naming',
        label: 'Auto-naming',
        description: 'Automatic session title and semantic git branch generation via fast CLI one-shot.',
        icon: <SparkleIcon />,
      },
      {
        id: 'models',
        label: 'Visible models',
        description: 'Control which models appear in the model picker for each provider.',
        icon: <ModelsIcon />,
      },
    ],
  },
  {
    title: 'Activity',
    items: [
      {
        id: 'usage',
        label: 'Quotas',
        description: 'Live 5h and weekly quotas across agents, plus active session context.',
        icon: <UsageIcon />,
      },
      {
        id: 'stats',
        label: 'Stats',
        description: 'Aggregated token and conversation history across local agent transcripts.',
        icon: <StatsIcon />,
      },
    ],
  },
]

const ALL_NAV_ITEMS = NAV_GROUPS.flatMap((g) => g.items)

/** Keeps the whole settings blob well under the server's 64 KiB limit. */
const GLOBAL_INSTRUCTIONS_MAX_LENGTH = 16_000

type Props = {
  routePage: 'settings' | 'usage' | 'stats'
  onNavigatePage: (page: 'settings' | 'usage' | 'stats') => void
  onBack: () => void
  onSelectSession: (id: string) => void
}

export function SettingsView({ routePage, onNavigatePage, onBack, onSelectSession }: Props) {
  const [settings, setSettings] = useSettings()
  const providerUpdates = useProviderUpdates()
  const lemonUpdate = useLemonUpdate()
  const [settingsTab, setSettingsTab] = useState<Exclude<SettingsSection, 'usage' | 'stats'>>('appearance')

  const section: SettingsSection =
    routePage === 'usage' ? 'usage' : routePage === 'stats' ? 'stats' : settingsTab

  function selectSection(next: SettingsSection) {
    if (next === 'usage' || next === 'stats') {
      onNavigatePage(next)
    } else {
      setSettingsTab(next)
      if (routePage !== 'settings') onNavigatePage('settings')
    }
  }

  const activeNav = ALL_NAV_ITEMS.find((item) => item.id === section) ?? ALL_NAV_ITEMS[0]
  const enabledAgents = getEnabledAgents(settings)
  const activeAgents = enabledAgents.length > 0 ? enabledAgents : AGENTS
  const namingAgentDef = getAgentDef(settings.naming.agent)
  const namingModel =
    namingAgentDef.models.find((m) => m.id === settings.naming.model) ?? namingAgentDef.models[0]
  const hasNamingEffort = getEffortLevels(namingAgentDef, namingModel).length > 0
  const resolvedNamingEffort = resolveEffort(
    namingAgentDef,
    namingModel,
    settings.naming.effort,
    DEFAULT_NAMING_EFFORT,
  )
  const fastNamingDefault = getDefaultNamingSelection(namingAgentDef)
  const isFastNamingDefault =
    namingModel?.id === fastNamingDefault.model &&
    (!hasNamingEffort || resolvedNamingEffort === fastNamingDefault.effort)
  const namingPreview = `${namingAgentDef.label} · ${namingModel?.label ?? ''}${
    hasNamingEffort ? ` (${EFFORT_LABELS[resolvedNamingEffort]})` : ''
  }`
  const defaultAgentDef = getAgentDef(settings.defaultAgent)
  const defaultAgentModels = getVisibleModels(defaultAgentDef, settings)
  const defaultModel = defaultAgentModels.find((m) => m.id === settings.defaultModel) ?? defaultAgentModels[0]
  const defaultMode = resolveMode(defaultAgentDef, settings.defaultModes[defaultAgentDef.id])
  const hasDefaultEffort = getEffortLevels(defaultAgentDef, defaultModel).length > 0
  const resolvedDefaultEffort = resolveEffort(defaultAgentDef, defaultModel, settings.defaultEffort)

  const launchPreview = `${defaultAgentDef.label} · ${defaultModel?.label ?? ''}${
    hasDefaultEffort ? ` (${EFFORT_LABELS[resolvedDefaultEffort]})` : ''
  } · ${defaultMode.label}`

  function setTheme(theme: ThemeMode) {
    setSettings({ ...settings, theme })
  }

  function setNamingAgent(agent: NamingAgentId) {
    const sel = getDefaultNamingSelection(agent)
    setSettings({
      ...settings,
      naming: {
        ...settings.naming,
        agent,
        model: sel.model,
        effort: sel.effort,
      },
    })
  }

  function setNamingModel(nextModelId: string) {
    const model = namingAgentDef.models.find((m) => m.id === nextModelId)
    setSettings({
      ...settings,
      naming: {
        ...settings.naming,
        model: nextModelId,
        effort: resolveEffort(namingAgentDef, model, settings.naming.effort, DEFAULT_NAMING_EFFORT),
      },
    })
  }

  function setNamingEffort(nextEffort: string) {
    setSettings({
      ...settings,
      naming: {
        ...settings.naming,
        effort: resolveEffort(namingAgentDef, namingModel, nextEffort, DEFAULT_NAMING_EFFORT),
      },
    })
  }

  function resetNamingToFastDefault() {
    setSettings({
      ...settings,
      naming: {
        ...settings.naming,
        model: fastNamingDefault.model,
        effort: fastNamingDefault.effort,
      },
    })
  }

  function setDefaultAgent(agent: AgentId) {
    const def = AGENTS.find((a) => a.id === agent)!
    const sel = resolveAgentSelection(def, settings)
    setSettings({
      ...settings,
      defaultAgent: agent,
      defaultModel: sel.model,
      defaultEffort: sel.effort,
    })
  }

  function setDefaultModel(nextModelId: string) {
    const model = defaultAgentModels.find((m) => m.id === nextModelId)
    setSettings({
      ...settings,
      defaultModel: nextModelId,
      defaultEffort: resolveEffort(defaultAgentDef, model, settings.defaultEffort),
    })
  }

  function setDefaultEffort(nextEffort: string) {
    setSettings({
      ...settings,
      defaultEffort: resolveEffort(defaultAgentDef, defaultModel, nextEffort),
    })
  }

  function setModelVisibility(agent: AgentDef, modelId: string, visible: boolean) {
    const hidden = settings.hiddenModels[agent.id] ?? []
    const nextHidden = visible ? hidden.filter((id) => id !== modelId) : [...hidden, modelId]
    const next = {
      ...settings,
      hiddenModels: {
        ...settings.hiddenModels,
        [agent.id]: nextHidden,
      },
    }
    if (!visible && settings.defaultAgent === agent.id && settings.defaultModel === modelId) {
      const fallbackModel = getVisibleModels(agent, next)[0]
      next.defaultModel = fallbackModel.id
      next.defaultEffort = resolveEffort(agent, fallbackModel, DEFAULT_EFFORT)
    }
    setSettings(next)
  }

  const navBadge = (id: SettingsSection): string | null => {
    if (id === 'appearance') return settings.theme === 'light' ? 'Light' : 'Dark'
    if (id === 'providers' && providerUpdates.updatesCount > 0) return String(providerUpdates.updatesCount)
    if (id === 'updates' && lemonUpdate.available) return lemonUpdate.status?.latest_version ?? null
    if (id === 'naming') return settings.naming.enabled ? 'On' : 'Off'
    return null
  }

  const isWide = section === 'usage' || section === 'stats'

  return (
    <div className="settings-layout">
      <aside className="settings-nav" aria-label="Settings sections">
        <div className="settings-nav-top">
          <button
            type="button"
            className="settings-back-btn"
            onClick={onBack}
            title="Return to workspace"
          >
            <BackIcon />
            <span>Back to workspace</span>
          </button>
        </div>

        <div className="settings-nav-head">
          <h2>Settings</h2>
        </div>

        <nav className="settings-nav-groups" role="tablist" aria-orientation="vertical">
          {NAV_GROUPS.map((group) => (
            <div key={group.title} className="settings-nav-group">
              <div className="settings-nav-group-title">{group.title}</div>
              {group.items.map((item) => {
                const active = item.id === section
                const badge = navBadge(item.id)
                const isUpdateBadge =
                  (item.id === 'providers' && providerUpdates.updatesCount > 0) ||
                  (item.id === 'updates' && lemonUpdate.available)
                return (
                  <button
                    key={item.id}
                    type="button"
                    role="tab"
                    aria-selected={active}
                    className={`settings-nav-item ${active ? 'active' : ''}`}
                    onClick={() => selectSection(item.id)}
                  >
                    <span className="settings-nav-icon">{item.icon}</span>
                    <span className="settings-nav-label">{item.label}</span>
                    {badge && (
                      <span className={`settings-nav-badge ${isUpdateBadge ? 'accent' : ''}`}>
                        {badge}
                      </span>
                    )}
                  </button>
                )
              })}
            </div>
          ))}
        </nav>
      </aside>

      <div className="settings-content" role="tabpanel" aria-label={activeNav.label}>
        <div className={`settings-panel ${isWide ? 'wide' : ''}`}>
          {section === 'usage' || section === 'stats' ? (
            <UsageView
              tab={section}
              embedded
              onSelectSession={onSelectSession}
            />
          ) : (
            <>
              <header className="settings-section-head">
                <div>
                  <h3>{activeNav.label}</h3>
                  <p className="muted">{activeNav.description}</p>
                </div>
              </header>

              {section === 'appearance' && (
                <section className="settings-card">
                  <div className="settings-card-head">
                    <div>
                      <h4>Theme</h4>
                      <p className="muted">
                        Switch between dark and light interface themes. Applies instantly to chat, syntax highlighting, diffs, and terminal.
                      </p>
                    </div>
                  </div>

                  <div className="settings-fields">
                    <div className="theme-grid" role="radiogroup" aria-label="Interface theme">
                      <button
                        type="button"
                        role="radio"
                        aria-checked={settings.theme === 'dark'}
                        className={`theme-card ${settings.theme === 'dark' ? 'active' : ''}`}
                        onClick={() => setTheme('dark')}
                      >
                        <div className="theme-preview theme-preview-dark" aria-hidden="true">
                          <div className="tp-sidebar">
                            <span className="tp-brand" />
                            <span className="tp-line active" />
                            <span className="tp-line" />
                            <span className="tp-line short" />
                          </div>
                          <div className="tp-main">
                            <span className="tp-bubble user" />
                            <span className="tp-bubble bot" />
                            <span className="tp-composer" />
                          </div>
                        </div>
                        <div className="theme-card-foot">
                          <div className="theme-card-meta">
                            <span className="theme-card-title">
                              <MoonIcon />
                              Dark
                            </span>
                            <span className="muted">Low-glare dark workspace</span>
                          </div>
                          <span className="theme-card-check" aria-hidden="true">
                            {settings.theme === 'dark' ? '✓' : ''}
                          </span>
                        </div>
                      </button>

                      <button
                        type="button"
                        role="radio"
                        aria-checked={settings.theme === 'light'}
                        className={`theme-card ${settings.theme === 'light' ? 'active' : ''}`}
                        onClick={() => setTheme('light')}
                      >
                        <div className="theme-preview theme-preview-light" aria-hidden="true">
                          <div className="tp-sidebar">
                            <span className="tp-brand" />
                            <span className="tp-line active" />
                            <span className="tp-line" />
                            <span className="tp-line short" />
                          </div>
                          <div className="tp-main">
                            <span className="tp-bubble user" />
                            <span className="tp-bubble bot" />
                            <span className="tp-composer" />
                          </div>
                        </div>
                        <div className="theme-card-foot">
                          <div className="theme-card-meta">
                            <span className="theme-card-title">
                              <SunIcon />
                              Light
                            </span>
                            <span className="muted">Crisp daylight workspace</span>
                          </div>
                          <span className="theme-card-check" aria-hidden="true">
                            {settings.theme === 'light' ? '✓' : ''}
                          </span>
                        </div>
                      </button>
                    </div>
                  </div>
                </section>
              )}

              {section === 'sessions' && (
                <>
                  <section className="settings-card">
                    <div className="settings-card-head">
                      <div>
                        <h4>New session defaults</h4>
                        <p className="muted">
                          Choose the default provider, model, reasoning effort, and git workspace mode.
                        </p>
                      </div>
                    </div>

                    <div className="settings-fields">
                      <div className="setting-row">
                        <div className="setting-label">
                          <span>Default provider, model &amp; effort</span>
                          <span className="muted">Preselected whenever you create a new session</span>
                        </div>
                        <AgentModelPicker
                          agent={settings.defaultAgent}
                          modelId={settings.defaultModel}
                          effort={resolvedDefaultEffort}
                          hiddenModels={settings.hiddenModels}
                          enabledProviders={settings.enabledProviders}
                          allowAgentSwitch
                          direction="auto"
                          align="right"
                          onSelectAgent={setDefaultAgent}
                          onSelectModel={setDefaultModel}
                          onSelectEffort={setDefaultEffort}
                        />
                      </div>

                      <div className="setting-row">
                        <div className="setting-label">
                          <span>Create git worktree by default</span>
                          <span className="muted">Isolate every new repo session in its own branch and folder</span>
                        </div>
                        <label className="switch">
                          <input
                            type="checkbox"
                            checked={settings.defaultWorktree}
                            onChange={(e) => setSettings({ ...settings, defaultWorktree: e.target.checked })}
                          />
                          <span className="switch-track" />
                        </label>
                      </div>

                      <div className="settings-preview-box">
                        <span className="settings-preview-lbl">Launch preview</span>
                        <code>{launchPreview}</code>
                      </div>
                    </div>
                  </section>

                  <section className="settings-card">
                    <div className="settings-card-head">
                      <div>
                        <h4>Global instructions</h4>
                        <p className="muted">
                          Instructions sent to every agent, whatever the provider. Use them instead of maintaining
                          CLAUDE.md, AGENTS.md or similar files per tool.
                        </p>
                      </div>
                    </div>

                    <div className="settings-fields">
                      <div className="setting-row stack">
                        <textarea
                          rows={6}
                          maxLength={GLOBAL_INSTRUCTIONS_MAX_LENGTH}
                          aria-label="Global instructions for all providers"
                          placeholder={'e.g. "Always answer in Spanish. Use pnpm, never npm. Do not commit unless asked."'}
                          value={settings.globalInstructions}
                          onChange={(e) => setSettings({ ...settings, globalInstructions: e.target.value })}
                        />
                      </div>
                    </div>
                  </section>

                  <section className="settings-card">
                    <div className="settings-card-head">
                      <div>
                        <h4>Archiving</h4>
                        <p className="muted">
                          Idle sessions archive in one click. Confirmation is only shown while a turn is running.
                        </p>
                      </div>
                    </div>

                    <div className="settings-fields">
                      <div className="setting-row">
                        <div className="setting-label">
                          <span>Remove git worktree on archive</span>
                          <span className="muted">Automatically delete the worktree folder when archiving (the branch is kept)</span>
                        </div>
                        <label className="switch">
                          <input
                            type="checkbox"
                            checked={settings.archiveRemoveWorktree}
                            onChange={(e) =>
                              setSettings({
                                ...settings,
                                archiveRemoveWorktree: e.target.checked,
                                archiveForceRemoveWorktree: e.target.checked ? settings.archiveForceRemoveWorktree : false,
                              })
                            }
                          />
                          <span className="switch-track" />
                        </label>
                      </div>

                      <div className={`setting-row ${settings.archiveRemoveWorktree ? '' : 'dimmed-row'}`}>
                        <div className="setting-label">
                          <span>Force-remove worktrees with uncommitted changes</span>
                          <span className="muted">Discard local edits instead of asking when archiving a dirty worktree</span>
                        </div>
                        <label className="switch">
                          <input
                            type="checkbox"
                            disabled={!settings.archiveRemoveWorktree}
                            checked={settings.archiveRemoveWorktree && settings.archiveForceRemoveWorktree}
                            onChange={(e) =>
                              setSettings({ ...settings, archiveForceRemoveWorktree: e.target.checked })
                            }
                          />
                          <span className="switch-track" />
                        </label>
                      </div>
                    </div>
                  </section>
                </>
              )}

              {section === 'providers' && <ProvidersSettingsSection />}

              {section === 'updates' && <LemonUpdateSettingsSection />}

              {section === 'permissions' && (
                <section className="settings-card">
                  <div className="settings-card-head">
                    <div>
                      <h4>Permission modes by provider</h4>
                      <p className="muted">Default approval &amp; sandbox policy applied per CLI agent.</p>
                    </div>
                  </div>

                  <div className="settings-fields">
                    {activeAgents.map((a) => {
                      const currentMode = resolveMode(a, settings.defaultModes[a.id])
                      return (
                        <div key={a.id} className="setting-row">
                          <div className="setting-label">
                            <span className="setting-agent-title">
                              <span className="agent-dot" style={{ background: a.color }} />
                              {a.label}
                            </span>
                            <span className="muted">Default execution mode for {a.label} sessions</span>
                          </div>
                          <PermissionModeSegmented
                            modes={a.modes}
                            value={currentMode.id}
                            ariaLabel={`${a.label} default mode`}
                            onChange={(nextMode) =>
                              setSettings({
                                ...settings,
                                defaultModes: { ...settings.defaultModes, [a.id]: nextMode },
                              })
                            }
                          />
                        </div>
                      )
                    })}
                  </div>
                </section>
              )}

              {section === 'naming' && (
                <section className="settings-card">
                  <div className="settings-card-head">
                    <div>
                      <h4>Auto-naming (session title &amp; branch)</h4>
                      <p className="muted">
                        Calls a fast CLI one-shot to derive a short descriptive title and semantic git branch name (including on the first message of a new Web Chat).
                      </p>
                    </div>
                    <label className="switch" title="Enable CLI auto-naming">
                      <input
                        type="checkbox"
                        checked={settings.naming.enabled}
                        onChange={(e) =>
                          setSettings({
                            ...settings,
                            naming: { ...settings.naming, enabled: e.target.checked },
                          })
                        }
                      />
                      <span className="switch-track" />
                    </label>
                  </div>

                  <div className={`settings-fields ${settings.naming.enabled ? '' : 'dimmed'}`}>
                    <div className="setting-row">
                      <div className="setting-label">
                        <span>Provider, model &amp; effort</span>
                        <span className="muted">
                          Uses all registered models; switching provider picks its lightweight model at Low effort
                        </span>
                      </div>
                      <AgentModelPicker
                        agent={settings.naming.agent}
                        modelId={settings.naming.model}
                        effort={resolvedNamingEffort}
                        hiddenModels={settings.hiddenModels}
                        enabledProviders={settings.enabledProviders}
                        allowAgentSwitch
                        ignoreHiddenModels
                        highlightFast
                        defaultEffort={DEFAULT_NAMING_EFFORT}
                        direction="auto"
                        align="right"
                        disabled={!settings.naming.enabled}
                        onSelectAgent={setNamingAgent}
                        onSelectModel={setNamingModel}
                        onSelectEffort={setNamingEffort}
                      />
                    </div>

                    <div className="settings-preview-box">
                      <span className="settings-preview-lbl">Naming preview</span>
                      <div className="settings-preview-right">
                        <code>{namingPreview}</code>
                        {isFastNamingDefault ? (
                          <span className="amp-fast-badge">Fast default</span>
                        ) : (
                          <button
                            type="button"
                            className="settings-link-btn"
                            disabled={!settings.naming.enabled}
                            onClick={resetNamingToFastDefault}
                          >
                            Use fast default
                          </button>
                        )}
                      </div>
                    </div>

                    <div className="setting-row stack">
                      <div className="setting-label">
                        <span>Extra naming instructions</span>
                        <span className="muted">Optional rules appended to the naming prompt (e.g. language, ticket prefix)</span>
                      </div>
                      <textarea
                        rows={3}
                        disabled={!settings.naming.enabled}
                        placeholder='e.g. "Write titles in Spanish, keep branch names in English with feat/ or fix/"'
                        value={settings.naming.instructions}
                        onChange={(e) =>
                          setSettings({
                            ...settings,
                            naming: { ...settings.naming, instructions: e.target.value },
                          })
                        }
                      />
                    </div>
                  </div>
                </section>
              )}

              {section === 'models' && (
                <section className="settings-card">
                  <div className="settings-card-head">
                    <div>
                      <h4>Visible models</h4>
                      <p className="muted">Toggle which models appear in the model picker. At least one stays enabled per provider.</p>
                    </div>
                  </div>

                  <div className="settings-fields">
                    {activeAgents.filter((agent) => agent.models.length > 0).map((agent) => {
                      const visibleModels = getVisibleModels(agent, settings)
                      return (
                        <div key={agent.id} className="settings-model-section">
                          <div className="settings-model-section-head">
                            <span className="agent-dot" style={{ background: agent.color }} />
                            <span>{agent.label}</span>
                            <span className="muted">
                              {visibleModels.length}/{agent.models.length}
                            </span>
                          </div>
                          <div className="settings-model-chips">
                            {agent.models.map((model) => {
                              const visible = visibleModels.includes(model)
                              const locked = visible && visibleModels.length === 1
                              return (
                                <button
                                  key={model.id}
                                  type="button"
                                  className={`model-toggle-chip ${visible ? 'on' : ''}`}
                                  disabled={locked}
                                  aria-pressed={visible}
                                  onClick={() => setModelVisibility(agent, model.id, !visible)}
                                  title={locked ? 'At least one model must stay visible' : `${visible ? 'Hide' : 'Show'} ${model.label}`}
                                >
                                  <span className="model-toggle-check">{visible ? '✓' : '+'}</span>
                                  <span>{model.label}</span>
                                </button>
                              )
                            })}
                          </div>
                        </div>
                      )
                    })}
                  </div>
                </section>
              )}
            </>
          )}
        </div>
      </div>
    </div>
  )
}

function BackIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path d="M15 6l-6 6 6 6" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function UpdateIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path d="M12 4v11M7 10l5 5 5-5M5 20h14" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function ThemeIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <circle cx="12" cy="12" r="9" stroke="currentColor" strokeWidth="1.8" />
      <path d="M12 3a9 9 0 0 1 0 18V3Z" fill="currentColor" opacity="0.85" />
    </svg>
  )
}

function SessionsIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path d="M4 7h16M4 12h16M4 17h10" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" />
      <circle cx="9" cy="7" r="2" fill="currentColor" />
      <circle cx="15" cy="12" r="2" fill="currentColor" />
    </svg>
  )
}

function ProvidersIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M5 7l4 4-4 4M11 15h8"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <rect x="2.5" y="4" width="19" height="16" rx="2.5" stroke="currentColor" strokeWidth="1.6" />
    </svg>
  )
}

function ShieldIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M12 3l7 3v5c0 4.5-3 8.2-7 9.8-4-1.6-7-5.3-7-9.8V6l7-3Z"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function SparkleIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M12 3l1.8 5.2L19 10l-5.2 1.8L12 17l-1.8-5.2L5 10l5.2-1.8L12 3Z"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
      <path d="M19 16v3M20.5 17.5h-3" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" />
    </svg>
  )
}

function ModelsIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="4" y="4" width="6.5" height="6.5" rx="1.5" stroke="currentColor" strokeWidth="1.8" />
      <rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5" stroke="currentColor" strokeWidth="1.8" />
      <rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5" stroke="currentColor" strokeWidth="1.8" />
      <rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5" stroke="currentColor" strokeWidth="1.8" />
    </svg>
  )
}

function UsageIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M12 3a9 9 0 1 0 9 9"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M12 12l5-5"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <circle cx="12" cy="12" r="1.5" fill="currentColor" />
    </svg>
  )
}

function StatsIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M4 19V11M10 19V5M16 19v-8M22 19v-5"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function MoonIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5Z"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function SunIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <circle cx="12" cy="12" r="4" stroke="currentColor" strokeWidth="1.8" />
      <path
        d="M12 2.5v2M12 19.5v2M4.5 12h-2M21.5 12h-2M5.6 5.6l1.4 1.4M17 17l1.4 1.4M18.4 5.6 17 7M7 17l-1.4 1.4"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
      />
    </svg>
  )
}
