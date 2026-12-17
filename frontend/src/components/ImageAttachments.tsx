import { useCallback, useEffect, useState } from 'react'
import { createPortal } from 'react-dom'
import type { PendingImage } from '../hooks/useComposerPaste'

/** Thumbnails of images pasted into a composer, each removable. */
export function PendingImageStrip({
  images,
  error,
  disabled,
  onRemove,
}: {
  images: PendingImage[]
  error: string | null
  disabled?: boolean
  onRemove: (key: string) => void
}) {
  const [viewing, setViewing] = useState<number | null>(null)
  if (images.length === 0 && !error) return null
  return (
    <div className="attach-strip">
      {images.map((img, i) => (
        <div key={img.key} className="attach-thumb" title={img.name}>
          <button
            type="button"
            className="attach-open"
            onClick={() => setViewing(i)}
            aria-label={`View image ${i + 1}`}
          >
            <img src={img.previewUrl} alt={`Attached image ${i + 1}`} />
          </button>
          <button
            type="button"
            className="attach-remove"
            onClick={() => onRemove(img.key)}
            disabled={disabled}
            aria-label={`Remove image ${i + 1}`}
            title="Remove image"
          >
            ×
          </button>
        </div>
      ))}
      {error && <span className="attach-error">{error}</span>}
      {viewing != null && images.length > 0 && (
        <ImageLightbox
          urls={images.map((i) => i.previewUrl)}
          index={Math.min(viewing, images.length - 1)}
          onIndexChange={setViewing}
          onClose={() => setViewing(null)}
        />
      )}
    </div>
  )
}

/** Images already sent with a chat message. */
export function SentImages({ urls }: { urls: string[] }) {
  const [viewing, setViewing] = useState<number | null>(null)
  if (urls.length === 0) return null
  return (
    <div className="chat-user-images">
      {urls.map((url, i) => (
        <button
          key={url}
          type="button"
          className="chat-user-image"
          onClick={() => setViewing(i)}
          aria-label={`View image ${i + 1}`}
        >
          <img src={url} alt={`Attached image ${i + 1}`} loading="lazy" />
        </button>
      ))}
      {viewing != null && (
        <ImageLightbox urls={urls} index={viewing} onIndexChange={setViewing} onClose={() => setViewing(null)} />
      )}
    </div>
  )
}

/** Full-size image viewer: Esc or backdrop click closes, ←/→ move between images. */
function ImageLightbox({
  urls,
  index,
  onIndexChange,
  onClose,
}: {
  urls: string[]
  index: number
  onIndexChange: (i: number) => void
  onClose: () => void
}) {
  const many = urls.length > 1
  const step = useCallback(
    (delta: number) => onIndexChange((index + delta + urls.length) % urls.length),
    [index, urls.length, onIndexChange],
  )

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation()
        onClose()
      } else if (many && e.key === 'ArrowLeft') step(-1)
      else if (many && e.key === 'ArrowRight') step(1)
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [many, step, onClose])

  return createPortal(
    <div
      className="lightbox"
      role="dialog"
      aria-modal="true"
      aria-label={`Image ${index + 1} of ${urls.length}`}
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <img className="lightbox-img" src={urls[index]} alt={`Image ${index + 1} of ${urls.length}`} />
      <button type="button" className="lightbox-btn lightbox-close" onClick={onClose} aria-label="Close" title="Close (Esc)">
        ×
      </button>
      {many && (
        <>
          <button
            type="button"
            className="lightbox-btn lightbox-prev"
            onClick={() => step(-1)}
            aria-label="Previous image"
          >
            ‹
          </button>
          <button
            type="button"
            className="lightbox-btn lightbox-next"
            onClick={() => step(1)}
            aria-label="Next image"
          >
            ›
          </button>
          <div className="lightbox-count">
            {index + 1} / {urls.length}
          </div>
        </>
      )}
    </div>,
    document.body,
  )
}
