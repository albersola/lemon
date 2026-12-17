import { useState } from 'react'
import type { SessionInfo } from '../lib/api'
import { Modal } from '../components/Modal'

export function DeleteDialog({
  session,
  mode = 'archive',
  initialWorktree = false,
  initialForce = false,
  initialError = null,
  onClose,
  onConfirm,
}: {
  session: SessionInfo
  mode?: 'archive' | 'delete'
  initialWorktree?: boolean
  initialForce?: boolean
  initialError?: string | null
  onClose: () => void
  onConfirm: (opts: { worktree: boolean; force: boolean }) => Promise<void>
}) {
  const [worktree, setWorktree] = useState(initialWorktree)
  const [force, setForce] = useState(initialForce)
  const [error, setError] = useState<string | null>(initialError)
  const [busy, setBusy] = useState(false)

  const isArchive = mode === 'archive'

  async function confirm() {
    setBusy(true)
    setError(null)
    try {
      await onConfirm({ worktree, force })
    } catch (e) {
      setError((e as Error).message)
      setBusy(false)
    }
  }

  return (
    <Modal
      title={isArchive ? `Archive “${session.name}”?` : `Delete “${session.name}” permanently?`}
      onClose={onClose}
    >
      <div className="delete-dialog">
        {isArchive ? (
          <>
            {session.status === 'working' ? (
              <p>
                A turn is currently in progress and will be stopped. The conversation history will remain saved in
                Archived.
              </p>
            ) : (
              <p>This session will be moved to Archived so you can inspect or restore it later.</p>
            )}
          </>
        ) : (
          <p>
            {session.project
              ? 'This permanently deletes the session and its saved chat history. This cannot be undone.'
              : 'This permanently deletes the session, its saved chat history, and its temporary workspace files. This cannot be undone.'}
          </p>
        )}
        {session.worktree && (
          <>
            <p>
              The worktree at <code>{session.worktree}</code> is kept unless you remove it here.
            </p>
            <label className="check">
              <input type="checkbox" checked={worktree} onChange={(e) => setWorktree(e.target.checked)} />
              Also remove the worktree (the branch is kept)
            </label>
            {worktree && (
              <label className="check">
                <input type="checkbox" checked={force} onChange={(e) => setForce(e.target.checked)} />
                Force: discard uncommitted changes in it
              </label>
            )}
          </>
        )}
        {error && <p className="error">{error}</p>}
        <div className="actions">
          <button onClick={onClose}>Cancel</button>
          <button
            className={isArchive ? 'primary' : 'danger'}
            autoFocus
            onClick={confirm}
            disabled={busy}
          >
            {busy ? (isArchive ? 'Archiving…' : 'Deleting…') : isArchive ? 'Archive' : 'Delete permanently'}
          </button>
        </div>
      </div>
    </Modal>
  )
}
