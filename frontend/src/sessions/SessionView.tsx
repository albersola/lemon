import { useCallback, useEffect, useRef, useState } from 'react'
import { api, type DiffBase, type SessionInfo } from '../lib/api'
import { STATUS_LABEL } from '../lib/status'
import { Changes, type ChangesState } from './Changes'
import { ChatView } from './ChatView'
import { Files, type OpenFileTarget } from './Files'
import { Terminal } from './Terminal'
import { SessionUsageChip } from './SessionUsageChip'
import { formatRelativeTime } from '../components/ArchivedView'

type PanelTab = 'changes' | 'files' | 'shell'

const TABS: PanelTab[] = ['changes', 'files', 'shell']

const TAB_LABEL: Record<PanelTab, string> = {
  changes: 'Changes',
  files: 'Files',
  shell: 'Shell',
}

const SPLIT_WIDTH_KEY = 'lemon.ui.rightSplitPct'

function loadSplitPct(): number {
  try {
    const raw = Number(localStorage.getItem(SPLIT_WIDTH_KEY))
    if (Number.isFinite(raw) && raw >= 28 && raw <= 74) return raw
  } catch {
  }
  return 45
}

type Props = {
  session: SessionInfo
  showSidebarToggle?: boolean
  onToggleSidebar?: () => void
  onBackToArchived?: () => void
  onUnarchive?: (s: SessionInfo) => Promise<void>
  onDelete?: (s: SessionInfo) => void
}

export function SessionView({
  session,
  showSidebarToggle,
  onToggleSidebar,
  onBackToArchived,
  onUnarchive,
  onDelete,
}: Props) {
  const [compact, setCompact] = useState(() =>
    typeof window !== 'undefined' ? window.matchMedia('(max-width: 960px)').matches : false,
  )
  useEffect(() => {
    const mq = window.matchMedia('(max-width: 960px)')
    const sync = () => setCompact(mq.matches)
    sync()
    mq.addEventListener('change', sync)
    return () => mq.removeEventListener('change', sync)
  }, [])

  const hasProject = Boolean(session.project)
  const visibleTabs: PanelTab[] = hasProject ? TABS : ['files', 'shell']

  const [rightTab, setRightTab] = useState<PanelTab | null>(null)
  const [rightExpanded, setRightExpanded] = useState(false)
  const [splitPct, setSplitPct] = useState<number>(loadSplitPct)
  const [resizing, setResizing] = useState(false)

  const [filesOpened, setFilesOpened] = useState(false)
  const [shellOpened, setShellOpened] = useState(false)
  const [shellGen, setShellGen] = useState(0)
  const [openTarget, setOpenTarget] = useState<OpenFileTarget | null>(null)
  const seqRef = useRef(0)
  const bodyRef = useRef<HTMLDivElement>(null)
  const changes = useChanges(session, hasProject)

  const closePanel = useCallback(() => {
    setRightTab(null)
    setRightExpanded(false)
  }, [])

  const openTab = useCallback(
    (t: PanelTab) => {
      if (t === 'files') setFilesOpened(true)
      if (t === 'shell') setShellOpened(true)
      if (t === 'changes') changes.refresh()

      setRightTab((cur) => {
        if (cur === t) {
          setRightExpanded(false)
          return null
        }
        return t
      })
    },
    [changes],
  )

  const handleOpenFile = useCallback((path: string, line?: number, endLine?: number) => {
    seqRef.current += 1
    setFilesOpened(true)
    setOpenTarget({ path, line, endLine, seq: seqRef.current })
    setRightTab('files')
  }, [])

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.altKey && !e.ctrlKey && !e.metaKey && e.key === ']') {
        e.preventDefault()
        if (rightTab) {
          closePanel()
        } else {
          openTab(hasProject ? 'changes' : 'files')
        }
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [rightTab, openTab, closePanel, hasProject])

  function startResize(e: React.PointerEvent) {
    if (compact || rightExpanded || !bodyRef.current) return
    e.preventDefault()
    setResizing(true)
    const rect = bodyRef.current.getBoundingClientRect()
    const railWidth = 56
    const usable = Math.max(300, rect.width - railWidth)

    const onMove = (ev: PointerEvent) => {
      const fromRight = rect.right - railWidth - ev.clientX
      const pct = Math.min(74, Math.max(28, (fromRight / usable) * 100))
      setSplitPct(pct)
    }
    const onUp = () => {
      setResizing(false)
      window.removeEventListener('pointermove', onMove)
      window.removeEventListener('pointerup', onUp)
      setSplitPct((val) => {
        try {
          localStorage.setItem(SPLIT_WIDTH_KEY, String(Math.round(val)))
        } catch {
        }
        return val
      })
    }
    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', onUp)
  }

  const showPrimary = compact ? rightTab === null : !(rightTab !== null && rightExpanded)
  const showRightDrawer = rightTab !== null
  const primaryActive = showPrimary

  return (
    <div className={`session-view ${resizing ? 'is-resizing' : ''}`}>
      <SessionBanner
        session={session}
        onBackToArchived={onBackToArchived}
        onUnarchive={onUnarchive}
        onDelete={onDelete}
      />

      <div className="session-workspace" ref={bodyRef}>
        {showSidebarToggle && onToggleSidebar && (
          <button
            type="button"
            className="floating-session-pill"
            onClick={onToggleSidebar}
            aria-label="Open sessions sidebar"
            title={`${session.name} — Toggle sidebar (Alt+[)`}
          >
            <SidebarExpandIcon />
            <span className={`dot ${session.status}`} title={STATUS_LABEL[session.status]} />
            <span className="floating-pill-name">{session.name}</span>
            {session.branch && <span className="floating-pill-branch">{session.branch}</span>}
          </button>
        )}

        <section className={`session-primary ${showPrimary ? '' : 'hidden'}`}>
          <ChatView
            session={session}
            active={primaryActive}
            onOpenFile={handleOpenFile}
            onTurnFinished={hasProject ? changes.refresh : undefined}
          />
        </section>

        {!compact && showRightDrawer && !rightExpanded && (
          <div
            className="split-resizer"
            role="separator"
            aria-orientation="vertical"
            aria-label="Resize side panel"
            onPointerDown={startResize}
          />
        )}

        <section
          className={`session-right-panel ${showRightDrawer ? '' : 'hidden'} ${rightExpanded || compact ? 'expanded' : ''}`}
          style={!compact && showRightDrawer && !rightExpanded ? { width: `${splitPct}%` } : undefined}
        >
          {rightTab && (
            <div className="right-panel-head">
              <div className="right-panel-title">
                <TabIcon tab={rightTab} />
                <span>{TAB_LABEL[rightTab]}</span>
                {rightTab === 'changes' && changes.count > 0 && (
                  <span className="right-panel-badge">{changes.count}</span>
                )}
              </div>
              <div className="right-panel-actions">
                {!compact && (
                  <button
                    type="button"
                    className="right-panel-btn"
                    title={rightExpanded ? 'Split view' : 'Expand panel'}
                    aria-label={rightExpanded ? 'Split view' : 'Expand panel'}
                    onClick={() => setRightExpanded((v) => !v)}
                  >
                    {rightExpanded ? <SplitIcon /> : <ExpandIcon />}
                  </button>
                )}
                <button
                  type="button"
                  className="right-panel-btn right-panel-close-btn"
                  title="Close panel (Alt+])"
                  aria-label="Close panel"
                  onClick={closePanel}
                >
                  <CloseIcon />
                  <span>Close</span>
                </button>
              </div>
            </div>
          )}

          <div className="right-panel-body">
            {shellOpened && (
              <div className={`pane ${rightTab === 'shell' ? '' : 'hidden'}`}>
                <Terminal
                  key={shellGen}
                  id={session.id}
                  active={rightTab === 'shell'}
                  onRestart={() => setShellGen((g) => g + 1)}
                  onOpenFile={handleOpenFile}
                />
              </div>
            )}
            {filesOpened && (
              <div className={`pane ${rightTab === 'files' ? '' : 'hidden'}`}>
                <Files sessionId={session.id} openTarget={openTarget} />
              </div>
            )}
            {hasProject && rightTab === 'changes' && (
              <div className="pane">
                <Changes
                  session={session}
                  base={changes.base}
                  onBase={changes.setBase}
                  changes={changes.state}
                  onRefresh={changes.refresh}
                />
              </div>
            )}
          </div>
        </section>

        <nav className="right-sidenav" aria-label="Session panels">
          <div className="right-sidenav-tabs">
            {visibleTabs.map((t) => {
              const isActive = rightTab === t
              return (
                <button
                  key={t}
                  type="button"
                  className={`right-nav-btn ${isActive ? 'on' : ''}`}
                  onClick={() => openTab(t)}
                  title={isActive ? `Close ${TAB_LABEL[t]}` : TAB_LABEL[t]}
                  aria-pressed={isActive}
                >
                  <span className="right-nav-icon">
                    <TabIcon tab={t} />
                    {t === 'changes' && changes.count > 0 && (
                      <span className="right-nav-badge">{changes.count > 99 ? '99+' : changes.count}</span>
                    )}
                  </span>
                  <span className="right-nav-lbl">{TAB_LABEL[t]}</span>
                </button>
              )
            })}
            {rightTab !== null && (
              <button
                type="button"
                className="right-nav-btn right-nav-close"
                onClick={closePanel}
                title="Close panel (Alt+])"
                aria-label="Close panel"
              >
                <span className="right-nav-icon">
                  <PanelRightCloseIcon />
                </span>
                <span className="right-nav-lbl">Close</span>
              </button>
            )}
          </div>

          <div className="right-sidenav-foot">
            <SessionUsageChip session={session} variant="rail" />
          </div>
        </nav>
      </div>
    </div>
  )
}

function useChanges(session: SessionInfo, enabled: boolean) {
  const [base, setBase] = useState<DiffBase>(session.worktree && session.base_ref ? 'fork' : 'head')
  const [state, setState] = useState<ChangesState | null>(null)
  const seq = useRef(0)

  const refresh = useCallback(() => {
    if (!enabled) return
    const n = ++seq.current
    api
      .changes(session.id, base)
      .then((files) => n === seq.current && setState({ base, files, at: Date.now() }))
      .catch((e) => n === seq.current && setState({ base, error: (e as Error).message }))
  }, [session.id, base, enabled])

  useEffect(() => {
    if (!enabled) return
    refresh()
  }, [refresh, enabled])

  const prevStatus = useRef(session.status)
  useEffect(() => {
    if (enabled && prevStatus.current === 'working' && session.status !== 'working') refresh()
    prevStatus.current = session.status
  }, [session.status, refresh, enabled])

  const count = enabled && state?.base === base && 'files' in state ? state.files.length : 0
  return { base, setBase, state, refresh, count }
}

function SessionBanner({
  session,
  onBackToArchived,
  onUnarchive,
  onDelete,
}: Omit<Props, 'showSidebarToggle' | 'onToggleSidebar'>) {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function unarchive() {
    if (!onUnarchive) return
    setBusy(true)
    setError(null)
    try {
      await onUnarchive(session)
    } catch (e) {
      setError((e as Error).message)
      setBusy(false)
    }
  }

  if (!session.archived_at) return null

  return (
    <div className="session-banner">
      {onBackToArchived && (
        <button type="button" onClick={onBackToArchived}>
          ← Archived
        </button>
      )}
      <span className="text" title={new Date(session.archived_at).toLocaleString()}>
        Archived {formatRelativeTime(session.archived_at)} · read-only history.
        {error && <span className="error"> {error}</span>}
      </span>
      {onUnarchive && (
        <button type="button" onClick={unarchive} disabled={busy} title="Restore and continue this chat">
          Restore
        </button>
      )}
      {onDelete && (
        <button type="button" className="danger" onClick={() => onDelete(session)} disabled={busy}>
          Delete
        </button>
      )}
    </div>
  )
}

function TabIcon({ tab }: { tab: PanelTab }) {
  switch (tab) {
    case 'changes':
      return (
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <circle cx="6" cy="6" r="2.5" stroke="currentColor" strokeWidth="1.7" />
          <circle cx="18" cy="18" r="2.5" stroke="currentColor" strokeWidth="1.7" />
          <path d="M6 8.5v9M18 15.5V9a3 3 0 0 0-3-3h-2" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" />
          <path d="M15 4l-2 2 2 2" stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      )
    case 'files':
      return (
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path
            d="M3 6.5A2.5 2.5 0 0 1 5.5 4H9l2 2.5h7.5A2.5 2.5 0 0 1 21 9v8.5a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5v-11Z"
            stroke="currentColor"
            strokeWidth="1.7"
            strokeLinejoin="round"
          />
        </svg>
      )
    case 'shell':
      return (
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path d="M5 7l5 5-5 5M12 17h7" stroke="currentColor" strokeWidth="1.9" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      )
  }
}

function CloseIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path d="M6 6l12 12M18 6L6 18" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
    </svg>
  )
}

function PanelRightCloseIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="3" y="4" width="18" height="16" rx="2" stroke="currentColor" strokeWidth="1.8" />
      <path d="M15 4v16" stroke="currentColor" strokeWidth="1.8" />
      <path d="M9 10l2 2-2 2" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function SidebarExpandIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="3" y="4" width="18" height="16" rx="2" stroke="currentColor" strokeWidth="1.8" />
      <path d="M9 4v16" stroke="currentColor" strokeWidth="1.8" />
      <path d="M13 10l2 2-2 2" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function ExpandIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path d="M15 4h5v5M9 20H4v-5M20 4l-6 6M4 20l6-6" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function SplitIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="3" y="4" width="18" height="16" rx="2" stroke="currentColor" strokeWidth="1.8" />
      <path d="M12 4v16" stroke="currentColor" strokeWidth="1.8" />
    </svg>
  )
}
