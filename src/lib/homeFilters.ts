import type { Priority, Task } from './types'
import { bucketOf } from './taskBuckets'

/** Home "My work" filters (per user, per workspace in localStorage `arnotes-home-filters`). */
export interface HomeFilters {
  hideOverdue: boolean
  hideNoDate: boolean
  /** Show only tasks with at least one of these labels (empty = no constraint). */
  includeLabels: number[]
  /** Hide tasks with any of these labels. */
  excludeLabels: number[]
  projects: number[]
  priorities: Priority[]
}

export const HOME_FILTERS_KEY = 'arnotes-home-filters'
const PRIORITY_IDS: Priority[] = ['urgent', 'high', 'medium', 'low', 'none']

export const emptyHomeFilters = (): HomeFilters =>
  ({ hideOverdue: false, hideNoDate: false, includeLabels: [], excludeLabels: [], projects: [], priorities: [] })

/** Number of active conditions (for the filter chip badge). */
export function activeFilterCount(f: HomeFilters) {
  return Number(f.hideOverdue) + Number(f.hideNoDate) + f.includeLabels.length + f.excludeLabels.length + f.projects.length + f.priorities.length
}

export function matchesHomeFilters(t: Pick<Task, 'due_date' | 'label_ids' | 'project_id' | 'priority'>, f: HomeFilters, today?: string) {
  if (f.hideNoDate && !t.due_date) return false
  if (f.hideOverdue && bucketOf(t, today) === 'overdue') return false
  if (f.includeLabels.length && !t.label_ids.some(id => f.includeLabels.includes(id))) return false
  if (f.excludeLabels.length && t.label_ids.some(id => f.excludeLabels.includes(id))) return false
  if (f.projects.length && !f.projects.includes(t.project_id)) return false
  if (f.priorities.length && !f.priorities.includes(t.priority)) return false
  return true
}

const ids = (v: unknown) => (Array.isArray(v) ? [...new Set(v.filter((x): x is number => Number.isInteger(x)))] : [])

/** Sanitises a stored value (unknown keys / wrong types fall back to "off"). */
export function parseHomeFilters(v: unknown): HomeFilters {
  const o = (v && typeof v === 'object' ? v : {}) as Record<string, unknown>
  return {
    hideOverdue: o.hideOverdue === true,
    hideNoDate: o.hideNoDate === true,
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
