import { memo, useEffect, useRef, useState } from 'react'

type Props = {
  manualName: string
  manualBranch: string
  effectiveWorktree: boolean
  baseBranch: string | null
  disabled: boolean
  onChangeName: (value: string) => void
  onChangeBranch: (value: string) => void
  onReset: () => void
  onReturnFocus?: () => void
}

export const SessionMetaEditor = memo(function SessionMetaEditor({
  manualName,
  manualBranch,
  effectiveWorktree,
  baseBranch,
  disabled,
  onChangeName,
  onChangeBranch,
  onReset,
  onReturnFocus,
}: Props) {
  const [editing, setEditing] = useState(false)
  const firstInputRef = useRef<HTMLInputElement>(null)

  const trimmedName = manualName.trim()
  const trimmedBranch = effectiveWorktree ? manualBranch.trim() : ''
  const hasCustom = Boolean(trimmedName || trimmedBranch)

  useEffect(() => {
    if (!editing) return
    requestAnimationFrame(() => firstInputRef.current?.focus())
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopImmediatePropagation()
        setEditing(false)
        onReturnFocus?.()
      }
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [editing, onReturnFocus])

  function finishEditing() {
    setEditing(false)
    onReturnFocus?.()
  }

  function onInputKeyDown(e: React.KeyboardEvent<HTMLInputElement>) {
    if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
      e.preventDefault()
      finishEditing()
    }
  }

  return (
    <div className="composer-meta">
      {editing ? (
        <div className="composer-meta-edit">
          {effectiveWorktree && (
            <label className="meta-input-group">
              <span>Branch{baseBranch ? ` (from ${baseBranch})` : ''}</span>
              <input
                ref={firstInputRef}
                placeholder="Auto (generated on start)"
                value={manualBranch}
                onChange={(e) => onChangeBranch(e.target.value)}
                onKeyDown={onInputKeyDown}
                disabled={disabled}
              />
            </label>
          )}
          <label className="meta-input-group">
            <span>Session name</span>
            <input
              ref={effectiveWorktree ? undefined : firstInputRef}
              placeholder="Auto (generated on start)"
              value={manualName}
              onChange={(e) => onChangeName(e.target.value)}
              onKeyDown={onInputKeyDown}
              disabled={disabled}
            />
          </label>
          <div className="meta-edit-actions">
            {(manualBranch || manualName) && (
              <button
                type="button"
                className="ghost-btn"
                onClick={onReset}
                disabled={disabled}
              >
                Reset
              </button>
            )}
            <button type="button" className="ghost-btn meta-done-btn" onClick={finishEditing}>
              Done
            </button>
          </div>
        </div>
      ) : hasCustom ? (
        <div className="composer-preview-row custom">
          <span className="preview-chip" title="Session name">
            <SparkIcon />
            <span className="preview-key">Session</span>
            {trimmedName ? (
              <span className="preview-val">{trimmedName}</span>
            ) : (
              <span className="auto-badge">Auto</span>
            )}
          </span>
          {effectiveWorktree && (
            <span className="preview-chip branch" title="Worktree git branch">
              <BranchIcon />
              <span className="preview-key">Branch</span>
              {trimmedBranch ? (
                <code>{trimmedBranch}</code>
              ) : (
                <span className="auto-badge">Auto</span>
              )}
              {baseBranch && <span className="from-ref">from {baseBranch}</span>}
            </span>
          )}
          <div className="preview-actions">
            <button
              type="button"
              className="ghost-btn preview-edit-btn"
              onClick={onReset}
              disabled={disabled}
              title="Reset to automatic naming"
            >
              Reset
            </button>
            <button
              type="button"
              className="ghost-btn preview-edit-btn"
              onClick={() => setEditing(true)}
              disabled={disabled}
            >
              Edit
            </button>
          </div>
        </div>
      ) : (
        <div className="composer-meta-quiet">
          <span className="meta-quiet-summary">
            <SparkIcon />
            <span>
              Auto-named
              {effectiveWorktree
                ? baseBranch
                  ? ` · new branch from ${baseBranch}`
                  : ' · new worktree branch'
                : ' · direct in repo'}
            </span>
          </span>
          <button
            type="button"
            className="ghost-btn preview-edit-btn"
            onClick={() => setEditing(true)}
            disabled={disabled}
          >
            Customize
          </button>
        </div>
      )}
    </div>
  )
})

function SparkIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <path
        d="M8 1.5 9.6 6.4 14.5 8 9.6 9.6 8 14.5 6.4 9.6 1.5 8 6.4 6.4 8 1.5Z"
        stroke="currentColor"
        strokeWidth="1.3"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function BranchIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 16 16" fill="none" aria-hidden="true">
      <circle cx="4.5" cy="3.5" r="1.5" stroke="currentColor" strokeWidth="1.35" />
      <circle cx="4.5" cy="12.5" r="1.5" stroke="currentColor" strokeWidth="1.35" />
      <circle cx="11.5" cy="5.5" r="1.5" stroke="currentColor" strokeWidth="1.35" />
      <path d="M4.5 5v6M11.5 7c0 2.5-1.5 3.5-7 3.5" stroke="currentColor" strokeWidth="1.35" />
    </svg>
  )
}
