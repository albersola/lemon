import { useCallback, useEffect, useState } from 'react'
import {
  api,
  type AgentQuota,
  type DayStats,
  type GlobalUsageResponse,
  type QuotaWindow,
  type SessionUsageSummary,
  type StatsRange,
  type StatsResponse,
} from '../lib/api'
import { STATUS_LABEL } from '../lib/status'
import {
  AGENT_COLOR,
  AGENT_LABEL,
  fmtNum,
  formatPct,
  formatReset,
  formatTokens,
  levelClass,
} from '../lib/usageFormat'

type Props = {
  tab: 'usage' | 'stats'
  onTabChange?: (tab: 'usage' | 'stats') => void
  onSelectSession: (id: string) => void
  embedded?: boolean
}

const RANGES: { id: StatsRange; label: string }[] = [
  { id: 'today', label: 'Today' },
  { id: '7d', label: '7d' },
  { id: '30d', label: '30d' },
  { id: 'all', label: 'All' },
]

export function UsageView({ tab, onTabChange, onSelectSession, embedded = false }: Props) {
  const [now, setNow] = useState(() => Date.now())
  const [usageData, setUsageData] = useState<GlobalUsageResponse | null>(null)
  const [usageError, setUsageError] = useState<string | null>(null)
  const [refreshing, setRefreshing] = useState(false)

  const [range, setRange] = useState<StatsRange>('7d')
  const [statsData, setStatsData] = useState<StatsResponse | null>(null)
  const [statsLoading, setStatsLoading] = useState(false)
  const [statsError, setStatsError] = useState<string | null>(null)

  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 15_000)
    return () => window.clearInterval(t)
  }, [])

  const loadUsage = useCallback(async (force = false) => {
    if (force) setRefreshing(true)
    try {
      const res = await api.globalUsage(force)
      setUsageData(res)
      setUsageError(null)
    } catch (e) {
      setUsageError((e as Error).message)
    } finally {
      if (force) setRefreshing(false)
    }
  }, [])

  const loadStats = useCallback(async (r: StatsRange, showSpinner = false) => {
    if (showSpinner) setStatsLoading(true)
    try {
      const res = await api.stats(r)
      setStatsData(res)
      setStatsError(null)
    } catch (e) {
      setStatsError((e as Error).message)
    } finally {
      if (showSpinner) setStatsLoading(false)
    }
  }, [])

  const anyQuotaLoading = usageData?.quotas.some((q) => q.loading) ?? false

  useEffect(() => {
    if (tab !== 'usage') return
    let stop = false
    const tick = () => {
      api
        .globalUsage(false)
        .then((res) => {
          if (!stop) {
            setUsageData(res)
            setUsageError(null)
          }
        })
        .catch((e) => {
          if (!stop) setUsageError((e as Error).message)
        })
    }
    tick()
    const t = window.setInterval(tick, anyQuotaLoading ? 2000 : 10_000)
    return () => {
      stop = true
      window.clearInterval(t)
    }
  }, [tab, anyQuotaLoading])

  useEffect(() => {
    if (tab !== 'stats') return
    void loadStats(range, true)
  }, [tab, range, loadStats])

  function handleRefresh() {
    if (tab === 'usage') {
      void loadUsage(true)
    } else {
      void loadStats(range, true)
    }
  }

  const content = (
    <>
      <header className="settings-section-head usage-page-head">
        <div>
          <h3>{tab === 'usage' ? 'Quotas' : 'Stats'}</h3>
          <p className="muted">
            {tab === 'usage'
              ? 'Live 5h and weekly quotas across agents, plus active session context.'
              : 'Aggregated token and conversation history across local agent transcripts.'}
          </p>
        </div>
        <div className="usage-page-controls">
          {!embedded && onTabChange && (
            <div className="segmented" role="tablist" aria-label="Usage section">
              <button
                type="button"
                role="tab"
                aria-selected={tab === 'usage'}
                className={tab === 'usage' ? 'on' : ''}
                onClick={() => onTabChange('usage')}
              >
                Quotas
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={tab === 'stats'}
                className={tab === 'stats' ? 'on' : ''}
                onClick={() => onTabChange('stats')}
              >
                Stats
              </button>
            </div>
          )}
          <button
            type="button"
            className="usage-refresh"
            onClick={handleRefresh}
            disabled={refreshing || statsLoading}
            title="Refresh data"
          >
            {refreshing || statsLoading ? 'Refreshing…' : '↻ Refresh'}
          </button>
        </div>
      </header>

      {tab === 'usage' ? (
        <QuotasTab
          data={usageData}
          error={usageError}
          now={now}
          onSelectSession={onSelectSession}
        />
      ) : (
        <StatsTab
          range={range}
          onRange={setRange}
          data={statsData}
          loading={statsLoading}
          error={statsError}
        />
      )}
    </>
  )

  if (embedded) {
    return <div className="usage-embedded">{content}</div>
  }

  return (
    <div className="usage-page">
      <div className="usage-wrap">{content}</div>
    </div>
  )
}

function QuotasTab({
  data,
  error,
  now,
  onSelectSession,
}: {
  data: GlobalUsageResponse | null
  error: string | null
  now: number
  onSelectSession: (id: string) => void
}) {
  const quotas = data?.quotas ?? []
  const sessions = data?.sessions ?? []

  return (
    <>
      {error && <p className="error">{error}</p>}

      <section className="usage-block">
        <div className="usage-grid">
          {quotas.length > 0
            ? quotas.map((q) => <AgentQuotaCard key={q.agent} quota={q} now={now} />)
            : (['claude', 'codex', 'agy'] as const).map((a) => (
                <AgentQuotaCard
                  key={a}
                  quota={{
                    agent: a,
                    five_hour: null,
                    weekly: null,
                    loading: true,
                    error: null,
                    updated_at: null,
                  }}
                  now={now}
                />
              ))}
        </div>
      </section>

      <section className="usage-block">
        <div className="usage-block-head">
          <h3>Active sessions</h3>
          <span className="muted usage-block-meta">
            {sessions.length} {sessions.length === 1 ? 'session' : 'sessions'}
          </span>
        </div>

        {sessions.length === 0 ? (
          <div className="usage-empty">
            <p className="muted">No active sessions right now.</p>
          </div>
        ) : (
          <ul className="usage-sessions">
            {sessions.map((s) => (
              <SessionUsageRow key={s.id} session={s} onSelect={() => onSelectSession(s.id)} />
            ))}
          </ul>
        )}
      </section>
    </>
  )
}

function AgentQuotaCard({ quota: q, now }: { quota: AgentQuota; now: number }) {
  return (
    <div className="quota-card">
      <div className="quota-card-head">
        <div className="quota-card-agent">
          <span
            className="agent-dot"
            style={{ background: AGENT_COLOR[q.agent] }}
            aria-hidden="true"
          />
          <strong>{AGENT_LABEL[q.agent]}</strong>
        </div>
        {q.loading ? (
          <span className="usage-spin">updating…</span>
        ) : q.error && !q.five_hour && !q.weekly ? (
          <span className="quota-card-err muted">{q.error}</span>
        ) : null}
      </div>

      <div className="quota-card-windows">
        <QuotaWindowBlock
          label="5h limit"
          window={q.five_hour}
          loading={q.loading}
          error={q.error}
          now={now}
        />
        <QuotaWindowBlock
          label="Weekly"
          window={q.weekly}
          loading={q.loading}
          error={q.error}
          now={now}
        />
      </div>
    </div>
  )
}

function QuotaWindowBlock({
  label,
  window: win,
  loading,
  error,
  now,
}: {
  label: string
  window: QuotaWindow | null
  loading: boolean
  error: string | null
  now: number
}) {
  const pct = win?.used_percent ?? null
  const reset = win ? formatReset(win.resets_at, now) : null

  return (
    <div className="quota-win">
      <div className="quota-win-row">
        <span className="quota-win-label muted">{label}</span>
        <span className={`quota-win-val ${pct !== null ? levelClass(pct) : 'muted'}`}>
          {pct !== null ? formatPct(pct) : loading ? '…' : '—'}
        </span>
      </div>
      <div className="meter thin">
        {pct !== null && (
          <div
            className={`meter-fill ${levelClass(pct)}`}
            style={{ width: `${Math.min(100, Math.max(0, pct))}%` }}
          />
        )}
      </div>
      <div className="quota-win-sub muted">
        {pct !== null ? reset ?? 'Active window' : loading ? 'Checking…' : error ?? 'Unavailable'}
      </div>
    </div>
  )
}

function SessionUsageRow({
  session: s,
  onSelect,
}: {
  session: SessionUsageSummary
  onSelect: () => void
}) {
  const ctx = s.context
  const pct =
    ctx && ctx.context_window ? Math.min(100, (ctx.context_tokens / ctx.context_window) * 100) : null

  return (
    <li className="usage-session-row" onClick={onSelect}>
      <span className={`dot ${s.status}`} title={STATUS_LABEL[s.status]} />
      <div className="usage-session-main">
        <div className="usage-session-top">
          <span className="usage-session-name">{s.name}</span>
          {s.agent && (
            <span className="usage-session-agent">
              <span
                className="agent-dot"
                style={{ background: AGENT_COLOR[s.agent] }}
                aria-hidden="true"
              />
              {AGENT_LABEL[s.agent]}
            </span>
          )}
          {ctx?.model && <span className="tag">{ctx.model}</span>}
        </div>
        <div className="usage-session-meta muted">
          {[s.project ?? 'No project', s.branch].filter(Boolean).join(' · ')}
        </div>
      </div>
      <div className="usage-session-ctx">
        {ctx ? (
          <>
            <div className="usage-session-ctx-head">
              <span className={pct !== null ? `mini-meter-val ${levelClass(pct)}` : 'mini-meter-val'}>
                {pct !== null ? formatPct(pct) : formatTokens(ctx.context_tokens)}
              </span>
              <span className="muted">
                {ctx.context_window
                  ? `${formatTokens(ctx.context_tokens)} / ${formatTokens(ctx.context_window)}`
                  : `${fmtNum(ctx.messages)} ${ctx.messages === 1 ? 'turn' : 'turns'}`}
              </span>
            </div>
            <div className="meter thin">
              {pct !== null ? (
                <div
                  className={`meter-fill ${levelClass(pct)}`}
                  style={{ width: `${Math.min(100, Math.max(0, pct))}%` }}
                />
              ) : (
                <div
                  className="meter-fill"
                  style={{
                    width: '38%',
                    background: s.agent ? AGENT_COLOR[s.agent] : 'var(--accent)',
                    opacity: 0.55,
                  }}
                />
              )}
            </div>
          </>
        ) : (
          <span className="muted usage-session-empty">No turns yet</span>
        )}
      </div>
    </li>
  )
}

function tokenBreakdownTitle(t: {
  input_tokens: number
  output_tokens: number
  cache_read_tokens: number
  cache_creation_tokens: number
}): string {
  const parts = [
    `In: ${fmtNum(t.input_tokens)}`,
    `Out: ${fmtNum(t.output_tokens)}`,
    `Cache read: ${fmtNum(t.cache_read_tokens)}`,
  ]
  if (t.cache_creation_tokens > 0) {
    parts.push(`Cache write: ${fmtNum(t.cache_creation_tokens)}`)
  }
  return parts.join(' · ')
}

function StatsTab({
  range,
  onRange,
  data,
  loading,
  error,
}: {
  range: StatsRange
  onRange: (r: StatsRange) => void
  data: StatsResponse | null
  loading: boolean
  error: string | null
}) {
  const [hoveredDay, setHoveredDay] = useState<DayStats | null>(null)

  const totals = data?.totals
  const totalCacheTokens = totals ? totals.cache_read_tokens + totals.cache_creation_tokens : 0
  const maxAgentTokens = Math.max(1, ...(data?.by_agent.map((a) => a.totals.total_tokens) ?? [1]))
  const maxModelTokens = Math.max(1, ...(data?.by_model.map((m) => m.totals.total_tokens) ?? [1]))
  const maxProjectTokens = Math.max(1, ...(data?.by_project.map((p) => p.totals.total_tokens) ?? [1]))
  const maxDayTokens = Math.max(1, ...(data?.by_day.map((d) => d.total_tokens) ?? [1]))
  const hoveredAgents = hoveredDay
    ? (['claude', 'codex', 'agy'] as const).filter((a) => hoveredDay.by_agent[a] > 0)
    : []
  const hoveredCacheDenom = hoveredDay
    ? hoveredDay.input_tokens + hoveredDay.cache_read_tokens + hoveredDay.cache_creation_tokens
    : 0
  const hoveredCacheHit =
    hoveredDay && hoveredCacheDenom > 0
      ? (hoveredDay.cache_read_tokens / hoveredCacheDenom) * 100
      : null

  return (
    <>
      <div className="stats-toolbar">
        <div className="segmented" role="group" aria-label="Time range">
          {RANGES.map((r) => (
            <button
              key={r.id}
              type="button"
              className={range === r.id ? 'on' : ''}
              onClick={() => {
                setHoveredDay(null)
                onRange(r.id)
              }}
            >
              {r.label}
            </button>
          ))}
        </div>
        {loading && !data && <span className="muted stats-loading">Scanning transcripts…</span>}
      </div>

      {error && <p className="error">{error}</p>}

      {data && totals && (
        <>
          <section className="stats-kpis">
            <div className="stats-kpi" title={tokenBreakdownTitle(totals)}>
              <span className="stats-kpi-label">Total tokens</span>
              <strong className="stats-kpi-val">{formatTokens(totals.total_tokens)}</strong>
              <span className="stats-kpi-sub muted">
                {formatTokens(totals.input_tokens)} in · {formatTokens(totals.output_tokens)} out ·{' '}
                {formatTokens(totalCacheTokens)} cache
              </span>
            </div>
            <div className="stats-kpi">
              <span className="stats-kpi-label">Turns</span>
              <strong className="stats-kpi-val">{fmtNum(totals.messages)}</strong>
              <span className="stats-kpi-sub muted">
                {fmtNum(totals.sessions)} {totals.sessions === 1 ? 'transcript' : 'transcripts'}
              </span>
            </div>
            <div className="stats-kpi" title={tokenBreakdownTitle(totals)}>
              <span className="stats-kpi-label">Cache hit</span>
              <strong className="stats-kpi-val">{formatPct(totals.cache_hit_ratio * 100)}</strong>
              <span className="stats-kpi-sub muted">
                {totals.cache_creation_tokens > 0
                  ? `${formatTokens(totals.cache_read_tokens)} read · ${formatTokens(totals.cache_creation_tokens)} write`
                  : `${formatTokens(totals.cache_read_tokens)} cached read`}
              </span>
            </div>
            <div className="stats-kpi">
              <span className="stats-kpi-label">Lemon sessions</span>
              <strong className="stats-kpi-val">{fmtNum(data.lemon_sessions.active)}</strong>
              <span className="stats-kpi-sub muted">
                {fmtNum(data.lemon_sessions.running)} running · {fmtNum(data.lemon_sessions.archived)} archived
              </span>
            </div>
          </section>

          <section className="stats-card">
            <div className="stats-card-head">
              <h3>Daily activity</h3>
              <div className="stats-legend">
                {(['claude', 'codex', 'agy'] as const).map((a) => (
                  <span key={a} className="stats-legend-item">
                    <span className="agent-dot" style={{ background: AGENT_COLOR[a] }} />
                    {AGENT_LABEL[a]}
                  </span>
                ))}
              </div>
            </div>

            {data.by_day.length === 0 || totals.total_tokens === 0 ? (
              <p className="muted stats-empty-inline">No transcript activity in this range.</p>
            ) : (
              <>
                {hoveredDay ? (
                  <div className="stats-day-detail" title={tokenBreakdownTitle(hoveredDay)}>
                    <div className="stats-day-detail-top">
                      <span className="stats-day-detail-main muted">
                        <strong>{hoveredDay.day}</strong> · <strong>{formatTokens(hoveredDay.total_tokens)}</strong> tokens ·{' '}
                        {fmtNum(hoveredDay.messages)} {hoveredDay.messages === 1 ? 'turn' : 'turns'} ·{' '}
                        {fmtNum(hoveredDay.sessions)}{' '}
                        {hoveredDay.sessions === 1 ? 'transcript' : 'transcripts'}
                      </span>
                      {hoveredAgents.length > 0 && (
                        <span className="stats-day-agents">
                          {hoveredAgents.map((a) => (
                            <span key={a} className="stats-day-agent" title={`${AGENT_LABEL[a]}: ${fmtNum(hoveredDay.by_agent[a])}`}>
                              <span className="agent-dot" style={{ background: AGENT_COLOR[a] }} />
                              {formatTokens(hoveredDay.by_agent[a])}
                            </span>
                          ))}
                        </span>
                      )}
                    </div>
                    <div className="stats-day-breakdown">
                      <span className="stats-day-metric">
                        <span className="muted">In</span>
                        <strong>{formatTokens(hoveredDay.input_tokens)}</strong>
                      </span>
                      <span className="stats-day-metric">
                        <span className="muted">Out</span>
                        <strong>{formatTokens(hoveredDay.output_tokens)}</strong>
                      </span>
                      <span className="stats-day-metric">
                        <span className="muted">Cache read</span>
                        <strong>{formatTokens(hoveredDay.cache_read_tokens)}</strong>
                      </span>
                      {hoveredDay.cache_creation_tokens > 0 && (
                        <span className="stats-day-metric">
                          <span className="muted">Cache write</span>
                          <strong>{formatTokens(hoveredDay.cache_creation_tokens)}</strong>
                        </span>
                      )}
                      {hoveredCacheHit !== null && (
                        <span className="stats-day-metric">
                          <span className="muted">Cache hit</span>
                          <strong>{formatPct(hoveredCacheHit)}</strong>
                        </span>
                      )}
                    </div>
                  </div>
                ) : (
                  <div className="stats-day-detail empty">
                    <span className="muted">
                      Hover a bar to inspect daily tokens (in, out, cache) and agents.
                    </span>
                  </div>
                )}

                <div
                  className="stats-chart"
                  onMouseLeave={() => setHoveredDay(null)}
                >
                  {data.by_day.map((d, idx) => {
                    const totalH = (d.total_tokens / maxDayTokens) * 100
                    const claudeH = d.total_tokens > 0 ? (d.by_agent.claude / d.total_tokens) * 100 : 0
                    const codexH = d.total_tokens > 0 ? (d.by_agent.codex / d.total_tokens) * 100 : 0
                    const agyH = d.total_tokens > 0 ? (d.by_agent.agy / d.total_tokens) * 100 : 0
                    const showLabel =
                      data.by_day.length <= 10 ||
                      idx === 0 ||
                      idx === data.by_day.length - 1 ||
                      idx % Math.ceil(data.by_day.length / 7) === 0
                    return (
                      <div
                        key={d.day}
                        className={`stats-bar-col ${hoveredDay?.day === d.day ? 'hovered' : ''}`}
                        tabIndex={0}
                        onMouseEnter={() => setHoveredDay(d)}
                        onFocus={() => setHoveredDay(d)}
                        onClick={() => setHoveredDay(d)}
                      >
                        <div className="stats-bar-track">
                          {d.total_tokens > 0 && (
                            <div
                              className="stats-bar-stack"
                              style={{ height: `${Math.max(3, totalH)}%` }}
                            >
                              {agyH > 0 && (
                                <span
                                  className="stats-bar-seg"
                                  style={{ height: `${agyH}%`, background: AGENT_COLOR.agy }}
                                />
                              )}
                              {codexH > 0 && (
                                <span
                                  className="stats-bar-seg"
                                  style={{ height: `${codexH}%`, background: AGENT_COLOR.codex }}
                                />
                              )}
                              {claudeH > 0 && (
                                <span
                                  className="stats-bar-seg"
                                  style={{ height: `${claudeH}%`, background: AGENT_COLOR.claude }}
                                />
                              )}
                            </div>
                          )}
                        </div>
                        <span className="stats-bar-lbl">
                          {showLabel ? d.day.slice(5) : ''}
                        </span>
                      </div>
                    )
                  })}
                </div>
              </>
            )}
          </section>

          <div className="stats-split">
            <section className="stats-card">
              <h3>By agent</h3>
              <div className="stats-bars">
                {data.by_agent.map((a) => {
                  const pct = (a.totals.total_tokens / maxAgentTokens) * 100
                  return (
                    <div key={a.agent} className="stats-row">
                      <div className="stats-row-top">
                        <span className="stats-row-name">
                          <span className="agent-dot" style={{ background: AGENT_COLOR[a.agent] }} />
                          {AGENT_LABEL[a.agent]}
                        </span>
                        <span className="stats-row-val" title={tokenBreakdownTitle(a.totals)}>
                          {formatTokens(a.totals.total_tokens)}
                          <span className="muted"> · {fmtNum(a.totals.messages)} turns</span>
                        </span>
                      </div>
                      <div className="meter thin">
                        {a.totals.total_tokens > 0 && (
                          <div
                            className="meter-fill"
                            style={{
                              width: `${Math.max(2, pct)}%`,
                              background: AGENT_COLOR[a.agent],
                            }}
                          />
                        )}
                      </div>
                    </div>
                  )
                })}
              </div>
            </section>

            <section className="stats-card">
              <h3>By model</h3>
              {data.by_model.length === 0 ? (
                <p className="muted stats-empty-inline">No model data yet.</p>
              ) : (
                <div className="stats-bars">
                  {data.by_model.slice(0, 8).map((m) => {
                    const pct = (m.totals.total_tokens / maxModelTokens) * 100
                    return (
                      <div key={`${m.agent}:${m.model}`} className="stats-row">
                        <div className="stats-row-top">
                          <span className="stats-row-name" title={m.model}>
                            <span className="agent-dot" style={{ background: AGENT_COLOR[m.agent] }} />
                            <span className="stats-ellipsis">{m.model}</span>
                          </span>
                          <span className="stats-row-val" title={tokenBreakdownTitle(m.totals)}>
                            {formatTokens(m.totals.total_tokens)}
                            <span className="muted"> · {fmtNum(m.totals.messages)}</span>
                          </span>
                        </div>
                        <div className="meter thin">
                          <div
                            className="meter-fill"
                            style={{
                              width: `${Math.max(2, pct)}%`,
                              background: AGENT_COLOR[m.agent],
                              opacity: 0.85,
                            }}
                          />
                        </div>
                      </div>
                    )
                  })}
                </div>
              )}
            </section>
          </div>

          <section className="stats-card">
            <h3>Top projects</h3>
            {data.by_project.length === 0 ? (
              <p className="muted stats-empty-inline">No project activity in this range.</p>
            ) : (
              <div className="stats-bars">
                {data.by_project.map((p) => {
                  const pct = (p.totals.total_tokens / maxProjectTokens) * 100
                  return (
                    <div key={p.project} className="stats-row" title={p.path ?? p.project}>
                      <div className="stats-row-top">
                        <span className="stats-row-name">
                          <span className="stats-ellipsis">{p.project}</span>
                          {p.path && <span className="stats-proj-path muted">{p.path}</span>}
                        </span>
                        <span className="stats-row-val" title={tokenBreakdownTitle(p.totals)}>
                          {formatTokens(p.totals.total_tokens)}
                          <span className="muted">
                            {' '}
                            · {fmtNum(p.totals.sessions)} {p.totals.sessions === 1 ? 'sess' : 'sess'} ·{' '}
                            {fmtNum(p.totals.messages)} turns
                          </span>
                        </span>
                      </div>
                      <div className="meter thin">
                        <div
                          className="meter-fill"
                          style={{
                            width: `${Math.max(2, pct)}%`,
                            background: 'var(--accent)',
                            opacity: 0.75,
                          }}
                        />
                      </div>
                    </div>
                  )
                })}
              </div>
            )}
          </section>
        </>
      )}
    </>
  )
}
