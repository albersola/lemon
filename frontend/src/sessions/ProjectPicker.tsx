import { memo, useEffect, useMemo, useRef, useState } from 'react'
import { api, type Project } from '../lib/api'
import {
  isExplicitPath,
  isValidCreateCandidate,
  resolvePreviewPath,
  tilde,
} from '../hooks/useProjects'

const MAX_RESULTS = 50

export type SelectedProject = Project & {
  git?: boolean
}

type Props = {
  project: SelectedProject | null
  projects: Project[] | null
  roots: string[]
  home: string | null
  loading: boolean
  disabled: boolean
  onSelect: (project: SelectedProject | null) => void
  onProjectCreated: (project: SelectedProject) => void
  onRefresh: () => void
  onReturnFocus?: () => void
}

export const ProjectPicker = memo(function ProjectPicker({
  project,
  projects,
  roots,
  home,
  loading,
  disabled,
  onSelect,
  onProjectCreated,
  onRefresh,
  onReturnFocus,
}: Props) {
  const [open, setOpen] = useState(false)
  const [menuUp, setMenuUp] = useState(false)
  const [query, setQuery] = useState('')
  const [cursor, setCursor] = useState(0)

  const [creating, setCreating] = useState(false)
  const [newProjName, setNewProjName] = useState('')
  const [newProjRoot, setNewProjRoot] = useState('')
  const [newProjGitInit, setNewProjGitInit] = useState(true)
  const [creatingBusy, setCreatingBusy] = useState(false)
  const [createError, setCreateError] = useState<string | null>(null)

  const anchorRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const searchInputRef = useRef<HTMLInputElement>(null)
  const newProjInputRef = useRef<HTMLInputElement>(null)
  const listRef = useRef<HTMLUListElement>(null)

  const defaultRoot = roots[0] ?? home ?? ''
  const effectiveNewRoot = newProjRoot || defaultRoot

  const closeMenu = (restoreTriggerFocus = false) => {
    setOpen(false)
    setCreating(false)
    setCreateError(null)
    if (restoreTriggerFocus) {
      requestAnimationFrame(() => triggerRef.current?.focus())
    }
  }

  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent) => {
      if (anchorRef.current && !anchorRef.current.contains(e.target as Node)) {
        setOpen(false)
        setCreating(false)
        setCreateError(null)
      }
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopImmediatePropagation()
        if (creating) {
          setCreating(false)
          setCreateError(null)
          requestAnimationFrame(() => searchInputRef.current?.focus())
        } else {
          setOpen(false)
          requestAnimationFrame(() => triggerRef.current?.focus())
        }
      }
    }
    window.addEventListener('mousedown', onDown)
    window.addEventListener('keydown', onKey, true)
    return () => {
      window.removeEventListener('mousedown', onDown)
      window.removeEventListener('keydown', onKey, true)
    }
  }, [open, creating])

  useEffect(() => {
    if (open && creating) {
      requestAnimationFrame(() => newProjInputRef.current?.focus())
    } else if (open && !creating) {
      requestAnimationFrame(() => searchInputRef.current?.focus())
    }
  }, [open, creating])

  const filteredProjects = useMemo(() => {
    const all = projects ?? []
    const terms = query.toLowerCase().split(/\s+/).filter(Boolean)
    const hits = terms.length
      ? all.filter((p) => {
          const hay = `${p.name} ${p.path}`.toLowerCase()
          return terms.every((t) => hay.includes(t))
        })
      : all.slice()
    const q = terms.join(' ')
    if (q) {
      hits.sort(
        (a, b) => Number(!a.name.toLowerCase().startsWith(q)) - Number(!b.name.toLowerCase().startsWith(q)),
      )
    }
    const out: SelectedProject[] = hits.slice(0, MAX_RESULTS).map((p) => ({ ...p, git: true }))
    const trimmed = query.trim()
    if (/^[~/]/.test(trimmed) && !out.some((p) => p.path === trimmed || tilde(p.path, home) === trimmed)) {
      out.push({
        name: trimmed.split('/').filter(Boolean).pop() ?? trimmed,
        path: trimmed,
        branch: null,
        modified: 0,
      })
    }
    return out
  }, [projects, query, home])

  const quickCreateTarget = useMemo(() => {
    const trimmed = query.trim()
    if (!isValidCreateCandidate(trimmed)) return null
    const preview = resolvePreviewPath(trimmed, defaultRoot, home)
    if (!preview) return null
    const all = projects ?? []
    const exactMatch = all.some((p) => {
      if (isExplicitPath(trimmed)) {
        return p.path === trimmed || tilde(p.path, home) === preview
      }
      return p.name.toLowerCase() === trimmed.toLowerCase() || tilde(p.path, home) === preview
    })
    if (exactMatch) return null
    return { raw: trimmed, preview }
  }, [projects, query, defaultRoot, home])

  const showNoProjectRow = useMemo(() => {
    const trimmed = query.trim().toLowerCase()
    if (!trimmed) return true
    const hay = 'no project none scratch chat temporary'
    return trimmed.split(/\s+/).every((t) => hay.includes(t))
  }, [query])

  const projectOffset = showNoProjectRow ? 1 : 0
  const totalItems = projectOffset + filteredProjects.length + (quickCreateTarget ? 1 : 0)
  const activeCursor = totalItems > 0 ? Math.min(cursor, totalItems - 1) : 0

  useEffect(() => {
    if (!open || creating) return
    listRef.current?.querySelector<HTMLElement>('.cursor')?.scrollIntoView({ block: 'nearest' })
  }, [activeCursor, open, creating])

  function toggleMenu() {
    if (open) {
      closeMenu()
      return
    }
    const rect = anchorRef.current?.getBoundingClientRect()
    setMenuUp(Boolean(rect && window.innerHeight - rect.bottom < 310))
    setCreating(false)
    setCreateError(null)
    setCursor(0)
    setOpen(true)
  }

  function openCreateProject(prefill = '') {
    setNewProjName(prefill)
    setNewProjRoot((cur) => cur || defaultRoot)
    setNewProjGitInit(true)
    setCreateError(null)
    setCreating(true)
  }

  function pickProject(next: SelectedProject | null) {
    onSelect(next)
    setQuery('')
    closeMenu()
    onReturnFocus?.()
  }

  async function handleCreateProject() {
    if (creatingBusy) return
    const name = newProjName.trim()
    if (!name) {
      setCreateError('Enter a project name or path')
      newProjInputRef.current?.focus()
      return
    }
    setCreatingBusy(true)
    setCreateError(null)
    try {
      const created = await api.createProject({
        name,
        root: isExplicitPath(name) ? undefined : effectiveNewRoot || undefined,
        git_init: newProjGitInit,
      })
      const selected: SelectedProject = { ...created, git: newProjGitInit }
      setQuery('')
      setNewProjName('')
      setCreating(false)
      setOpen(false)
      onProjectCreated(selected)
      onReturnFocus?.()
    } catch (e) {
      setCreateError((e as Error).message)
    } finally {
      setCreatingBusy(false)
    }
  }

  function onSearchKeyDown(e: React.KeyboardEvent<HTMLInputElement>) {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      setCursor((c) => Math.min(c + 1, Math.max(0, totalItems - 1)))
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      setCursor((c) => Math.max(c - 1, 0))
    } else if (e.key === 'Enter') {
      if (showNoProjectRow && activeCursor === 0) {
        e.preventDefault()
        pickProject(null)
      } else if (
        activeCursor >= projectOffset &&
        activeCursor < projectOffset + filteredProjects.length &&
        filteredProjects[activeCursor - projectOffset]
      ) {
        e.preventDefault()
        pickProject(filteredProjects[activeCursor - projectOffset])
      } else if (quickCreateTarget && activeCursor === projectOffset + filteredProjects.length) {
        e.preventDefault()
        openCreateProject(quickCreateTarget.raw)
      }
    }
  }

  function onCreateInputKeyDown(e: React.KeyboardEvent) {
    if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
      e.preventDefault()
      e.stopPropagation()
      void handleCreateProject()
    }
  }

  const previewPath = creating ? resolvePreviewPath(newProjName, effectiveNewRoot, home) : null

  return (
    <div className="pill-anchor" ref={anchorRef}>
      <button
        ref={triggerRef}
        type="button"
        className={`pill project-pill ${!project ? 'is-projectless' : ''} ${open ? 'open' : ''}`}
        onClick={toggleMenu}
        disabled={disabled}
        aria-haspopup="listbox"
        aria-expanded={open}
        title={project ? tilde(project.path, home) : 'No project — isolated temporary workspace'}
      >
        {project ? <FolderIcon /> : <ChatOnlyIcon />}
        <span className="pill-text">
          {project ? project.name : loading && projects === null ? 'Loading…' : 'No project'}
        </span>
        {project?.branch && <span className="pill-sub">{project.branch}</span>}
        <ChevronIcon />
      </button>

      {open && (
        <div className={`popover project-popover ${menuUp ? 'popover-up' : ''}`}>
          {creating ? (
            <div className="popover-create">
              <div className="popover-create-head">
                <span className="popover-create-title">New project</span>
                <button
                  type="button"
                  className="ghost-btn popover-back-btn"
                  onClick={() => {
                    setCreating(false)
                    setCreateError(null)
                  }}
                  disabled={creatingBusy}
                >
                  Back
                </button>
              </div>
              <div className="popover-create-body">
                <label className="popover-field">
                  <span>Name or path</span>
                  <input
                    ref={newProjInputRef}
                    placeholder="my-app or ~/path/to/my-app"
                    value={newProjName}
                    onChange={(e) => {
                      setNewProjName(e.target.value)
                      if (createError) setCreateError(null)
                    }}
                    onKeyDown={onCreateInputKeyDown}
                    disabled={creatingBusy}
                  />
                </label>

                {!isExplicitPath(newProjName.trim()) && roots.length > 1 && (
                  <label className="popover-field">
                    <span>Location</span>
                    <select
                      value={effectiveNewRoot}
                      onChange={(e) => setNewProjRoot(e.target.value)}
                      onKeyDown={onCreateInputKeyDown}
                      disabled={creatingBusy}
                    >
                      {roots.map((r) => (
                        <option key={r} value={r}>
                          {tilde(r, home)}
                        </option>
                      ))}
                    </select>
                  </label>
                )}

                {previewPath && (
                  <div className="popover-path-preview muted">
                    <code>{previewPath}</code>
                  </div>
                )}

                <label className="popover-check">
                  <input
                    type="checkbox"
                    checked={newProjGitInit}
                    onChange={(e) => setNewProjGitInit(e.target.checked)}
                    disabled={creatingBusy}
                  />
                  <span>Initialize git repository</span>
                </label>

                {createError && <div className="popover-create-error">{createError}</div>}
              </div>
              <div className="popover-foot">
                <button
                  type="button"
                  className="ghost-btn"
                  onClick={() => {
                    setCreating(false)
                    setCreateError(null)
                  }}
                  disabled={creatingBusy}
                >
                  Cancel
                </button>
                <button
                  type="button"
                  className="primary popover-create-submit"
                  onClick={() => void handleCreateProject()}
                  disabled={creatingBusy || !newProjName.trim()}
                >
                  {creatingBusy ? (
                    <>
                      <span className="spinner" />
                      Creating…
                    </>
                  ) : (
                    'Create project'
                  )}
                </button>
              </div>
            </div>
          ) : (
            <>
              <div className="popover-search">
                <input
                  ref={searchInputRef}
                  placeholder={projects ? 'Search repos or type name / ~/path…' : 'Loading repos…'}
                  value={query}
                  onChange={(e) => {
                    setQuery(e.target.value)
                    setCursor(0)
                  }}
                  onKeyDown={onSearchKeyDown}
                />
                <button
                  type="button"
                  className={`ghost-btn popover-refresh-btn ${loading ? 'spinning' : ''}`}
                  onClick={onRefresh}
                  disabled={loading}
                  title="Rescan repositories"
                  aria-label="Rescan repositories"
                >
                  <RefreshIcon />
                </button>
              </div>
              <ul className="popover-list" ref={listRef} role="listbox" aria-label="Projects">
                {showNoProjectRow && (
                  <li
                    role="option"
                    aria-selected={project === null}
                    className={`no-project-row ${filteredProjects.length ? 'has-bottom-sep' : ''} ${activeCursor === 0 ? 'cursor' : ''} ${project === null ? 'active' : ''}`}
                    onMouseEnter={() => setCursor(0)}
                    onClick={() => pickProject(null)}
                  >
                    <div className="pop-row-main">
                      <ChatOnlyIcon />
                      <span className="pname">No project</span>
                    </div>
                    <span className="muted pop-path">Isolated temporary workspace</span>
                  </li>
                )}
                {filteredProjects.map((p, i) => {
                  const idx = i + projectOffset
                  return (
                    <li
                      key={p.path}
                      role="option"
                      aria-selected={project?.path === p.path}
                      className={`${idx === activeCursor ? 'cursor' : ''} ${project?.path === p.path ? 'active' : ''}`}
                      onMouseEnter={() => setCursor(idx)}
                      onClick={() => pickProject(p)}
                    >
                      <div className="pop-row-main">
                        <span className="pname">{p.name}</span>
                        {p.branch && <span className="tag">{p.branch}</span>}
                      </div>
                      <span className="muted pop-path">{tilde(p.path, home)}</span>
                    </li>
                  )
                })}
                {quickCreateTarget && (
                  <li
                    role="option"
                    aria-selected={false}
                    className={`create-row ${filteredProjects.length || showNoProjectRow ? 'has-sep' : ''} ${activeCursor === projectOffset + filteredProjects.length ? 'cursor' : ''}`}
                    onMouseEnter={() => setCursor(projectOffset + filteredProjects.length)}
                    onClick={() => openCreateProject(quickCreateTarget.raw)}
                  >
                    <div className="pop-row-main">
                      <span className="create-plus">+</span>
                      <span className="pname">Create “{quickCreateTarget.raw}”</span>
                    </div>
                    <span className="muted pop-path">{quickCreateTarget.preview}</span>
                  </li>
                )}
                {projects && !filteredProjects.length && !quickCreateTarget && !showNoProjectRow && (
                  <li className="muted none">No matching repos</li>
                )}
              </ul>
              <div className="popover-foot">
                <button
                  type="button"
                  className="ghost-btn popover-new-btn"
                  onClick={() => openCreateProject(quickCreateTarget?.raw ?? '')}
                >
                  + New project
                </button>
                {project !== null && (
                  <button
                    type="button"
                    className="ghost-btn"
                    onClick={() => pickProject(null)}
                  >
                    No project
                  </button>
                )}
              </div>
            </>
          )}
        </div>
      )}
    </div>
  )
})

function FolderIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M1.75 3.75A1.25 1.25 0 0 1 3 2.5h3.1c.36 0 .7.16.94.44l.72.81c.24.28.58.44.94.44H13a1.25 1.25 0 0 1 1.25 1.25v6.81A1.25 1.25 0 0 1 13 13.5H3a1.25 1.25 0 0 1-1.25-1.25V3.75Z"
        stroke="currentColor"
        strokeWidth="1.35"
      />
    </svg>
  )
}

function ChatOnlyIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M2.5 4.25A1.75 1.75 0 0 1 4.25 2.5h7.5a1.75 1.75 0 0 1 1.75 1.75v5.5a1.75 1.75 0 0 1-1.75 1.75H6.2l-2.7 2v-2H4.25A1.75 1.75 0 0 1 2.5 9.75v-5.5Z"
        stroke="currentColor"
        strokeWidth="1.35"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function ChevronIcon() {
  return (
    <svg width="11" height="11" viewBox="0 0 16 16" fill="none" aria-hidden="true" className="chev">
      <path d="M4.5 6.5 8 10l3.5-3.5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function RefreshIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M13.25 8a5.25 5.25 0 1 1-1.3-3.46M13.25 2.75v2.5h-2.5"
        stroke="currentColor"
        strokeWidth="1.4"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}
