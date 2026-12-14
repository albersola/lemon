import { useCallback, useEffect, useSyncExternalStore } from 'react'
import { api, type Project, type ProjectsResponse } from '../lib/api'

const STALE_MS = 15_000

type ProjectsSnapshot = {
  projects: Project[] | null
  roots: string[]
  home: string | null
  loading: boolean
  error: string | null
}

let snapshot: ProjectsSnapshot = {
  projects: null,
  roots: [],
  home: null,
  loading: false,
  error: null,
}

let lastFetchedAt = 0
let inflight: Promise<ProjectsResponse> | null = null
const listeners = new Set<() => void>()

function emit() {
  for (const fn of listeners) fn()
}

function setSnapshot(patch: Partial<ProjectsSnapshot>) {
  snapshot = { ...snapshot, ...patch }
  emit()
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

export function getProjectsSnapshot(): ProjectsSnapshot {
  return snapshot
}

export function refreshProjects(force = false): Promise<ProjectsResponse | null> {
  if (!force && snapshot.projects !== null && Date.now() - lastFetchedAt < STALE_MS) {
    return Promise.resolve({
      projects: snapshot.projects,
      roots: snapshot.roots,
      home: snapshot.home ?? '',
    })
  }
  if (inflight) return inflight

  setSnapshot({ loading: true, error: null })
  const req = api
    .projects()
    .then((res) => {
      lastFetchedAt = Date.now()
      setSnapshot({
        projects: res.projects,
        roots: res.roots,
        home: res.home || null,
        loading: false,
        error: null,
      })
      return res
    })
    .catch((e: unknown) => {
      setSnapshot({
        loading: false,
        error: e instanceof Error ? e.message : 'Failed to load projects',
      })
      throw e
    })
    .finally(() => {
      if (inflight === req) inflight = null
    })

  inflight = req
  return req.catch(() => null)
}

export function prefetchProjects() {
  void refreshProjects(false)
}

export function addCachedProject(created: Project) {
  const prev = snapshot.projects ?? []
  setSnapshot({
    projects: [created, ...prev.filter((p) => p.path !== created.path)],
    error: null,
  })
}

export function markProjectUsed(path: string) {
  if (!snapshot.projects) return
  const idx = snapshot.projects.findIndex((p) => p.path === path)
  if (idx <= 0) return
  const item = snapshot.projects[idx]
  const next = [item, ...snapshot.projects.slice(0, idx), ...snapshot.projects.slice(idx + 1)]
  setSnapshot({ projects: next })
}

export function useProjects() {
  const state = useSyncExternalStore(subscribe, getProjectsSnapshot, getProjectsSnapshot)

  useEffect(() => {
    void refreshProjects(false)
  }, [])

  const refresh = useCallback(() => {
    void refreshProjects(true)
  }, [])

  return {
    ...state,
    refresh,
    addProject: addCachedProject,
  }
}

export function tilde(path: string, home: string | null) {
  if (!home) return path
  if (path === home) return '~'
  return path.startsWith(home + '/') ? '~' + path.slice(home.length) : path
}

export function isExplicitPath(raw: string) {
  return raw.startsWith('/') || raw === '~' || raw.startsWith('~/')
}

export function isValidCreateCandidate(raw: string) {
  const s = raw.trim()
  if (!s || s === '.' || s === '..' || s === '~' || s === '~/' || s === '/') return false
  if (s.includes('\\') || s.includes('\0')) return false
  const parts = s.split('/').filter(Boolean)
  if (!parts.length) return false
  return !parts.some((p) => p === '.' || p === '..')
}

export function resolvePreviewPath(raw: string, root: string, home: string | null) {
  const s = raw.trim().replace(/\/+$/, '')
  if (!s) return null
  if (isExplicitPath(s)) return tilde(s, home)
  const base = (root || home || '~').replace(/\/+$/, '')
  return tilde(`${base}/${s.replace(/^\/+/, '')}`, home)
}
