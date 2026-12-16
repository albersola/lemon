import { useState } from 'react'
import type { SessionInfo } from '../lib/api'
import { getAgentDef } from '../lib/settings'
import { STATUS_LABEL } from '../lib/status'
import type { Alert } from '../hooks/useSessions'
import { useProviderUpdates } from '../hooks/useProviders'
import { ProviderUpdateDot } from './ProviderUpdateBadge'

type Props = {
  sessions: SessionInfo[]
  archivedCount: number
  selected: string | null
  activePage: 'new' | 'session' | 'usage' | 'stats' | 'archived' | 'settings'
  viewingArchived: boolean
  alerts: Record<string, Alert>
  connected: boolean
  newVersion: string | null
  error: string | null
  collapsed: boolean
  drawerOpen: boolean
  onCloseDrawer: () => void
  onToggleCollapse: () => void
  onDismissError: () => void
  onSelect: (id: string) => void
  onHome: () => void
  onUsage: () => void
  onStats: () => void
  onArchived: () => void
  onSettings: () => void
  onNew: () => void
  onArchive: (s: SessionInfo) => void
  onRename: (s: SessionInfo, name: string) => void
}

export function Sidebar(p: Props) {
  const [editing, setEditing] = useState<string | null>(null)
  const providerUpdates = useProviderUpdates()

  return (
    <>
      {p.drawerOpen && <div className="sidebar-backdrop" onClick={p.onCloseDrawer} aria-hidden="true" />}
      <aside className={`sidebar ${p.collapsed ? 'collapsed' : ''} ${p.drawerOpen ? 'drawer-open' : ''}`}>
        <header className="sidebar-head">
          <div className="sidebar-head-left">
            <button
              type="button"
              className="sidebar-collapse-btn"
              title="Collapse sidebar (Alt+[)"
              aria-label="Collapse sidebar"
              onClick={p.onToggleCollapse}
            >
              <SidebarCollapseIcon />
            </button>
            <h1 className="sidebar-brand" onClick={p.onHome} title="New session page">
              lemon
              {!p.connected && (
                <span className="offline" title="Reconnecting to the server…">
                  offline
                </span>
              )}
            </h1>
          </div>
          <button className="add" title="New session" onClick={p.onNew}>
            ＋
          </button>
        </header>
      {p.newVersion && (
        <div className="update-banner">
          <span>New Lemon version ({p.newVersion})</span>
          <button className="primary" onClick={() => location.reload()}>
            Reload
          </button>
        </div>
      )}
      {p.error && (
        <p className="error" onClick={p.onDismissError} title="Dismiss">
          {p.error}
        </p>
      )}
      <ul className="sessions">
        {p.sessions.map((s) => {
          const alert = p.alerts[s.id]
          const agentDef = getAgentDef(s.agent)
          return (
            <li
              key={s.id}
              className={s.id === p.selected ? 'active' : ''}
              onClick={() => p.onSelect(s.id)}
            >
              <span className={`dot ${s.status}`} title={STATUS_LABEL[s.status]} />
              <div className="session-text">
                {editing === s.id ? (
                  <input
                    className="rename"
                    autoFocus
                    defaultValue={s.name}
                    onClick={(e) => e.stopPropagation()}
                    onBlur={(e) => {
                      const v = e.currentTarget.value.trim()
                      if (v && v !== s.name) p.onRename(s, v)
                      setEditing(null)
                    }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') e.currentTarget.blur()
                      if (e.key === 'Escape') setEditing(null)
                    }}
                  />
                ) : (
                  <div className="session-title-row">
                    <span
                      className="name"
                      title={`${s.name} — double-click to rename`}
                      onDoubleClick={(e) => {
                        e.stopPropagation()
                        setEditing(s.id)
                      }}
                    >
                      {s.name}
                    </span>
                    {alert && <span className={`badge ${alert}`} title={alert} />}
                  </div>
                )}
                <div className="session-meta-row" title={[agentDef.label, s.project, s.branch, s.cwd].filter(Boolean).join(' · ')}>
                  <span className="session-meta-path">
                    {s.project && <span className="session-proj">{s.project}</span>}
                    {s.project && s.branch && <span className="session-meta-sep">·</span>}
                    {s.branch && <span className="session-branch">{s.branch}</span>}
                    {!s.project && !s.branch && <span className="session-branch">{s.cwd}</span>}
                  </span>
                  <span className="session-tags">
                    <span className="tag tag-agent" title={agentDef.label}>
                      <span className="agent-dot" style={{ background: agentDef.color }} />
                      {agentDef.id}
                    </span>
                    {s.worktree && <span className="tag">wt</span>}
                  </span>
                </div>
              </div>
              <button
                className="kill"
                title={s.status === 'working' ? 'Stop & archive session' : 'Archive session'}
                aria-label="Archive session"
                onClick={(e) => {
                  e.stopPropagation()
                  p.onArchive(s)
                }}
              >
                ×
              </button>
            </li>
          )
        })}
      </ul>
      <footer className="sidebar-foot compact-icons" aria-label="Navigation">
        <button
          type="button"
          className={`sidebar-icon-btn ${p.activePage === 'usage' ? 'active' : ''}`}
          onClick={p.onUsage}
          title="Usage & Quotas"
          aria-label="Usage"
        >
          <UsageIcon />
        </button>
        <button
          type="button"
          className={`sidebar-icon-btn ${p.activePage === 'stats' ? 'active' : ''}`}
          onClick={p.onStats}
          title="Stats"
          aria-label="Stats"
        >
          <StatsIcon />
        </button>
        <button
          type="button"
          className={`sidebar-icon-btn ${p.activePage === 'archived' || p.viewingArchived ? 'active' : ''}`}
          onClick={p.onArchived}
          title={p.archivedCount > 0 ? `Archived (${p.archivedCount})` : 'Archived'}
          aria-label="Archived"
        >
          <ArchiveIcon />
          {p.archivedCount > 0 && (
            <span className="sidebar-icon-badge">{p.archivedCount > 99 ? '99+' : p.archivedCount}</span>
          )}
        </button>
        <button
          type="button"
          className={`sidebar-icon-btn ${p.activePage === 'settings' ? 'active' : ''}`}
          onClick={p.onSettings}
          title={providerUpdates.tooltip ? `Settings — ${providerUpdates.tooltip}` : 'Settings'}
          aria-label={providerUpdates.tooltip ? `Settings (${providerUpdates.tooltip})` : 'Settings'}
        >
          <GearIcon />
          <ProviderUpdateDot />
        </button>
      </footer>
    </aside>
    </>
  )
}

function SidebarCollapseIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="3" y="4" width="18" height="16" rx="2" stroke="currentColor" strokeWidth="1.8" />
      <path d="M9 4v16" stroke="currentColor" strokeWidth="1.8" />
      <path d="M15 10l-2 2 2 2" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function UsageIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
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
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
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

function ArchiveIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect
        x="3"
        y="4"
        width="18"
        height="4"
        rx="1"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M5 8v10a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M10 12h4"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function GearIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1Z"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}
