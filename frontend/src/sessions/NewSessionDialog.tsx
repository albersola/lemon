import { useEffect, useState } from 'react'
import type { SessionInfo } from '../lib/api'
import { NewSessionComposer } from './NewSessionComposer'

export function NewSessionDialog({
  from,
  onClose,
  onCreated,
}: {
  from?: SessionInfo
  onClose: () => void
  onCreated: (s: SessionInfo) => void
}) {
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !busy) onClose()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose, busy])

  return (
    <div
      className="backdrop composer-backdrop"
      onMouseDown={(e) => {
        if (!busy && e.target === e.currentTarget) onClose()
      }}
    >
      <div className="modal composer-modal" role="dialog" aria-modal="true" aria-label="New session">
        <div className="composer-modal-head">
          <div className="composer-modal-title">
            <span className="composer-modal-dot" />
            <h2>New session</h2>
          </div>
          <button
            type="button"
            className="ghost-btn modal-close"
            onClick={onClose}
            disabled={busy}
            title={busy ? 'Creating session…' : 'Close (Esc)'}
            aria-label="Close dialog"
          >
            ×
          </button>
        </div>
        <NewSessionComposer
          variant="modal"
          from={from}
          onCreated={onCreated}
          onCancel={onClose}
          onBusyChange={setBusy}
        />
      </div>
    </div>
  )
}
