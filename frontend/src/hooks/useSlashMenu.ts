import { useMemo, useState } from 'react'
import type { SlashCommand } from '../lib/api'

const SLASH_QUERY_RE = /^\/([a-zA-Z0-9_:.-]*)$/

export function extractSlashQuery(draft: string): string | null {
  const m = SLASH_QUERY_RE.exec(draft)
  return m ? m[1] : null
}

export function filterSlashCommands(commands: SlashCommand[], query: string): SlashCommand[] {
  const q = query.trim().toLowerCase()
  if (!q) return commands

  const prefix: SlashCommand[] = []
  const nameSub: SlashCommand[] = []
  const descSub: SlashCommand[] = []

  for (const cmd of commands) {
    const name = cmd.name.toLowerCase()
    if (name.startsWith(q)) {
      prefix.push(cmd)
    } else if (name.includes(q)) {
      nameSub.push(cmd)
    } else if (cmd.description.toLowerCase().includes(q)) {
      descSub.push(cmd)
    }
  }

  return [...prefix, ...nameSub, ...descSub]
}

type UseSlashMenuOpts = {
  draft: string
  commands: SlashCommand[]
  disabled?: boolean
  onInsert: (text: string) => void
  onExecute?: (text: string) => void
}

export function useSlashMenu({ draft, commands, disabled = false, onInsert, onExecute }: UseSlashMenuOpts) {
  const [dismissedForDraft, setDismissedForDraft] = useState<string | null>(null)
  const [selection, setSelection] = useState<{ query: string | null; index: number }>({
    query: null,
    index: 0,
  })

  const query = useMemo(() => (disabled ? null : extractSlashQuery(draft)), [draft, disabled])
  const matches = useMemo(
    () => (query === null ? [] : filterSlashCommands(commands, query)),
    [commands, query],
  )
  const open = query !== null && dismissedForDraft !== draft && matches.length > 0
  const rawIndex = selection.query === query ? selection.index : 0
  const safeIndex = matches.length > 0 ? Math.min(rawIndex, matches.length - 1) : 0

  function setSelectedIndex(index: number) {
    setSelection({ query, index })
  }

  function selectCommand(cmd: SlashCommand, mode: 'enter' | 'tab' | 'click') {
    if (!cmd.takes_args && mode !== 'tab' && onExecute) {
      setDismissedForDraft(null)
      onExecute(`/${cmd.name}`)
      return
    }
    setDismissedForDraft(null)
    onInsert(`/${cmd.name} `)
  }

  function handleKeyDown(e: React.KeyboardEvent<HTMLTextAreaElement>): boolean {
    if (!open) return false

    if (e.key === 'ArrowDown' || (e.ctrlKey && e.key === 'n')) {
      e.preventDefault()
      setSelectedIndex((safeIndex + 1) % matches.length)
      return true
    }
    if (e.key === 'ArrowUp' || (e.ctrlKey && e.key === 'p')) {
      e.preventDefault()
      setSelectedIndex((safeIndex - 1 + matches.length) % matches.length)
      return true
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      setDismissedForDraft(draft)
      return true
    }
    if (e.key === 'Tab') {
      e.preventDefault()
      const item = matches[safeIndex]
      if (item) selectCommand(item, 'tab')
      return true
    }
    if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault()
      const item = matches[safeIndex]
      if (item) selectCommand(item, 'enter')
      return true
    }
    return false
  }

  function resetDismiss() {
    setDismissedForDraft(null)
  }

  return {
    open,
    matches,
    selectedIndex: safeIndex,
    setSelectedIndex,
    selectCommand,
    handleKeyDown,
    resetDismiss,
  }
}
