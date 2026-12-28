import type { InboxNotification, NotificationKind } from './types'

/*
 * Pure inbox helpers (Inbox split view + Home "Needs you"): group notifications by task, pick the ones
 * that need me, keep rows read in this session on the Unread tab, and the one-line event text.
 */
type Note = Pick<InboxNotification, 'id' | 'task_id' | 'kind' | 'created_at' | 'read_at'> & Pick<Partial<InboxNotification>, 'resurfaced_at' | 'note_id'>

/** Row identity: `t12` (task 12) or `n5` (note 5 — note comment notifications group by note). */
export const groupKey = (n: Pick<Note, 'task_id' | 'note_id'>) => (n.note_id != null ? `n${n.note_id}` : `t${n.task_id}`)

export interface TaskGroup<T extends Note = InboxNotification> {
  key: string
  /** The row's task, or null for a note row (`noteId`). */
  taskId: number | null
  noteId: number | null
  /** Newest notification of the task (what the row describes). */
  latest: T
  /** All notifications of the task, newest first. */
  items: T[]
  ids: number[]
  unreadIds: number[]
  unread: boolean
}

/** When it counts as having happened: an ended snooze (`resurfaced_at`) puts it back on top. */
export const sortTime = (n: Pick<Note, 'created_at' | 'resurfaced_at'>) =>
  n.resurfaced_at && n.resurfaced_at > n.created_at ? n.resurfaced_at : n.created_at

const newestFirst = (a: Pick<Note, 'id' | 'created_at' | 'resurfaced_at'>, b: Pick<Note, 'id' | 'created_at' | 'resurfaced_at'>) =>
  sortTime(b).localeCompare(sortTime(a)) || b.created_at.localeCompare(a.created_at) || b.id - a.id

/** One row per task / note (newest activity first); read/archive on a row applies to all its `ids`. */
export function groupByTask<T extends Note>(list: T[]): TaskGroup<T>[] {
  const byKey = new Map<string, T[]>()
  for (const n of [...list].sort(newestFirst)) {
    const key = groupKey(n), items = byKey.get(key)
    if (items) items.push(n); else byKey.set(key, [n])
  }
  return [...byKey.entries()].map(([key, items]) => {
    const unreadIds = items.filter(n => !n.read_at).map(n => n.id)
    const noteId = items[0].note_id ?? null
    return { key, taskId: noteId == null ? items[0].task_id : null, noteId, latest: items[0], items, ids: items.map(n => n.id), unreadIds, unread: unreadIds.length > 0 }
  })
}

/** Kinds that ask something of me (plain comments / status changes on watched tasks don't). */
export const NEEDS_YOU_KINDS: NotificationKind[] = ['mentioned', 'assigned', 'due_soon']

/**
 * Home "Needs you": the latest unarchived mentions / assignments / due reminders, read or not (opening
 * one must not make it vanish; the unread dot shows what's new), newest first, one per task, at most
 * `limit`. `others` = every unread notification not shown as a row (other tasks, or more on a shown task).
 */
export function needsYou<T extends Note & Pick<InboxNotification, 'archived_at'>>(list: T[], limit = 5): { items: T[]; others: number } {
  const live = list.filter(n => !n.archived_at)
  const unread = live.filter(n => !n.read_at)
  const seen = new Set<string>()
  const items: T[] = []
  for (const n of [...live].sort(newestFirst)) {
    if (items.length >= limit) break
    if (!NEEDS_YOU_KINDS.includes(n.kind) || seen.has(groupKey(n))) continue
    seen.add(groupKey(n))
    items.push(n)
  }
  const shown = new Set(items.map(n => n.id))
  return { items, others: unread.filter(n => !shown.has(n.id)).length }
}

/**
 * Unread tab: a reload drops rows I just read (the server filters on read_at). Keep the ones read in
 * this session (`sticky`) so the list doesn't jump under the cursor; merged back in time order.
 */
export function mergeSticky<T extends Pick<Note, 'id' | 'created_at'>>(prev: T[], next: T[], sticky: ReadonlySet<number>): T[] {
  if (!sticky.size) return next
  const have = new Set(next.map(n => n.id))
  const kept = prev.filter(n => sticky.has(n.id) && !have.has(n.id))
  return kept.length ? [...next, ...kept].sort(newestFirst) : next
}

/**
 * Undoes a failed optimistic change of the `hit` rows only: they are as `before` again, while rows that
 * changed, arrived or left since (other actions, a reload) stay as they are `now`.
 */
export function rollbackRows<T extends { id: number }>(before: T[], now: T[], hit: (n: T) => boolean): T[] {
  const current = new Map(now.map(n => [n.id, n]))
  const known = new Set(before.map(n => n.id))
  return [...now.filter(n => !known.has(n.id)), ...before.flatMap(n => (hit(n) ? [n] : current.get(n.id) ?? []))]
}

/** The reminder stage of a `due_soon` notification (older reminders carry only the date in `snippet`). */
export function dueLabel(n: Pick<InboxNotification, 'source' | 'snippet'>, today: string) {
  if (n.source === 'overdue') return 'Overdue'
  if (n.source === 'today') return 'Due today'
  if (n.source === 'tomorrow') return 'Due tomorrow'
  return n.snippet && n.snippet <= today ? 'Due today' : 'Due tomorrow'
}

/** What happened, without the actor: "moved it to In Review", "commented", "Due tomorrow". */
export function eventVerb(n: Pick<InboxNotification, 'kind' | 'source' | 'snippet'>, today: string) {
  switch (n.kind) {
    case 'mentioned': return n.source === 'description' ? 'mentioned you in the description' : n.source === 'note_comment' ? 'mentioned you in a comment' : 'mentioned you'
    case 'assigned': return 'assigned it to you'
    case 'commented': return n.source === 'note_reply' ? 'replied to a thread' : 'commented'
    case 'status_changed': {
      const to = n.snippet.split(' → ')[1] ?? n.snippet
      return to ? `moved it to ${to}` : 'changed the status'
    }
    case 'due_soon': return dueLabel(n, today)
  }
}

/** The comment / mention text worth quoting under an event (none for descriptions, statuses, reminders). */
export const eventQuote = (n: Pick<InboxNotification, 'kind' | 'source' | 'snippet'>) =>
  (n.kind === 'commented' || (n.kind === 'mentioned' && n.source !== 'description') ? n.snippet : '')

/** "Claude moved it to In Review", "Olivia mentioned you: …", "Due tomorrow" — one muted line per event. */
export function eventLine(n: Pick<InboxNotification, 'kind' | 'source' | 'snippet'>, who: string, today: string) {
  if (n.kind === 'due_soon') return eventVerb(n, today)
  const quote = eventQuote(n)
  return `${who} ${eventVerb(n, today)}${quote ? `: ${quote}` : ''}`
}
