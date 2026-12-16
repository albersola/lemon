import { useEffect, useRef } from 'react'
import type { SlashCommand } from '../lib/api'

const SOURCE_LABELS: Partial<Record<SlashCommand['source'], string>> = {
  session: 'session',
  project: 'project',
  user: 'user',
  skill: 'skill',
}

export function SlashCommandMenu({
  open,
  items,
  selectedIndex,
  direction = 'up',
  agentLabel,
  onHover,
  onSelect,
}: {
  open: boolean
  items: SlashCommand[]
  selectedIndex: number
  direction?: 'up' | 'down'
  agentLabel: string
  onHover: (idx: number) => void
  onSelect: (cmd: SlashCommand) => void
}) {
  const listRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (!open) return
    const active = listRef.current?.querySelector<HTMLElement>('[data-active="true"]')
    active?.scrollIntoView({ block: 'nearest' })
  }, [open, selectedIndex])

  if (!open || items.length === 0) return null

  return (
    <div
      className={`slash-menu slash-menu-${direction}`}
      role="listbox"
      aria-label={`${agentLabel} slash commands`}
      onMouseDown={(e) => {
        e.preventDefault()
      }}
    >
      <div className="slash-menu-head">
        <span>{agentLabel} commands</span>
        <span className="slash-menu-count">{items.length}</span>
      </div>
      <div className="slash-menu-list" ref={listRef}>
        {items.map((cmd, idx) => {
          const active = idx === selectedIndex
          const badge = SOURCE_LABELS[cmd.source]
          return (
            <button
              key={`${cmd.source}:${cmd.name}`}
              type="button"
              role="option"
              aria-selected={active}
              data-active={active ? 'true' : undefined}
              className={`slash-menu-item ${active ? 'active' : ''}`}
              onMouseEnter={() => onHover(idx)}
              onClick={() => onSelect(cmd)}
            >
              <div className="slash-menu-item-top">
                <span className="slash-menu-name">/{cmd.name}</span>
                {cmd.argument_hint && <span className="slash-menu-args">{cmd.argument_hint}</span>}
                {badge && <span className={`slash-menu-badge ${cmd.source}`}>{badge}</span>}
              </div>
              {cmd.description && <div className="slash-menu-desc">{cmd.description}</div>}
            </button>
          )
        })}
      </div>
      <div className="slash-menu-foot">
        <span>↑↓ navigate</span>
        <span>·</span>
        <span>Tab complete</span>
        <span>·</span>
        <span>Enter select</span>
        <span>·</span>
        <span>Esc close</span>
      </div>
    </div>
  )
}
