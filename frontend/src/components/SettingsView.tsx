import { AgentModelPicker } from './AgentModelPicker'
import { ProvidersSettingsSection } from './ProvidersSettingsSection'
import {
  AGENTS,
  DEFAULT_SETTINGS,
  EFFORT_LABELS,
  NAMING_MODELS,
  getAgentDef,
  getEnabledAgents,
  getVisibleModels,
  isProviderEnabled,
  resolveAgentSelection,
  resolveEffort,
  resolveMode,
  useSettings,
  useSettingsSync,
  type AgentDef,
  type AgentId,
  type NamingAgentId,
} from '../lib/settings'

const NAMING_AGENTS: { id: NamingAgentId; label: string; color: string }[] = [
  { id: 'claude', label: 'Claude', color: '#e59956' },
  { id: 'agy', label: 'Agy', color: '#7aa7ff' },
  { id: 'codex', label: 'Codex', color: '#5cc98f' },
]

export function SettingsView() {
  const [settings, setSettings] = useSettings()
  const sync = useSettingsSync()
  const enabledAgents = getEnabledAgents(settings)
  const activeAgents = enabledAgents.length > 0 ? enabledAgents : AGENTS
  const activeNamingAgents = NAMING_AGENTS.filter(
    (a) => enabledAgents.length === 0 || isProviderEnabled(a.id, settings),
  )
  const namingModels = NAMING_MODELS[settings.naming.agent]
  const defaultAgentDef = getAgentDef(settings.defaultAgent)
  const defaultAgentModels = getVisibleModels(defaultAgentDef, settings)
  const defaultModel = defaultAgentModels.find((m) => m.id === settings.defaultModel) ?? defaultAgentModels[0]
  const defaultMode = resolveMode(defaultAgentDef, settings.defaultModes[defaultAgentDef.id])

  const effectiveEffortVal =
    settings.defaultEffort === 'default'
      ? (defaultModel?.defaultVariant ?? 'default')
      : settings.defaultEffort

  const launchPreview = `${defaultAgentDef.label} · ${defaultModel?.label ?? ''}${
    effectiveEffortVal !== 'default'
      ? ` (${EFFORT_LABELS[effectiveEffortVal as keyof typeof EFFORT_LABELS] ?? effectiveEffortVal})`
      : ''
  } · ${defaultMode.label}`

  function setNamingAgent(agent: NamingAgentId) {
    setSettings({
      ...settings,
      naming: {
        ...settings.naming,
        agent,
        model: NAMING_MODELS[agent][0].id,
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
      next.defaultModel = getVisibleModels(agent, next)[0].id
      next.defaultEffort = 'default'
    }
    setSettings(next)
  }

  const syncLabel =
    sync.state === 'saving'
      ? 'Saving to DB…'
      : sync.state === 'loading'
        ? 'Syncing…'
        : sync.state === 'error'
          ? 'Sync error (saved locally)'
          : 'Synced to SQLite DB'

  return (
    <div className="settings-page">
      <div className="settings-wrap">
        <header className="settings-head">
          <div>
            <h2>Settings</h2>
            <p className="muted">
              Defaults are persisted in Lemon&apos;s SQLite database and shared across devices.
            </p>
          </div>
          <div className="settings-head-actions">
            <span className={`settings-sync-pill ${sync.state}`} title={sync.error ?? syncLabel}>
              <span className="settings-sync-dot" />
              {syncLabel}
            </span>
            <button
              type="button"
              className="ghost-btn"
              onClick={() => setSettings(DEFAULT_SETTINGS)}
            >
              Reset defaults
            </button>
          </div>
        </header>

        <ProvidersSettingsSection />

        <section className="settings-card">
          <div className="settings-card-head">
            <div>
              <h3>New session defaults</h3>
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
                effort={settings.defaultEffort}
                hiddenModels={settings.hiddenModels}
                enabledProviders={settings.enabledProviders}
                allowAgentSwitch
                showDefaultEffort
                direction="auto"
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
              <h3>Permission modes by provider</h3>
              <p className="muted">Default approval &amp; sandbox policy applied per CLI agent.</p>
            </div>
          </div>

          <div className="settings-fields">
            {activeAgents.map((a) => {
              const currentMode = resolveMode(a, settings.defaultModes[a.id])
              const isWarn = currentMode.id === 'unrestricted'
              return (
                <div key={a.id} className="setting-row">
                  <div className="setting-label">
                    <span className="setting-agent-title">
                      <span className="agent-dot" style={{ background: a.color }} />
                      {a.label}
                    </span>
                    <span className="muted">Default execution mode for {a.label} sessions</span>
                  </div>
                  <select
                    aria-label={`${a.label} default mode`}
                    className={isWarn ? 'select-warn' : ''}
                    value={currentMode.id}
                    onChange={(e) =>
                      setSettings({
                        ...settings,
                        defaultModes: { ...settings.defaultModes, [a.id]: e.target.value },
                      })
                    }
                  >
                    {a.modes.map((m) => (
                      <option key={m.id} value={m.id}>
                        {m.label}
                      </option>
                    ))}
                  </select>
                </div>
              )
            })}
          </div>
        </section>

        <section className="settings-card">
          <div className="settings-card-head">
            <div>
              <h3>Auto-naming (session title &amp; branch)</h3>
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
                <span>Naming CLI</span>
                <span className="muted">Which installed CLI generates names</span>
              </div>
              <div className="segmented">
                {activeNamingAgents.map((a) => (
                  <button
                    key={a.id}
                    type="button"
                    disabled={!settings.naming.enabled}
                    className={settings.naming.agent === a.id ? 'on' : ''}
                    onClick={() => setNamingAgent(a.id)}
                  >
                    <span className="agent-dot" style={{ background: a.color }} />
                    {a.label}
                  </button>
                ))}
              </div>
            </div>

            <div className="setting-row">
              <div className="setting-label">
                <span>Fast model</span>
                <span className="muted">Pick a lightweight model for low latency</span>
              </div>
              <div className="setting-control-col">
                <select
                  value={namingModels.some((m) => m.id === settings.naming.model) ? settings.naming.model : '__custom__'}
                  disabled={!settings.naming.enabled}
                  onChange={(e) => {
                    if (e.target.value !== '__custom__') {
                      setSettings({
                        ...settings,
                        naming: { ...settings.naming, model: e.target.value },
                      })
                    }
                  }}
                >
                  {namingModels.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label} ({m.id})
                    </option>
                  ))}
                  {!namingModels.some((m) => m.id === settings.naming.model) && (
                    <option value="__custom__">Custom ({settings.naming.model})</option>
                  )}
                </select>
                <input
                  type="text"
                  disabled={!settings.naming.enabled}
                  placeholder="Model ID or alias"
                  value={settings.naming.model}
                  onChange={(e) =>
                    setSettings({
                      ...settings,
                      naming: { ...settings.naming, model: e.target.value },
                    })
                  }
                />
              </div>
            </div>

            <div className="setting-row stack">
              <div className="setting-label">
                <span>Extra naming instructions</span>
                <span className="muted">Optional rules appended to the naming prompt (e.g. language, ticket prefix)</span>
              </div>
              <textarea
                rows={2}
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

        <section className="settings-card">
          <div className="settings-card-head">
            <div>
              <h3>Visible models</h3>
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
      </div>
    </div>
  )
}
