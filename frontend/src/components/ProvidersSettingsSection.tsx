import { useProviders } from '../hooks/useProviders'
import {
  AGENTS,
  getEnabledAgents,
  isProviderEnabled,
  setProviderEnabled,
  useSettings,
} from '../lib/settings'

function shortenPath(path: string | null): string | null {
  if (!path) return null
  return path.replace(/^\/home\/[^/]+/, '~').replace(/^\/Users\/[^/]+/, '~')
}

export function ProvidersSettingsSection() {
  const [settings] = useSettings()
  const {
    providers,
    byId,
    loading,
    refreshing,
    error,
    busyByAgent,
    actionErrors,
    refresh,
    install,
    update,
    clearFeedback,
    syncEnabledToInstalled,
  } = useProviders()

  const enabledAgents = getEnabledAgents(settings)
  const installedCount = providers ? providers.filter((p) => p.installed).length : 0
  const updatesCount = providers ? providers.filter((p) => p.installed && p.update_available).length : 0

  const differsFromDetected = Boolean(
    providers &&
      installedCount > 0 &&
      providers.some((p) => isProviderEnabled(p.id, settings) !== p.installed),
  )

  return (
    <section className="settings-card providers-card">
      <div className="settings-card-head">
        <div>
          <div className="providers-title-row">
            <h3>Providers</h3>
            {updatesCount > 0 && (
              <span className="provider-head-update-pill" title="CLI updates available">
                <UpdateArrowIcon />
                {updatesCount === 1 ? '1 update' : `${updatesCount} updates`}
              </span>
            )}
          </div>
          <p className="muted">
            Detect installed CLIs, choose which providers are enabled, and install or update them directly.
          </p>
        </div>

        <div className="providers-head-actions">
          {differsFromDetected && (
            <button
              type="button"
              className="ghost-btn providers-action-btn"
              onClick={() => syncEnabledToInstalled()}
              title="Enable only the providers currently installed on this machine"
            >
              Sync detected
            </button>
          )}
          <button
            type="button"
            className="ghost-btn providers-action-btn"
            disabled={loading || refreshing}
            onClick={() => refresh(true)}
            title="Re-detect installed providers and check for CLI updates"
          >
            <RefreshIcon spinning={loading || refreshing} />
            <span>{loading ? 'Detecting…' : refreshing ? 'Checking…' : 'Check updates'}</span>
          </button>
        </div>
      </div>

      {error && (
        <div className="provider-feedback error" role="alert">
          <span>{error}</span>
          <button type="button" className="ghost-btn" onClick={() => refresh(true)}>
            Retry
          </button>
        </div>
      )}

      <div className="providers-list">
        {AGENTS.map((agent) => {
          const info = byId[agent.id]
          const installed = info?.installed ?? false
          const enabled = isProviderEnabled(agent.id, settings)
          const busyAction = busyByAgent[agent.id] ?? (info?.busy ? 'update' : undefined)
          const actionError = actionErrors[agent.id]
          const shortPath = shortenPath(info?.path ?? null)

          const enabledInstalledCount = enabledAgents.filter(
            (a) => (byId[a.id]?.installed ?? true),
          ).length
          const lockLastEnabled = enabled && installed && enabledInstalledCount <= 1

          return (
            <div
              key={agent.id}
              className={`provider-row ${installed ? 'installed' : 'missing'} ${info?.update_available ? 'has-update' : ''}`}
            >
              <div className="provider-row-main">
                <div className="provider-info">
                  <div className="provider-name-line">
                    <span className="agent-dot" style={{ background: agent.color }} />
                    <span className="provider-name">{agent.label}</span>

                    {loading && !info ? (
                      <span className="provider-badge muted-badge">Detecting…</span>
                    ) : installed ? (
                      <>
                        {info?.version && (
                          <span className="provider-version" title={info.raw_version ?? info.version}>
                            v{info.version}
                          </span>
                        )}
                        {info?.update_available && info.latest_version && (
                          <span
                            className="provider-badge update-badge"
                            title={`Update available: v${info.version ?? '?'} → v${info.latest_version}`}
                          >
                            <UpdateArrowIcon />
                            v{info.latest_version}
                          </span>
                        )}
                      </>
                    ) : (
                      <>
                        <span className="provider-badge missing-badge">Not installed</span>
                        {info?.latest_version && (
                          <span className="provider-version muted">latest v{info.latest_version}</span>
                        )}
                      </>
                    )}
                  </div>

                  <div className="provider-subline muted">
                    {installed ? (
                      <>
                        {shortPath && <span className="provider-path" title={info?.path ?? undefined}>{shortPath}</span>}
                        {info?.install_method && <span className="provider-meta-sep">·</span>}
                        {info?.install_method && <span>{info.install_method}</span>}
                        {info?.error && (
                          <>
                            <span className="provider-meta-sep">·</span>
                            <span className="provider-soft-warn" title={info.error}>
                              Update check unavailable
                            </span>
                          </>
                        )}
                      </>
                    ) : (
                      <span>Install the {agent.label} CLI to enable it in Lemon</span>
                    )}
                  </div>
                </div>

                <div className="provider-controls">
                  {busyAction ? (
                    <button type="button" className="provider-btn busy" disabled>
                      <span className="spinner" />
                      <span>{busyAction === 'install' ? 'Installing…' : 'Updating…'}</span>
                    </button>
                  ) : !installed && !loading ? (
                    <button
                      type="button"
                      className="provider-btn install"
                      onClick={() => void install(agent.id)}
                      title={`Install ${agent.label} CLI`}
                    >
                      <DownloadIcon />
                      <span>Install</span>
                    </button>
                  ) : info?.update_available ? (
                    <button
                      type="button"
                      className="provider-btn update"
                      onClick={() => void update(agent.id)}
                      title={`Update ${agent.label} to v${info.latest_version ?? 'latest'}`}
                    >
                      <UpdateArrowIcon />
                      <span>Update</span>
                    </button>
                  ) : null}

                  <label
                    className={`switch ${!installed || lockLastEnabled ? 'disabled' : ''}`}
                    title={
                      !installed
                        ? `Install ${agent.label} first to enable it`
                        : lockLastEnabled
                          ? 'At least one installed provider must stay enabled'
                          : enabled
                            ? `Disable ${agent.label}`
                            : `Enable ${agent.label}`
                    }
                  >
                    <input
                      type="checkbox"
                      checked={installed && enabled}
                      disabled={!installed || lockLastEnabled || Boolean(busyAction)}
                      aria-label={`Enable ${agent.label}`}
                      onChange={(e) => setProviderEnabled(agent.id, e.target.checked)}
                    />
                    <span className="switch-track" />
                  </label>
                </div>
              </div>

              {actionError && (
                <div className="provider-feedback error" role="alert">
                  <span className="provider-feedback-text">{actionError}</span>
                  <button
                    type="button"
                    className="provider-feedback-close"
                    aria-label="Dismiss error"
                    onClick={() => clearFeedback(agent.id)}
                  >
                    ×
                  </button>
                </div>
              )}
            </div>
          )
        })}
      </div>
    </section>
  )
}

function RefreshIcon({ spinning }: { spinning: boolean }) {
  return (
    <svg
      width="13"
      height="13"
      viewBox="0 0 24 24"
      fill="none"
      aria-hidden="true"
      className={spinning ? 'provider-spin' : undefined}
    >
      <path
        d="M21 12a9 9 0 1 1-2.64-6.36L21 8"
        stroke="currentColor"
        strokeWidth="1.9"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M21 3v5h-5"
        stroke="currentColor"
        strokeWidth="1.9"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function UpdateArrowIcon() {
  return (
    <svg width="11" height="11" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M8 12.5V3.5M4.5 7 8 3.5 11.5 7"
        stroke="currentColor"
        strokeWidth="1.75"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function DownloadIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M8 2.5v7.5M5 7l3 3 3-3M3 13h10"
        stroke="currentColor"
        strokeWidth="1.6"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}
