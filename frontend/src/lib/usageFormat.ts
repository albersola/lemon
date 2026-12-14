import type { AgentKind } from './api'

export const AGENT_LABEL: Record<AgentKind, string> = {
  claude: 'Claude',
  codex: 'Codex',
  agy: 'Antigravity',
}

export const AGENT_COLOR: Record<AgentKind, string> = {
  claude: '#e59956',
  codex: '#5cc98f',
  agy: '#7aa7ff',
}

export function formatDuration(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const sec = s % 60
  return h ? `${h}h ${m}m ${sec}s` : m ? `${m}m ${sec}s` : `${sec}s`
}

export function formatReset(resetsAt: number | null, now: number): string | null {
  if (!resetsAt) return null
  const diff = resetsAt - now
  if (diff <= 0) return 'Resetting…'
  const mins = Math.ceil(diff / 60_000)
  if (mins < 60) return `Resets in ${mins}m`
  const hours = Math.floor(mins / 60)
  const remMins = mins % 60
  if (hours < 24) return remMins ? `Resets in ${hours}h ${remMins}m` : `Resets in ${hours}h`
  const days = Math.floor(hours / 24)
  const remHours = hours % 24
  return remHours ? `Resets in ${days}d ${remHours}h` : `Resets in ${days}d`
}

export function formatResetShort(resetsAt: number | null, now: number): string | null {
  if (!resetsAt) return null
  const diff = resetsAt - now
  if (diff <= 0) return 'now'
  const mins = Math.ceil(diff / 60_000)
  if (mins < 60) return `${mins}m`
  const hours = Math.floor(mins / 60)
  const remMins = mins % 60
  if (hours < 24) return remMins ? `${hours}h ${remMins}m` : `${hours}h`
  const days = Math.floor(hours / 24)
  const remHours = hours % 24
  return remHours ? `${days}d ${remHours}h` : `${days}d`
}

export function formatTokens(n: number): string {
  if (n < 1_000) return String(n)
  if (n < 1_000_000) return `${(n / 1_000).toFixed(n >= 100_000 ? 0 : 1)}k`
  if (n < 1_000_000_000) return `${(n / 1_000_000).toFixed(2).replace(/\.?0+$/, '')}M`
  return `${(n / 1_000_000_000).toFixed(2).replace(/\.?0+$/, '')}B`
}

export function formatPct(pct: number): string {
  if (pct > 0 && pct < 0.5) return '<1%'
  return `${Math.round(pct)}%`
}

export function levelClass(pct: number): 'ok' | 'warn' | 'crit' {
  if (pct >= 90) return 'crit'
  if (pct >= 75) return 'warn'
  return 'ok'
}

export function fmtNum(n: number): string {
  return n.toLocaleString()
}
