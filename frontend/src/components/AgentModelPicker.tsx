import { memo, useEffect, useMemo, useRef, useState } from 'react'
import {
  AGENTS,
  EFFORT_LABELS,
  getAgentDef,
  getEffortLevels,
  getVisibleModels,
  resolveEffort,
  type AgentId,
  type EffortSelection,
  type LemonSettings,
  type ModelOption,
} from '../lib/settings'

const EFFORT_SHORT: Record<string, string> = {
  default: 'Auto',
  low: 'Low',
  medium: 'Med',
  high: 'High',
  xhigh: 'XHigh',
  max: 'Max',
  ultra: 'Ultra',
}

function groupAgyModels(models: ModelOption[]) {
  const groups: { title: string; items: ModelOption[] }[] = [
    { title: 'Gemini 4', items: [] },
    { title: 'Claude', items: [] },
    { title: 'Orchestrators', items: [] },
    { title: 'Other', items: [] },
  ]
  for (const m of models) {
    if (m.id.startsWith('gemini-pro-orchestrator')) groups[2].items.push(m)
    else if (m.id.startsWith('gemini-')) groups[0].items.push(m)
    else if (m.id.startsWith('claude-')) groups[1].items.push(m)
    else groups[3].items.push(m)
  }
  return groups.filter((g) => g.items.length > 0)
}

export type AgentModelPickerProps = {
  agent: AgentId
  modelId: string
  effort: EffortSelection
  hiddenModels: LemonSettings['hiddenModels']
  enabledProviders?: LemonSettings['enabledProviders']
  allowAgentSwitch?: boolean
  showDefaultEffort?: boolean
  direction?: 'auto' | 'up' | 'down'
  disabled?: boolean
  onSelectAgent?: (agent: AgentId) => void
  onSelectModel: (modelId: string) => void
  onSelectEffort: (effort: string) => void
  onOpenChange?: (open: boolean) => void
  onReturnFocus?: () => void
}

export const AgentModelPicker = memo(function AgentModelPicker({
  agent,
  modelId,
  effort,
  hiddenModels,
  enabledProviders,
  allowAgentSwitch = false,
  showDefaultEffort = true,
  direction = 'auto',
  disabled = false,
  onSelectAgent,
  onSelectModel,
  onSelectEffort,
  onOpenChange,
  onReturnFocus,
}: AgentModelPickerProps) {
  const [open, setOpen] = useState(false)
  const [autoUp, setAutoUp] = useState(false)
  const anchorRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)

  const agentDef = useMemo(() => getAgentDef(agent), [agent])
  const availableProviders = useMemo(() => {
    if (!enabledProviders) return AGENTS
    const filtered = AGENTS.filter((p) => enabledProviders[p.id] !== false || p.id === agent)
    return filtered.length > 0 ? filtered : AGENTS
  }, [enabledProviders, agent])
  const visibleModels = useMemo(
    () => getVisibleModels(agentDef, { hiddenModels }),
    [agentDef, hiddenModels],
  )
  const activeModel = useMemo(
    () => visibleModels.find((m) => m.id === modelId) ?? visibleModels[0],
    [visibleModels, modelId],
  )

  const effortLevels = useMemo(
    () => getEffortLevels(agentDef, activeModel),
    [agentDef, activeModel],
  )
  const activeEffort = resolveEffort(agentDef, activeModel, effort)
  const effectiveEffort =
    activeEffort === 'default' ? (activeModel?.defaultVariant ?? 'default') : activeEffort

  const modelGroups = useMemo(() => {
    if (agent === 'agy') {
      return groupAgyModels(visibleModels)
    }
    return visibleModels.length > 0 ? [{ title: `${agentDef.label} models`, items: visibleModels }] : []
  }, [agent, agentDef.label, visibleModels])

  const setOpenState = (next: boolean) => {
    setOpen(next)
    onOpenChange?.(next)
  }

  useEffect(() => {
    if (!open) return
    const onDown = (e: MouseEvent) => {
      if (anchorRef.current && !anchorRef.current.contains(e.target as Node)) {
        setOpen(false)
        onOpenChange?.(false)
      }
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopImmediatePropagation()
        setOpen(false)
        onOpenChange?.(false)
        requestAnimationFrame(() => triggerRef.current?.focus())
      }
    }
    window.addEventListener('mousedown', onDown)
    window.addEventListener('keydown', onKey, true)
    return () => {
      window.removeEventListener('mousedown', onDown)
      window.removeEventListener('keydown', onKey, true)
    }
  }, [open, onOpenChange])

  function toggleOpen() {
    if (open) {
      setOpenState(false)
      return
    }
    if (direction === 'auto') {
      const rect = anchorRef.current?.getBoundingClientRect()
      setAutoUp(Boolean(rect && window.innerHeight - rect.bottom < 360))
    }
    setOpenState(true)
  }

  function handlePickAgent(next: AgentId) {
    onSelectAgent?.(next)
  }

  function handlePickModel(nextId: string) {
    const nextModel = visibleModels.find((m) => m.id === nextId)
    const nextEfforts = getEffortLevels(agentDef, nextModel)
    const sameModel = nextId === activeModel?.id
    onSelectModel(nextId)
    if (sameModel || nextEfforts.length === 0) {
      setOpenState(false)
      onReturnFocus?.()
    }
  }

  function handlePickEffort(nextEffort: string) {
    onSelectEffort(nextEffort)
    setOpenState(false)
    onReturnFocus?.()
  }

  const opensUp = direction === 'up' || (direction === 'auto' && autoUp)

  const effortBadge =
    effortLevels.length > 0
      ? EFFORT_SHORT[effectiveEffort] ??
        EFFORT_LABELS[effectiveEffort as keyof typeof EFFORT_LABELS] ??
        'Auto'
      : null

  const triggerTitle = [
    `${agentDef.label} · ${activeModel?.label ?? ''}`,
    effortBadge ? `Effort: ${EFFORT_LABELS[effectiveEffort as keyof typeof EFFORT_LABELS] ?? effortBadge}` : null,
  ]
    .filter(Boolean)
    .join(' · ')

  return (
    <div className="amp-anchor" ref={anchorRef}>
      <button
        ref={triggerRef}
        type="button"
        className={`amp-trigger ${open ? 'open' : ''} ${allowAgentSwitch ? 'with-agent' : 'compact-chat'}`}
        onClick={toggleOpen}
        disabled={disabled}
        aria-haspopup="dialog"
        aria-expanded={open}
        title={triggerTitle}
      >
        <span className="agent-dot" style={{ background: agentDef.color }} />
        {allowAgentSwitch ? (
          <>
            <span className="amp-agent">{agentDef.label}</span>
            {activeModel && (
              <>
                <span className="amp-sep" aria-hidden="true">·</span>
                <span className="amp-model">{activeModel.label}</span>
              </>
            )}
          </>
        ) : (
          <span className="amp-model">{activeModel?.label ?? ''}</span>
        )}
        {effortBadge && <span className="amp-effort-badge">{effortBadge}</span>}
        <ChevronIcon up={opensUp} />
      </button>

      {open && (
        <div
          className={`amp-popover ${opensUp ? 'amp-up' : 'amp-down'}`}
          role="dialog"
          aria-label={allowAgentSwitch ? 'Select provider, model and effort' : 'Select model and effort'}
        >
          {allowAgentSwitch && (
            <div className="amp-section amp-providers-section">
              <div className="amp-section-label">Provider</div>
              <div className="amp-providers" role="tablist" aria-label="Provider">
                {availableProviders.map((p) => {
                  const isOn = p.id === agent
                  return (
                    <button
                      key={p.id}
                      type="button"
                      role="tab"
                      aria-selected={isOn}
                      className={`amp-provider-btn ${isOn ? 'on' : ''}`}
                      onClick={() => handlePickAgent(p.id)}
                    >
                      <span className="agent-dot" style={{ background: p.color }} />
                      <span>{p.label}</span>
                    </button>
                  )
                })}
              </div>
            </div>
          )}

          {modelGroups.length > 0 && (
            <div className="amp-models-scroll" role="listbox" aria-label="Models">
              {modelGroups.map((group) => (
                <div key={group.title} className="amp-group">
                  {(modelGroups.length > 1 || !allowAgentSwitch) && (
                    <div className="amp-group-title">{group.title}</div>
                  )}
                  {group.items.map((m) => {
                    const selected = m.id === activeModel?.id
                    return (
                      <button
                        key={m.id}
                        type="button"
                        role="option"
                        aria-selected={selected}
                        className={`amp-model-opt ${selected ? 'active' : ''}`}
                        onClick={() => handlePickModel(m.id)}
                      >
                        <span className="amp-model-opt-main">
                          <span className="amp-model-opt-name">{m.label}</span>
                          {m.defaultVariant && (
                            <span className="amp-model-opt-hint">
                              {EFFORT_SHORT[m.defaultVariant] ?? m.defaultVariant}
                            </span>
                          )}
                        </span>
                        {selected && <span className="amp-check">✓</span>}
                      </button>
                    )
                  })}
                </div>
              ))}
            </div>
          )}

          {effortLevels.length > 0 && (
            <div className="amp-section amp-effort-section">
              <div className="amp-effort-head">
                <span className="amp-section-label">
                  <BrainIcon />
                  <span>Effort</span>
                </span>
                <span className="amp-effort-current">
                  {activeEffort === 'default' && activeModel?.defaultVariant
                    ? `Auto (${EFFORT_LABELS[activeModel.defaultVariant]})`
                    : EFFORT_LABELS[effectiveEffort as keyof typeof EFFORT_LABELS] ?? effortBadge}
                </span>
              </div>
              <div className="amp-effort-grid" role="group" aria-label="Reasoning effort">
                {showDefaultEffort && (
                  <button
                    type="button"
                    className={`amp-effort-pill ${activeEffort === 'default' ? 'on' : ''}`}
                    onClick={() => handlePickEffort('default')}
                    title={
                      activeModel?.defaultVariant
                        ? `Auto (${EFFORT_LABELS[activeModel.defaultVariant]})`
                        : 'CLI default'
                    }
                  >
                    Auto
                  </button>
                )}
                {effortLevels.map((level) => {
                  const isOn = showDefaultEffort ? activeEffort === level : effectiveEffort === level
                  return (
                    <button
                      key={level}
                      type="button"
                      className={`amp-effort-pill ${isOn ? 'on' : ''}`}
                      onClick={() => handlePickEffort(level)}
                      title={`Reasoning: ${EFFORT_LABELS[level]}`}
                    >
                      {EFFORT_SHORT[level] ?? EFFORT_LABELS[level]}
                    </button>
                  )
                })}
              </div>
            </div>
          )}
        </div>
      )}
    </div>
  )
})

function BrainIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M9.5 4a3.5 3.5 0 0 0-3.4 2.7A3 3 0 0 0 4 9.5a3 3 0 0 0 1 2.2A3 3 0 0 0 6 17a3 3 0 0 0 3.5 2.9V4Z"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
      <path
        d="M14.5 4a3.5 3.5 0 0 1 3.4 2.7A3 3 0 0 1 20 9.5a3 3 0 0 1-1 2.2A3 3 0 0 1 18 17a3 3 0 0 1-3.5 2.9V4Z"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function ChevronIcon({ up }: { up: boolean }) {
  return (
    <svg width="11" height="11" viewBox="0 0 16 16" fill="none" aria-hidden="true" className="chev">
      <path
        d={up ? 'M4.5 9.5 8 6l3.5 3.5' : 'M4.5 6.5 8 10l3.5-3.5'}
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}
