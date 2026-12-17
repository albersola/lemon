import { Fragment, useCallback, useEffect, useRef, useState } from 'react'
import { api, formatSize, rawFileUrl, type FileContent, type Tree, type TreeEntry } from '../lib/api'
import { highlight } from '../lib/highlight'
import { useTheme } from '../lib/settings'

export type OpenFileTarget = {
  path: string
  line?: number
  endLine?: number
  seq: number
}

type Dirs = Record<string, Tree | 'loading' | { error: string }>

const TREE_HIDDEN_KEY = 'lemon.files.treeHidden'

function loadTreeHidden() {
  try {
    return localStorage.getItem(TREE_HIDDEN_KEY) === '1'
  } catch {
    return false
  }
}

export function Files({ sessionId, openTarget }: { sessionId: string; openTarget?: OpenFileTarget | null }) {
  const [dirs, setDirs] = useState<Dirs>({})
  const [open, setOpen] = useState<Set<string>>(new Set(['']))
  const [selected, setSelected] = useState<OpenFileTarget | null>(openTarget ?? null)
  const [selectedTreePath, setSelectedTreePath] = useState<string | null>(null)
  const [treeHidden, setTreeHidden] = useState(loadTreeHidden)
  const dirsRef = useRef(dirs)
  useEffect(() => {
    dirsRef.current = dirs
  })

  function toggleTree() {
    const next = !treeHidden
    setTreeHidden(next)
    try {
      localStorage.setItem(TREE_HIDDEN_KEY, next ? '1' : '0')
    } catch {
    }
  }

  const load = useCallback(
    async (path: string) => {
      setDirs((d) => ({ ...d, [path]: 'loading' }))
      try {
        const tree = await api.tree(sessionId, path)
        setDirs((d) => ({ ...d, [path]: tree }))
      } catch (e) {
        setDirs((d) => ({ ...d, [path]: { error: (e as Error).message } }))
      }
    },
    [sessionId],
  )

  useEffect(() => {
    load('')
  }, [load])

  useEffect(() => {
    if (!openTarget) return
    setSelected(openTarget)
  }, [openTarget])

  const handleResolved = useCallback(
    (resolvedPath: string, inCwd: boolean) => {
      if (!inCwd) {
        setSelectedTreePath(null)
        return
      }
      setSelectedTreePath(resolvedPath)
      const parts = resolvedPath.split('/')
      if (parts.length <= 1) return
      const ancestors: string[] = []
      for (let i = 0; i < parts.length - 1; i++) {
        ancestors.push(parts.slice(0, i + 1).join('/'))
      }
      setOpen((prev) => {
        if (ancestors.every((a) => prev.has(a))) return prev
        const next = new Set(prev)
        for (const a of ancestors) next.add(a)
        return next
      })
      for (const a of ancestors) {
        if (!dirsRef.current[a]) load(a)
      }
    },
    [load],
  )

  function toggle(entry: TreeEntry) {
    if (!entry.dir) {
      setSelected({ path: entry.path, seq: Date.now() })
      setSelectedTreePath(entry.path)
      return
    }
    const next = new Set(open)
    if (next.has(entry.path)) {
      next.delete(entry.path)
    } else {
      next.add(entry.path)
      if (!dirs[entry.path]) load(entry.path)
    }
    setOpen(next)
  }

  function refresh() {
    setDirs({})
    for (const p of open) load(p)
  }

  function renderDir(path: string, depth: number): React.ReactNode {
    const d = dirs[path]
    const pad = { paddingLeft: 8 + depth * 14 }
    if (!d || d === 'loading') return <div className="tree-msg" style={pad}>Loading…</div>
    if ('error' in d) return <div className="tree-msg error" style={pad}>{d.error}</div>
    if (!d.entries.length) return <div className="tree-msg" style={pad}>Empty</div>
    return (
      <>
        {d.entries.map((e) => (
          <div key={e.path}>
            <div
              className={`tree-row ${e.ignored ? 'ignored' : ''} ${selectedTreePath === e.path ? 'selected' : ''}`}
              style={pad}
              title={e.ignored ? `${e.path} (git-ignored)` : e.path}
              onClick={() => toggle(e)}
            >
              <span className="twisty">{e.dir ? (open.has(e.path) ? '▾' : '▸') : ''}</span>
              <span className={e.dir ? 'dir-name' : ''}>{e.name}</span>
              {e.symlink && <span className="muted"> ↗</span>}
            </div>
            {e.dir && open.has(e.path) && renderDir(e.path, depth + 1)}
          </div>
        ))}
        {d.truncated && <div className="tree-msg" style={pad}>… listing truncated</div>}
      </>
    )
  }

  return (
    <div className={`files ${selected ? 'has-selection' : ''} ${treeHidden ? 'tree-hidden' : ''}`}>
      <div className="tree">
        <div className="tree-head">
          <span className="muted">Files</span>
          <span className="tree-head-actions">
            <button type="button" className="icon" title="Refresh" onClick={refresh}>
              ↻
            </button>
            <button
              type="button"
              className="icon tree-toggle-btn"
              title="Hide file tree"
              aria-label="Hide file tree"
              onClick={toggleTree}
            >
              <TreeToggleIcon collapsed={false} />
            </button>
          </span>
        </div>
        {renderDir('', 0)}
      </div>
      <div className="viewer">
        {selected ? (
          <Viewer
            key={selected.path}
            sessionId={sessionId}
            path={selected.path}
            line={selected.line}
            endLine={selected.endLine}
            seq={selected.seq}
            onResolved={handleResolved}
            onBack={() => setSelected(null)}
            treeHidden={treeHidden}
            onShowTree={toggleTree}
          />
        ) : (
          <>
            {treeHidden && (
              <div className="viewer-head viewer-head-empty">
                <button
                  type="button"
                  className="icon tree-toggle-btn"
                  title="Show file tree"
                  aria-label="Show file tree"
                  onClick={toggleTree}
                >
                  <TreeToggleIcon collapsed />
                </button>
              </div>
            )}
            <p className="empty">Select a file.</p>
          </>
        )}
      </div>
    </div>
  )
}

const WRAP_KEY = 'lemon.files.wrap'

function loadWrap() {
  try {
    return localStorage.getItem(WRAP_KEY) !== '0'
  } catch {
    return true
  }
}

type ViewerProps = {
  sessionId: string
  path: string
  line?: number
  endLine?: number
  seq: number
  onResolved: (path: string, inCwd: boolean) => void
  onBack?: () => void
  treeHidden?: boolean
  onShowTree?: () => void
}

function Viewer({ sessionId, path, line, endLine, seq, onResolved, onBack, treeHidden, onShowTree }: ViewerProps) {
  const theme = useTheme()
  const [file, setFile] = useState<FileContent | null>(null)
  const [wrap, setWrap] = useState(loadWrap)
  const [html, setHtml] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [svgSource, setSvgSource] = useState(false)
  const [actualSize, setActualSize] = useState(false)
  const [imgDims, setImgDims] = useState<{ w: number; h: number } | null>(null)
  const codeRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    let cancelled = false
    api
      .file(sessionId, path)
      .then((f) => {
        if (cancelled) return
        setFile(f)
        onResolved(f.path, f.in_cwd)
      })
      .catch((e) => !cancelled && setError(e.message))
    return () => {
      cancelled = true
    }
  }, [sessionId, path, onResolved])

  useEffect(() => {
    if (!file || file.text === null) return
    let cancelled = false
    highlight(file.path, file.text, theme).then((h) => {
      if (!cancelled) setHtml(h)
    })
    return () => {
      cancelled = true
    }
  }, [file, theme])

  const showingCode = file && (file.kind === 'text' || (file.kind === 'image' && file.mime === 'image/svg+xml' && svgSource))

  useEffect(() => {
    if (!showingCode || !codeRef.current) return
    const lines = codeRef.current.querySelectorAll('.line')
    const rangeEnd = line !== undefined ? Math.max(line, endLine ?? line) : undefined
    lines.forEach((el, idx) => {
      const ln = idx + 1
      el.classList.toggle('target-line', line !== undefined && rangeEnd !== undefined && ln >= line && ln <= rangeEnd)
    })
    if (line !== undefined && line >= 1 && line <= lines.length) {
      lines[line - 1].scrollIntoView({ block: 'center' })
    }
  }, [showingCode, html, file, line, endLine, seq])

  function toggleWrap() {
    const next = !wrap
    setWrap(next)
    try {
      localStorage.setItem(WRAP_KEY, next ? '1' : '0')
    } catch {
    }
  }

  const displayPath = file?.path ?? path
  const rawUrl = rawFileUrl(sessionId, displayPath, false)
  const downloadUrl = rawFileUrl(sessionId, displayPath, true)
  const isSvg = file?.kind === 'image' && file.mime === 'image/svg+xml'

  return (
    <>
      <div className="viewer-head">
        {onBack && (
          <button type="button" className="viewer-back-btn" onClick={onBack} title="Back to file list">
            ← Files
          </button>
        )}
        {treeHidden && onShowTree && (
          <button
            type="button"
            className="icon tree-toggle-btn"
            title="Show file tree"
            aria-label="Show file tree"
            onClick={onShowTree}
          >
            <TreeToggleIcon collapsed />
          </button>
        )}
        <span className="viewer-path" title={displayPath}>
          {displayPath}
          {line !== undefined && (
            <span className="muted">
              :{line}
              {endLine !== undefined && endLine > line ? `-${endLine}` : ''}
            </span>
          )}
          {file && !file.in_cwd && <span className="tag">$HOME</span>}
        </span>
        <span className="viewer-tools">
          {imgDims && file?.kind === 'image' && !svgSource && (
            <span className="muted">
              {imgDims.w}×{imgDims.h}
            </span>
          )}
          {file && <span className="muted">{formatSize(file.size)}</span>}
          {isSvg && file.text !== null && (
            <button
              className={`toggle ${svgSource ? 'on' : ''}`}
              title="Toggle rendered SVG preview vs XML source"
              aria-pressed={svgSource}
              onClick={() => setSvgSource((s) => !s)}
            >
              {svgSource ? 'Preview' : 'Source'}
            </button>
          )}
          {file?.kind === 'image' && !svgSource && (
            <button
              className={`toggle ${actualSize ? 'on' : ''}`}
              title={actualSize ? 'Fit image to viewport' : 'Show actual pixel size (1:1)'}
              aria-pressed={actualSize}
              onClick={() => setActualSize((z) => !z)}
            >
              {actualSize ? '1:1' : 'Fit'}
            </button>
          )}
          {showingCode && (
            <button
              className={`toggle ${wrap ? 'on' : ''}`}
              title={wrap ? 'Word wrap on (click to scroll long lines)' : 'Word wrap off (click to wrap long lines)'}
              aria-pressed={wrap}
              onClick={toggleWrap}
            >
              Wrap
            </button>
          )}
          {file && (
            <>
              <a className="tool-link" href={rawUrl} target="_blank" rel="noopener noreferrer" title="Open raw file in new tab">
                Open ↗
              </a>
              <a className="tool-link" href={downloadUrl} download title="Download file">
                Download
              </a>
            </>
          )}
        </span>
      </div>
      <div className="viewer-body">
        {error ? (
          <p className="empty">{error}</p>
        ) : !file ? (
          <p className="empty">Loading…</p>
        ) : showingCode ? (
          file.text === null ? (
            <div className="binary-card">
              <p className="binary-name">{displayPath.split('/').pop()}</p>
              <p className="muted">
                {file.too_large ? 'File is too large to render inline.' : 'Cannot display text content.'} ({formatSize(file.size)})
              </p>
              <div className="binary-actions">
                <a className="btn-link primary" href={downloadUrl} download>
                  Download
                </a>
                <a className="btn-link" href={rawUrl} target="_blank" rel="noopener noreferrer">
                  Open raw ↗
                </a>
              </div>
            </div>
          ) : html ? (
            <div ref={codeRef} className={`code ${wrap ? 'wrap' : ''}`} dangerouslySetInnerHTML={{ __html: html }} />
          ) : (
            <div ref={codeRef} className={`code ${wrap ? 'wrap' : ''}`}>
              <pre>
                <code>
                  {file.text.split('\n').map((l, i, arr) => (
                    <Fragment key={i}>
                      <span className="line">{l}</span>
                      {i < arr.length - 1 ? '\n' : ''}
                    </Fragment>
                  ))}
                </code>
              </pre>
            </div>
          )
        ) : file.kind === 'image' ? (
          <div className={`media-stage ${actualSize ? 'actual' : ''}`}>
            <img
              className="media-img"
              src={rawUrl}
              alt={displayPath}
              onClick={() => setActualSize((z) => !z)}
              title={actualSize ? 'Click to fit' : 'Click for 1:1 size'}
              onLoad={(e) => {
                const img = e.currentTarget
                if (img.naturalWidth && img.naturalHeight) {
                  setImgDims({ w: img.naturalWidth, h: img.naturalHeight })
                }
              }}
            />
          </div>
        ) : file.kind === 'pdf' ? (
          <iframe className="pdf-frame" src={rawUrl} title={displayPath} />
        ) : file.kind === 'video' ? (
          <div className="media-stage">
            <video className="media-video" controls src={rawUrl} />
          </div>
        ) : file.kind === 'audio' ? (
          <div className="media-stage">
            <audio className="media-audio" controls src={rawUrl} />
          </div>
        ) : (
          <div className="binary-card">
            <p className="binary-name">{displayPath.split('/').pop()}</p>
            <p className="muted">
              {file.mime} · {formatSize(file.size)}
            </p>
            <div className="binary-actions">
              <a className="btn-link primary" href={downloadUrl} download>
                Download
              </a>
              <a className="btn-link" href={rawUrl} target="_blank" rel="noopener noreferrer">
                Open raw ↗
              </a>
            </div>
          </div>
        )}
      </div>
    </>
  )
}

function TreeToggleIcon({ collapsed }: { collapsed: boolean }) {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <rect x="3" y="4" width="18" height="16" rx="2" stroke="currentColor" strokeWidth="1.8" />
      <path d="M9 4v16" stroke="currentColor" strokeWidth="1.8" />
      <path
        d={collapsed ? 'M13 10l2 2-2 2' : 'M15 10l-2 2 2 2'}
        stroke="currentColor"
        strokeWidth="1.8"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  )
}
