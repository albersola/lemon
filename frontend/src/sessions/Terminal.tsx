import { useEffect, useRef, useState } from 'react'
import { Terminal as XTerm, type ITheme } from '@xterm/xterm'
import { FitAddon } from '@xterm/addon-fit'
import '@xterm/xterm/css/xterm.css'
import { wsUrl } from '../lib/api'
import { useTheme, type ThemeMode } from '../lib/settings'
import { FileHoverCard } from '../components/FileHoverCard'
import {
  createTerminalLinkProvider,
  parseOscUri,
  probeFile,
  type HoverPayload,
} from '../lib/terminalLinks'

type Props = {
  id: string
  active: boolean
  onRestart?: () => void
  onOpenFile?: (path: string, line?: number, endLine?: number) => void
}

const HOVER_DELAY_MS = 160
const RECONNECT_MIN_MS = 500
const RECONNECT_MAX_MS = 5000

const TERM_THEMES: Record<ThemeMode, ITheme> = {
  dark: {
    background: '#111111',
    foreground: '#dddddd',
    cursor: '#f5d742',
    selectionBackground: 'rgba(245, 215, 66, 0.24)',
  },
  light: {
    background: '#ffffff',
    foreground: '#1f2328',
    cursor: '#9a6700',
    cursorAccent: '#ffffff',
    selectionBackground: 'rgba(29, 95, 214, 0.2)',
    black: '#24292f',
    red: '#cf222e',
    green: '#116329',
    yellow: '#9a6700',
    blue: '#0969da',
    magenta: '#8250df',
    cyan: '#1b7c83',
    white: '#6e7781',
    brightBlack: '#57606a',
    brightRed: '#a40e26',
    brightGreen: '#1a7f37',
    brightYellow: '#bf8700',
    brightBlue: '#218bff',
    brightMagenta: '#a475f9',
    brightCyan: '#3192aa',
    brightWhite: '#8c959f',
  },
}

export function Terminal({ id, active, onRestart, onOpenFile }: Props) {
  const theme = useTheme()
  const themeRef = useRef(theme)
  const containerRef = useRef<HTMLDivElement>(null)
  const termRef = useRef<XTerm | null>(null)
  const restartRef = useRef(onRestart)
  const openFileRef = useRef(onOpenFile)
  const activeRef = useRef(active)
  const [hover, setHover] = useState<HoverPayload | null>(null)
  const [reconnecting, setReconnecting] = useState(false)
  const hoverTimerRef = useRef<number | null>(null)

  useEffect(() => {
    restartRef.current = onRestart
    openFileRef.current = onOpenFile
    activeRef.current = active
    themeRef.current = theme
  })

  useEffect(() => {
    const clearHover = () => {
      if (hoverTimerRef.current !== null) {
        window.clearTimeout(hoverTimerRef.current)
        hoverTimerRef.current = null
      }
      setHover(null)
    }

    const scheduleHover = (payload: HoverPayload) => {
      if (hoverTimerRef.current !== null) {
        window.clearTimeout(hoverTimerRef.current)
      }
      hoverTimerRef.current = window.setTimeout(() => {
        hoverTimerRef.current = null
        setHover(payload)
      }, HOVER_DELAY_MS)
    }

    const openFile = (path: string, line?: number, endLine?: number) => {
      openFileRef.current?.(path, line, endLine)
    }

    const term = new XTerm({
      cursorBlink: true,
      fontFamily: 'ui-monospace, Menlo, Consolas, monospace',
      fontSize: 13,
      theme: TERM_THEMES[themeRef.current],
      linkHandler: {
        activate(_event, text) {
          clearHover()
          const parsed = parseOscUri(text)
          if (!parsed) return
          if (parsed.kind === 'web') {
            window.open(parsed.url, '_blank', 'noopener,noreferrer')
            return
          }
          void probeFile(id, parsed.path).then((file) => {
            if (file) openFile(file.path, parsed.line, parsed.endLine)
          })
        },
        hover(event, text) {
          const parsed = parseOscUri(text)
          if (!parsed || parsed.kind !== 'file') return
          scheduleHover({
            sessionId: id,
            path: parsed.path,
            line: parsed.line,
            endLine: parsed.endLine,
            x: event.clientX,
            y: event.clientY,
          })
        },
        leave() {
          clearHover()
        },
      },
    })
    termRef.current = term
    const fit = new FitAddon()
    term.loadAddon(fit)
    term.open(containerRef.current!)

    const linkProvider = term.registerLinkProvider(
      createTerminalLinkProvider({
        term,
        sessionId: id,
        onOpenFile: openFile,
        onHover: scheduleHover,
        onLeave: clearHover,
      }),
    )

    let ws: WebSocket | null = null
    let exited = false
    let disposed = false
    let retry = 0
    let retryTimer: number | undefined
    let fitted = false
    const encoder = new TextEncoder()

    const fitToContainer = () => {
      const el = containerRef.current
      if (!el || el.offsetWidth === 0 || el.offsetHeight === 0) return
      fit.fit()
      fitted = true
    }

    const sendResize = () => {
      fitToContainer()
      if (fitted && ws?.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }))
      }
    }

    const connect = () => {
      fitToContainer()
      const size = fitted ? `?cols=${term.cols}&rows=${term.rows}` : ''
      const sock = new WebSocket(wsUrl(`/ws/${id}/shell${size}`))
      sock.binaryType = 'arraybuffer'
      ws = sock
      let snapshot = true
      sock.onopen = () => {
        retry = 0
        setReconnecting(false)
        sendResize()
        if (activeRef.current) term.focus()
      }
      sock.onmessage = (e) => {
        if (typeof e.data === 'string') {
          const msg = JSON.parse(e.data)
          if (msg.type === 'exit') {
            exited = true
            term.write(`\r\n\x1b[2m[shell exited with code ${msg.code}]\x1b[0m\r\n`)
            term.write('\x1b[2m[press any key for a new shell]\x1b[0m\r\n')
          }
        } else {
          if (snapshot) {
            snapshot = false
            term.reset()
          }
          term.write(new Uint8Array(e.data))
        }
      }
      sock.onclose = () => {
        if (disposed || exited || ws !== sock) return
        setReconnecting(true)
        const delay = Math.min(RECONNECT_MAX_MS, RECONNECT_MIN_MS * 2 ** retry++)
        retryTimer = window.setTimeout(connect, delay)
      }
    }
    connect()

    const input = term.onData((d) => {
      if (exited) {
        restartRef.current?.()
        return
      }
      if (ws?.readyState === WebSocket.OPEN) ws.send(encoder.encode(d))
    })

    const onScroll = term.onScroll(() => clearHover())

    const observer = new ResizeObserver(() => sendResize())
    observer.observe(containerRef.current!)

    return () => {
      disposed = true
      window.clearTimeout(retryTimer)
      clearHover()
      observer.disconnect()
      onScroll.dispose()
      linkProvider.dispose()
      input.dispose()
      ws?.close()
      term.dispose()
      termRef.current = null
    }
  }, [id])

  useEffect(() => {
    if (termRef.current) {
      termRef.current.options.theme = TERM_THEMES[theme]
    }
  }, [theme])

  useEffect(() => {
    if (active) {
      termRef.current?.focus()
    } else if (hoverTimerRef.current !== null) {
      window.clearTimeout(hoverTimerRef.current)
      hoverTimerRef.current = null
    }
  }, [active])

  return (
    <>
      <div className="terminal-wrap">
        <div className="terminal-host" ref={containerRef} />
      </div>
      {reconnecting && <div className="reconnecting">reconnecting…</div>}
      {active && <FileHoverCard hover={hover} />}
    </>
  )
}
