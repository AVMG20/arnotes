import type { Priority, StateCategory, Status, Task } from './types'
import { bucketOf } from './taskBuckets'

/** Home "My work" filters (per user, per workspace in localStorage `arnotes-home-filters`). */
export interface HomeFilters {
  hideOverdue: boolean
  hideNoDate: boolean
  hideNoStart: boolean
  /** Hide tasks whose start date is still in the future. */
  hideNotStarted: boolean
  /**
   * Which board columns show up, by column name (lower-cased, so "In Review" in every project counts):
   * true = show, false = hide. Columns without an entry follow the default: open columns show,
   * done / cancelled ones don't.
   */
  columns: Record<string, boolean>
  /** Show only tasks with at least one of these labels (empty = no constraint). */
  includeLabels: number[]
  /** Hide tasks with any of these labels. */
  excludeLabels: number[]
  projects: number[]
  priorities: Priority[]
}

export const HOME_FILTERS_KEY = 'arnotes-home-filters'
const PRIORITY_IDS: Priority[] = ['urgent', 'high', 'medium', 'low', 'none']
const CLOSED_STATUSES: Status[] = ['done', 'cancelled']

export const emptyHomeFilters = (): HomeFilters =>
  ({ hideOverdue: false, hideNoDate: false, hideNoStart: false, hideNotStarted: false, columns: {}, includeLabels: [], excludeLabels: [], projects: [], priorities: [] })

/** Key of a column in `HomeFilters.columns`. */
export const columnKey = (name: string) => name.trim().toLowerCase()
/** Columns of these categories show up by default. */
export const shownByDefault = (category: StateCategory) => category !== 'completed' && category !== 'cancelled'

/** A task's column for filtering: its workflow state, or none (legacy tasks fall back to the status). */
export interface ColumnRef { name: string; category: StateCategory }

/** The override for a column key, if any (own keys only: a column may be called "constructor"). */
export const columnOverride = (f: HomeFilters, key: string): boolean | undefined =>
  (Object.hasOwn(f.columns, key) ? f.columns[key] : undefined)

/** Does a task in this column show up? `status` decides for tasks without a known state. */
export function columnVisible(f: HomeFilters, column: ColumnRef | undefined, status: Status) {
  if (!column) return !CLOSED_STATUSES.includes(status)
  return columnOverride(f, columnKey(column.name)) ?? shownByDefault(column.category)
}

/** Number of active conditions (for the filter chip badge). */
export function activeFilterCount(f: HomeFilters) {
  return Number(f.hideOverdue) + Number(f.hideNoDate) + Number(f.hideNoStart) + Number(f.hideNotStarted) + Object.keys(f.columns).length
    + f.includeLabels.length + f.excludeLabels.length + f.projects.length + f.priorities.length
}

type FilterableTask = Pick<Task, 'due_date' | 'label_ids' | 'project_id' | 'priority'> & Partial<Pick<Task, 'start_date' | 'status'>>

export function matchesHomeFilters(t: FilterableTask, f: HomeFilters, today?: string, column?: ColumnRef) {
  if (!columnVisible(f, column, t.status ?? 'todo')) return false
  if (f.hideNoDate && !t.due_date) return false
  if (f.hideOverdue && !CLOSED_STATUSES.includes(t.status ?? 'todo') && bucketOf(t, today) === 'overdue') return false
  if (f.hideNoStart && !t.start_date) return false
  if (f.hideNotStarted && t.start_date && today && t.start_date > today) return false
  if (f.includeLabels.length && !t.label_ids.some(id => f.includeLabels.includes(id))) return false
  if (f.excludeLabels.length && t.label_ids.some(id => f.excludeLabels.includes(id))) return false
  if (f.projects.length && !f.projects.includes(t.project_id)) return false
  if (f.priorities.length && !f.priorities.includes(t.priority)) return false
  return true
}

const ids = (v: unknown) => (Array.isArray(v) ? [...new Set(v.filter((x): x is number => Number.isInteger(x)))] : [])
function columns(v: unknown): Record<string, boolean> {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return {}
  return Object.fromEntries(Object.entries(v as Record<string, unknown>)
    .filter(([k, on]) => typeof on === 'boolean' && columnKey(k).length > 0 && k.length <= 100).slice(0, 200)
    .map(([k, on]) => [columnKey(k), on as boolean]))
}

/** Sanitises a stored value (unknown keys / wrong types fall back to "off"). */
export function parseHomeFilters(v: unknown): HomeFilters {
  const o = (v && typeof v === 'object' ? v : {}) as Record<string, unknown>
  return {
    hideOverdue: o.hideOverdue === true,
    hideNoDate: o.hideNoDate === true,
    hideNoStart: o.hideNoStart === true,
    hideNotStarted: o.hideNotStarted === true,
    columns: columns(o.columns),
    includeLabels: ids(o.includeLabels),
    excludeLabels: ids(o.excludeLabels),
    projects: ids(o.projects),
    priorities: Array.isArray(o.priorities) ? PRIORITY_IDS.filter(p => (o.priorities as unknown[]).includes(p)) : [],
  }
}

/** Reads one workspace's filters from the stored `{ [groupId]: HomeFilters }` JSON. */
export function readHomeFilters(raw: string | null, groupId: number): HomeFilters {
  try { return parseHomeFilters(raw ? (JSON.parse(raw) as Record<string, unknown>)[groupId] : null) } catch { return emptyHomeFilters() }
}

/** Returns the new stored JSON with this workspace's filters replaced (removed when empty). */
export function writeHomeFilters(raw: string | null, groupId: number, f: HomeFilters): string {
  let all: Record<string, unknown> = {}
  try { const v: unknown = raw ? JSON.parse(raw) : {}; if (v && typeof v === 'object' && !Array.isArray(v)) all = v as Record<string, unknown> } catch { /* reset */ }
  if (activeFilterCount(f)) all[groupId] = f; else delete all[groupId]
  return JSON.stringify(all)
}
