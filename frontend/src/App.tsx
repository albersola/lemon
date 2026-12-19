import { useCallback, useEffect, useRef, useState } from 'react'
import { api, setAuthProblemHandler, type SessionInfo } from './lib/api'
import { AuthSetup, Login } from './components/Login'
import { NewSessionComposer } from './sessions/NewSessionComposer'
import { NewSessionDialog } from './sessions/NewSessionDialog'
import { DeleteDialog } from './sessions/DeleteDialog'
import { SessionView } from './sessions/SessionView'
import { ArchivedView } from './components/ArchivedView'
import { SettingsView } from './components/SettingsView'
import { Sidebar } from './components/Sidebar'
import { LemonIcon } from './components/LemonIcon'
import { useSessions, type Alert } from './hooks/useSessions'
import { prefetchProjects } from './hooks/useProjects'
import { prefetchProviders } from './hooks/useProviders'
import { useLemonUpdateChecker } from './hooks/useLemonUpdate'
import { hydrateSettingsFromServer, loadSettings } from './lib/settings'

type Auth = 'checking' | 'login' | 'unconfigured' | 'ready'

type Route =
  | { page: 'new' }
  | { page: 'usage' }
  | { page: 'stats' }
  | { page: 'archived' }
  | { page: 'settings' }
  | { page: 'session'; id: string }

function parseRoute(pathname: string): Route {
  if (pathname === '/usage' || pathname === '/usage/') return { page: 'usage' }
  if (pathname === '/stats' || pathname === '/stats/' || pathname === '/usage/stats' || pathname === '/usage/stats/') {
    return { page: 'stats' }
  }
  if (pathname === '/archived' || pathname === '/archived/') return { page: 'archived' }
  if (pathname === '/settings' || pathname === '/settings/') return { page: 'settings' }
  const m = pathname.match(/^\/session\/([^/]+)\/?$/)
  if (m) return { page: 'session', id: decodeURIComponent(m[1]) }
  return { page: 'new' }
}

function routePath(r: Route): string {
  if (r.page === 'usage') return '/usage'
  if (r.page === 'stats') return '/stats'
  if (r.page === 'archived') return '/archived'
  if (r.page === 'settings') return '/settings'
  if (r.page === 'session') return `/session/${encodeURIComponent(r.id)}`
  return '/'
}

export default function App() {
  const [auth, setAuth] = useState<Auth>('checking')

  // 401 and "token not configured" are routed through the auth problem handler
  // before the request rejects; any other failure falls through to the workspace.
  const checkAuth = useCallback(
    () =>
      api
        .me()
        .then(() => setAuth('ready'))
        .catch(() => setAuth((cur) => (cur === 'checking' ? 'ready' : cur))),
    [],
  )

  useEffect(() => {
    setAuthProblemHandler(setAuth)
    void checkAuth()
  }, [checkAuth])

  if (auth === 'checking') return null
  if (auth === 'unconfigured') return <AuthSetup onRecheck={checkAuth} />
  if (auth === 'login') return <Login onLogin={() => setAuth('ready')} />
  return <Workspace onAuthLost={() => setAuth('login')} />
}

const ALERT_TEXT: Record<Alert, string> = {
  done: 'finished',
  failed: 'failed',
}

function notify(s: SessionInfo, alert: Alert) {
  if (!('Notification' in window) || Notification.permission !== 'granted') return
  const body = `${s.agent} — ${ALERT_TEXT[alert]}`
  const n = new Notification(`lemon: ${s.name} ${ALERT_TEXT[alert]}`, {
    body,
    icon: '/favicon.svg',
    tag: `${s.id}-${alert}`,
  })
  n.onclick = () => {
    window.focus()
    n.close()
  }
}

function requestNotifications() {
  if ('Notification' in window && Notification.permission === 'default') {
    Notification.requestPermission()
  }
}

function useNewVersion(connected: boolean) {
  const loaded = useRef<string | null>(null)
  const [newVersion, setNewVersion] = useState<string | null>(null)
  useEffect(() => {
    if (!connected) return
    api
      .health()
      .then((h) => {
        if (loaded.current === null) loaded.current = h.version
        else setNewVersion(h.version === loaded.current ? null : h.version)
      })
      .catch(() => {})
  }, [connected])
  return newVersion
}

const SIDEBAR_STORAGE_KEY = 'lemon.ui.sidebarCollapsed'

function loadSidebarCollapsed(): boolean {
  try {
    return localStorage.getItem(SIDEBAR_STORAGE_KEY) === '1'
  } catch {
    return false
  }
}

function useMediaQuery(query: string): boolean {
  const [matches, setMatches] = useState(() =>
    typeof window !== 'undefined' ? window.matchMedia(query).matches : false,
  )
  useEffect(() => {
    const mq = window.matchMedia(query)
    const onChange = () => setMatches(mq.matches)
    onChange()
    mq.addEventListener('change', onChange)
    return () => mq.removeEventListener('change', onChange)
  }, [query])
  return matches
}

function Workspace({ onAuthLost }: { onAuthLost: () => void }) {
  const [route, setRoute] = useState<Route>(() => parseRoute(window.location.pathname))
  const [alerts, setAlerts] = useState<Record<string, Alert>>({})
  const [creating, setCreating] = useState(false)
  const [confirming, setConfirming] = useState<{
    session: SessionInfo
    mode: 'archive' | 'delete'
    initialWorktree?: boolean
    initialForce?: boolean
    initialError?: string | null
  } | null>(null)
  const [error, setError] = useState<string | null>(null)
  const isNarrow = useMediaQuery('(max-width: 1024px)')
  const [sidebarCollapsed, setSidebarCollapsed] = useState<boolean>(loadSidebarCollapsed)
  const [drawerOpen, setDrawerOpen] = useState(false)
  const lastWorkspaceRouteRef = useRef<Route>(
    route.page === 'settings' || route.page === 'usage' || route.page === 'stats'
      ? { page: 'new' }
      : route,
  )

  const isSettingsLayout = route.page === 'settings' || route.page === 'usage' || route.page === 'stats'

  useEffect(() => {
    if (!isSettingsLayout) {
      lastWorkspaceRouteRef.current = route
    }
  }, [isSettingsLayout, route])

  const toggleSidebar = useCallback(() => {
    if (isNarrow) {
      setDrawerOpen((v) => !v)
    } else {
      setSidebarCollapsed((prev) => {
        const next = !prev
        try {
          localStorage.setItem(SIDEBAR_STORAGE_KEY, next ? '1' : '0')
        } catch {
        }
        return next
      })
    }
  }, [isNarrow])

  const navigate = useCallback((next: Route, replace = false) => {
    const path = routePath(next)
    if (window.location.pathname !== path) {
      if (replace) window.history.replaceState(null, '', path)
      else window.history.pushState(null, '', path)
    }
    setRoute(next)
    setDrawerOpen(false)
  }, [])

  useLemonUpdateChecker()

  useEffect(() => {
    prefetchProjects()
    hydrateSettingsFromServer()
    prefetchProviders()
  }, [])

  useEffect(() => {
    const onPop = () => setRoute(parseRoute(window.location.pathname))
    window.addEventListener('popstate', onPop)
    return () => window.removeEventListener('popstate', onPop)
  }, [])

  const selected = route.page === 'session' ? route.id : null

  const onAlert = useCallback(
    (s: SessionInfo, alert: Alert) => {
      const visible = s.id === selected && !document.hidden
      if (s.id !== selected) {
        setAlerts((a) => ({ ...a, [s.id]: alert }))
      }
      if (!visible) notify(s, alert)
    },
    [selected],
  )

  const { sessions, connected } = useSessions(onAlert, onAuthLost)
  const newVersion = useNewVersion(connected)
  const allSessions = [...sessions.values()]
  const activeList = allSessions
    .filter((s) => !s.archived_at)
    .sort((a, b) => b.last_activity_at - a.last_activity_at || b.started_at - a.started_at)
  const archivedList = allSessions
    .filter((s) => Boolean(s.archived_at))
    .sort(
      (a, b) =>
        (b.archived_at ?? b.ended_at ?? b.started_at) - (a.archived_at ?? a.ended_at ?? a.started_at),
    )
  const current = selected ? sessions.get(selected) : undefined

  const select = useCallback(
    (id: string, replace = false) => {
      navigate({ page: 'session', id }, replace)
      setAlerts((a) => {
        if (!(id in a)) return a
        const next = { ...a }
        delete next[id]
        return next
      })
    },
    [navigate],
  )

  async function archive(s: SessionInfo, opts: { worktree?: boolean; force?: boolean } = {}) {
    await api.archiveSession(s.id, opts)
    if (selected === s.id) navigate({ page: 'new' }, true)
  }

  async function unarchive(s: SessionInfo) {
    await api.unarchiveSession(s.id)
  }

  async function removePermanently(s: SessionInfo, opts: { worktree?: boolean; force?: boolean } = {}) {
    await api.deleteSession(s.id, opts)
    if (selected === s.id) navigate({ page: 'archived' }, true)
  }

  function requestArchive(s: SessionInfo) {
    const settings = loadSettings()
    const removeWt = Boolean(s.worktree) && settings.archiveRemoveWorktree
    const forceWt = removeWt && settings.archiveForceRemoveWorktree

    if (s.status === 'working') {
      setConfirming({
        session: s,
        mode: 'archive',
        initialWorktree: removeWt,
        initialForce: forceWt,
      })
      return
    }

    archive(s, { worktree: removeWt, force: forceWt }).catch((e) => {
      if (removeWt && !forceWt) {
        setConfirming({
          session: s,
          mode: 'archive',
          initialWorktree: true,
          initialForce: false,
          initialError: e.message,
        })
      } else {
        setError(e.message)
      }
    })
  }

  function requestDelete(s: SessionInfo) {
    setConfirming({ session: s, mode: 'delete' })
  }

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null
      const inTerminal = Boolean(target?.closest('.xterm'))
      const isAltN = e.altKey && !e.ctrlKey && !e.metaKey && e.key.toLowerCase() === 'n'
      const isCmdK = e.metaKey && !e.ctrlKey && e.key.toLowerCase() === 'k'
      const isCtrlKOutsideTerm = e.ctrlKey && !e.metaKey && !inTerminal && e.key.toLowerCase() === 'k'
      if (isAltN || isCmdK || isCtrlKOutsideTerm) {
        e.preventDefault()
        requestNotifications()
        setCreating((v) => !v)
        return
      }
      const isAltBracket = e.altKey && !e.ctrlKey && !e.metaKey && e.key === '['
      const isCmdB = (e.metaKey || (e.ctrlKey && !inTerminal)) && !e.altKey && e.key.toLowerCase() === 'b'
      if (isAltBracket || isCmdB) {
        e.preventDefault()
        toggleSidebar()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [toggleSidebar])

  const showSidebarToggle = isNarrow || sidebarCollapsed

  if (isSettingsLayout) {
    return (
      <div className="app app-settings">
        <SettingsView
          routePage={route.page}
          onNavigatePage={(page) => navigate({ page })}
          onBack={() => navigate(lastWorkspaceRouteRef.current)}
          onSelectSession={(id) => select(id)}
        />
        {creating && (
          <NewSessionDialog
            from={current}
            onClose={() => setCreating(false)}
            onCreated={(s) => {
              setCreating(false)
              select(s.id)
            }}
          />
        )}
      </div>
    )
  }

  return (
    <div className="app">
      <Sidebar
        sessions={activeList}
        archivedCount={archivedList.length}
        selected={selected}
        activePage={route.page}
        viewingArchived={Boolean(current?.archived_at)}
        alerts={alerts}
        connected={connected}
        newVersion={newVersion}
        error={error}
        collapsed={!isNarrow && sidebarCollapsed}
        drawerOpen={isNarrow && drawerOpen}
        onCloseDrawer={() => setDrawerOpen(false)}
        onToggleCollapse={toggleSidebar}
        onDismissError={() => setError(null)}
        onSelect={(id) => select(id)}
        onHome={() => navigate({ page: 'new' })}
        onStats={() => navigate({ page: 'stats' })}
        onArchived={() => navigate({ page: 'archived' })}
        onSettings={() => navigate({ page: 'settings' })}
        onNew={() => {
          setDrawerOpen(false)
          requestNotifications()
          setCreating(true)
        }}
        onArchive={requestArchive}
        onRename={(s, name) => api.renameSession(s.id, name).catch((e) => setError(e.message))}
      />
      <main className="main">
        {route.page !== 'session' && showSidebarToggle && (
          <button
            type="button"
            className="floating-sidebar-btn"
            onClick={toggleSidebar}
            aria-label="Open sidebar"
            title="Toggle sidebar (Alt+[)"
          >
            <SidebarExpandIcon />
            <LemonIcon size={16} className="brand-icon" />
            <span className="floating-sidebar-lbl">lemon</span>
          </button>
        )}
        <div className="main-body">
          {route.page === 'archived' ? (
            <ArchivedView
              sessions={archivedList}
              onSelect={(id) => select(id)}
              onUnarchive={unarchive}
              onDelete={requestDelete}
            />
          ) : route.page === 'session' ? (
            current ? (
              <SessionView
                key={current.id}
                session={current}
                showSidebarToggle={showSidebarToggle}
                onToggleSidebar={toggleSidebar}
                onBackToArchived={() => navigate({ page: 'archived' })}
                onUnarchive={unarchive}
                onDelete={requestDelete}
              />
            ) : connected ? (
              <div className="missing-session">
                {showSidebarToggle && (
                  <button type="button" onClick={toggleSidebar} style={{ marginRight: 8 }}>
                    ☰ Sessions
                  </button>
                )}
                <p>Session not found.</p>
                <button className="primary" onClick={() => navigate({ page: 'new' })}>
                  New session
                </button>
              </div>
            ) : null
          ) : (
            <div className="new-page">
              <NewSessionComposer
                variant="page"
                onCreated={(s) => {
                  requestNotifications()
                  select(s.id)
                }}
              />
            </div>
          )}
        </div>
      </main>
      {creating && (
        <NewSessionDialog
          from={current}
          onClose={() => setCreating(false)}
          onCreated={(s) => {
            setCreating(false)
            select(s.id)
          }}
        />
      )}
      {confirming && (
        <DeleteDialog
          session={confirming.session}
          mode={confirming.mode}
          initialWorktree={confirming.initialWorktree}
          initialForce={confirming.initialForce}
          initialError={confirming.initialError}
          onClose={() => setConfirming(null)}
          onConfirm={async (opts) => {
            if (confirming.mode === 'archive') {
              await archive(confirming.session, opts)
            } else {
              await removePermanently(confirming.session, opts)
            }
            setConfirming(null)
          }}
        />
      )}
    </div>
  )
}

function SidebarExpandIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="3" y="4" width="18" height="16" rx="2" stroke="currentColor" strokeWidth="1.8" />
      <path d="M9 4v16" stroke="currentColor" strokeWidth="1.8" />
      <path d="M13 10l2 2-2 2" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}
