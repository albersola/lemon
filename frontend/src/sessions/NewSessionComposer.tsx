import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import { api, type SessionInfo, type SlashCommand } from '../lib/api'
import {
  DEFAULT_EFFORT,
  getAgentDef,
  getEffortLevels,
  getVisibleModels,
  isProviderEnabled,
  resolveAgentSelection,
  resolveEffort,
  resolveMode,
  updateSettings,
  useSettings,
  type AgentId,
  type EffortSelection,
} from '../lib/settings'
import { markProjectUsed, useProjects } from '../hooks/useProjects'
import { SlashCommandMenu } from '../components/SlashCommandMenu'
import { LemonIcon } from '../components/LemonIcon'
import { useSlashMenu } from '../hooks/useSlashMenu'
import { useComposerPaste } from '../hooks/useComposerPaste'
import { PendingImageStrip } from '../components/ImageAttachments'
import { ComposerBar } from './ComposerBar'
import type { SelectedProject } from './ProjectPicker'

const LAST_PROJECTLESS_KEY = 'lemon.ui.lastProjectless'

function loadLastProjectless(): boolean {
  try {
    return localStorage.getItem(LAST_PROJECTLESS_KEY) === '1'
  } catch {
    return false
  }
}

function saveLastProjectless(v: boolean) {
  try {
    if (v) localStorage.setItem(LAST_PROJECTLESS_KEY, '1')
    else localStorage.removeItem(LAST_PROJECTLESS_KEY)
  } catch {
  }
}

function startingProject(s: SessionInfo | undefined): SelectedProject | null | undefined {
  if (!s) return loadLastProjectless() ? null : undefined
  if (!s.project) return null
  const path = s.worktree ? s.repo : s.cwd
  if (!path) return null
  const name = path.split('/').filter(Boolean).pop() ?? path
  return {
    name,
    path,
    branch: s.worktree ? null : s.branch,
    modified: 0,
    git: Boolean(s.repo),
  }
}

export function NewSessionComposer({
  variant,
  from,
  onCreated,
  onBusyChange,
}: {
  variant: 'page' | 'modal'
  from?: SessionInfo
  onCreated: (s: SessionInfo) => void
  onBusyChange?: (busy: boolean) => void
}) {
  const [settings] = useSettings()
  const { projects, roots, home, loading: projectsLoading, error: projectsError, refresh, addProject } = useProjects()

  const [selectedProject, setSelectedProject] = useState<SelectedProject | null | undefined>(() =>
    startingProject(from),
  )
  const [prompt, setPrompt] = useState('')
  const [commands, setCommands] = useState<SlashCommand[]>([])
  const [selectedAgent, setAgent] = useState<AgentId>(settings.defaultAgent)
  const [selectedModelId, setModelId] = useState<string>(settings.defaultModel)
  const [selectedEffort, setEffort] = useState<EffortSelection>(settings.defaultEffort)
  const [modeOverrides, setModeOverrides] = useState<Partial<Record<AgentId, string>>>({})
  const [useWorktree, setUseWorktree] = useState<boolean>(settings.defaultWorktree)

  const agentFallback =
    !isProviderEnabled(selectedAgent, settings) && isProviderEnabled(settings.defaultAgent, settings)
  const agent: AgentId = agentFallback ? settings.defaultAgent : selectedAgent
  const modelId: string = agentFallback ? settings.defaultModel : selectedModelId
  const effort: EffortSelection = agentFallback ? settings.defaultEffort : selectedEffort
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const mountedRef = useRef(true)
  const paste = useComposerPaste({ value: prompt, setValue: setPrompt, textareaRef, disabled: busy })

  useEffect(() => {
    mountedRef.current = true
    return () => {
      mountedRef.current = false
    }
  }, [])

  useEffect(() => {
    onBusyChange?.(busy)
  }, [busy, onBusyChange])

  useEffect(() => {
    textareaRef.current?.focus()
  }, [])

  useLayoutEffect(() => {
    const el = textareaRef.current
    if (!el) return
    if (!prompt) {
      el.style.height = ''
      return
    }
    el.style.height = 'auto'
    el.style.height = `${Math.min(el.scrollHeight, 220)}px`
  }, [prompt])

  const project: SelectedProject | null = useMemo(() => {
    if (selectedProject === null) return null
    if (selectedProject) {
      const fresh = projects?.find((p) => p.path === selectedProject.path)
      return fresh ? { ...fresh, git: true } : selectedProject
    }
    const first = projects?.[0]
    return first ? { ...first, git: true } : null
  }, [selectedProject, projects])

  const agentDef = useMemo(() => getAgentDef(agent), [agent])
  const visibleModels = useMemo(() => getVisibleModels(agentDef, settings), [agentDef, settings])
  const activeModel = useMemo(
    () => visibleModels.find((m) => m.id === modelId) ?? visibleModels[0],
    [visibleModels, modelId],
  )
  const activeEffort: EffortSelection = resolveEffort(
    agentDef,
    activeModel,
    activeModel?.id === modelId ? effort : DEFAULT_EFFORT,
  )
  const mode = useMemo(
    () => resolveMode(agentDef, modeOverrides[agent] ?? settings.defaultModes[agent]),
    [agentDef, agent, modeOverrides, settings.defaultModes],
  )

  const canWorktree = Boolean(project) && project?.git !== false
  const effectiveWorktree = canWorktree && useWorktree

  useEffect(() => {
    let cancelled = false
    api
      .commands(agent, project?.path)
      .then((res) => {
        if (!cancelled) setCommands(res.commands)
      })
      .catch(() => {
        if (!cancelled) setCommands([])
      })
    return () => {
      cancelled = true
    }
  }, [agent, project?.path])

  const insertSlashText = useCallback((text: string) => {
    setPrompt(text)
    requestAnimationFrame(() => {
      const el = textareaRef.current
      if (!el) return
      el.focus()
      el.setSelectionRange(text.length, text.length)
    })
  }, [])

  const slashMenu = useSlashMenu({
    draft: prompt,
    commands,
    disabled: busy,
    onInsert: insertSlashText,
  })

  const focusPrompt = useCallback(() => {
    requestAnimationFrame(() => textareaRef.current?.focus())
  }, [])

  const handleSelectProject = useCallback((next: SelectedProject | null) => {
    setSelectedProject(next)
  }, [])

  const handleProjectCreated = useCallback(
    (created: SelectedProject) => {
      addProject(created)
      setSelectedProject(created)
      setUseWorktree(false)
    },
    [addProject],
  )

  const handleSelectAgent = useCallback(
    (next: AgentId) => {
      setAgent(next)
      const def = getAgentDef(next)
      const sel = resolveAgentSelection(def, settings)
      setModelId(sel.model)
      setEffort(sel.effort)
      updateSettings({
        defaultAgent: next,
        defaultModel: sel.model,
        defaultEffort: sel.effort,
      })
    },
    [settings],
  )

  const handleSelectModel = useCallback(
    (nextModel: string) => {
      const model = visibleModels.find((m) => m.id === nextModel)
      const nextEffort = resolveEffort(agentDef, model, activeEffort)
      setModelId(nextModel)
      setEffort(nextEffort)
      updateSettings({
        defaultAgent: agent,
        defaultModel: nextModel,
        defaultEffort: nextEffort,
        agentModels: {
          ...settings.agentModels,
          [agent]: { model: nextModel, effort: nextEffort },
        },
      })
    },
    [visibleModels, agentDef, activeEffort, agent, settings.agentModels],
  )

  const handleSelectEffort = useCallback(
    (value: string) => {
      const next = resolveEffort(agentDef, activeModel, value)
      const nextModel = activeModel?.id ?? visibleModels[0].id
      setModelId(nextModel)
      setEffort(next)
      updateSettings({
        defaultAgent: agent,
        defaultModel: nextModel,
        defaultEffort: next,
        agentModels: {
          ...settings.agentModels,
          [agent]: { model: nextModel, effort: next },
        },
      })
    },
    [agentDef, activeModel, visibleModels, agent, settings.agentModels],
  )

  const handleSelectMode = useCallback(
    (nextMode: string) => {
      setModeOverrides((prev) => ({ ...prev, [agent]: nextMode }))
    },
    [agent],
  )

  const handleToggleWorktree = useCallback(() => {
    if (!canWorktree) return
    // Per-session choice only: the default comes from Settings and is not persisted here.
    setUseWorktree((prev) => !prev)
  }, [canWorktree])

  const willUseCliNaming = Boolean(prompt.trim()) && settings.naming.enabled

  const busyLabel = busy
    ? willUseCliNaming
      ? 'Naming…'
      : effectiveWorktree
        ? 'Preparing…'
        : 'Starting…'
    : null

  async function doSubmit() {
    if (busy) return
    setBusy(true)
    setError(null)
    try {
      const hasEffort = getEffortLevels(agentDef, activeModel).length > 0
      const namingAgentDef = getAgentDef(settings.naming.agent)
      const namingModelDef = namingAgentDef.models.find((m) => m.id === settings.naming.model)
      const namingHasEffort = getEffortLevels(namingAgentDef, namingModelDef).length > 0
      const s = await api.createSession({
        agent,
        chat_model: activeModel?.id,
        chat_effort: hasEffort ? activeEffort : undefined,
        chat_mode: mode.id,
        project: project?.path,
        auto_worktree: effectiveWorktree,
        prompt: paste.expand(prompt).trim() || undefined,
        images: paste.images.length > 0 ? paste.imagePayload() : undefined,
        naming: {
          enabled: settings.naming.enabled,
          agent: settings.naming.agent,
          model: settings.naming.model || undefined,
          effort: namingHasEffort ? settings.naming.effort : undefined,
          instructions: settings.naming.instructions.trim() || undefined,
        },
      })
      if (project?.path) {
        markProjectUsed(project.path)
        saveLastProjectless(false)
      } else {
        saveLastProjectless(true)
      }
      if (!mountedRef.current) return
      onCreated(s)
    } catch (e) {
      if (!mountedRef.current) return
      setError((e as Error).message)
      setBusy(false)
    }
  }

  function onSubmit(e: FormEvent) {
    e.preventDefault()
    void doSubmit()
  }

  function onTextareaKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (slashMenu.handleKeyDown(e)) return
    if (paste.handleKeyDown(e)) return
    if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault()
      void doSubmit()
    }
  }

  const displayError = error ?? projectsError

  return (
    <div className={`composer-shell composer-${variant}`}>
      {variant === 'page' && (
        <div className="composer-hero">
          <LemonIcon size={44} className="composer-hero-icon" />
          <h2>What do you want to work on?</h2>
          <p className="muted">Pick an agent and optional project to start a new session.</p>
        </div>
      )}

      <form className="composer-card" onSubmit={onSubmit} onDrop={paste.onDrop} onDragOver={paste.onDragOver}>
        <div className="composer-input-wrap">
          <SlashCommandMenu
            open={slashMenu.open}
            items={slashMenu.matches}
            selectedIndex={slashMenu.selectedIndex}
            direction="down"
            agentLabel={agentDef.label}
            onHover={slashMenu.setSelectedIndex}
            onSelect={(cmd) => slashMenu.selectCommand(cmd, 'click')}
          />
          <textarea
            ref={textareaRef}
            className="composer-textarea"
            rows={variant === 'page' ? 3 : 3}
            placeholder={
              project
                ? 'Describe what you want to work on, or type / for commands…'
                : 'Ask anything, or type / for commands…'
            }
            value={prompt}
            onChange={(e) => setPrompt(e.target.value)}
            onKeyDown={onTextareaKeyDown}
            onPaste={paste.onPaste}
            disabled={busy}
          />
          <PendingImageStrip
            images={paste.images}
            error={paste.error}
            disabled={busy}
            onRemove={paste.removeImage}
          />
        </div>

        <ComposerBar
          project={project}
          projects={projects}
          roots={roots}
          home={home}
          projectsLoading={projectsLoading}
          agent={agent}
          agentDef={agentDef}
          modelId={activeModel?.id ?? modelId}
          activeEffort={activeEffort}
          hiddenModels={settings.hiddenModels}
          enabledProviders={settings.enabledProviders}
          modeId={mode.id}
          canWorktree={canWorktree}
          effectiveWorktree={effectiveWorktree}
          busy={busy}
          busyLabel={busyLabel}
          onSelectProject={handleSelectProject}
          onProjectCreated={handleProjectCreated}
          onRefreshProjects={refresh}
          onSelectAgent={handleSelectAgent}
          onSelectModel={handleSelectModel}
          onSelectEffort={handleSelectEffort}
          onSelectMode={handleSelectMode}
          onToggleWorktree={handleToggleWorktree}
          onReturnFocus={focusPrompt}
        />

        {displayError && <div className="composer-error">{displayError}</div>}
      </form>

      {variant === 'page' && (
        <div className="composer-foot muted">
          <span>
            <kbd>Enter</kbd> to start
          </span>
          <span>·</span>
          <span>
            <kbd>Shift</kbd>+<kbd>Enter</kbd> new line
          </span>
          <span>·</span>
          <span>
            <kbd>Alt</kbd>+<kbd>N</kbd> quick dialog
          </span>
        </div>
      )}
    </div>
  )
}
