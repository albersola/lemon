import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import {
  api,
  attachmentUrl,
  wsUrl,
  type ChatConfig,
  type ChatImageRef,
  type ChatWsOut,
  type DeniedAction,
  type SessionInfo,
  type SlashCommand,
  type StoredChatEvent,
  type TurnUsage,
} from '../lib/api'
import {
  getAgentDef,
  getEffortLevels,
  getVisibleModels,
  resolveAgentSelection,
  resolveEffort,
  resolveMode,
  useSettings,
  type ModelOption,
} from '../lib/settings'
import { formatTokens } from '../lib/usageFormat'
import { AgentModelPicker } from '../components/AgentModelPicker'
import { PermissionModePicker } from '../components/PermissionModePicker'
import { Markdown } from '../components/Markdown'
import { SlashCommandMenu } from '../components/SlashCommandMenu'
import { useSlashMenu } from '../hooks/useSlashMenu'
import { fetchImagePayloads, useComposerPaste, type ImagePayload } from '../hooks/useComposerPaste'
import { PendingImageStrip, SentImages } from '../components/ImageAttachments'

type Props = {
  session: SessionInfo
  active: boolean
  onOpenFile?: (path: string, line?: number, endLine?: number) => void
  onTurnFinished?: () => void
}

type StepItem =
  | { kind: 'thinking'; stepIndex: number; text: string }
  | { kind: 'text'; stepIndex: number; text: string }
  | {
      kind: 'tool'
      stepIndex: number
      toolName: string
      parameters: unknown
      output?: string | null
      error?: string | null
      durationSeconds?: number | null
      done: boolean
    }

type Turn = {
  id: string
  startedAt: number
  userText: string
  userImages: ChatImageRef[]
  requestedModel?: string | null
  requestedEffort?: string | null
  requestedMode?: string | null
  resolvedModel?: string | null
  steps: StepItem[]
  done: boolean
  status?: string
  durationSeconds?: number | null
  usage?: TurnUsage | null
  deniedActions: DeniedAction[]
  errors: string[]
}

const EFFORT_SHORT: Record<string, string> = {
  low: 'Low',
  medium: 'Med',
  high: 'High',
  xhigh: 'XHigh',
  max: 'Max',
  ultra: 'Ultra',
}

const QUICK_PROMPTS = [
  'Summarize the structure and key files of this project',
  'Review my current git diff and flag any risks',
  'Find TODOs or potential bugs in the codebase',
]

const GENERAL_QUICK_PROMPTS = [
  'Help me brainstorm and structure an idea',
  'Write a quick script to automate a task',
  'Explain a technical concept with examples',
]

function buildTurns(events: StoredChatEvent[]): { turns: Turn[]; orphanErrors: string[] } {
  const byId = new Map<string, Turn>()
  const order: Turn[] = []
  const orphanErrors: string[] = []

  const getOrCreate = (turnId: string, ts: number): Turn => {
    let t = byId.get(turnId)
    if (!t) {
      t = {
        id: turnId,
        startedAt: ts,
        userText: '',
        userImages: [],
        steps: [],
        done: false,
        deniedActions: [],
        errors: [],
      }
      byId.set(turnId, t)
      order.push(t)
    }
    return t
  }

  for (const { ts, event } of events) {
    switch (event.type) {
      case 'user_message': {
        const t = getOrCreate(event.turn_id, ts)
        t.userText = event.text
        t.userImages = event.images ?? []
        t.requestedModel = event.model
        t.requestedEffort = event.effort
        t.requestedMode = event.mode
        break
      }
      case 'turn_started': {
        const t = getOrCreate(event.turn_id, ts)
        t.requestedModel ??= event.model
        t.requestedEffort ??= event.effort
        t.requestedMode ??= event.mode
        break
      }
      case 'init': {
        const t = getOrCreate(event.turn_id, ts)
        if (event.model) t.resolvedModel = event.model
        break
      }
      case 'thinking_delta': {
        const t = getOrCreate(event.turn_id, ts)
        const prev = t.steps[t.steps.length - 1]
        if (prev && prev.kind === 'thinking' && prev.stepIndex === event.step_index) {
          prev.text += event.text
        } else {
          t.steps.push({ kind: 'thinking', stepIndex: event.step_index, text: event.text })
        }
        break
      }
      case 'text_delta': {
        const t = getOrCreate(event.turn_id, ts)
        const prev = t.steps[t.steps.length - 1]
        if (prev && prev.kind === 'text' && prev.stepIndex === event.step_index) {
          prev.text += event.text
        } else {
          t.steps.push({ kind: 'text', stepIndex: event.step_index, text: event.text })
        }
        break
      }
      case 'tool_call': {
        const t = getOrCreate(event.turn_id, ts)
        const existing = t.steps.find(
          (s): s is Extract<StepItem, { kind: 'tool' }> => s.kind === 'tool' && s.stepIndex === event.step_index,
        )
        if (existing) {
          existing.toolName = event.tool_name
          existing.parameters = event.parameters
        } else {
          t.steps.push({
            kind: 'tool',
            stepIndex: event.step_index,
            toolName: event.tool_name,
            parameters: event.parameters,
            done: false,
          })
        }
        break
      }
      case 'tool_result': {
        const t = getOrCreate(event.turn_id, ts)
        const existing = t.steps.find(
          (s): s is Extract<StepItem, { kind: 'tool' }> => s.kind === 'tool' && s.stepIndex === event.step_index,
        )
        if (existing) {
          existing.output = event.output
          existing.error = event.error
          existing.durationSeconds = event.duration_seconds
          existing.done = true
        } else {
          t.steps.push({
            kind: 'tool',
            stepIndex: event.step_index,
            toolName: event.tool_name,
            parameters: null,
            output: event.output,
            error: event.error,
            durationSeconds: event.duration_seconds,
            done: true,
          })
        }
        break
      }
      case 'turn_done': {
        const t = getOrCreate(event.turn_id, ts)
        t.done = true
        t.status = event.status
        t.durationSeconds = event.duration_seconds
        t.usage = event.usage
        t.deniedActions = event.denied_actions ?? []
        break
      }
      case 'error': {
        if (event.turn_id) {
          const t = getOrCreate(event.turn_id, ts)
          t.errors.push(event.message)
        } else {
          orphanErrors.push(event.message)
        }
        break
      }
    }
  }

  return { turns: order, orphanErrors }
}

function summarizeTool(toolName: string, params: unknown, cwd: string): { summary: string; filePath?: string } {
  if (!params || typeof params !== 'object') return { summary: '' }
  const p = params as Record<string, unknown>
  const stripCwd = (raw: string) => (raw.startsWith(cwd + '/') ? raw.slice(cwd.length + 1) : raw)

  const pathKeys = ['Path', 'path', 'file_path', 'notebook_path', 'TargetFile', 'DirectoryPath', 'SearchPath', 'AbsolutePath']
  for (const k of pathKeys) {
    if (typeof p[k] === 'string' && p[k]) {
      const rel = stripCwd(p[k] as string)
      const start = typeof p.StartLine === 'number' ? p.StartLine : typeof p.offset === 'number' ? p.offset : undefined
      const end = typeof p.EndLine === 'number' ? p.EndLine : undefined
      const range = start ? `:${start}${end && end !== start ? `-${end}` : ''}` : ''
      const lower = toolName.toLowerCase()
      const isFile = !lower.includes('dir') && !lower.includes('find') && !lower.includes('glob') && !lower.includes('grep')
      return { summary: `${rel}${range}`, filePath: isFile ? rel : undefined }
    }
  }
  if (typeof p.CommandLine === 'string') return { summary: p.CommandLine }
  if (typeof p.command === 'string') return { summary: p.command }
  if (typeof p.pattern === 'string') return { summary: p.pattern }
  if (typeof p.Query === 'string') return { summary: p.Query }
  if (typeof p.query === 'string') return { summary: p.query }
  if (typeof p.Url === 'string') return { summary: p.Url }
  if (typeof p.url === 'string') return { summary: p.url }
  return { summary: '' }
}

function formatModelLabel(raw: string | null | undefined, models: ModelOption[]): string {
  if (!raw || raw === 'default') return 'Default'
  const exact = models.find((m) => m.id === raw)
  if (exact) return exact.label
  for (const m of models) {
    if (raw.startsWith(m.id + '-')) {
      const suffix = raw.slice(m.id.length + 1)
      return `${m.label} (${EFFORT_SHORT[suffix] ?? suffix})`
    }
  }
  return raw
}

type ToolStep = Extract<StepItem, { kind: 'tool' }>

type RenderBlock =
  | { kind: 'thinking'; key: string; text: string; active: boolean }
  | { kind: 'text'; key: string; text: string }
  | { kind: 'tools'; key: string; items: ToolStep[] }

function buildRenderBlocks(steps: StepItem[], isStreaming: boolean): RenderBlock[] {
  const blocks: RenderBlock[] = []
  let pendingTools: ToolStep[] = []

  const flushTools = () => {
    if (pendingTools.length === 0) return
    blocks.push({
      kind: 'tools',
      key: `tg-${pendingTools[0].stepIndex}`,
      items: pendingTools,
    })
    pendingTools = []
  }

  for (let i = 0; i < steps.length; i++) {
    const step = steps[i]
    if (step.kind === 'tool') {
      pendingTools.push(step)
    } else if (step.kind === 'thinking') {
      blocks.push({
        kind: 'thinking',
        key: `th-${i}`,
        text: step.text,
        active: isStreaming && i === steps.length - 1,
      })
    } else {
      flushTools()
      blocks.push({
        kind: 'text',
        key: `tx-${i}`,
        text: step.text,
      })
    }
  }
  flushTools()
  return blocks
}

function handleScrollableDraftKey(
  e: React.KeyboardEvent<HTMLTextAreaElement>,
  busy: boolean,
  onSend: () => void,
) {
  if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
    e.preventDefault()
    if (!busy) onSend()
  }
}

export function ChatView({ session, active, onOpenFile, onTurnFinished }: Props) {
  const [settings] = useSettings()
  const agentDef = useMemo(() => getAgentDef(session.agent), [session.agent])
  const visibleModels = useMemo(() => getVisibleModels(agentDef, settings), [agentDef, settings])
  const defaultAgentSel = useMemo(() => resolveAgentSelection(agentDef, settings), [agentDef, settings])

  const [events, setEvents] = useState<StoredChatEvent[]>([])
  const [busy, setBusy] = useState(false)
  const [connected, setConnected] = useState(false)
  const [modelId, setModelId] = useState<string>(() => session.chat_model ?? defaultAgentSel.model)
  const [effort, setEffort] = useState<string>(() => session.chat_effort ?? defaultAgentSel.effort)
  const [modeId, setModeId] = useState<string>(
    () => session.chat_mode ?? settings.defaultModes[agentDef.id] ?? 'auto',
  )

  const [draft, setDraft] = useState('')
  const [commands, setCommands] = useState<SlashCommand[]>([])
  const [pinnedBottom, setPinnedBottom] = useState(true)

  const wsRef = useRef<WebSocket | null>(null)
  const scrollRef = useRef<HTMLDivElement>(null)
  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const paste = useComposerPaste({ value: draft, setValue: setDraft, textareaRef })
  const onTurnFinishedRef = useRef(onTurnFinished)
  const prevBusyRef = useRef(false)

  useEffect(() => {
    onTurnFinishedRef.current = onTurnFinished
  })

  const applyServerConfig = useCallback(
    (cfg: ChatConfig) => {
      if (cfg.model) setModelId(cfg.model)
      if (cfg.effort && cfg.effort !== 'default') setEffort(cfg.effort)
      if (cfg.mode) setModeId(cfg.mode)
    },
    [],
  )

  useEffect(() => {
    let disposed = false
    let retry = 0
    let timer: number | undefined

    const connect = () => {
      const sock = new WebSocket(wsUrl(`/ws/${session.id}/chat`))
      wsRef.current = sock
      sock.onopen = () => {
        retry = 0
        setConnected(true)
      }
      sock.onmessage = (e) => {
        try {
          const msg = JSON.parse(e.data) as ChatWsOut
          if (msg.type === 'snapshot') {
            setEvents(msg.events)
            setBusy(msg.busy)
            applyServerConfig(msg.config)
          } else if (msg.type === 'event') {
            setEvents((prev) => {
              if (prev.length && prev[prev.length - 1].seq === msg.event.seq) return prev
              return [...prev, msg.event]
            })
          } else if (msg.type === 'status') {
            setBusy(msg.busy)
            applyServerConfig(msg.config)
          }
        } catch {
        }
      }
      sock.onclose = () => {
        setConnected(false)
        if (disposed || wsRef.current !== sock) return
        const delay = Math.min(5000, 400 * 2 ** retry++)
        timer = window.setTimeout(connect, delay)
      }
    }

    connect()
    return () => {
      disposed = true
      window.clearTimeout(timer)
      wsRef.current?.close()
      wsRef.current = null
    }
  }, [session.id, applyServerConfig])

  useEffect(() => {
    if (prevBusyRef.current && !busy) {
      onTurnFinishedRef.current?.()
    }
    prevBusyRef.current = busy
  }, [busy])

  useEffect(() => {
    const el = textareaRef.current
    if (!el) return
    el.style.height = 'auto'
    el.style.height = `${Math.min(el.scrollHeight, 180)}px`
  }, [draft])

  useEffect(() => {
    if (active && window.innerWidth > 900) {
      textareaRef.current?.focus()
    }
  }, [active])

  const { turns, orphanErrors } = useMemo(() => buildTurns(events), [events])
  const initCount = useMemo(
    () => events.reduce((acc, item) => acc + (item.event.type === 'init' ? 1 : 0), 0),
    [events],
  )

  useEffect(() => {
    let cancelled = false
    api
      .sessionCommands(session.id)
      .then((res) => {
        if (!cancelled) setCommands(res.commands)
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [session.id, initCount])

  useEffect(() => {
    const el = scrollRef.current
    if (!el || !pinnedBottom) return
    el.scrollTop = el.scrollHeight
  }, [events, busy, pinnedBottom])

  function handleScroll() {
    const el = scrollRef.current
    if (!el) return
    const dist = el.scrollHeight - el.scrollTop - el.clientHeight
    setPinnedBottom(dist < 64)
  }

  function jumpToBottom() {
    const el = scrollRef.current
    if (!el) return
    el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' })
    setPinnedBottom(true)
  }

  const activeModel =
    visibleModels.find((m) => m.id === modelId) ??
    visibleModels[0]
  const hasEffort = getEffortLevels(agentDef, activeModel).length > 0
  const activeEffort = resolveEffort(agentDef, activeModel, effort)
  const activeMode = resolveMode(agentDef, modeId)

  function syncConfig(next: { model?: string; effort?: string; mode?: string }) {
    if (wsRef.current?.readyState === WebSocket.OPEN) {
      wsRef.current.send(JSON.stringify({ type: 'config', ...next }))
    }
  }

  function chooseModel(nextId: string) {
    const m = visibleModels.find((x) => x.id === nextId)
    const nextEffort = resolveEffort(agentDef, m, effort)
    setModelId(nextId)
    setEffort(nextEffort)
    syncConfig({ model: nextId, effort: nextEffort })
  }

  function chooseEffort(nextEffort: string) {
    const resolved = resolveEffort(agentDef, activeModel, nextEffort)
    setEffort(resolved)
    syncConfig({ model: activeModel?.id ?? modelId, effort: resolved })
  }

  function chooseMode(nextMode: string) {
    setModeId(nextMode)
    syncConfig({ mode: nextMode })
  }

  function sendPrompt(text: string, overrideMode?: string, images: ImagePayload[] = []) {
    const clean = text.trim()
    if ((!clean && images.length === 0) || busy || wsRef.current?.readyState !== WebSocket.OPEN) return false
    const modeToSend = overrideMode ?? activeMode.id
    if (overrideMode) setModeId(overrideMode)
    setPinnedBottom(true)
    wsRef.current.send(
      JSON.stringify({
        type: 'prompt',
        text: clean,
        images: images.length > 0 ? images : undefined,
        model: activeModel?.id ?? modelId,
        effort: hasEffort ? activeEffort : undefined,
        mode: modeToSend,
      }),
    )
    return true
  }

  function sendDraft() {
    if (sendPrompt(paste.expand(draft), undefined, paste.imagePayload())) {
      setDraft('')
      paste.reset()
    }
  }

  async function retryTurn(turn: Turn, overrideMode: string) {
    const images = await fetchImagePayloads(
      turn.userImages.map((img) => ({ url: attachmentUrl(session.id, img.id), mediaType: img.media_type })),
    ).catch(() => [])
    sendPrompt(turn.userText, overrideMode, images)
  }

  function handleSubmit(e: FormEvent) {
    e.preventDefault()
    sendDraft()
  }

  function handleCancel() {
    if (wsRef.current?.readyState === WebSocket.OPEN) {
      wsRef.current.send(JSON.stringify({ type: 'cancel' }))
    }
  }

  const readOnly = Boolean(session.archived_at)

  const insertSlashText = useCallback((text: string) => {
    setDraft(text)
    requestAnimationFrame(() => {
      const el = textareaRef.current
      if (!el) return
      el.focus()
      el.setSelectionRange(text.length, text.length)
    })
  }, [])

  const slashMenu = useSlashMenu({
    draft,
    commands,
    disabled: !connected || readOnly,
    onInsert: insertSlashText,
    onExecute: !busy
      ? (cmd) => {
          if (sendPrompt(cmd)) setDraft('')
        }
      : undefined,
  })

  function handleKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (slashMenu.handleKeyDown(e)) return
    if (paste.handleKeyDown(e)) return
    handleScrollableDraftKey(e, busy, sendDraft)
  }

  return (
    <div className="chat-view">
      <div className="chat-thread" ref={scrollRef} onScroll={handleScroll}>
        <div className="chat-thread-inner">
          {turns.length > 0 && (
            <div className="chat-inline-meta" title={session.project ? session.cwd : 'Temporary workspace'}>
              <span className={`dot ${session.status}`} />
              <span className="chat-inline-name">{session.name}</span>
              <span className="chat-inline-sub">
                {session.project ? [session.project, session.branch].filter(Boolean).join(' · ') : 'No project'}
              </span>
              {session.worktree && <span className="tag">wt</span>}
            </div>
          )}
          {turns.length === 0 && !busy ? (
            <div className="chat-empty">
              <div className="chat-empty-badge">
                <span className="agent-dot" style={{ background: agentDef.color }} />
                <span>{agentDef.label}</span>
              </div>
              <h3>{session.name}</h3>
              <p className="muted">
                {session.project
                  ? [session.project, session.branch].filter(Boolean).join(' · ')
                  : 'No project · temporary workspace'}
              </p>
              {!readOnly && (
                <div className="chat-suggestions">
                  {(session.project ? QUICK_PROMPTS : GENERAL_QUICK_PROMPTS).map((q) => (
                    <button
                      key={q}
                      type="button"
                      className="chat-suggestion"
                      disabled={!connected || busy}
                      onClick={() => sendPrompt(q)}
                    >
                      {q}
                    </button>
                  ))}
                </div>
              )}
            </div>
          ) : (
            turns.map((turn, idx) => {
              const isLatest = idx === turns.length - 1
              const isStreaming = isLatest && busy && !turn.done
              const assistantText = turn.steps
                .filter((s): s is Extract<StepItem, { kind: 'text' }> => s.kind === 'text')
                .map((s) => s.text.trim())
                .filter(Boolean)
                .join('\n\n')
              return (
                <article key={turn.id} className="chat-turn">
                  {(turn.userText || turn.userImages.length > 0) && (
                    <div className="chat-user-row">
                      <div className="chat-user-col">
                        <SentImages urls={turn.userImages.map((img) => attachmentUrl(session.id, img.id))} />
                        {turn.userText && (
                          <div className="chat-user-bubble">
                            <UserText text={turn.userText} />
                          </div>
                        )}
                        {turn.userText && (
                          <div className="chat-user-actions">
                            <CopyButton text={turn.userText} label="Copy message" />
                          </div>
                        )}
                      </div>
                    </div>
                  )}

                  <div className="chat-assistant-col">
                    {buildRenderBlocks(turn.steps, isStreaming).map((block) => {
                      if (block.kind === 'thinking') {
                        return (
                          <details key={block.key} className={`chat-thinking ${block.active ? 'live' : ''}`}>
                            <summary>
                              <BrainIcon />
                              <span>{block.active ? 'Thinking…' : 'Thought process'}</span>
                            </summary>
                            <div className="chat-thinking-body">{block.text}</div>
                          </details>
                        )
                      }
                      if (block.kind === 'tools') {
                        return (
                          <ToolCallGroup
                            key={block.key}
                            items={block.items}
                            cwd={session.cwd}
                            onOpenFile={onOpenFile}
                          />
                        )
                      }
                      return (
                        <div key={block.key} className="chat-assistant-text">
                          <Markdown text={block.text} cwd={session.cwd} onOpenFile={onOpenFile} />
                        </div>
                      )
                    })}

                    {isStreaming && turn.steps.length === 0 && (
                      <div className="chat-streaming-indicator">
                        <span className="spinner" />
                        <span>{agentDef.label} is thinking…</span>
                      </div>
                    )}

                    {isStreaming && turn.steps.length > 0 && (
                      <div className="chat-streaming-indicator subtle">
                        <span className="spinner" />
                        <span>Working…</span>
                      </div>
                    )}

                    {turn.deniedActions.length > 0 && (
                      <div className="chat-denied-card">
                        <div className="chat-denied-head">
                          <strong>Permission blocked in headless mode</strong>
                          <span className="muted">
                            {turn.deniedActions.map((d) => d.display_name ?? d.action).join(', ')} was auto-denied in{' '}
                            <code>{turn.requestedMode ?? activeMode.id}</code> mode.
                          </span>
                        </div>
                        {!readOnly && (turn.userText || turn.userImages.length > 0) && (
                          <button
                            type="button"
                            className="primary chat-denied-retry"
                            disabled={busy}
                            onClick={() => void retryTurn(turn, 'unrestricted')}
                          >
                            Switch to Unrestricted &amp; Retry
                          </button>
                        )}
                      </div>
                    )}

                    {turn.errors.map((err, eIdx) => (
                      <div key={`er-${eIdx}`} className="chat-error-card">
                        {err}
                      </div>
                    ))}

                    {turn.done && (
                      <div className="chat-turn-foot">
                        {assistantText && <CopyButton text={assistantText} label="Copy response" />}
                        <span>{formatModelLabel(turn.resolvedModel ?? turn.requestedModel, visibleModels)}</span>
                        {turn.durationSeconds != null && <span>{turn.durationSeconds.toFixed(1)}s</span>}
                        {turn.usage && turn.usage.total_tokens > 0 && (
                          <span>
                            {formatTokens(turn.usage.input_tokens)} in · {formatTokens(turn.usage.output_tokens)} out
                            {turn.usage.thinking_tokens > 0 && ` · ${formatTokens(turn.usage.thinking_tokens)} think`}
                          </span>
                        )}
                        {turn.status && turn.status !== 'SUCCESS' && (
                          <span className={`chat-status-tag ${turn.status.toLowerCase()}`}>{turn.status}</span>
                        )}
                      </div>
                    )}
                  </div>
                </article>
              )
            })
          )}

          {orphanErrors.map((err, i) => (
            <div key={`oe-${i}`} className="chat-error-card">
              {err}
            </div>
          ))}
        </div>
      </div>

      {!pinnedBottom && (
        <button type="button" className="chat-jump-bottom" onClick={jumpToBottom} title="Jump to latest">
          ↓ Latest
        </button>
      )}

      {!readOnly && (
        <div className="chat-composer-dock">
          <form
            className="chat-composer"
            onSubmit={handleSubmit}
            onDrop={paste.onDrop}
            onDragOver={paste.onDragOver}
          >
            <SlashCommandMenu
              open={slashMenu.open}
              items={slashMenu.matches}
              selectedIndex={slashMenu.selectedIndex}
              direction="up"
              agentLabel={agentDef.label}
              onHover={slashMenu.setSelectedIndex}
              onSelect={(cmd) => slashMenu.selectCommand(cmd, 'click')}
            />
            <textarea
              ref={textareaRef}
              className="chat-input"
              rows={1}
              placeholder={
                !connected
                  ? `Connecting to ${agentDef.label}…`
                  : busy
                    ? `Type your next message while ${agentDef.label} works…`
                    : `Ask ${agentDef.label} to inspect, edit, or type / for commands…`
              }
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              onKeyDown={handleKeyDown}
              onPaste={paste.onPaste}
              disabled={!connected}
            />
            <PendingImageStrip images={paste.images} error={paste.error} onRemove={paste.removeImage} />

            <div className="chat-controls">
              <div className="chat-controls-left">
                <AgentModelPicker
                  agent={agentDef.id}
                  modelId={activeModel?.id ?? modelId}
                  effort={activeEffort}
                  hiddenModels={settings.hiddenModels}
                  allowAgentSwitch={false}
                  direction="up"
                  disabled={busy}
                  onSelectModel={chooseModel}
                  onSelectEffort={chooseEffort}
                  onReturnFocus={() => requestAnimationFrame(() => textareaRef.current?.focus())}
                />

                {agentDef.modes.length > 0 && (
                  <PermissionModePicker
                    modes={agentDef.modes}
                    value={activeMode.id}
                    direction="up"
                    size="md"
                    disabled={busy}
                    onChange={chooseMode}
                    onReturnFocus={() => requestAnimationFrame(() => textareaRef.current?.focus())}
                  />
                )}
              </div>

              <div className="chat-controls-right">
                {busy ? (
                  <button
                    type="button"
                    className="danger chat-stop-btn"
                    onClick={handleCancel}
                    title="Stop generation"
                    aria-label="Stop generation"
                  >
                    <StopIcon />
                  </button>
                ) : (
                  <button
                    type="submit"
                    className="primary chat-send-btn"
                    disabled={!connected || (!draft.trim() && paste.images.length === 0)}
                    title="Send prompt (Enter)"
                    aria-label="Send prompt"
                  >
                    <ArrowUpIcon />
                  </button>
                )}
              </div>
            </div>
          </form>
        </div>
      )}
    </div>
  )
}

const USER_TEXT_COLLAPSE_CHARS = 1200
const USER_TEXT_COLLAPSE_LINES = 14

/** User message text, folded when it's long (e.g. a big paste). */
function UserText({ text }: { text: string }) {
  const [expanded, setExpanded] = useState(false)
  const long = text.length > USER_TEXT_COLLAPSE_CHARS || text.split('\n').length > USER_TEXT_COLLAPSE_LINES
  return (
    <>
      <div className={`chat-user-text ${long && !expanded ? 'collapsed' : ''}`}>{renderUserText(text)}</div>
      {long && (
        <button type="button" className="chat-user-more" onClick={() => setExpanded((v) => !v)}>
          {expanded ? 'Show less' : `Show more (${text.split('\n').length} lines)`}
        </button>
      )}
    </>
  )
}

function renderUserText(text: string) {
  const m = /^(\/[a-zA-Z0-9_:.-]+)([\s\S]*)$/.exec(text)
  if (!m) return text
  return (
    <>
      <span className="chat-user-slash">{m[1]}</span>
      {m[2]}
    </>
  )
}

function ToolCallGroup({
  items,
  cwd,
  onOpenFile,
}: {
  items: ToolStep[]
  cwd: string
  onOpenFile?: (path: string, line?: number, endLine?: number) => void
}) {
  const [expanded, setExpanded] = useState(false)
  const latest = items[items.length - 1]
  const { summary } = useMemo(
    () => summarizeTool(latest.toolName, latest.parameters, cwd),
    [latest.toolName, latest.parameters, cwd],
  )

  if (items.length === 1) {
    return (
      <div className="tool-group">
        <ToolCallCard step={latest} cwd={cwd} onOpenFile={onOpenFile} />
      </div>
    )
  }

  const anyActive = items.some((s) => !s.done)
  const errorCount = items.filter((s) => Boolean(s.error)).length

  if (!expanded) {
    return (
      <div className="tool-group">
        <button
          type="button"
          className={`tool-group-collapsed ${anyActive ? 'active' : ''} ${errorCount > 0 ? 'has-err' : ''}`}
          onClick={() => setExpanded(true)}
          title={`Show all ${items.length} tool calls`}
        >
          <span className="tool-state-icon">
            {!latest.done ? <span className="spinner" /> : latest.error ? '!' : '✓'}
          </span>
          <span className="tool-name">{latest.toolName}</span>
          {summary && <span className="tool-summary">{summary}</span>}
          <span className="tool-card-right">
            <span className="tool-group-count">+{items.length - 1}</span>
            <span className="tool-chevron">▸</span>
          </span>
        </button>
      </div>
    )
  }

  return (
    <div className="tool-group expanded">
      <button
        type="button"
        className="tool-group-head"
        onClick={() => setExpanded(false)}
        title="Collapse to latest tool call"
      >
        <span>
          {items.length} tool calls{errorCount > 0 ? ` · ${errorCount} failed` : ''}
        </span>
        <span className="tool-chevron">▾</span>
      </button>
      <div className="tool-group-list">
        {items.map((step) => (
          <ToolCallCard
            key={`tl-${step.stepIndex}`}
            step={step}
            cwd={cwd}
            onOpenFile={onOpenFile}
          />
        ))}
      </div>
    </div>
  )
}

function ToolCallCard({
  step,
  cwd,
  onOpenFile,
}: {
  step: ToolStep
  cwd: string
  onOpenFile?: (path: string, line?: number, endLine?: number) => void
}) {
  const [open, setOpen] = useState(false)
  const { summary, filePath } = useMemo(
    () => summarizeTool(step.toolName, step.parameters, cwd),
    [step.toolName, step.parameters, cwd],
  )
  const hasParams = step.parameters !== null && step.parameters !== undefined
  const hasOutput = Boolean(step.output || step.error)

  return (
    <div className={`tool-card ${step.done ? (step.error ? 'err' : 'done') : 'active'}`}>
      <div className="tool-card-head" onClick={() => setOpen((v) => !v)}>
        <span className="tool-state-icon">
          {!step.done ? <span className="spinner" /> : step.error ? '!' : '✓'}
        </span>
        <span className="tool-name">{step.toolName}</span>
        {summary &&
          (filePath && onOpenFile ? (
            <button
              type="button"
              className="tool-summary-link"
              title={`Open ${filePath}`}
              onClick={(e) => {
                e.stopPropagation()
                onOpenFile(filePath)
              }}
            >
              {summary}
            </button>
          ) : (
            <span className="tool-summary" title={summary}>
              {summary}
            </span>
          ))}
        <span className="tool-card-right">
          {step.durationSeconds != null && (
            <span className="tool-dur">{step.durationSeconds.toFixed(2)}s</span>
          )}
          <span className="tool-chevron">{open ? '▾' : '▸'}</span>
        </span>
      </div>
      {open && (hasParams || hasOutput) && (
        <div className="tool-card-body">
          {hasParams && (
            <div className="tool-section">
              <div className="tool-section-lbl">Parameters</div>
              <pre>{JSON.stringify(step.parameters, null, 2)}</pre>
            </div>
          )}
          {step.output && (
            <div className="tool-section">
              <div className="tool-section-lbl">Output</div>
              <pre>{step.output}</pre>
            </div>
          )}
          {step.error && (
            <div className="tool-section err">
              <div className="tool-section-lbl">Error</div>
              <pre>{step.error}</pre>
            </div>
          )}
        </div>
      )}
    </div>
  )
}

function BrainIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M9.5 4a3.5 3.5 0 0 0-3.4 2.7A3 3 0 0 0 4 9.5a3 3 0 0 0 1 2.2A3 3 0 0 0 6 17a3 3 0 0 0 3.5 2.9V4Z"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinejoin="round"
      />
      <path
        d="M14.5 4a3.5 3.5 0 0 1 3.4 2.7A3 3 0 0 1 20 9.5a3 3 0 0 1-1 2.2A3 3 0 0 1 18 17a3 3 0 0 1-3.5 2.9V4Z"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinejoin="round"
      />
    </svg>
  )
}

function ArrowUpIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path d="M12 19V5M6 11l6-6 6 6" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  )
}

function StopIcon() {
  return (
    <svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
      <rect x="6" y="6" width="12" height="12" rx="2" />
    </svg>
  )
}

function fallbackCopyText(text: string): boolean {
  try {
    const ta = document.createElement('textarea')
    ta.value = text
    ta.setAttribute('readonly', '')
    ta.style.position = 'fixed'
    ta.style.opacity = '0'
    ta.style.pointerEvents = 'none'
    document.body.appendChild(ta)
    ta.select()
    const ok = document.execCommand('copy')
    document.body.removeChild(ta)
    return ok
  } catch {
    return false
  }
}

function copyTextToClipboard(text: string): Promise<boolean> {
  if (navigator.clipboard?.writeText) {
    return navigator.clipboard.writeText(text).then(
      () => true,
      () => fallbackCopyText(text),
    )
  }
  return Promise.resolve(fallbackCopyText(text))
}

function CopyButton({ text, label = 'Copy to clipboard' }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false)
  const timerRef = useRef<number | undefined>(undefined)

  useEffect(() => {
    return () => window.clearTimeout(timerRef.current)
  }, [])

  function handleCopy() {
    void copyTextToClipboard(text).then((ok) => {
      if (!ok) return
      setCopied(true)
      window.clearTimeout(timerRef.current)
      timerRef.current = window.setTimeout(() => setCopied(false), 1500)
    })
  }

  return (
    <button
      type="button"
      className={`chat-copy-btn ${copied ? 'copied' : ''}`}
      onClick={handleCopy}
      title={copied ? 'Copied' : label}
      aria-label={copied ? 'Copied' : label}
    >
      {copied ? <CheckIcon /> : <CopyIcon />}
    </button>
  )
}

function CopyIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="9" y="9" width="11" height="11" rx="2" stroke="currentColor" strokeWidth="1.8" />
      <path
        d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
      />
    </svg>
  )
}

function CheckIcon() {
  return (
    <svg width="13" height="13" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <path
        d="M5 13l4 4L19 7"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}
