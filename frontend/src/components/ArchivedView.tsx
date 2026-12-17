import { useMemo, useState } from 'react'
import type { SessionInfo } from '../lib/api'
import { STATUS_LABEL } from '../lib/status'

type Props = {
  sessions: SessionInfo[]
  onSelect: (id: string) => void
  onUnarchive: (s: SessionInfo) => Promise<void>
  onDelete: (s: SessionInfo) => void
}

export function formatRelativeTime(ms: number): string {
  const diff = Math.max(0, Date.now() - ms)
  const mins = Math.floor(diff / 60_000)
  if (mins < 1) return 'just now'
  if (mins < 60) return `${mins}m ago`
  const hours = Math.floor(mins / 60)
  if (hours < 24) return `${hours}h ago`
  const days = Math.floor(hours / 24)
  if (days < 7) return `${days}d ago`
  return new Date(ms).toLocaleDateString(undefined, { month: 'short', day: 'numeric' })
}

export function ArchivedView({ sessions, onSelect, onUnarchive, onDelete }: Props) {
  const [query, setQuery] = useState('')
  const [projectFilter, setProjectFilter] = useState<string>('all')
  const [busyId, setBusyId] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)

  const hasProjectless = useMemo(() => sessions.some((s) => !s.project), [sessions])

  const projects = useMemo(() => {
    const set = new Set<string>()
    for (const s of sessions) {
      if (s.project) set.add(s.project)
    }
    return [...set].sort((a, b) => a.localeCompare(b))
  }, [sessions])

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase()
    return sessions.filter((s) => {
      if (projectFilter === '__none__' && s.project !== null) return false
      if (projectFilter !== 'all' && projectFilter !== '__none__' && s.project !== projectFilter) return false
      if (!q) return true
      return [s.name, s.project ?? 'no project', s.branch, s.command, s.cwd]
        .filter(Boolean)
        .some((v) => v!.toLowerCase().includes(q))
    })
  }, [sessions, query, projectFilter])

  async function handleUnarchive(s: SessionInfo) {
    setBusyId(s.id)
    setError(null)
    try {
      await onUnarchive(s)
    } catch (e) {
      setError((e as Error).message)
    } finally {
      setBusyId(null)
    }
  }

  return (
    <div className="archived-page">
      <div className="archived-wrap">
        <header className="settings-head">
          <div>
            <h2>Archived sessions</h2>
            <p className="muted">
              {sessions.length === 0
                ? 'Closed sessions are archived here instead of deleted.'
                : `${sessions.length} ${sessions.length === 1 ? 'past session' : 'past sessions'} saved with full chat history.`}
            </p>
          </div>
        </header>

        {sessions.length > 0 && (
          <div className="archived-toolbar">
            <input
              type="search"
              className="archived-search"
              placeholder="Filter by name, project, branch or command…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
            {projects.length + (hasProjectless ? 1 : 0) > 1 && (
              <select
                aria-label="Filter by project"
                value={projectFilter}
                onChange={(e) => setProjectFilter(e.target.value)}
              >
                <option value="all">All projects</option>
                {hasProjectless && <option value="__none__">No project</option>}
                {projects.map((proj) => (
                  <option key={proj} value={proj}>
                    {proj}
                  </option>
                ))}
              </select>
            )}
          </div>
        )}

        {error && (
          <p className="error" onClick={() => setError(null)} title="Dismiss">
            {error}
          </p>
        )}

        {sessions.length === 0 ? (
          <div className="archived-empty">
            <p>No archived sessions yet.</p>
            <p className="muted">Click × on any session in the sidebar to archive it here.</p>
          </div>
        ) : filtered.length === 0 ? (
          <div className="archived-empty">
            <p>No archived sessions match your filter.</p>
          </div>
        ) : (
          <ul className="archived-list">
            {filtered.map((s) => {
              const ts = s.archived_at ?? s.ended_at ?? s.started_at
              const isBusy = busyId === s.id
              return (
                <li key={s.id} className="archived-item" onClick={() => onSelect(s.id)}>
                  <span className={`dot ${s.status}`} title={STATUS_LABEL[s.status]} />
                  <div className="archived-item-main">
                    <div className="archived-item-top">
                      <span className="archived-item-name">{s.name}</span>
                      <span className="archived-item-time" title={new Date(ts).toLocaleString()}>
                        {formatRelativeTime(ts)}
                      </span>
                    </div>
                    <div className="archived-item-meta" title={s.project ? s.cwd : 'Temporary workspace'}>
                      <span>
                        {s.project ? [s.project, s.branch].filter(Boolean).join(' · ') : 'No project'}
                      </span>
                      {s.worktree && <span className="tag">wt</span>}
                      <span className="archived-item-cmd">
                        <code>{s.command}</code>
                      </span>
                    </div>
                  </div>
                  <div className="archived-item-actions" onClick={(e) => e.stopPropagation()}>
                    <button
                      type="button"
                      className="archived-action"
                      disabled={isBusy}
                      title="Restore to active sidebar"
                      onClick={() => handleUnarchive(s)}
                    >
                      Restore
                    </button>
                    <button
                      type="button"
                      className="kill archived-delete"
                      disabled={isBusy}
                      title="Delete permanently"
                      onClick={() => onDelete(s)}
                    >
                      ×
                    </button>
                  </div>
                </li>
              )
            })}
          </ul>
        )}
      </div>
    </div>
  )
}
