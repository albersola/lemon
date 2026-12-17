import { useCallback, useRef, useState } from 'react'

/** Pasted image waiting to be sent with the next prompt. */
export type PendingImage = {
  key: string
  mediaType: string
  /** Base64 payload (no `data:` prefix). */
  data: string
  previewUrl: string
  name: string
}

export type ImagePayload = { media_type: string; data: string }

const SUPPORTED_TYPES = new Set(['image/png', 'image/jpeg', 'image/gif', 'image/webp'])
export const MAX_IMAGES = 10
/** Keep base64 under Claude's 5 MB per-image limit. */
const MAX_IMAGE_BYTES = 3.5 * 1024 * 1024
const MAX_DIMENSION = 2048

/** Pastes longer than this collapse into a `[Pasted text #N +L lines]` token. */
const COLLAPSE_MIN_CHARS = 800
const COLLAPSE_MIN_LINES = 8

const TOKEN_RE = /\[Pasted text #(\d+)(?: \+\d+ lines?)?\]/g
const TRAILING_TOKEN_RE = /\[Pasted text #\d+(?: \+\d+ lines?)?\]$/
const LEADING_TOKEN_RE = /^\[Pasted text #\d+(?: \+\d+ lines?)?\]/

function lineCount(text: string) {
  return text.split('\n').length
}

function shouldCollapse(text: string) {
  return text.length >= COLLAPSE_MIN_CHARS || lineCount(text) > COLLAPSE_MIN_LINES
}

function readAsDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader()
    r.onload = () => resolve(r.result as string)
    r.onerror = () => reject(r.error ?? new Error('could not read image'))
    r.readAsDataURL(blob)
  })
}

function loadImage(url: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image()
    img.onload = () => resolve(img)
    img.onerror = () => reject(new Error('could not decode image'))
    img.src = url
  })
}

/** Downscale/re-encode images that are too big for the agents to accept. */
async function normalizeImage(file: Blob): Promise<{ mediaType: string; dataUrl: string }> {
  const dataUrl = await readAsDataUrl(file)
  if (file.size <= MAX_IMAGE_BYTES || file.type === 'image/gif') {
    return { mediaType: file.type, dataUrl }
  }
  const img = await loadImage(dataUrl)
  const scale = Math.min(1, MAX_DIMENSION / Math.max(img.naturalWidth, img.naturalHeight))
  const canvas = document.createElement('canvas')
  canvas.width = Math.max(1, Math.round(img.naturalWidth * scale))
  canvas.height = Math.max(1, Math.round(img.naturalHeight * scale))
  const ctx = canvas.getContext('2d')
  if (!ctx) return { mediaType: file.type, dataUrl }
  ctx.fillStyle = '#fff'
  ctx.fillRect(0, 0, canvas.width, canvas.height)
  ctx.drawImage(img, 0, 0, canvas.width, canvas.height)
  for (const quality of [0.9, 0.8, 0.65, 0.5]) {
    const out = canvas.toDataURL('image/jpeg', quality)
    if (out.length * 0.75 <= MAX_IMAGE_BYTES) return { mediaType: 'image/jpeg', dataUrl: out }
  }
  return { mediaType: 'image/jpeg', dataUrl: canvas.toDataURL('image/jpeg', 0.4) }
}

let keySeq = 0

/**
 * Composer paste behaviour shared by the chat and new-session composers:
 * pasted images become attachments, long pasted text collapses into a
 * placeholder token that is expanded back when the prompt is sent.
 */
export function useComposerPaste({
  value,
  setValue,
  textareaRef,
  disabled = false,
}: {
  value: string
  setValue: (next: string) => void
  textareaRef: React.RefObject<HTMLTextAreaElement | null>
  disabled?: boolean
}) {
  const [images, setImages] = useState<PendingImage[]>([])
  const [error, setError] = useState<string | null>(null)
  const pastesRef = useRef(new Map<number, string>())
  const nextPasteRef = useRef(1)

  const insertAtCursor = useCallback(
    (text: string) => {
      const el = textareaRef.current
      const start = el?.selectionStart ?? value.length
      const end = el?.selectionEnd ?? value.length
      const next = value.slice(0, start) + text + value.slice(end)
      setValue(next)
      const caret = start + text.length
      requestAnimationFrame(() => {
        const t = textareaRef.current
        if (!t) return
        t.focus()
        t.setSelectionRange(caret, caret)
      })
    },
    [value, setValue, textareaRef],
  )

  const addImageFiles = useCallback(
    async (files: File[]) => {
      const usable = files.filter((f) => SUPPORTED_TYPES.has(f.type))
      if (usable.length === 0) {
        if (files.length > 0) setError('Only PNG, JPEG, GIF and WebP images are supported')
        return
      }
      setError(null)
      const loaded: PendingImage[] = []
      for (const file of usable) {
        try {
          const { mediaType, dataUrl } = await normalizeImage(file)
          const data = dataUrl.slice(dataUrl.indexOf(',') + 1)
          loaded.push({
            key: `img-${++keySeq}`,
            mediaType,
            data,
            previewUrl: dataUrl,
            name: file.name || 'image',
          })
        } catch (e) {
          setError((e as Error).message)
        }
      }
      setImages((prev) => {
        const merged = [...prev, ...loaded]
        if (merged.length > MAX_IMAGES) {
          setError(`You can attach up to ${MAX_IMAGES} images per message`)
          return merged.slice(0, MAX_IMAGES)
        }
        return merged
      })
    },
    [],
  )

  const onPaste = useCallback(
    (e: React.ClipboardEvent<HTMLTextAreaElement>) => {
      if (disabled) return
      const cd = e.clipboardData
      const text = cd.getData('text/plain')
      const files = Array.from(cd.files ?? []).filter((f) => f.type.startsWith('image/'))

      // Spreadsheets put both text and a rendered image on the clipboard; the
      // text is what the user means then.
      if (files.length > 0 && !text) {
        e.preventDefault()
        void addImageFiles(files)
        return
      }
      if (text && shouldCollapse(text)) {
        e.preventDefault()
        const n = nextPasteRef.current++
        const normalized = text.replace(/\r\n?/g, '\n')
        pastesRef.current.set(n, normalized)
        const lines = lineCount(normalized)
        insertAtCursor(`[Pasted text #${n} +${lines} line${lines === 1 ? '' : 's'}]`)
      }
    },
    [disabled, addImageFiles, insertAtCursor],
  )

  const onDrop = useCallback(
    (e: React.DragEvent) => {
      if (disabled) return
      const files = Array.from(e.dataTransfer?.files ?? []).filter((f) => f.type.startsWith('image/'))
      if (files.length === 0) return
      e.preventDefault()
      void addImageFiles(files)
    },
    [disabled, addImageFiles],
  )

  const onDragOver = useCallback((e: React.DragEvent) => {
    if (Array.from(e.dataTransfer?.items ?? []).some((i) => i.kind === 'file')) e.preventDefault()
  }, [])

  /** Backspace/Delete next to a paste token removes the whole token. Returns true if handled. */
  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
      if (e.key !== 'Backspace' && e.key !== 'Delete') return false
      const el = e.currentTarget
      const { selectionStart: start, selectionEnd: end } = el
      if (start !== end) return false
      if (e.key === 'Backspace') {
        const m = TRAILING_TOKEN_RE.exec(value.slice(0, start))
        if (!m) return false
        e.preventDefault()
        const from = start - m[0].length
        setValue(value.slice(0, from) + value.slice(start))
        requestAnimationFrame(() => el.setSelectionRange(from, from))
        return true
      }
      const m = LEADING_TOKEN_RE.exec(value.slice(start))
      if (!m) return false
      e.preventDefault()
      setValue(value.slice(0, start) + value.slice(start + m[0].length))
      requestAnimationFrame(() => el.setSelectionRange(start, start))
      return true
    },
    [value, setValue],
  )

  const removeImage = useCallback((key: string) => {
    setImages((prev) => prev.filter((i) => i.key !== key))
    setError(null)
  }, [])

  /** Replaces paste tokens with the text they stand for. */
  const expand = useCallback((text: string) => {
    return text.replace(TOKEN_RE, (whole, n: string) => pastesRef.current.get(Number(n)) ?? whole)
  }, [])

  const imagePayload = useCallback(
    (): ImagePayload[] => images.map((i) => ({ media_type: i.mediaType, data: i.data })),
    [images],
  )

  const reset = useCallback(() => {
    setImages([])
    setError(null)
    pastesRef.current.clear()
    nextPasteRef.current = 1
  }, [])

  return {
    images,
    error,
    onPaste,
    onDrop,
    onDragOver,
    handleKeyDown,
    removeImage,
    expand,
    imagePayload,
    reset,
  }
}

/** Fetches previously sent attachments so a turn can be retried with them. */
export async function fetchImagePayloads(urls: { url: string; mediaType: string }[]): Promise<ImagePayload[]> {
  const out: ImagePayload[] = []
  for (const { url, mediaType } of urls) {
    const res = await fetch(url, { credentials: 'same-origin' })
    if (!res.ok) continue
    const dataUrl = await readAsDataUrl(await res.blob())
    out.push({ media_type: mediaType, data: dataUrl.slice(dataUrl.indexOf(',') + 1) })
  }
  return out
}
