import { Fragment, memo, useEffect, useMemo, useState, type ReactNode } from 'react'
import { highlightLang } from '../lib/highlight'
import { useTheme } from '../lib/settings'

type Props = {
  text: string
  cwd?: string
  onOpenFile?: (path: string, line?: number, endLine?: number) => void
}

type Block =
  | { type: 'code'; lang: string; code: string }
  | { type: 'heading'; level: number; text: string }
  | { type: 'hr' }
  | { type: 'quote'; lines: string[] }
  | { type: 'list'; ordered: boolean; items: string[] }
  | { type: 'table'; headers: string[]; rows: string[][] }
  | { type: 'paragraph'; text: string }

function parseBlocks(src: string): Block[] {
  const lines = src.replace(/\r\n/g, '\n').split('\n')
  const out: Block[] = []
  let i = 0

  while (i < lines.length) {
    const line = lines[i]

    const fence = /^```([^\s`]*)\s*$/.exec(line)
    if (fence) {
      const lang = fence[1] || ''
      const codeLines: string[] = []
      i++
      while (i < lines.length && !/^```\s*$/.test(lines[i])) {
        codeLines.push(lines[i])
        i++
      }
      if (i < lines.length) i++
      out.push({ type: 'code', lang, code: codeLines.join('\n') })
      continue
    }

    if (!line.trim()) {
      i++
      continue
    }

    if (/^\s*(?:---+|\*\*\*+|___+)\s*$/.test(line)) {
      out.push({ type: 'hr' })
      i++
      continue
    }

    const heading = /^(#{1,4})\s+(.+?)\s*#*\s*$/.exec(line)
    if (heading) {
      out.push({ type: 'heading', level: heading[1].length, text: heading[2] })
      i++
      continue
    }

    if (/^\s*>\s?/.test(line)) {
      const qLines: string[] = []
      while (i < lines.length && /^\s*>\s?/.test(lines[i])) {
        qLines.push(lines[i].replace(/^\s*>\s?/, ''))
        i++
      }
      out.push({ type: 'quote', lines: qLines })
      continue
    }

    if (
      line.includes('|') &&
      i + 1 < lines.length &&
      /^\s*\|?\s*:?-{2,}:?\s*(?:\|\s*:?-{2,}:?\s*)+\|?\s*$/.test(lines[i + 1])
    ) {
      const splitRow = (r: string) =>
        r
          .trim()
          .replace(/^\|/, '')
          .replace(/\|$/, '')
          .split('|')
          .map((c) => c.trim())
      const headers = splitRow(line)
      i += 2
      const rows: string[][] = []
      while (i < lines.length && lines[i].trim() && lines[i].includes('|')) {
        rows.push(splitRow(lines[i]))
        i++
      }
      out.push({ type: 'table', headers, rows })
      continue
    }

    const ulMatch = /^\s*[-*+]\s+(.*)$/.exec(line)
    const olMatch = /^\s*\d+[.)]\s+(.*)$/.exec(line)
    if (ulMatch || olMatch) {
      const ordered = Boolean(olMatch)
      const items: string[] = []
      const itemRe = ordered ? /^\s*\d+[.)]\s+(.*)$/ : /^\s*[-*+]\s+(.*)$/
      while (i < lines.length) {
        const m = itemRe.exec(lines[i])
        if (m) {
          items.push(m[1])
          i++
        } else if (lines[i].startsWith('  ') && items.length > 0 && lines[i].trim()) {
          items[items.length - 1] += '\n' + lines[i].trim()
          i++
        } else {
          break
        }
      }
      out.push({ type: 'list', ordered, items })
      continue
    }

    const pLines: string[] = [line]
    i++
    while (
      i < lines.length &&
      lines[i].trim() &&
      !/^```/.test(lines[i]) &&
      !/^#{1,4}\s+/.test(lines[i]) &&
      !/^\s*>\s?/.test(lines[i]) &&
      !/^\s*[-*+]\s+/.test(lines[i]) &&
      !/^\s*\d+[.)]\s+/.test(lines[i]) &&
      !/^\s*(?:---+|\*\*\*+|___+)\s*$/.test(lines[i])
    ) {
      pLines.push(lines[i])
      i++
    }
    out.push({ type: 'paragraph', text: pLines.join('\n') })
  }

  return out
}

function parseFileLink(href: string, cwd?: string): { path: string; line?: number; endLine?: number } | null {
  if (!href.startsWith('file://')) return null
  const raw = decodeURIComponent(href.slice('file://'.length))
  const [pathPart, hash] = raw.split('#')
  let path = pathPart
  if (cwd && path.startsWith(cwd + '/')) {
    path = path.slice(cwd.length + 1)
  }
  let line: number | undefined
  let endLine: number | undefined
  if (hash) {
    const m = /^L(\d+)(?:-L?(\d+))?$/i.exec(hash)
    if (m) {
      line = Number(m[1])
      if (m[2]) endLine = Number(m[2])
    }
  }
  return { path, line, endLine }
}

function renderInline(
  text: string,
  cwd: string | undefined,
  onOpenFile: Props['onOpenFile'],
  keyPrefix: string,
): ReactNode[] {
  const tokenRe =
    /(`[^`\n]+`|\[([^\]]+)\]\(([^)\s]+)\)|\*\*([^*]+)\*\*|__([^_]+)__|\*([^*\n]+)\*|(https?:\/\/[^\s<>)]+))/g
  const nodes: ReactNode[] = []
  let last = 0
  let match: RegExpExecArray | null
  let idx = 0

  while ((match = tokenRe.exec(text)) !== null) {
    if (match.index > last) {
      nodes.push(text.slice(last, match.index))
    }
    const full = match[0]
    const k = `${keyPrefix}-${idx++}`

    if (full.startsWith('`')) {
      nodes.push(
        <code key={k} className="md-inline-code">
          {full.slice(1, -1)}
        </code>,
      )
    } else if (match[2] !== undefined && match[3] !== undefined) {
      const label = match[2]
      const href = match[3]
      const fileRef = parseFileLink(href, cwd)
      if (fileRef && onOpenFile) {
        nodes.push(
          <button
            key={k}
            type="button"
            className="md-file-link"
            title={`${fileRef.path}${fileRef.line ? `:${fileRef.line}` : ''}`}
            onClick={() => onOpenFile(fileRef.path, fileRef.line, fileRef.endLine)}
          >
            {label}
          </button>,
        )
      } else {
        nodes.push(
          <a key={k} className="md-link" href={href} target="_blank" rel="noopener noreferrer">
            {label}
          </a>,
        )
      }
    } else if (match[4] !== undefined || match[5] !== undefined) {
      nodes.push(<strong key={k}>{renderInline(match[4] ?? match[5], cwd, onOpenFile, k)}</strong>)
    } else if (match[6] !== undefined) {
      nodes.push(<em key={k}>{renderInline(match[6], cwd, onOpenFile, k)}</em>)
    } else if (match[7] !== undefined) {
      nodes.push(
        <a key={k} className="md-link" href={match[7]} target="_blank" rel="noopener noreferrer">
          {match[7]}
        </a>,
      )
    }
    last = match.index + full.length
  }

  if (last < text.length) {
    nodes.push(text.slice(last))
  }
  return nodes
}

function renderLines(text: string, cwd: string | undefined, onOpenFile: Props['onOpenFile'], keyPrefix: string) {
  const parts = text.split('\n')
  return parts.map((line, i) => (
    <Fragment key={`${keyPrefix}-l${i}`}>
      {renderInline(line, cwd, onOpenFile, `${keyPrefix}-l${i}`)}
      {i < parts.length - 1 && <br />}
    </Fragment>
  ))
}

function CodeBlock({ lang, code }: { lang: string; code: string }) {
  const theme = useTheme()
  const [highlighted, setHighlighted] = useState<{ key: string; html: string } | null>(null)
  const [copied, setCopied] = useState(false)
  const key = `${theme}\0${lang}\0${code}`

  useEffect(() => {
    let cancelled = false
    if (!lang) return
    highlightLang(lang, code, theme).then((res) => {
      if (!cancelled && res) setHighlighted({ key, html: res })
    })
    return () => {
      cancelled = true
    }
  }, [lang, code, theme, key])

  const html = lang && highlighted?.key === key ? highlighted.html : null

  function copy() {
    navigator.clipboard?.writeText(code).then(() => {
      setCopied(true)
      window.setTimeout(() => setCopied(false), 1400)
    })
  }

  return (
    <div className="md-code-block">
      <div className="md-code-head">
        <span className="md-code-lang">{lang || 'text'}</span>
        <button type="button" className="md-code-copy" onClick={copy}>
          {copied ? 'Copied' : 'Copy'}
        </button>
      </div>
      {html ? (
        <div className="md-code-body" dangerouslySetInnerHTML={{ __html: html }} />
      ) : (
        <pre className="md-code-body">
          <code>{code}</code>
        </pre>
      )}
    </div>
  )
}

export const Markdown = memo(function Markdown({ text, cwd, onOpenFile }: Props) {
  const blocks = useMemo(() => parseBlocks(text), [text])

  return (
    <div className="md">
      {blocks.map((b, i) => {
        switch (b.type) {
          case 'code':
            return <CodeBlock key={i} lang={b.lang} code={b.code} />
          case 'hr':
            return <hr key={i} />
          case 'heading': {
            const content = renderInline(b.text, cwd, onOpenFile, `h${i}`)
            if (b.level === 1) return <h1 key={i}>{content}</h1>
            if (b.level === 2) return <h2 key={i}>{content}</h2>
            if (b.level === 3) return <h3 key={i}>{content}</h3>
            return <h4 key={i}>{content}</h4>
          }
          case 'quote':
            return (
              <blockquote key={i}>
                {renderLines(b.lines.join('\n'), cwd, onOpenFile, `q${i}`)}
              </blockquote>
            )
          case 'list': {
            const ListTag = b.ordered ? 'ol' : 'ul'
            return (
              <ListTag key={i}>
                {b.items.map((item, idx) => (
                  <li key={idx}>{renderLines(item, cwd, onOpenFile, `li${i}-${idx}`)}</li>
                ))}
              </ListTag>
            )
          }
          case 'table':
            return (
              <div key={i} className="md-table-wrap">
                <table>
                  <thead>
                    <tr>
                      {b.headers.map((h, idx) => (
                        <th key={idx}>{renderInline(h, cwd, onOpenFile, `th${i}-${idx}`)}</th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {b.rows.map((row, rIdx) => (
                      <tr key={rIdx}>
                        {row.map((cell, cIdx) => (
                          <td key={cIdx}>{renderInline(cell, cwd, onOpenFile, `td${i}-${rIdx}-${cIdx}`)}</td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )
          case 'paragraph':
            return <p key={i}>{renderLines(b.text, cwd, onOpenFile, `p${i}`)}</p>
        }
      })}
    </div>
  )
})
