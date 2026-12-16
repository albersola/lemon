import { useEffect, useState } from 'react'
import { formatSize, rawFileUrl, type FileContent } from '../lib/api'
import { highlight } from '../lib/highlight'
import { useTheme } from '../lib/settings'
import { probeFile, type HoverPayload } from '../lib/terminalLinks'

const SNIPPET_BEFORE = 3
const SNIPPET_AFTER = 7
const SNIPPET_DEFAULT = 10
const SNIPPET_MAX_LINES = 20

type Snippet = {
  startLine: number
  lines: string[]
  targetLine?: number
  targetEndLine?: number
  totalLines: number
  htmlLines: string[] | null
}

function buildSnippet(text: string, targetLine?: number, targetEndLine?: number): Snippet {
  const all = text.split('\n')
  const totalLines = all.length
  let start = 1
  let end = Math.min(totalLines, SNIPPET_DEFAULT)
  if (targetLine !== undefined && targetLine >= 1) {
    const clampedStart = Math.min(targetLine, totalLines)
    const clampedEnd = targetEndLine !== undefined ? Math.min(Math.max(targetEndLine, clampedStart), totalLines) : clampedStart
    if (targetEndLine !== undefined && targetEndLine > targetLine) {
      start = Math.max(1, clampedStart - 1)
      end = Math.min(totalLines, clampedEnd + 1, start + SNIPPET_MAX_LINES - 1)
    } else {
      start = Math.max(1, clampedStart - SNIPPET_BEFORE)
      end = Math.min(totalLines, clampedStart + SNIPPET_AFTER)
    }
  }
  return {
    startLine: start,
    lines: all.slice(start - 1, end),
    targetLine,
    targetEndLine: targetLine !== undefined ? Math.max(targetLine, targetEndLine ?? targetLine) : undefined,
    totalLines,
    htmlLines: null,
  }
}

function extractShikiLines(html: string): string[] | null {
  try {
    const doc = new DOMParser().parseFromString(html, 'text/html')
    const nodes = doc.querySelectorAll('.line')
    if (!nodes.length) return null
    return Array.from(nodes, (n) => n.innerHTML)
  } catch {
    return null
  }
}

export function FileHoverCard({ hover }: { hover: HoverPayload | null }) {
  if (!hover) return null
  const key = `${hover.sessionId}:${hover.path}:${hover.line ?? ''}:${hover.endLine ?? ''}`
  return <FileHoverCardInner key={key} hover={hover} />
}

function FileHoverCardInner({ hover }: { hover: HoverPayload }) {
  const theme = useTheme()
  const [file, setFile] = useState<FileContent | null>(null)
  const [snippet, setSnippet] = useState<Snippet | null>(null)

  useEffect(() => {
    let cancelled = false
    void probeFile(hover.sessionId, hover.path).then(async (found) => {
      if (cancelled || !found) return
      setFile(found)
      if (found.kind === 'text' && found.text !== null) {
        const s = buildSnippet(found.text, hover.line, hover.endLine)
        setSnippet(s)
        const h = await highlight(found.path, s.lines.join('\n'), theme)
        if (!cancelled && h) {
          const htmlLines = extractShikiLines(h)
          if (htmlLines) setSnippet((cur) => (cur ? { ...cur, htmlLines } : cur))
        }
      }
    })
    return () => {
      cancelled = true
    }
  }, [hover.sessionId, hover.path, hover.line, hover.endLine, theme])

  if (!file) return null

  const cardWidth = file.kind === 'image' ? 360 : file.kind === 'text' ? 480 : 300
  const estHeight =
    file.kind === 'image'
      ? 290
      : file.kind === 'text'
        ? Math.min(420, 72 + (snippet?.lines.length ?? SNIPPET_DEFAULT) * 17)
        : 88
  const pad = 14
  let left = hover.x + 14
  if (left + cardWidth > window.innerWidth - pad) {
    left = Math.max(pad, window.innerWidth - cardWidth - pad)
  }
  const openAbove = hover.y + 18 + estHeight > window.innerHeight - pad
  const style: React.CSSProperties = openAbove
    ? { left, bottom: Math.max(pad, window.innerHeight - hover.y + 12), maxWidth: cardWidth }
    : { left, top: hover.y + 18, maxWidth: cardWidth }

  const rawUrl = rawFileUrl(hover.sessionId, file.path, false)

  return (
    <div className="file-hover" style={style}>
      <div className="file-hover-head">
        <span className="file-hover-path">
          {file.path}
          {hover.line !== undefined && (
            <span className="muted">
              :{hover.line}
              {hover.endLine !== undefined && hover.endLine > hover.line ? `-${hover.endLine}` : ''}
            </span>
          )}
        </span>
        <span className="muted">{formatSize(file.size)}</span>
      </div>

      {file.kind === 'image' ? (
        <div className="file-hover-img-wrap">
          <img className="file-hover-img" src={rawUrl} alt={file.path} />
        </div>
      ) : file.kind === 'text' && snippet ? (
        <div className="file-hover-code">
          {snippet.lines.map((lineText, idx) => {
            const lineNo = snippet.startLine + idx
            const isTarget =
              snippet.targetLine !== undefined &&
              snippet.targetEndLine !== undefined &&
              lineNo >= snippet.targetLine &&
              lineNo <= snippet.targetEndLine
            const html = snippet.htmlLines?.[idx]
            return (
              <div key={lineNo} className={`file-hover-line${isTarget ? ' target' : ''}`}>
                <span className="file-hover-ln">{lineNo}</span>
                {html !== undefined ? (
                  <span className="file-hover-src" dangerouslySetInnerHTML={{ __html: html || ' ' }} />
                ) : (
                  <span className="file-hover-src">{lineText || ' '}</span>
                )}
              </div>
            )
          })}
          {snippet.startLine + snippet.lines.length - 1 < snippet.totalLines && (
            <div className="file-hover-more">… {snippet.totalLines} lines total</div>
          )}
        </div>
      ) : (
        <div className="file-hover-meta">
          <span className="file-hover-badge">{file.kind.toUpperCase()}</span>
          <span className="muted">{file.mime}</span>
        </div>
      )}

      <div className="file-hover-foot">Click to open in Files</div>
    </div>
  )
}
