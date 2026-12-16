import { useEffect, useMemo, useState } from 'react'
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

export function Changes({ session, base, onBase, changes: loaded, onRefresh }: Props) {
  const [selected, setSelected] = useState<string | null>(null)
  const changes = loaded?.base === base ? loaded : null
  const files = changes && 'files' in changes ? changes.files : null
  const current = files?.find((f) => f.path === selected) ?? null

  const totals = useMemo(
    () =>
      (files ?? []).reduce((t, f) => ({ add: t.add + f.additions, del: t.del + f.deletions }), { add: 0, del: 0 }),
    [files],
  )

  return (
    <div className={`files changes ${current ? 'has-selection' : ''}`}>
      <div className="tree">
        <div className="tree-head">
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
          <button className="icon" title="Refresh" onClick={onRefresh}>
            ↻
          </button>
        </div>
        {!changes ? (
          <div className="tree-msg pad">Loading…</div>
        ) : 'error' in changes ? (
          <div className="tree-msg pad error">{changes.error}</div>
        ) : (
          <>
            <div className="changes-totals">
              {files!.length ? (
                <>
                  {files!.length} file{files!.length === 1 ? '' : 's'} <span className="num-add">+{totals.add}</span>{' '}
                  <span className="num-del">−{totals.del}</span>
                </>
              ) : (
                <span className="muted">No changes{base === 'fork' && session.base_ref ? ` since ${session.base_ref}` : ''}.</span>
              )}
            </div>
            {files!.map((f) => {
              const slash = f.path.lastIndexOf('/')
              return (
                <div
                  key={f.path}
                  className={`tree-row change-row ${selected === f.path ? 'selected' : ''}`}
                  title={f.old_path ? `${f.old_path} → ${f.path}` : f.path}
                  onClick={() => setSelected(f.path)}
                >
                  <span className={`change-status s-${f.status === '?' ? 'u' : f.status}`} title={STATUS_TITLE[f.status]}>
                    {f.status === '?' ? 'U' : f.status}
                  </span>
                  <span className="change-path">
                    {slash >= 0 && <span className="muted">{f.path.slice(0, slash + 1)}</span>}
                    {f.path.slice(slash + 1)}
                  </span>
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
                </div>
              )
            })}
          </>
        )}
      </div>
      <div className="viewer">
        {current && changes && 'files' in changes ? (
          <DiffView
            key={`${current.path}:${base}:${changes.at}`}
            sessionId={session.id}
            change={current}
            base={base}
            onBack={() => setSelected(null)}
          />
        ) : (
          <p className="empty">{files?.length ? 'Select a file.' : ''}</p>
        )}
      </div>
    </div>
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

function DiffView({
  sessionId,
  change,
  base,
  onBack,
}: {
  sessionId: string
  change: Change
  base: DiffBase
  onBack?: () => void
}) {
  const theme = useTheme()
  const [diff, setDiff] = useState<FileDiff | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [tokens, setTokens] = useState<Token[][] | null>(null)
  const parsed = useMemo(() => (diff?.diff ? parseDiff(diff.diff) : null), [diff])

  useEffect(() => {
    let cancelled = false
    api
      .diff(sessionId, change, base)
      .then((d) => !cancelled && setDiff(d))
      .catch((e) => !cancelled && setError((e as Error).message))
    return () => {
      cancelled = true
    }
  }, [sessionId, change, base])

  useEffect(() => {
    if (!parsed) return
    let cancelled = false
    tokenize(change.path, parsed.contents, theme).then((t) => !cancelled && setTokens(t))
    return () => {
      cancelled = true
    }
  }, [parsed, change.path, theme])

  return (
    <>
      <div className="viewer-head">
        {onBack && (
          <button type="button" className="viewer-back-btn" onClick={onBack} title="Back to changes">
            ← Changes
          </button>
        )}
        <span className="viewer-path" title={change.path}>
          {change.old_path && <span className="muted">{change.old_path} → </span>}
          {change.path}
        </span>
        <span className="viewer-tools">
          {!change.binary && (
            <span className="muted">
              <span className="num-add">+{change.additions}</span> <span className="num-del">−{change.deletions}</span>
            </span>
          )}
        </span>
      </div>
      <div className="viewer-body">
        {error ? (
          <p className="empty">{error}</p>
        ) : !diff ? (
          <p className="empty">Loading…</p>
        ) : diff.binary ? (
          <p className="empty">Binary file, no text diff.</p>
        ) : diff.too_large ? (
          <p className="empty">The diff is too large to show.</p>
        ) : !parsed || !parsed.rows.length ? (
          <p className="empty">No textual changes (mode or rename only).</p>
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
    </>
  )
}
