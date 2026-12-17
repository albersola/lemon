import { useState, type FormEvent } from 'react'
import { api } from '../lib/api'
import { LemonIcon } from './LemonIcon'

export function Login({ onLogin }: { onLogin: () => void }) {
  const [token, setToken] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)

  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    setError(null)
    try {
      await api.login(token)
      if ('Notification' in window && Notification.permission === 'default') Notification.requestPermission()
      onLogin()
    } catch (e) {
      setError((e as { status?: number }).status === 401 ? 'Invalid token' : String(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="login">
      <form onSubmit={submit} className="login-box">
        <h1 className="login-brand">
          <LemonIcon size={28} className="brand-icon" />
          <span>lemon</span>
        </h1>
        <input
          type="password"
          autoFocus
          placeholder="Access token (LEMON_TOKEN)"
          value={token}
          onChange={(e) => setToken(e.target.value)}
        />
        <button className="primary" type="submit" disabled={busy || !token}>
          Sign in
        </button>
        {error && <p className="error">{error}</p>}
      </form>
    </div>
  )
}

const SETUP_SNIPPET = 'echo "LEMON_TOKEN=$(openssl rand -hex 32)" >> ~/.lemon/.env\nsystemctl --user restart lemon'

/** Shown while the server runs without LEMON_TOKEN: the API is locked until one is configured. */
export function AuthSetup({ onRecheck }: { onRecheck: () => Promise<void> }) {
  const [busy, setBusy] = useState(false)
  const [stillLocked, setStillLocked] = useState(false)

  async function recheck() {
    setBusy(true)
    setStillLocked(false)
    await onRecheck()
    // If the token is now set we've been unmounted (login screen); otherwise say so.
    setBusy(false)
    setStillLocked(true)
  }

  return (
    <div className="login">
      <div className="login-box auth-setup">
        <h1 className="login-brand">
          <LemonIcon size={28} className="brand-icon" />
          <span>lemon</span>
        </h1>
        <p className="auth-setup-title">Access token not configured</p>
        <p className="auth-setup-text">
          Lemon can run commands on this machine, so its API stays locked until <code>LEMON_TOKEN</code> is
          set. Generate one and restart the server:
        </p>
        <pre className="auth-setup-code">{SETUP_SNIPPET}</pre>
        <p className="auth-setup-text dim">
          Running from source? Put <code>LEMON_TOKEN=…</code> in a <code>.env</code> at the repo root and restart{' '}
          <code>cargo run</code>.
        </p>
        <button className="primary" type="button" onClick={recheck} disabled={busy}>
          {busy ? 'Checking…' : 'Check again'}
        </button>
        {stillLocked && <p className="error">Still not configured. Did the server restart?</p>}
      </div>
    </div>
  )
}
