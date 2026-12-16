import { memo } from 'react'
import type { Project } from '../lib/api'
import {
  type AgentDef,
  type AgentId,
  type EffortSelection,
  type LemonSettings,
} from '../lib/settings'
import { AgentModelPicker } from '../components/AgentModelPicker'
import { PermissionModePicker } from '../components/PermissionModePicker'
import { ProjectPicker, type SelectedProject } from './ProjectPicker'

type Props = {
  variant: 'page' | 'modal'
  project: SelectedProject | null
  projects: Project[] | null
  roots: string[]
  home: string | null
  projectsLoading: boolean
  agent: AgentId
  agentDef: AgentDef
  modelId: string
  activeEffort: EffortSelection
  hiddenModels: LemonSettings['hiddenModels']
  enabledProviders?: LemonSettings['enabledProviders']
  modeId: string
  canWorktree: boolean
  effectiveWorktree: boolean
  busy: boolean
  busyLabel: string | null
  onSelectProject: (project: SelectedProject | null) => void
  onProjectCreated: (project: SelectedProject) => void
  onRefreshProjects: () => void
  onSelectAgent: (agent: AgentId) => void
  onSelectModel: (modelId: string) => void
  onSelectEffort: (effort: string) => void
  onSelectMode: (modeId: string) => void
  onToggleWorktree: () => void
  onCancel?: () => void
  onReturnFocus?: () => void
}

export const ComposerBar = memo(function ComposerBar({
  variant,
  project,
  projects,
  roots,
  home,
  projectsLoading,
  agent,
  agentDef,
  modelId,
  activeEffort,
  hiddenModels,
  enabledProviders,
  modeId,
  canWorktree,
  effectiveWorktree,
  busy,
  busyLabel,
  onSelectProject,
  onProjectCreated,
  onRefreshProjects,
  onSelectAgent,
  onSelectModel,
  onSelectEffort,
  onSelectMode,
  onToggleWorktree,
  onCancel,
  onReturnFocus,
}: Props) {
  return (
    <div className="composer-bar">
      <div className="composer-pills">
        <ProjectPicker
          project={project}
          projects={projects}
          roots={roots}
          home={home}
          loading={projectsLoading}
          disabled={busy}
          onSelect={onSelectProject}
          onProjectCreated={onProjectCreated}
          onRefresh={onRefreshProjects}
          onReturnFocus={onReturnFocus}
        />

        <AgentModelPicker
          agent={agent}
          modelId={modelId}
          effort={activeEffort}
          hiddenModels={hiddenModels}
          enabledProviders={enabledProviders}
          allowAgentSwitch
          direction="auto"
          disabled={busy}
          onSelectAgent={onSelectAgent}
          onSelectModel={onSelectModel}
          onSelectEffort={onSelectEffort}
          onReturnFocus={onReturnFocus}
        />

        {agentDef.modes.length > 0 && (
          <PermissionModePicker
            modes={agentDef.modes}
            value={modeId}
            direction="auto"
            size="sm"
            disabled={busy}
            onChange={onSelectMode}
            onReturnFocus={onReturnFocus}
          />
        )}

        <button
          type="button"
          className={`pill wt-pill ${effectiveWorktree ? 'on' : ''}`}
          onClick={onToggleWorktree}
          disabled={busy || !canWorktree}
          title={
            !canWorktree
              ? 'Select a git repository to use worktrees'
              : effectiveWorktree
                ? 'Creates an isolated git worktree & branch (click to run directly in repo)'
                : 'Runs directly in project directory (click to isolate in a worktree)'
          }
        >
          <BranchIcon />
          <span className="pill-text">{effectiveWorktree ? 'Worktree' : 'Direct'}</span>
        </button>
      </div>

      <div className="composer-submit-group">
        {variant === 'modal' && onCancel && (
          <button type="button" className="ghost-btn" onClick={onCancel} disabled={busy}>
            Cancel
          </button>
        )}
        <button
          type="submit"
          className="primary composer-send"
          disabled={busy}
          title="Start session (Enter)"
        >
          {busy ? (
            <>
              <span className="spinner" />
              {busyLabel}
            </>
          ) : (
            <>
              Start
              <ArrowUpIcon />
            </>
          )}
        </button>
      </div>
    </div>
  )
})

function BranchIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <circle cx="4.5" cy="3.5" r="1.5" stroke="currentColor" strokeWidth="1.35" />
      <circle cx="4.5" cy="12.5" r="1.5" stroke="currentColor" strokeWidth="1.35" />
      <circle cx="11.5" cy="5.5" r="1.5" stroke="currentColor" strokeWidth="1.35" />
      <path d="M4.5 5v6M11.5 7c0 2.5-1.5 3.5-7 3.5" stroke="currentColor" strokeWidth="1.35" />
    </svg>
  )
}

function ArrowUpIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path d="M8 12.5V3.5M4 7.5l4-4 4 4" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}
