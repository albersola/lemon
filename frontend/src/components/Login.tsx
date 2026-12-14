import { useState, type FormEvent } from 'react'
import { api } from '../lib/api'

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
        <h1>lemon</h1>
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
