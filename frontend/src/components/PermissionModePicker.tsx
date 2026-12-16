import { memo, useEffect, useRef, useState } from 'react'

export type PermissionModeId = 'read' | 'auto' | 'unrestricted'

export type PermissionModeOption = {
  id: string
  label: string
}

const MODE_META: Record<PermissionModeId, { label: string; description: string }> = {
  read: {
    label: 'Read',
    description: 'Read-only & plan mode. No edits or shell commands.',
  },
  auto: {
    label: 'Auto',
    description: 'Approves safe edits automatically inside sandbox.',
  },
  unrestricted: {
    label: 'Unrestricted',
    description: 'Full access. Skips permissions & disables sandbox.',
  },
}

function normalizeMode(id: string): PermissionModeId {
  if (id === 'read') return 'read'
  if (id === 'unrestricted') return 'unrestricted'
  return 'auto'
}

export function ModeIcon({ mode, size = 15 }: { mode: string; size?: number }) {
  const normalized = normalizeMode(mode)
  if (normalized === 'read') {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <path
          d="M2.5 12s3.5-6.5 9.5-6.5S21.5 12 21.5 12s-3.5 6.5-9.5 6.5S2.5 12 2.5 12Z"
          stroke="currentColor"
          strokeWidth="1.8"
          strokeLinejoin="round"
        />
        <circle cx="12" cy="12" r="2.8" stroke="currentColor" strokeWidth="1.8" />
      </svg>
    )
  }
  if (normalized === 'unrestricted') {
    return (
      <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <rect x="4.5" y="11" width="15" height="9.5" rx="2.5" stroke="currentColor" strokeWidth="1.8" />
        <path
          d="M8.5 11V7.5a3.5 3.5 0 0 1 6.7-1.4"
          stroke="currentColor"
          strokeWidth="1.8"
          strokeLinecap="round"
        />
        <circle cx="12" cy="15.75" r="1.25" fill="currentColor" />
      </svg>
    )
  }
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M12 3l7 3v5c0 4.5-3 8.2-7 10-4-1.8-7-5.5-7-10V6l7-3Z"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinejoin="round"
      />
      <path
        d="M9 12.2l2 2 4-4.2"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}

type PickerProps = {
  modes: readonly PermissionModeOption[]
  value: string
  direction?: 'auto' | 'up' | 'down'
  size?: 'sm' | 'md'
  disabled?: boolean
  onChange: (modeId: string) => void
  onOpenChange?: (open: boolean) => void
  onReturnFocus?: () => void
}

export const PermissionModePicker = memo(function PermissionModePicker({
  modes,
  value,
  direction = 'auto',
  size = 'sm',
  disabled = false,
  onChange,
  onOpenChange,
  onReturnFocus,
}: PickerProps) {
  const [open, setOpen] = useState(false)
  const [autoUp, setAutoUp] = useState(false)
  const anchorRef = useRef<HTMLDivElement>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)

  const activeMode = normalizeMode(value)
  const activeMeta = MODE_META[activeMode]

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
      setAutoUp(Boolean(rect && window.innerHeight - rect.bottom < 240))
    }
    setOpenState(true)
  }

  function handleSelect(modeId: string) {
    onChange(modeId)
    setOpenState(false)
    onReturnFocus?.()
  }

  const opensUp = direction === 'up' || (direction === 'auto' && autoUp)

  return (
    <div className="pmp-anchor" ref={anchorRef}>
      <button
        ref={triggerRef}
        type="button"
        className={`pmp-trigger pmp-${size} mode-${activeMode} ${open ? 'open' : ''}`}
        onClick={toggleOpen}
        disabled={disabled}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-label={`Permission mode: ${activeMeta.label}`}
        title={`Mode: ${activeMeta.label} — ${activeMeta.description}`}
      >
        <ModeIcon mode={activeMode} size={size === 'md' ? 15 : 14} />
      </button>

      {open && (
        <div
          className={`pmp-popover ${opensUp ? 'pmp-up' : 'pmp-down'}`}
          role="menu"
          aria-label="Permission mode"
        >
          <div className="pmp-pop-title">Permission mode</div>
          {modes.map((m) => {
            const norm = normalizeMode(m.id)
            const meta = MODE_META[norm]
            const isOn = activeMode === norm
            return (
              <button
                key={m.id}
                type="button"
                role="menuitemradio"
                aria-checked={isOn}
                className={`pmp-option mode-${norm} ${isOn ? 'active' : ''}`}
                onClick={() => handleSelect(m.id)}
              >
                <span className={`pmp-opt-icon mode-${norm}`}>
                  <ModeIcon mode={norm} size={14} />
                </span>
                <span className="pmp-opt-text">
                  <span className="pmp-opt-label">{m.label}</span>
                  <span className="pmp-opt-desc">{meta.description}</span>
                </span>
                {isOn && <span className="pmp-check">✓</span>}
              </button>
            )
          })}
        </div>
      )}
    </div>
  )
})

export const PermissionModeSegmented = memo(function PermissionModeSegmented({
  modes,
  value,
  ariaLabel,
  onChange,
}: {
  modes: readonly PermissionModeOption[]
  value: string
  ariaLabel: string
  onChange: (modeId: string) => void
}) {
  const activeMode = normalizeMode(value)

  return (
    <div className="segmented pmp-segmented" role="radiogroup" aria-label={ariaLabel}>
      {modes.map((m) => {
        const norm = normalizeMode(m.id)
        const meta = MODE_META[norm]
        const isOn = activeMode === norm
        return (
          <button
            key={m.id}
            type="button"
            role="radio"
            aria-checked={isOn}
            className={`pmp-seg-btn mode-${norm} ${isOn ? 'on' : ''}`}
            title={meta.description}
            onClick={() => onChange(m.id)}
          >
            <ModeIcon mode={norm} size={13} />
            <span>{m.label}</span>
          </button>
        )
      })}
    </div>
  )
})
