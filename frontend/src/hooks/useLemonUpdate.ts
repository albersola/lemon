import { useCallback, useEffect, useSyncExternalStore } from 'react'
import { api, type LemonUpdateStatus } from '../lib/api'

const CHECK_INTERVAL_MS = 60 * 60_000
const POLL_MS = 2_000
const UPDATE_TIMEOUT_MS = 5 * 60_000
const DISMISS_KEY = 'lemon.update.dismissed'

export type UpdatePhase = 'idle' | 'starting' | 'updating' | 'failed'

export type LemonUpdateSnapshot = {
  status: LemonUpdateStatus | null
  checking: boolean
  phase: UpdatePhase
  error: string | null
  dismissed: string | null
}

let snapshot: LemonUpdateSnapshot = {
  status: null,
  checking: false,
  phase: 'idle',
  error: null,
  dismissed: readDismissed(),
}

const listeners = new Set<() => void>()
let inflight: Promise<void> | null = null
let pollTimer: ReturnType<typeof setTimeout> | null = null

function readDismissed(): string | null {
  try {
    return localStorage.getItem(DISMISS_KEY)
  } catch {
    return null
  }
}

function setSnapshot(patch: Partial<LemonUpdateSnapshot>) {
  snapshot = { ...snapshot, ...patch }
  for (const fn of listeners) fn()
}

function subscribe(fn: () => void) {
  listeners.add(fn)
  return () => {
    listeners.delete(fn)
  }
}

const getSnapshot = () => snapshot

export function checkLemonUpdate(force = false): Promise<void> {
  if (inflight && !force) return inflight
  setSnapshot({ checking: true })
  const req = api
    .lemonUpdate(force)
    .then((status) => {
      setSnapshot({ status, checking: false })
      // Page (re)loaded while an update started elsewhere is still running: follow it.
      if (status.job?.state === 'running' && snapshot.phase === 'idle') {
        followUpdate(status.current_version, Date.now())
      }
    })
    .catch(() => setSnapshot({ checking: false }))
    .finally(() => {
      if (inflight === req) inflight = null
    })
  inflight = req
  return req
}

/** Polls until the server comes back on a different version (then reloads) or the job fails. */
function followUpdate(fromVersion: string, startedAt: number) {
  if (pollTimer) clearTimeout(pollTimer)
  setSnapshot({ phase: 'updating', error: null })
  let sawRunning = false

  const tick = async () => {
    pollTimer = null
    try {
      // /api/health exists in every release, so it also detects the restart into a new version.
      const health = await api.health()
      if (health.version !== fromVersion) {
        location.reload()
        return
      }
      const status = await api.lemonUpdate()
      if (status.job?.state === 'running') sawRunning = true
      if (status.job?.state === 'failed') {
        setSnapshot({
          status,
          phase: 'failed',
          error: status.job.log || 'The update failed. Check `journalctl --user -u lemon-update`.',
        })
        return
      }
      // The job finished without changing the version (e.g. the installer rolled back).
      if (sawRunning && !status.job) {
        setSnapshot({
          status,
          phase: 'failed',
          error: `Lemon is still on ${status.current_version} after the update. Check \`journalctl --user -u lemon-update\`.`,
        })
        return
      }
    } catch {
      // The server is restarting; keep waiting.
    }
    if (Date.now() - startedAt > UPDATE_TIMEOUT_MS) {
      setSnapshot({ phase: 'failed', error: 'The update is taking too long. Reload the page to check again.' })
      return
    }
    pollTimer = setTimeout(tick, POLL_MS)
  }
  pollTimer = setTimeout(tick, POLL_MS)
}

export async function startLemonUpdate() {
  if (snapshot.phase === 'starting' || snapshot.phase === 'updating') return
  const fromVersion = snapshot.status?.current_version
  setSnapshot({ phase: 'starting', error: null })
  try {
    const status = await api.startLemonUpdate()
    setSnapshot({ status })
    followUpdate(fromVersion ?? status.current_version, Date.now())
  } catch (e) {
    setSnapshot({ phase: 'failed', error: e instanceof Error ? e.message : 'Could not start the update' })
  }
}

export function dismissLemonUpdate(version: string) {
  try {
    localStorage.setItem(DISMISS_KEY, version)
  } catch {
    // ignore
  }
  setSnapshot({ dismissed: version })
}

export function clearLemonUpdateError() {
  setSnapshot({ phase: 'idle', error: null })
}

/** Mount once near the app root: checks on load and then hourly. */
export function useLemonUpdateChecker() {
  useEffect(() => {
    void checkLemonUpdate()
    const id = setInterval(() => void checkLemonUpdate(), CHECK_INTERVAL_MS)
    return () => clearInterval(id)
  }, [])
}

export function useLemonUpdate() {
  const state = useSyncExternalStore(subscribe, getSnapshot, getSnapshot)
  const refresh = useCallback(() => void checkLemonUpdate(true), [])
  const status = state.status
  const available = Boolean(status?.update_available && status.latest_version)
  return {
    ...state,
    available,
    /** Show the sidebar banner: an update the user hasn't dismissed, or one in progress. */
    showBanner:
      state.phase !== 'idle' || (available && state.dismissed !== status?.latest_version),
    refresh,
    start: startLemonUpdate,
    dismiss: dismissLemonUpdate,
    clearError: clearLemonUpdateError,
  }
}
