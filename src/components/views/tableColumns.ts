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

type SortValue = string | number | null
/** Reads a column's sort value off a task (lookups built once per sort). */
function sortValueOf(key: string, members: Member[], fields: Field[]): (task: Task) => SortValue {
  const names = new Map(members.map(m => [m.id, m.name]))
  switch (key) {
    case 'title': return t => t.title
    case 'status': return t => (t.state_id != null ? stateById.value.get(t.state_id)?.position : undefined) ?? (statusRank.get(t.status) ?? 0) * 1024
    case 'priority': return t => priorityRank.get(t.priority) ?? 0
    case 'assignee': return t => (t.assignee_id == null ? null : names.get(t.assignee_id) ?? null)
    case 'labels': return t => t.label_ids.length || null
    case 'start_date': return t => t.start_date
    case 'due_date': return t => t.due_date
    case 'estimate': return t => t.estimate ?? null
    case 'cycle': return t => (t.cycle_id != null ? cycleById.value.get(t.cycle_id)?.start_date : undefined) ?? null
  }
  const field = fields.find(f => fieldKey(f) === key)
  if (!field) return () => null
  const id = String(field.id)
  const options = new Map(field.options.map(o => [o.id, o.label]))
  return t => {
    const v = t.fields[id]
    if (v == null || v === '') return null
    switch (field.kind) {
      case 'number': case 'duration': { const n = Number(v); return Number.isNaN(n) ? null : n }
      case 'checkbox': return v ? 1 : 0
      case 'select': return options.get(String(v)) ?? String(v)
      case 'multi_select': return Array.isArray(v) ? v.length : 0
      case 'person': return names.get(Number(v)) ?? null
      default: return String(v)
    }
  }
}

/** Sorts by `sort.key`; empty/null values always sort last, direction only orders the rest. */
export function sortTasks(tasks: Task[], sort: SortState, members: Member[], fields: Field[]): Task[] {
  if (!sort.key) return tasks
  const dir = sort.dir === 'asc' ? 1 : -1
  const valueOf = sortValueOf(sort.key, members, fields)
  return tasks.map(task => ({ task, v: valueOf(task) })).sort(({ v: a }, { v: b }) => {
    if (a == null || b == null) return a === b ? 0 : a == null ? 1 : -1
    return dir * (typeof a === 'number' && typeof b === 'number' ? a - b : String(a).localeCompare(String(b)))
  }).map(x => x.task)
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
