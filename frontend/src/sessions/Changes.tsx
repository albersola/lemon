import { useEffect, useMemo, useRef, useState } from 'react'
import { api, type Change, type DiffBase, type FileDiff, type SessionInfo } from '../lib/api'
import { tokenize, type Token } from '../lib/highlight'
import { useTheme } from '../lib/settings'

export type ChangesState = { base: DiffBase } & ({ files: Change[]; at: number } | { error: string })

type Props = {
  session: SessionInfo
  base: DiffBase
  onBase: (b: DiffBase) => void
  changes: ChangesState | null
  onRefresh: () => void
}

const STATUS_TITLE: Record<Change['status'], string> = {
  A: 'Added',
  M: 'Modified',
  D: 'Deleted',
  R: 'Renamed',
  '?': 'Untracked',
}

function fileMatches(f: Change, q: string) {
  if (!q) return true
  const hay = `${f.old_path ?? ''} ${f.path}`.toLowerCase()
  return q
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((t) => hay.includes(t))
}

export function Changes({ session, base, onBase, changes: loaded, onRefresh }: Props) {
  const [query, setQuery] = useState('')
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({})
  const scrollRef = useRef<HTMLDivElement>(null)

  const changes = loaded?.base === base ? loaded : null
  const files = changes && 'files' in changes ? changes.files : null
  const visible = useMemo(() => (files ?? []).filter((f) => fileMatches(f, query.trim())), [files, query])

  const totals = useMemo(
    () =>
      (files ?? []).reduce((t, f) => ({ add: t.add + f.additions, del: t.del + f.deletions }), { add: 0, del: 0 }),
    [files],
  )

  const isCollapsed = (f: Change) => collapsed[f.path] ?? true
  const toggle = (f: Change) => setCollapsed((c) => ({ ...c, [f.path]: !isCollapsed(f) }))
  const setAll = (value: boolean) =>
    setCollapsed((c) => ({ ...c, ...Object.fromEntries(visible.map((f) => [f.path, value])) }))

  return (
    <div className="changes-v">
      <div className="changes-bar">
        <span className="base-picker">
          <button
            className={`toggle ${base === 'head' ? 'on' : ''}`}
            title="HEAD vs the working tree, staged and untracked files included"
            onClick={() => onBase('head')}
          >
            Uncommitted
          </button>
          <button
            className={`toggle ${base === 'fork' ? 'on' : ''}`}
            disabled={!session.base_ref}
            title={
              session.base_ref
                ? `Everything since the branch left ${session.base_ref} (merge-base vs the working tree)`
                : 'Only for sessions in a worktree created by Lemon'
            }
            onClick={() => onBase('fork')}
          >
            Branch
          </button>
        </span>
        <input
          className="changes-filter"
          type="search"
          placeholder="Filter files…"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') setQuery('')
          }}
        />
        {files && files.length > 0 && (
          <span className="changes-totals">
            {query.trim() ? `${visible.length}/` : ''}
            {files.length} file{files.length === 1 ? '' : 's'} <span className="num-add">+{totals.add}</span>{' '}
            <span className="num-del">−{totals.del}</span>
          </span>
        )}
        <span className="changes-bar-tools">
          <button className="icon" title="Expand all" onClick={() => setAll(false)}>
            ⊞
          </button>
          <button className="icon" title="Collapse all" onClick={() => setAll(true)}>
            ⊟
          </button>
          <button className="icon" title="Refresh" onClick={onRefresh}>
            ↻
          </button>
        </span>
      </div>

      {!changes ? (
        <div className="tree-msg pad">Loading…</div>
      ) : 'error' in changes ? (
        <div className="tree-msg pad error">{changes.error}</div>
      ) : !files!.length ? (
        <p className="empty">No changes{base === 'fork' && session.base_ref ? ` since ${session.base_ref}` : ''}.</p>
      ) : (
        <div className="changes-stream" ref={scrollRef}>
          {!visible.length && <p className="file-diff-msg">No files match.</p>}
          {visible.map((f) => (
            <FileSection
              key={`${f.path}:${base}:${changes.at}`}
              sessionId={session.id}
              change={f}
              base={base}
              root={scrollRef}
              collapsed={isCollapsed(f)}
              onToggle={() => toggle(f)}
            />
          ))}
        </div>
      )}
    </div>
  )
}

function StatusBadge({ status }: { status: Change['status'] }) {
  return (
    <span className={`change-status s-${status === '?' ? 'u' : status}`} title={STATUS_TITLE[status]}>
      {status === '?' ? 'U' : status}
    </span>
  )
}

function ChangeCount({ f }: { f: Change }) {
  return (
    <span className="change-count">
      {f.binary ? (
        <span className="muted">bin</span>
      ) : (
        <>
          {f.additions > 0 && <span className="num-add">+{f.additions}</span>}
          {f.deletions > 0 && <span className="num-del"> −{f.deletions}</span>}
        </>
      )}
    </span>
  )
}

type CodeRow = { kind: 'add' | 'del' | 'ctx'; text: string; old?: number; new?: number; idx: number }
type Row = { kind: 'hunk' | 'meta'; text: string } | CodeRow

function parseDiff(diff: string): { rows: Row[]; contents: string[] } {
  const rows: Row[] = []
  const contents: string[] = []
  let oldNo = 0
  let newNo = 0
  let inHunk = false
  const lines = diff.split('\n')
  if (lines[lines.length - 1] === '') lines.pop()
  for (const l of lines) {
    const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@(.*)$/.exec(l)
    if (m) {
      oldNo = Number(m[1])
      newNo = Number(m[2])
      inHunk = true
      rows.push({ kind: 'hunk', text: l })
      continue
    }
    if (!inHunk || l.startsWith('diff --git ')) {
      inHunk = false
      if (/^(diff --git |index |--- |\+\+\+ )/.test(l)) continue
      rows.push({ kind: 'meta', text: l })
      continue
    }
    const c = l[0]
    const text = l.slice(1)
    if (c === '+') {
      rows.push({ kind: 'add', text, new: newNo++, idx: contents.push(text) - 1 })
    } else if (c === '-') {
      rows.push({ kind: 'del', text, old: oldNo++, idx: contents.push(text) - 1 })
    } else if (c === ' ' || l === '') {
      rows.push({ kind: 'ctx', text, old: oldNo++, new: newNo++, idx: contents.push(text) - 1 })
    } else {
      rows.push({ kind: 'meta', text: l })
    }
  }
  return { rows, contents }
}

function TokenLine({ tokens, text }: { tokens?: Token[]; text: string }) {
  if (!tokens) return <>{text}</>
  return (
    <>
      {tokens.map((t, i) => (
        <span
          key={i}
          style={{
            color: t.color,
            fontStyle: t.fontStyle && t.fontStyle & 1 ? 'italic' : undefined,
            fontWeight: t.fontStyle && t.fontStyle & 2 ? 'bold' : undefined,
          }}
        >
          {t.content}
        </span>
      ))}
    </>
  )
}

/** True once the element has come near the viewport, so big change sets only fetch the diffs you scroll to. */
function useNearViewport(ref: React.RefObject<HTMLElement | null>, root: React.RefObject<HTMLElement | null>) {
  const [near, setNear] = useState(false)
  useEffect(() => {
    const el = ref.current
    if (!el || near) return
    const io = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setNear(true), {
      root: root.current,
      rootMargin: '600px 0px',
    })
    io.observe(el)
    return () => io.disconnect()
  }, [ref, root, near])
  return near
}

function FileSection({
  sessionId,
  change,
  base,
  root,
  collapsed,
  onToggle,
}: {
  sessionId: string
  change: Change
  base: DiffBase
  root: React.RefObject<HTMLElement | null>
  collapsed: boolean
  onToggle: () => void
}) {
  const theme = useTheme()
  const elRef = useRef<HTMLElement>(null)
  const near = useNearViewport(elRef, root)
  const [diff, setDiff] = useState<FileDiff | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [tokens, setTokens] = useState<Token[][] | null>(null)
  const parsed = useMemo(() => (diff?.diff ? parseDiff(diff.diff) : null), [diff])
  const wanted = near && !collapsed

  useEffect(() => {
    if (!wanted || diff) return
    let cancelled = false
    api
      .diff(sessionId, change, base)
      .then((d) => !cancelled && setDiff(d))
      .catch((e) => !cancelled && setError((e as Error).message))
    return () => {
      cancelled = true
    }
  }, [wanted, diff, sessionId, change, base])

  useEffect(() => {
    if (!parsed) return
    let cancelled = false
    tokenize(change.path, parsed.contents, theme).then((t) => !cancelled && setTokens(t))
    return () => {
      cancelled = true
    }
  }, [parsed, change.path, theme])

  // Rough placeholder height so the scrollbar doesn't jump around while diffs stream in.
  const estimate = Math.min(change.additions + change.deletions + 8, 2000) * 18.75

  return (
    <section
      className={`file-diff ${collapsed ? 'collapsed' : ''}`}
      ref={elRef}
    >
      <header className="file-diff-head" onClick={onToggle} title={collapsed ? 'Expand' : 'Collapse'}>
        <span className="twisty">{collapsed ? '▸' : '▾'}</span>
        <StatusBadge status={change.status} />
        <span className="viewer-path" title={change.path}>
          {change.old_path && <span className="muted">{change.old_path} → </span>}
          {change.path}
        </span>
        <ChangeCount f={change} />
      </header>
      {!collapsed && (
        <div className="file-diff-body" style={!diff && !error ? { minHeight: estimate } : undefined}>
          {error ? (
            <p className="file-diff-msg">{error}</p>
          ) : !diff ? (
            <p className="file-diff-msg">Loading…</p>
          ) : diff.binary ? (
            <p className="file-diff-msg">Binary file, no text diff.</p>
          ) : diff.too_large ? (
            <p className="file-diff-msg">The diff is too large to show.</p>
          ) : !parsed || !parsed.rows.length ? (
            <p className="file-diff-msg">No textual changes (mode or rename only).</p>
          ) : (
            <div className="diff">
              {parsed.rows.map((r, i) =>
                !('idx' in r) ? (
                  <div key={i} className={`diff-row d-${r.kind}`}>
                    <span className="ln" />
                    <span className="ln" />
                    <span className="diff-text">{r.text}</span>
                  </div>
                ) : (
                  <div key={i} className={`diff-row d-${r.kind}`}>
                    <span className="ln">{r.old ?? ''}</span>
                    <span className="ln">{r.new ?? ''}</span>
                    <span className="diff-text">
                      <span className="sign">{r.kind === 'add' ? '+' : r.kind === 'del' ? '−' : ' '}</span>
                      <TokenLine tokens={tokens?.[r.idx]} text={r.text} />
                    </span>
                  </div>
                ),
              )}
            </div>
          )}
        </div>
      )}
    </section>
  )
}
