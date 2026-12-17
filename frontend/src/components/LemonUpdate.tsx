import { useEffect, useState } from 'react'
import { api } from '../lib/api'
import { useLemonUpdate } from '../hooks/useLemonUpdate'
import { Modal } from './Modal'

function UpdateDialog({ onClose }: { onClose: () => void }) {
  const u = useLemonUpdate()
  const [running, setRunning] = useState<number | null>(null)
  const s = u.status

  useEffect(() => {
    api
      .health()
      .then((h) => setRunning(h.running))
      .catch(() => {})
  }, [])

  if (!s) return null

  return (
    <Modal title={`Update Lemon to ${s.latest_version}?`} onClose={onClose}>
      <div className="lemon-update-dialog">
        <p>
          Lemon {s.current_version} → {s.latest_version}.{' '}
          {s.release_url && (
            <a href={s.release_url} target="_blank" rel="noreferrer">
              Release notes
            </a>
          )}
        </p>
        <p>
          The new release is downloaded from GitHub and Lemon restarts. This page reloads when it's back; if the new
          version fails to start, the installer rolls back automatically.
        </p>
        {running !== null && running > 0 && (
          <p className="lemon-update-warn">
            {running === 1 ? '1 session is' : `${running} sessions are`} running. Agent turns in progress will be
            interrupted by the restart.
          </p>
        )}
        <div className="actions">
          <button onClick={onClose}>Cancel</button>
          <button
            className="primary"
            onClick={() => {
              onClose()
              void u.start()
            }}
          >
            Update and restart
          </button>
        </div>
      </div>
    </Modal>
  )
}

function ManualUpdate({ command }: { command: string }) {
  const [copied, setCopied] = useState(false)
  return (
    <div className="lemon-update-manual">
      <span className="muted">Run on the Lemon host to update:</span>
      <div className="lemon-update-cmd">
        <code>{command}</code>
        <button
          type="button"
          onClick={() => {
            void navigator.clipboard?.writeText(command).then(() => {
              setCopied(true)
              setTimeout(() => setCopied(false), 1500)
            })
          }}
        >
          {copied ? 'Copied' : 'Copy'}
        </button>
      </div>
    </div>
  )
}

/** Sidebar notice: "Lemon x.y.z available" with an Update button, progress and errors. */
export function LemonUpdateBanner() {
  const u = useLemonUpdate()
  const [confirming, setConfirming] = useState(false)
  const [showManual, setShowManual] = useState(false)
  const s = u.status
  if (!u.showBanner || !s) return null

  if (u.phase === 'starting' || u.phase === 'updating') {
    return (
      <div className="update-banner lemon-update-banner">
        <span className="lemon-update-spinner" aria-hidden="true" />
        <span className="lemon-update-text">Updating to {s.latest_version}… Lemon will restart.</span>
      </div>
    )
  }

  if (u.phase === 'failed') {
    return (
      <div className="update-banner lemon-update-banner failed">
        <div className="lemon-update-text">
          <strong>Update failed</strong>
          {u.error && <pre className="lemon-update-log">{u.error}</pre>}
        </div>
        <button className="lemon-update-close" title="Dismiss" aria-label="Dismiss" onClick={u.clearError}>
          ×
        </button>
      </div>
    )
  }

  return (
    <>
      <div className="update-banner lemon-update-banner">
        <div className="lemon-update-row">
          <span className="lemon-update-text">
            Lemon {s.latest_version} is available
            {s.release_url && (
              <>
                {' · '}
                <a href={s.release_url} target="_blank" rel="noreferrer">
                  notes
                </a>
              </>
            )}
          </span>
          <span className="lemon-update-actions">
            <button
              className="primary"
              onClick={() => (s.can_self_update ? setConfirming(true) : setShowManual((v) => !v))}
            >
              Update
            </button>
            <button
              className="lemon-update-close"
              title="Hide until the next release"
              aria-label="Dismiss"
              onClick={() => s.latest_version && u.dismiss(s.latest_version)}
            >
              ×
            </button>
          </span>
        </div>
        {showManual && <ManualUpdate command={s.manual_command} />}
      </div>
      {confirming && <UpdateDialog onClose={() => setConfirming(false)} />}
    </>
  )
}

function formatChecked(ms: number | null) {
  if (!ms) return null
  return new Date(ms).toLocaleString()
}

/** Settings → Updates: current version, manual check, and the update button. */
export function LemonUpdateSettingsSection() {
  const u = useLemonUpdate()
  const [confirming, setConfirming] = useState(false)
  const s = u.status
  const busy = u.phase === 'starting' || u.phase === 'updating'

  return (
    <section className="settings-card lemon-update-section">
      <div className="settings-card-head">
        <div>
          <h4>Lemon {s?.current_version ?? ''}</h4>
          <p className="muted">
            {!s
              ? 'Checking for updates…'
              : !s.enabled
                ? 'Update checks are disabled (LEMON_UPDATE_CHECK).'
                : busy
                  ? `Updating to ${s.latest_version}… Lemon will restart.`
                  : u.available
                    ? `Version ${s.latest_version} is available.`
                    : s.latest_version
                      ? 'You are on the latest release.'
                      : 'Could not determine the latest release.'}
            {s?.release_url && u.available && (
              <>
                {' '}
                <a href={s.release_url} target="_blank" rel="noreferrer">
                  Release notes
                </a>
              </>
            )}
          </p>
          {s?.error && <p className="muted">Last check failed: {s.error}</p>}
          {s?.checked_at && <p className="muted">Last checked {formatChecked(s.checked_at)}</p>}
        </div>
        <div className="lemon-update-actions">
          <button onClick={u.refresh} disabled={u.checking || busy || (s !== null && !s.enabled)}>
            {u.checking ? 'Checking…' : 'Check now'}
          </button>
          {u.available && s?.can_self_update && (
            <button className="primary" disabled={busy} onClick={() => setConfirming(true)}>
              {busy ? 'Updating…' : 'Update'}
            </button>
          )}
        </div>
      </div>
      {u.available && s && !s.can_self_update && <ManualUpdate command={s.manual_command} />}
      {u.phase === 'failed' && u.error && (
        <div className="error lemon-update-error" onClick={u.clearError} title="Dismiss">
          <strong>Update failed</strong>
          <pre className="lemon-update-log">{u.error}</pre>
        </div>
      )}
      {confirming && <UpdateDialog onClose={() => setConfirming(false)} />}
    </section>
  )
}
