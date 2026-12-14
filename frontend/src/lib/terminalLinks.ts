import type { IBufferCellPosition, ILink, ILinkProvider, Terminal as XTerm } from '@xterm/xterm'
import { api, type FileContent } from './api'

export type ParsedLink =
  | { kind: 'web'; url: string }
  | { kind: 'file'; path: string; line?: number; endLine?: number }

export type HoverPayload = {
  sessionId: string
  path: string
  line?: number
  endLine?: number
  x: number
  y: number
}

type CacheEntry = { file: FileContent | null; at: number }
const CACHE_TTL_MS = 10_000
const CACHE_MAX = 120
const fileCache = new Map<string, CacheEntry>()

export async function probeFile(sessionId: string, path: string): Promise<FileContent | null> {
  const key = `${sessionId}\0${path}`
  const now = Date.now()
  const hit = fileCache.get(key)
  if (hit && now - hit.at < CACHE_TTL_MS) return hit.file
  try {
    const file = await api.file(sessionId, path)
    if (fileCache.size >= CACHE_MAX) {
      const oldest = fileCache.keys().next().value
      if (oldest !== undefined) fileCache.delete(oldest)
    }
    fileCache.set(key, { file, at: now })
    return file
  } catch {
    if (fileCache.size >= CACHE_MAX) {
      const oldest = fileCache.keys().next().value
      if (oldest !== undefined) fileCache.delete(oldest)
    }
    fileCache.set(key, { file: null, at: now })
    return null
  }
}

export function parseOscUri(uri: string): ParsedLink | null {
  const trimmed = uri.trim()
  if (/^https?:\/\//i.test(trimmed)) return { kind: 'web', url: trimmed }
  if (/^file:\/\//i.test(trimmed)) return parseFileUri(trimmed)
  return null
}

function normalizeRange(line: number, endLine?: number): { line: number; endLine?: number } {
  if (endLine !== undefined && endLine > line) return { line, endLine }
  return { line }
}

function parseFileUri(uri: string): ParsedLink | null {
  try {
    const u = new URL(uri)
    if (u.protocol !== 'file:') return null
    let path = decodeURIComponent(u.pathname)
    let line: number | undefined
    let endLine: number | undefined
    const hashMatch = u.hash.match(/^#L(\d+)(?:-L?(\d+))?/i)
    if (hashMatch) {
      ;({ line, endLine } = normalizeRange(Number(hashMatch[1]), hashMatch[2] ? Number(hashMatch[2]) : undefined))
    }
    if (line === undefined) {
      const rangeMatch = path.match(/^(.*):(\d+)-(\d+)$/)
      if (rangeMatch) {
        path = rangeMatch[1]
        ;({ line, endLine } = normalizeRange(Number(rangeMatch[2]), Number(rangeMatch[3])))
      } else {
        const colonMatch = path.match(/^(.*):(\d+)(?::\d+)?$/)
        if (colonMatch) {
          path = colonMatch[1]
          line = Number(colonMatch[2])
        }
      }
    }
    if (!path) return null
    return { kind: 'file', path, line, endLine }
  } catch {
    return null
  }
}

const TRAILING_PUNCT = /[.,;:'"`!?)\]}]+$/

function stripTrailing(raw: string): string {
  let s = raw
  while (s.length > 0) {
    const last = s[s.length - 1]
    if (last === ')' && s.includes('(')) break
    if (last === ']' && s.includes('[')) break
    if (!TRAILING_PUNCT.test(last)) break
    s = s.slice(0, -1)
  }
  return s
}

function splitPathAndLine(token: string): { path: string; line?: number; endLine?: number } {
  let m = token.match(/^(.+?)(?:#L(\d+)(?:-L?(\d+))?)$/i)
  if (m) return { path: m[1], ...normalizeRange(Number(m[2]), m[3] ? Number(m[3]) : undefined) }

  m = token.match(/^(.+?):(\d+)-(\d+)$/)
  if (m) return { path: m[1], ...normalizeRange(Number(m[2]), Number(m[3])) }

  m = token.match(/^(.+?):(\d+)(?::\d+)?$/)
  if (m) return { path: m[1], line: Number(m[2]) }

  m = token.match(/^(.+?)\((\d+)(?:,\d+)?\)$/)
  if (m) return { path: m[1], line: Number(m[2]) }

  return { path: token }
}

const TOKEN_RE =
  /(?:https?:\/\/[^\s<>'"`]+|file:\/\/[^\s<>'"`]+|~\/[A-Za-z0-9._@+/:-]+(?:#L\d+(?:-L?\d+)?)?|(?:\.{1,2}\/|\/)(?:[A-Za-z0-9._@+-]+\/)*[A-Za-z0-9._@+-]+(?::\d+(?:-\d+|:\d+)?|#L\d+(?:-L?\d+)?|\(\d+(?:,\d+)?\))?|[A-Za-z0-9._+-]+(?:\/[A-Za-z0-9._@+-]+)+(?::\d+(?:-\d+|:\d+)?|#L\d+(?:-L?\d+)?|\(\d+(?:,\d+)?\))?|[A-Za-z0-9_-]+\.[A-Za-z][A-Za-z0-9]{0,9}(?::\d+(?:-\d+|:\d+)?|#L\d+(?:-L?\d+)?|\(\d+(?:,\d+)?\))?)/g

type LogicalLine = {
  text: string
  cells: IBufferCellPosition[]
}

function readLogicalLine(term: XTerm, bufferLineNumber: number): LogicalLine | null {
  const buf = term.buffer.active
  let startY = bufferLineNumber - 1
  if (startY < 0 || startY >= buf.length) return null

  while (startY > 0 && buf.getLine(startY)?.isWrapped) {
    startY -= 1
  }

  let endY = startY
  while (endY + 1 < buf.length && buf.getLine(endY + 1)?.isWrapped) {
    endY += 1
  }

  if (endY - startY > 24) {
    startY = Math.max(startY, bufferLineNumber - 1 - 12)
    endY = Math.min(endY, bufferLineNumber - 1 + 12)
  }

  let text = ''
  const cells: IBufferCellPosition[] = []
  const reusable = buf.getNullCell()

  for (let y = startY; y <= endY; y++) {
    const line = buf.getLine(y)
    if (!line) continue
    let cols = line.length
    if (y === endY) {
      while (cols > 0) {
        const cell = line.getCell(cols - 1, reusable)
        const ch = cell?.getChars()
        if (ch && ch !== ' ') break
        cols -= 1
      }
    }
    for (let x = 0; x < cols; x++) {
      const cell = line.getCell(x, reusable)
      if (!cell) continue
      const width = cell.getWidth()
      if (width === 0) continue
      const ch = cell.getChars() || ' '
      text += ch
      for (let k = 0; k < ch.length; k++) {
        cells.push({ x: x + 1, y: y + 1 })
      }
    }
  }

  return { text, cells }
}

type ProviderOpts = {
  term: XTerm
  sessionId: string
  onOpenFile: (path: string, line?: number, endLine?: number) => void
  onHover: (payload: HoverPayload) => void
  onLeave: () => void
}

export function createTerminalLinkProvider(opts: ProviderOpts): ILinkProvider {
  return {
    provideLinks(bufferLineNumber, callback) {
      const logical = readLogicalLine(opts.term, bufferLineNumber)
      if (!logical || !logical.text) {
        callback(undefined)
        return
      }

      const links: ILink[] = []
      TOKEN_RE.lastIndex = 0
      let match: RegExpExecArray | null

      while ((match = TOKEN_RE.exec(logical.text)) !== null) {
        const raw = match[0]
        const startIdx = match.index
        const cleaned = stripTrailing(raw)
        if (!cleaned) continue

        const prev = startIdx > 0 ? logical.text[startIdx - 1] : ''
        if (prev && /[A-Za-z0-9_@]/.test(prev)) continue

        const endIdx = startIdx + cleaned.length - 1
        const startPos = logical.cells[startIdx]
        const endPos = logical.cells[endIdx]
        if (!startPos || !endPos) continue

        let parsed: ParsedLink | null = null
        if (/^https?:\/\//i.test(cleaned)) {
          parsed = { kind: 'web', url: cleaned }
        } else if (/^file:\/\//i.test(cleaned)) {
          parsed = parseFileUri(cleaned)
        } else {
          const { path, line, endLine } = splitPathAndLine(cleaned)
          if (path === '/' || /^\d+(?:\/\d+)+$/.test(path)) continue
          parsed = { kind: 'file', path, line, endLine }
        }

        if (!parsed) continue
        const target = parsed

        links.push({
          range: { start: startPos, end: endPos },
          text: cleaned,
          activate(_event, _text) {
            opts.onLeave()
            if (target.kind === 'web') {
              window.open(target.url, '_blank', 'noopener,noreferrer')
              return
            }
            void probeFile(opts.sessionId, target.path).then((file) => {
              if (file) opts.onOpenFile(file.path, target.line, target.endLine)
            })
          },
          hover(event, _text) {
            if (target.kind !== 'file') return
            opts.onHover({
              sessionId: opts.sessionId,
              path: target.path,
              line: target.line,
              endLine: target.endLine,
              x: event.clientX,
              y: event.clientY,
            })
          },
          leave() {
            opts.onLeave()
          },
        })
      }

      callback(links.length ? links : undefined)
    },
  }
}
