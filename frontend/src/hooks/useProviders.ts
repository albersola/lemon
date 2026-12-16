import { useCallback, useEffect, useMemo, useSyncExternalStore } from 'react'
import {
  api,
  type AgentKind,
  type ProviderActionResponse,
  type ProviderInfo,
  type ProvidersResponse,
} from '../lib/api'
import {
  AGENTS,
  applyDetectedProviders,
  getAgentDef,
  isProviderEnabled,
  loadSettings,
  setProviderEnabled,
  useSettings,
  whenSettingsHydrated,
  type AgentId,
} from '../lib/settings'

const STALE_MS = 60_000

export type ProviderActionKind = 'install' | 'update'

export type ProvidersSnapshot = {
  providers: ProviderInfo[] | null
  checkedAt: number | null
  loading: boolean
  refreshing: boolean
  error: string | null
  busyByAgent: Partial<Record<AgentId, ProviderActionKind>>
  actionErrors: Partial<Record<AgentId, string>>
}

let snapshot: ProvidersSnapshot = {
  providers: null,
  checkedAt: null,
  loading: false,
  refreshing: false,
  error: null,
  busyByAgent: {},
  actionErrors: {},
}

let lastFetchedAt = 0
let inflight: Promise<ProvidersResponse | null> | null = null
const listeners = new Set<() => void>()

function emit() {
  for (const fn of listeners) fn()
}

function setSnapshot(patch: Partial<ProvidersSnapshot>) {
  snapshot = { ...snapshot, ...patch }
  emit()
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

export function getProvidersSnapshot(): ProvidersSnapshot {
  return snapshot
}

function buildInstalledMap(providers: ProviderInfo[]): Partial<Record<AgentId, boolean>> {
  const map: Partial<Record<AgentId, boolean>> = {}
  for (const p of providers) {
    map[p.id] = p.installed
  }
  return map
}

async function seedEnabledProvidersOnce(providers: ProviderInfo[]) {
  await whenSettingsHydrated()
  applyDetectedProviders(buildInstalledMap(providers), { onlyIfUninitialized: true })
}

export function refreshProviders(force = false): Promise<ProvidersResponse | null> {
  if (!force && snapshot.providers !== null && Date.now() - lastFetchedAt < STALE_MS) {
    return Promise.resolve({
      providers: snapshot.providers,
      updates_available: snapshot.providers.filter((p) => p.update_available).length,
      checked_at: snapshot.checkedAt,
    })
  }
  if (inflight && !force) return inflight

  setSnapshot({
    loading: snapshot.providers === null,
    refreshing: force || snapshot.providers !== null,
    error: null,
  })

  const req = api
    .providers(force)
    .then((res) => {
      lastFetchedAt = Date.now()
      setSnapshot({
        providers: res.providers,
        checkedAt: res.checked_at ?? Date.now(),
        loading: false,
        refreshing: false,
        error: null,
      })
      void seedEnabledProvidersOnce(res.providers)
      return res
    })
    .catch((e: unknown) => {
      setSnapshot({
        loading: false,
        refreshing: false,
        error: e instanceof Error ? e.message : 'Failed to detect installed providers',
      })
      return null
    })
    .finally(() => {
      if (inflight === req) inflight = null
    })

  inflight = req
  return req
}

export function prefetchProviders() {
  void refreshProviders(false)
}

async function runProviderAction(
  agent: AgentKind,
  kind: ProviderActionKind,
): Promise<ProviderActionResponse | null> {
  if (snapshot.busyByAgent[agent]) return null

  const nextErrors = { ...snapshot.actionErrors }
  delete nextErrors[agent]

  setSnapshot({
    busyByAgent: { ...snapshot.busyByAgent, [agent]: kind },
    actionErrors: nextErrors,
  })

  try {
    const res =
      kind === 'install'
        ? await api.installProvider(agent)
        : await api.updateProvider(agent)

    const prevList = snapshot.providers ?? []
    const nextList = prevList.some((p) => p.id === agent)
      ? prevList.map((p) => (p.id === agent ? res.provider : p))
      : [...prevList, res.provider]

    const busyByAgent = { ...snapshot.busyByAgent }
    delete busyByAgent[agent]

    lastFetchedAt = Date.now()
    setSnapshot({
      providers: nextList,
      checkedAt: res.provider.checked_at ?? Date.now(),
      busyByAgent,
    })

    // Auto-enable a newly installed provider so it is immediately usable
    if (res.provider.installed && !isProviderEnabled(agent, loadSettings())) {
      setProviderEnabled(agent, true)
    }

    return res
  } catch (e: unknown) {
    const busyByAgent = { ...snapshot.busyByAgent }
    delete busyByAgent[agent]
    setSnapshot({
      busyByAgent,
      actionErrors: {
        ...snapshot.actionErrors,
        [agent]: e instanceof Error ? e.message : `Failed to ${kind} ${agent}`,
      },
    })
    return null
  }
}

export function installProvider(agent: AgentKind) {
  return runProviderAction(agent, 'install')
}

export function updateProvider(agent: AgentKind) {
  return runProviderAction(agent, 'update')
}

export function clearProviderFeedback(agent: AgentKind) {
  const nextErrors = { ...snapshot.actionErrors }
  delete nextErrors[agent]
  setSnapshot({ actionErrors: nextErrors })
}

export function syncEnabledProvidersToInstalled(): boolean {
  if (!snapshot.providers) return false
  return applyDetectedProviders(buildInstalledMap(snapshot.providers), {
    onlyIfUninitialized: false,
  })
}

export function useProviders() {
  const state = useSyncExternalStore(subscribe, getProvidersSnapshot, getProvidersSnapshot)

  useEffect(() => {
    void refreshProviders(false)
  }, [])

  const refresh = useCallback((force = true) => {
    void refreshProviders(force)
  }, [])

  const byId = useMemo(() => {
    const map: Partial<Record<AgentId, ProviderInfo>> = {}
    for (const p of state.providers ?? []) {
      map[p.id] = p
    }
    return map
  }, [state.providers])

  const orderedProviders = useMemo(
    () => AGENTS.map((a) => byId[a.id] ?? null),
    [byId],
  )

  return {
    ...state,
    byId,
    orderedProviders,
    refresh,
    install: installProvider,
    update: updateProvider,
    clearFeedback: clearProviderFeedback,
    syncEnabledToInstalled: syncEnabledProvidersToInstalled,
  }
}

export function useProviderUpdates() {
  const state = useSyncExternalStore(subscribe, getProvidersSnapshot, getProvidersSnapshot)
  const [settings] = useSettings()

  return useMemo(() => {
    const all = state.providers ?? []
    const allUpdatable = all.filter((p) => p.installed && p.update_available)
    const updatable = allUpdatable.filter((p) => isProviderEnabled(p.id, settings))
    const summary = updatable
      .map((p) => {
        const label = getAgentDef(p.id).label
        if (p.version && p.latest_version) {
          return `${label} (${p.version} → ${p.latest_version})`
        }
        return label
      })
      .join(', ')

    return {
      checked: state.providers !== null,
      updatesCount: updatable.length,
      allUpdatesCount: allUpdatable.length,
      updatableProviders: updatable,
      allUpdatableProviders: allUpdatable,
      tooltip:
        updatable.length === 1
          ? `Provider update available: ${summary}`
          : updatable.length > 1
            ? `${updatable.length} provider updates available: ${summary}`
            : null,
    }
  }, [state.providers, settings])
}
