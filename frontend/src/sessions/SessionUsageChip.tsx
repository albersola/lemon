import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type SessionInfo, type UsageResponse } from '../lib/api'
import { STATUS_LABEL } from '../lib/status'
import {
  AGENT_COLOR,
  AGENT_LABEL,
  fmtNum,
  formatDuration,
  formatPct,
  formatReset,
  formatResetShort,
  formatTokens,
  levelClass,
} from '../lib/usageFormat'

type Props = {
  session: SessionInfo
  variant?: 'chip' | 'rail'
}

export function SessionUsageChip({ session: s, variant = 'chip' }: Props) {
  const [open, setOpen] = useState(false)
  const [now, setNow] = useState(() => Date.now())
  const [data, setData] = useState<UsageResponse | null>(null)
  const [refreshing, setRefreshing] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const rootRef = useRef<HTMLDivElement>(null)

  const load = useCallback(
    async (force = false) => {
      if (force) setRefreshing(true)
      try {
        const res = await api.usage(s.id, force)
        setData(res)
        setError(null)
      } catch (e) {
        setError((e as Error).message)
      } finally {
        if (force) setRefreshing(false)
      }
    },
    [s.id],
  )

  const anyLoading = data?.quotas.some((q) => q.loading) ?? false

  useEffect(() => {
    let stop = false
    const tick = () => {
      api
        .usage(s.id)
        .then((res) => {
          if (!stop) {
            setData(res)
            setError(null)
          }
        })
        .catch((e) => {
          if (!stop) setError((e as Error).message)
        })
    }
    tick()
    const intervalMs = anyLoading ? 2500 : open ? 5000 : 12_000
    const t = window.setInterval(tick, intervalMs)
    return () => {
      stop = true
      window.clearInterval(t)
    }
  }, [s.id, anyLoading, open])

  const prevStatus = useRef(s.status)
  useEffect(() => {
    if (prevStatus.current === 'working' && s.status !== 'working') {
      void load(false)
    }
    prevStatus.current = s.status
  }, [s.status, load])

  useEffect(() => {
    if (!open) return
    const step = s.running ? 1000 : 15_000
    const t = window.setInterval(() => setNow(Date.now()), step)
    return () => window.clearInterval(t)
  }, [open, s.running])

  const toggleOpen = () => {
    setNow(Date.now())
    setOpen((v) => !v)
  }

  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false)
      }
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false)
    }
    window.addEventListener('mousedown', onDown)
    window.addEventListener('keydown', onKey)
    return () => {
      window.removeEventListener('mousedown', onDown)
      window.removeEventListener('keydown', onKey)
    }
  }, [open])

  const activeAgent = data?.agent ?? null
  const ctx = data?.session ?? null
  const activeQuota = activeAgent ? data?.quotas.find((q) => q.agent === activeAgent) ?? null : null

  const ctxPct =
    ctx && ctx.context_window ? Math.min(100, (ctx.context_tokens / ctx.context_window) * 100) : null
  const fivePct = activeQuota?.five_hour?.used_percent ?? null
  const weekPct = activeQuota?.weekly?.used_percent ?? null
  const loadingQuota = activeQuota?.loading ?? (Boolean(activeAgent) && !data)

  const ctxText = ctxPct !== null ? formatPct(ctxPct) : ctx ? formatTokens(ctx.context_tokens) : '0%'
  const fiveText = fivePct !== null ? formatPct(fivePct) : loadingQuota ? '…' : '—'
  const weekText = weekPct !== null ? formatPct(weekPct) : loadingQuota ? '…' : '—'

  const fiveResetShort = formatResetShort(activeQuota?.five_hour?.resets_at ?? null, now)
  const weekResetShort = formatResetShort(activeQuota?.weekly?.resets_at ?? null, now)

  const chipTitle = activeAgent
    ? [
        `${AGENT_LABEL[activeAgent]}${ctx?.model ? ` · ${ctx.model}` : ''}`,
        ctx
          ? `Context: ${fmtNum(ctx.context_tokens)}${ctx.context_window ? ` / ${fmtNum(ctx.context_window)}` : ''} tokens`
          : 'Context: no turns yet',
        `5h: ${fiveText}${fiveResetShort ? ` (resets in ${fiveResetShort})` : ''}`,
        `Weekly: ${weekText}${weekResetShort ? ` (resets in ${weekResetShort})` : ''}`,
      ].join('\n')
    : 'Session details & usage'

  const ringPct = ctxPct ?? (ctx ? 35 : 0)
  const ringLvl = ctxPct !== null ? levelClass(ctxPct) : null
  const fiveLvl = fivePct !== null ? levelClass(fivePct) : null
  const weekLvl = weekPct !== null ? levelClass(weekPct) : null

  return (
    <div className={`usage-chip-wrap ${variant === 'rail' ? 'is-rail' : ''}`} ref={rootRef}>
      {variant === 'rail' ? (
        activeAgent ? (
          <div className="rail-usage-stack">
            <RailRingButton
              pct={ringPct}
              lvl={ringLvl}
              fallbackStroke={AGENT_COLOR[activeAgent]}
              label={ctxText}
              centerDot={{ status: s.status, color: AGENT_COLOR[activeAgent] }}
              active={open}
              title={`Context: ${ctx ? `${fmtNum(ctx.context_tokens)}${ctx.context_window ? ` / ${fmtNum(ctx.context_window)}` : ''} tokens` : 'no turns yet'}`}
              ariaLabel={`Session context ${ctxText}`}
              onClick={toggleOpen}
            />
            <RailRingButton
              pct={fivePct ?? 0}
              lvl={fiveLvl}
              label={fiveText}
              centerText="5h"
              active={open}
              title={`5h quota: ${fiveText}${fiveResetShort ? ` (resets in ${fiveResetShort})` : ''}`}
              ariaLabel={`5 hour quota ${fiveText}`}
              onClick={toggleOpen}
            />
            <RailRingButton
              pct={weekPct ?? 0}
              lvl={weekLvl}
              label={weekText}
              centerText="7d"
              active={open}
              title={`Weekly quota: ${weekText}${weekResetShort ? ` (resets in ${weekResetShort})` : ''}`}
              ariaLabel={`Weekly quota ${weekText}`}
              onClick={toggleOpen}
            />
          </div>
        ) : (
          <RailRingButton
            pct={0}
            lvl={null}
            label="Info"
            centerDot={{ status: s.status }}
            active={open}
            title={chipTitle}
            ariaLabel="Session details and usage"
            onClick={toggleOpen}
          />
        )
      ) : (
        <button
          type="button"
          className={`usage-chip ${open ? 'open' : ''}`}
          onClick={toggleOpen}
          title={chipTitle}
          aria-expanded={open}
        >
          {activeAgent ? (
            <>
              <span
                className="usage-chip-dot"
                style={{ background: AGENT_COLOR[activeAgent] }}
                aria-hidden="true"
              />
              <ChipMetric
                label="ctx"
                value={ctxText}
                pct={ctxPct}
                indeterminate={ctx !== null && ctxPct === null}
                agentColor={AGENT_COLOR[activeAgent]}
              />
              <span className="usage-chip-sep" aria-hidden="true" />
              <ChipMetric label="5h" value={fiveText} pct={fivePct} />
              <span className="usage-chip-sep" aria-hidden="true" />
              <ChipMetric label="7d" value={weekText} pct={weekPct} />
            </>
          ) : (
            <span className="usage-chip-plain">
              <span className="usage-chip-dot neutral" aria-hidden="true" />
              <span>Session</span>
            </span>
          )}
        </button>
      )}

      {open && (
        <div
          className={`usage-popover ${variant === 'rail' ? 'rail-popover' : ''}`}
          role="dialog"
          aria-label="Session usage and details"
        >
          <div className="usage-pop-head">
            <div className="usage-pop-title">
              {activeAgent ? (
                <>
                  <span
                    className="usage-chip-dot"
                    style={{ background: AGENT_COLOR[activeAgent] }}
                    aria-hidden="true"
                  />
                  <strong>{AGENT_LABEL[activeAgent]}</strong>
                  {ctx?.model && <span className="tag">{ctx.model}</span>}
                </>
              ) : (
                <strong>Session details</strong>
              )}
            </div>
            <button
              type="button"
              className="usage-pop-refresh"
              onClick={() => load(true)}
              disabled={refreshing}
              title="Refresh quota & context"
            >
              {refreshing ? '…' : '↻'}
            </button>
          </div>
          {variant === 'rail' && (
            <div className="usage-pop-session-meta">
              <span className={`dot ${s.status}`} />
              <span className="usage-pop-session-name" title={s.name}>
                {s.name}
              </span>
              {s.branch && <span className="tag">{s.branch}</span>}
            </div>
          )}

          {error && <p className="error">{error}</p>}

          {activeAgent && (
            <div className="usage-pop-meters">
              <div className="usage-pop-metric">
                <div className="usage-pop-metric-head">
                  <span className="muted">Context</span>
                  <span className={`usage-pop-metric-val ${ctxPct !== null ? levelClass(ctxPct) : ''}`}>
                    {ctx
                      ? ctxPct !== null
                        ? `${formatPct(ctxPct)} · ${formatTokens(ctx.context_tokens)}`
                        : `${formatTokens(ctx.context_tokens)} tok`
                      : '—'}
                  </span>
                </div>
                <div className="meter thin">
                  {ctxPct !== null && (
                    <div
                      className={`meter-fill ${levelClass(ctxPct)}`}
                      style={{ width: `${Math.min(100, Math.max(0, ctxPct))}%` }}
                    />
                  )}
                </div>
                <div className="usage-pop-metric-sub muted">
                  {ctx
                    ? `${fmtNum(ctx.context_tokens)}${ctx.context_window ? ` / ${fmtNum(ctx.context_window)}` : ''} tokens · ${fmtNum(ctx.messages)} ${ctx.messages === 1 ? 'turn' : 'turns'}`
                    : 'No turns recorded yet'}
                </div>
              </div>

              <div className="usage-pop-metric">
                <div className="usage-pop-metric-head">
                  <span className="muted">5h limit</span>
                  <span className={`usage-pop-metric-val ${fivePct !== null ? levelClass(fivePct) : 'muted'}`}>
                    {fiveText}
                  </span>
                </div>
                <div className="meter thin">
                  {fivePct !== null && (
                    <div
                      className={`meter-fill ${levelClass(fivePct)}`}
                      style={{ width: `${Math.min(100, Math.max(0, fivePct))}%` }}
                    />
                  )}
                </div>
                <div className="usage-pop-metric-sub muted">
                  {fivePct !== null
                    ? formatReset(activeQuota?.five_hour?.resets_at ?? null, now) ?? 'Active window'
                    : loadingQuota
                      ? 'Checking quota…'
                      : activeQuota?.error ?? 'Unavailable'}
                </div>
              </div>

              <div className="usage-pop-metric">
                <div className="usage-pop-metric-head">
                  <span className="muted">Weekly limit</span>
                  <span className={`usage-pop-metric-val ${weekPct !== null ? levelClass(weekPct) : 'muted'}`}>
                    {weekText}
                  </span>
                </div>
                <div className="meter thin">
                  {weekPct !== null && (
                    <div
                      className={`meter-fill ${levelClass(weekPct)}`}
                      style={{ width: `${Math.min(100, Math.max(0, weekPct))}%` }}
                    />
                  )}
                </div>
                <div className="usage-pop-metric-sub muted">
                  {weekPct !== null
                    ? formatReset(activeQuota?.weekly?.resets_at ?? null, now) ?? 'Active window'
                    : loadingQuota
                      ? 'Checking quota…'
                      : activeQuota?.error ?? 'Unavailable'}
                </div>
              </div>
            </div>
          )}

          {ctx && (
            <div className="usage-pop-tokens">
              <div>
                <span className="muted">Input</span>
                <span>{formatTokens(ctx.input_tokens)}</span>
              </div>
              <div>
                <span className="muted">Output</span>
                <span>{formatTokens(ctx.output_tokens)}</span>
              </div>
              <div>
                <span className="muted">Cache read</span>
                <span>{formatTokens(ctx.cache_read_input_tokens)}</span>
              </div>
              {ctx.cache_creation_input_tokens > 0 && (
                <div>
                  <span className="muted">Cache write</span>
                  <span>{formatTokens(ctx.cache_creation_input_tokens)}</span>
                </div>
              )}
            </div>
          )}

          <details className="usage-pop-details">
            <summary>Session info</summary>
            <dl>
              <div>
                <dt>Status</dt>
                <dd>{STATUS_LABEL[s.status]}</dd>
              </div>
              <div>
                <dt>Agent</dt>
                <dd>{AGENT_LABEL[s.agent] ?? s.agent}</dd>
              </div>
              <div>
                <dt>Directory</dt>
                <dd>
                  <code>{s.cwd}</code>
                </dd>
              </div>
              {s.branch && (
                <div>
                  <dt>Branch</dt>
                  <dd>{s.branch}</dd>
                </div>
              )}
              {s.worktree && (
                <div>
                  <dt>Worktree</dt>
                  <dd>
                    <code>{s.worktree}</code>
                  </dd>
                </div>
              )}
              <div>
                <dt>{s.running ? 'Age' : 'Ran for'}</dt>
                <dd>{formatDuration((s.ended_at ?? now) - s.started_at)}</dd>
              </div>
            </dl>
          </details>
        </div>
      )}
    </div>
  )
}

function RailRingButton({
  pct,
  lvl,
  fallbackStroke,
  label,
  centerText,
  centerDot,
  active,
  title,
  ariaLabel,
  onClick,
}: {
  pct: number
  lvl: 'ok' | 'warn' | 'crit' | null
  fallbackStroke?: string
  label: string
  centerText?: string
  centerDot?: { status: string; color?: string }
  active: boolean
  title: string
  ariaLabel: string
  onClick: () => void
}) {
  const radius = 10
  const circ = 2 * Math.PI * radius
  const clamped = Math.min(100, Math.max(0, pct))
  const offset = circ * (1 - clamped / 100)

  return (
    <button
      type="button"
      className={`right-nav-btn rail-usage-btn ${active ? 'on' : ''}`}
      onClick={onClick}
      title={title}
      aria-expanded={active}
      aria-label={ariaLabel}
    >
      <span className="rail-ring-wrap" aria-hidden="true">
        <svg width="24" height="24" viewBox="0 0 24 24">
          <circle className="rail-ring-bg" cx="12" cy="12" r={radius} />
          {clamped > 0 && (
            <circle
              className={`rail-ring-fill ${lvl ?? 'soft'}`}
              cx="12"
              cy="12"
              r={radius}
              strokeDasharray={circ}
              strokeDashoffset={offset}
              style={!lvl && fallbackStroke ? { stroke: fallbackStroke } : undefined}
            />
          )}
        </svg>
        {centerText ? (
          <span className="rail-ring-center-lbl">{centerText}</span>
        ) : centerDot ? (
          <span
            className={`rail-ring-dot ${centerDot.status}`}
            style={centerDot.color ? { background: centerDot.color } : undefined}
          />
        ) : null}
      </span>
      <span className={`right-nav-lbl rail-usage-lbl ${lvl ?? ''}`}>{label}</span>
    </button>
  )
}

function ChipMetric({
  label,
  value,
  pct,
  indeterminate = false,
  agentColor,
}: {
  label: string
  value: string
  pct: number | null
  indeterminate?: boolean
  agentColor?: string
}) {
  const lvl = pct !== null ? levelClass(pct) : null
  return (
    <span className="usage-chip-item">
      <span className="usage-chip-row">
        <span className="usage-chip-lbl">{label}</span>
        <span className={`usage-chip-val ${lvl ?? ''}`}>{value}</span>
      </span>
      <span className="usage-chip-bar" aria-hidden="true">
        {pct !== null ? (
          <span
            className={`usage-chip-bar-fill ${lvl}`}
            style={{ width: `${Math.min(100, Math.max(pct > 0 ? 4 : 0, pct))}%` }}
          />
        ) : indeterminate ? (
          <span
            className="usage-chip-bar-fill soft"
            style={{ width: '42%', background: agentColor }}
          />
        ) : null}
      </span>
    </span>
  )
}
