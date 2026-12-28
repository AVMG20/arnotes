import { ref } from 'vue'
import type { FieldKind, Priority, Project, StateCategory, Status, Task } from './types'

export const STATUSES: { id: Status; label: string; color: string }[] = [
  { id: 'backlog', label: 'Backlog', color: '#8b8b96' },
  { id: 'todo', label: 'Todo', color: '#a1a1aa' },
  { id: 'in_progress', label: 'In Progress', color: '#f5a524' },
  { id: 'in_review', label: 'In Review', color: '#8b5cf6' },
  { id: 'done', label: 'Done', color: '#22c55e' },
  { id: 'cancelled', label: 'Cancelled', color: '#ef4444' },
]
export const PRIORITIES: { id: Priority; label: string; color: string }[] = [
  { id: 'urgent', label: 'Urgent', color: '#ef4444' },
  { id: 'high', label: 'High', color: '#f97316' },
  { id: 'medium', label: 'Medium', color: '#eab308' },
  { id: 'low', label: 'Low', color: '#3b82f6' },
  { id: 'none', label: 'No priority', color: '#71717a' },
]
export const FIELD_KINDS: { id: FieldKind; label: string }[] = [
  { id: 'text', label: 'Text' },
  { id: 'number', label: 'Number' },
  { id: 'duration', label: 'Duration' },
  { id: 'select', label: 'Select' },
  { id: 'multi_select', label: 'Multi-select' },
  { id: 'date', label: 'Date' },
  { id: 'checkbox', label: 'Checkbox' },
  { id: 'url', label: 'URL' },
  { id: 'person', label: 'Person' },
]
// Bold, saturated palette for projects, labels and select options.
export const PALETTE = ['#ff5f3d', '#f59e0b', '#84cc16', '#10b981', '#06b6d4', '#3b82f6', '#6366f1', '#a855f7', '#ec4899', '#f43f5e', '#78716c', '#64748b']
export const PROJECT_ICONS = [
  'rocket', 'layers', 'sparkles', 'smartphone', 'palette', 'globe', 'code', 'megaphone', 'flag', 'box', 'zap', 'target',
  'bug', 'book-open', 'briefcase', 'camera', 'chart', 'cloud', 'coffee', 'cpu', 'database', 'feather', 'flame', 'gem',
  'heart', 'lightbulb', 'map', 'music', 'package', 'pen', 'shield', 'shopping-bag', 'star', 'terminal', 'trophy', 'users',
] as const

export const statusMeta = (id: Status) => STATUSES.find(s => s.id === id) ?? STATUSES[1]
export const priorityMeta = (id: Priority) => PRIORITIES.find(p => p.id === id) ?? PRIORITIES[4]
export const isClosed = (status: Status) => status === 'done' || status === 'cancelled'

// ---------- workflow state categories (project_states.category) ----------
/** Categories in workflow order; `status` = the legacy task status each one reports as. */
export const STATE_CATEGORIES: { id: StateCategory; label: string; status: Status; color: string }[] = [
  { id: 'backlog', label: 'Backlog', status: 'backlog', color: '#8b8b96' },
  { id: 'unstarted', label: 'Unstarted', status: 'todo', color: '#a1a1aa' },
  { id: 'started', label: 'Started', status: 'in_progress', color: '#f5a524' },
  { id: 'review', label: 'Review', status: 'in_review', color: '#8b5cf6' },
  { id: 'completed', label: 'Completed', status: 'done', color: '#22c55e' },
  { id: 'cancelled', label: 'Cancelled', status: 'cancelled', color: '#ef4444' },
]
export const categoryMeta = (id: StateCategory) => STATE_CATEGORIES.find(c => c.id === id) ?? STATE_CATEGORIES[1]
export const statusOfCategory = (id: StateCategory): Status => categoryMeta(id).status
export const categoryOfStatus = (status: Status): StateCategory => STATE_CATEGORIES.find(c => c.status === status)?.id ?? 'unstarted'
export const isClosedCategory = (id: StateCategory) => id === 'completed' || id === 'cancelled'

/** Checklist progress from a TipTap description (taskItem nodes, `attrs.checked`); null when there is none. */
const checklistCache = new Map<string, { done: number; total: number } | null>()
export function checklistProgress(description: string | null | undefined): { done: number; total: number } | null {
  if (!description || !description.includes('taskItem')) return null
  const hit = checklistCache.get(description)
  if (hit !== undefined) return hit
  let done = 0, total = 0
  const walk = (node: { type?: string; attrs?: { checked?: boolean }; content?: unknown[] }) => {
    if (node.type === 'taskItem') { total++; if (node.attrs?.checked) done++ }
    for (const child of node.content ?? []) walk(child as typeof node)
  }
  try { walk(JSON.parse(description)) } catch { /* legacy HTML/plain text */ }
  const result = total ? { done, total } : null
  if (checklistCache.size > 2000) checklistCache.clear()
  checklistCache.set(description, result)
  return result
}

export function initials(name: string) {
  return name.split(/\s+/).filter(Boolean).map(part => part[0]).slice(0, 2).join('').toUpperCase()
}
export function taskKey(task: Task, project?: Project) {
  // Placeholder of an optimistic create (negative id): no number until the server assigns one.
  return `${project?.identifier ?? 'T'}-${task.id < 0 ? '…' : task.seq ?? task.id}`
}

// Intl formatters are slow to build (~20 µs each) and rows format dates on every render: build each once.
const isoDay = new Intl.DateTimeFormat('en-CA')
const shortDay = new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' })
const shortDayYear = new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric', year: 'numeric' })
/** A Date's local calendar day as YYYY-MM-DD. */
export const localISO = (d: Date) => isoDay.format(d)

const dayChanges = ref(0)
let today = { iso: '', from: 0, to: 0 }
/** Today's local date. Reactive: what is computed or rendered from it updates when the day changes. */
export function todayISO() {
  void dayChanges.value
  const now = Date.now()
  if (now < today.from || now >= today.to) {
    const d = new Date(now)
    today = { iso: localISO(d), from: new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime(), to: new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1).getTime() }
  }
  return today.iso
}
// A tab left open overnight (or a laptop waking up elsewhere) notices the new day within half a minute.
if (typeof window !== 'undefined') {
  let shown = localISO(new Date())
  setInterval(() => {
    const day = localISO(new Date())
    if (day === shown) return
    shown = day
    today = { iso: '', from: 0, to: 0 }
    dayChanges.value++
  }, 30_000)
}
export function addDays(iso: string, days: number) {
  const d = new Date(`${iso}T12:00:00`)
  d.setDate(d.getDate() + days)
  return localISO(d)
}
export function daysBetween(a: string, b: string) {
  return Math.round((new Date(`${b}T12:00:00`).getTime() - new Date(`${a}T12:00:00`).getTime()) / 86_400_000)
}
export function dateLabel(value: string | null | undefined, opts: { relative?: boolean } = {}) {
  if (!value) return ''
  if (opts.relative) {
    const diff = daysBetween(todayISO(), value)
    if (diff === 0) return 'Today'
    if (diff === 1) return 'Tomorrow'
    if (diff === -1) return 'Yesterday'
  }
  const date = new Date(`${value.slice(0, 10)}T12:00:00`)
  const sameYear = date.getFullYear() === new Date().getFullYear()
  return (sameYear ? shortDay : shortDayYear).format(date)
}
export function isOverdue(task: Pick<Task, 'due_date' | 'status'>) {
  return !!task.due_date && !isClosed(task.status) && task.due_date < todayISO()
}
export function timeAgo(value: string) {
  // Server timestamps are UTC "YYYY-MM-DD HH:MM:SS".
  const then = new Date(value.includes('T') ? value : `${value.replace(' ', 'T')}Z`).getTime()
  const s = Math.max(0, (Date.now() - then) / 1000)
  if (s < 60) return 'just now'
  if (s < 3600) return `${Math.floor(s / 60)}m ago`
  if (s < 86400) return `${Math.floor(s / 3600)}h ago`
  if (s < 604800) return `${Math.floor(s / 86400)}d ago`
  return dateLabel(localISO(new Date(then)))
}

/** "in 5d", "in 3h", "in 12m" for a future server timestamp; "expired" once it passed. */
export function timeUntil(value: string, now = Date.now()) {
  const at = new Date(value.includes('T') ? value : `${value.replace(' ', 'T')}Z`).getTime()
  const s = (at - now) / 1000
  if (s <= 0) return 'expired'
  if (s < 3600) return `in ${Math.max(1, Math.floor(s / 60))}m`
  if (s < 86400) return `in ${Math.floor(s / 3600)}h`
  return `in ${Math.floor(s / 86400)}d`
}

/** Plain text from a TipTap JSON string (or legacy HTML/plain text). */
export function plainText(value: string | null | undefined) {
  if (!value) return ''
  try {
    const walk = (node: { text?: string; content?: unknown[] }): string => `${node.text || ''}${(node.content || []).map(c => walk(c as typeof node)).join(' ')}`
    return walk(JSON.parse(value)).replace(/\s+/g, ' ').trim()
  } catch { return value.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim() }
}

/** Position between two neighbours for drag & drop ordering. */
export function between(before?: number, after?: number) {
  if (before === undefined && after === undefined) return 1024
  if (before === undefined) return after! - 1024
  if (after === undefined) return before + 1024
  return (before + after) / 2
}
