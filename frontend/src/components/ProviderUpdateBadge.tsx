import { useProviderUpdates } from '../hooks/useProviders'

/**
 * Tiny, subtle indicator dot for nav/icon buttons (e.g. Settings gear icon).
 * Renders nothing when no enabled installed providers have updates available.
 */
export function ProviderUpdateDot({ className = '' }: { className?: string }) {
  const { updatesCount, tooltip } = useProviderUpdates()
  if (updatesCount === 0) return null

  return (
    <span
      className={`provider-update-dot ${className}`.trim()}
      title={tooltip ?? 'Provider update available'}
      aria-label={tooltip ?? 'Provider update available'}
    />
  )
}

/**
 * Subtle clickable pill notice showing available provider updates.
 * Designed to drop cleanly into any header, sidebar, or settings surface.
 */
export function ProviderUpdateNotice({
  onClick,
  className = '',
}: {
  onClick?: () => void
  className?: string
}) {
  const { updatesCount, tooltip } = useProviderUpdates()
  if (updatesCount === 0) return null

  const label = updatesCount === 1 ? '1 CLI update' : `${updatesCount} CLI updates`

  if (!onClick) {
    return (
      <span className={`provider-update-notice ${className}`.trim()} title={tooltip ?? label}>
        <span className="provider-update-notice-dot" />
        <span>{label}</span>
      </span>
    )
  }

  return (
    <button
      type="button"
      className={`provider-update-notice clickable ${className}`.trim()}
      onClick={onClick}
      title={tooltip ?? label}
    >
      <span className="provider-update-notice-dot" />
      <span>{label}</span>
    </button>
  )
}
