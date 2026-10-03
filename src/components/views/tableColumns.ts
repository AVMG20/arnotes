import { PRIORITIES, STATUSES } from '@/lib/meta'
import { stateById } from '@/stores/states'
import { cycleById } from '@/stores/cycles'
import type { Field, Member, Task } from '@/lib/types'

/** TableView's built-in (non-custom-field) columns — everything besides the always-visible title column. */
export interface ColumnDef { key: string; label: string; defaultWidth: number; minWidth: number }

export const TITLE_COLUMN: ColumnDef = { key: 'title', label: 'Task', defaultWidth: 320, minWidth: 120 }
export const BUILTIN_COLUMNS: ColumnDef[] = [
  { key: 'status', label: 'Status', defaultWidth: 110, minWidth: 90 },
  { key: 'priority', label: 'Priority', defaultWidth: 100, minWidth: 90 },
  { key: 'assignee', label: 'Assignee', defaultWidth: 150, minWidth: 110 },
  { key: 'labels', label: 'Labels', defaultWidth: 170, minWidth: 110 },
  { key: 'start_date', label: 'Start date', defaultWidth: 110, minWidth: 90 },
  { key: 'due_date', label: 'Due date', defaultWidth: 110, minWidth: 90 },
  { key: 'estimate', label: 'Estimate', defaultWidth: 90, minWidth: 70 },
  { key: 'cycle', label: 'Cycle', defaultWidth: 140, minWidth: 90 },
]
export const FIELD_DEFAULT_WIDTH = 150
export const FIELD_MIN_WIDTH = 90

export const fieldKey = (f: Field) => `field:${f.id}`

const statusRank = new Map(STATUSES.map((s, i) => [s.id, i]))
// Workflow states sort by their position in the project (falls back to the legacy status order).
const priorityRank = new Map(PRIORITIES.map((p, i) => [p.id, i]))

export type SortDir = 'asc' | 'desc'
export interface SortState { key: string | null; dir: SortDir }

function sortValue(task: Task, key: string, members: Member[], fields: Field[]): string | number | null {
  switch (key) {
    case 'title': return task.title
    case 'status': { const s = task.state_id != null ? stateById.value.get(task.state_id) : undefined; return s ? s.position : (statusRank.get(task.status) ?? 0) * 1024 }
    case 'priority': return priorityRank.get(task.priority) ?? 0
    case 'assignee': return task.assignee_id == null ? null : (members.find(m => m.id === task.assignee_id)?.name ?? null)
    case 'labels': return task.label_ids.length || null
    case 'start_date': return task.start_date
    case 'due_date': return task.due_date
    case 'estimate': return task.estimate ?? null
    case 'cycle': { const c = task.cycle_id != null ? cycleById.value.get(task.cycle_id) : undefined; return c ? c.start_date : null }
    default: {
      if (!key.startsWith('field:')) return null
      const id = key.slice('field:'.length)
      const field = fields.find(f => String(f.id) === id)
      const v = task.fields[id]
      if (!field || v == null || v === '') return null
      switch (field.kind) {
        case 'number': case 'duration': return typeof v === 'number' ? v : Number(v)
        case 'checkbox': return v ? 1 : 0
        case 'select': return field.options.find(o => o.id === v)?.label ?? String(v)
        case 'multi_select': return Array.isArray(v) ? v.length : 0
        case 'person': return members.find(m => m.id === v)?.name ?? null
        default: return String(v)
      }
    }
  }
}

/** Sorts by `sort.key`; empty/null values always sort last, direction only orders the rest. */
export function sortTasks(tasks: Task[], sort: SortState, members: Member[], fields: Field[]): Task[] {
  if (!sort.key) return tasks
  const dir = sort.dir === 'asc' ? 1 : -1
  const key = sort.key
  return [...tasks].sort((a, b) => {
    const av = sortValue(a, key, members, fields)
    const bv = sortValue(b, key, members, fields)
    if (av == null && bv == null) return 0
    if (av == null) return 1
    if (bv == null) return -1
    if (typeof av === 'number' && typeof bv === 'number') return dir * (av - bv)
    return dir * String(av).localeCompare(String(bv))
  })
}

// ---------- per-project persistence: column widths + hidden columns ----------
interface TableColumnPrefs { hidden: string[]; widths: Record<string, number> }
const prefsKey = (projectId: number) => `arnotes-table-cols-${projectId}`

export function loadColumnPrefs(projectId: number): TableColumnPrefs {
  try {
    const raw = localStorage.getItem(prefsKey(projectId))
    if (raw) {
      const parsed = JSON.parse(raw)
      return { hidden: Array.isArray(parsed.hidden) ? parsed.hidden : [], widths: parsed.widths ?? {} }
    }
  } catch { /* private mode / corrupt value */ }
  return { hidden: [], widths: {} }
}
export function saveColumnPrefs(projectId: number, prefs: TableColumnPrefs) {
  try { localStorage.setItem(prefsKey(projectId), JSON.stringify(prefs)) } catch { /* private mode / quota */ }
}
