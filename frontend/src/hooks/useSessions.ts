import { useEffect, useRef, useState } from 'react'
import { api, wsUrl, type AppEvent, type SessionInfo } from '../lib/api'

export type Alert = 'done' | 'failed'

export function useSessions(onAlert: (s: SessionInfo, alert: Alert) => void, onAuthLost: () => void) {
  const [sessions, setSessions] = useState<Map<string, SessionInfo>>(new Map())
  const [connected, setConnected] = useState(false)
  const current = useRef(sessions)
  const handlers = useRef({ onAlert, onAuthLost })
  useEffect(() => {
    handlers.current = { onAlert, onAuthLost }
  })

  useEffect(() => {
    let ws: WebSocket | null = null
    let retry = 0
    let timer: number | undefined
    let stopped = false

    const commit = (next: Map<string, SessionInfo>) => {
      current.current = next
      setSessions(next)
    }

    const handle = (ev: AppEvent) => {
      const prev = current.current
      switch (ev.type) {
        case 'snapshot':
          commit(new Map(ev.sessions.map((s) => [s.id, s])))
          break
        case 'created':
        case 'updated':
        case 'exited': {
          const before = prev.get(ev.session.id)
          commit(new Map(prev).set(ev.session.id, ev.session))
          if (ev.type === 'exited' && !ev.session.archived_at && (!before || before.running)) {
            handlers.current.onAlert(ev.session, ev.session.exit_code === 0 ? 'done' : 'failed')
          }
          break
        }
        case 'removed': {
          const next = new Map(prev)
          next.delete(ev.id)
          commit(next)
          break
        }
      }
    }

    const connect = () => {
      ws = new WebSocket(wsUrl('/ws/events'))
      ws.onopen = () => {
        retry = 0
        setConnected(true)
      }
      ws.onmessage = (e) => handle(JSON.parse(e.data))
      ws.onclose = () => {
        setConnected(false)
        if (stopped) return
        const delay = Math.min(10_000, 500 * 2 ** retry++)
        timer = window.setTimeout(async () => {
          try {
            await api.me()
          } catch (e) {
            if ((e as { status?: number }).status === 401) {
              handlers.current.onAuthLost()
              return
            }
          }
          if (!stopped) connect()
        }, delay)
      }
    }
    connect()

    return () => {
      stopped = true
      window.clearTimeout(timer)
      ws?.close()
    }
  }, [])

  return { sessions, connected }
}
