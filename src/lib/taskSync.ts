import type { Task, Workspace } from './types'

/*
 * Merging workspace snapshots with what happened here while they were on the wire, and keeping object
 * identities stable so an unchanged part of the store doesn't re-render. Pure helpers for
 * stores/workspace.ts (taskSync.test.ts).
 */

/** Same elements in the same order. */
export function sameList<T>(a: readonly T[] | undefined, b: readonly T[]): a is readonly T[] {
  if (a === b) return true
  if (!a || a.length !== b.length) return false
  for (let i = 0; i < b.length; i++) if (a[i] !== b[i]) return false
  return true
}
/** For list computeds: the previous array when nothing in it changed, so its readers don't re-run. */
export const keepList = <T>(old: T[] | undefined, next: T[]): T[] => (sameList(old, next) ? old as T[] : next)

/** Structural equality of JSON data (key order doesn't matter). */
export function sameJson(a: unknown, b: unknown): boolean {
  if (a === b) return true
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false
  if (Array.isArray(a) !== Array.isArray(b)) return false
  const ka = Object.keys(a), kb = Object.keys(b)
  if (ka.length !== kb.length) return false
  for (const k of kb) if (!Object.hasOwn(a, k) || !sameJson((a as Record<string, unknown>)[k], (b as Record<string, unknown>)[k])) return false
  return true
}

/** Snapshot-only summary of a left-out description (lib/taskDescription.ts): not a difference by itself. */
const SUMMARY = new Set<string>(['description', 'has_description', 'checklist'])
/** Is snapshot copy `next` the task we already hold? (Same version; a description loaded here counts as the same.) */
function sameTask(have: Task, next: Task): boolean {
  if (have.updated_at !== next.updated_at || have.title !== next.title || have.position !== next.position) return false
  if (next.has_description ? !have.has_description && !have.description : have.has_description) return false
  if (next.has_description && have.has_description && !sameJson(have.checklist, next.checklist)) return false
  for (const k of Object.keys(next) as (keyof Task)[]) if (!SUMMARY.has(k) && !sameJson(have[k], next[k])) return false
  return true
}

/** `next` with every part that equals `have` replaced by `have`'s object (arrays, rows, tasks). */
export function reuseUnchanged(have: Workspace, next: Workspace, taskById: ReadonlyMap<number, Task>): Workspace {
  const out = { ...next } as Record<string, unknown>
  for (const [k, value] of Object.entries(next)) {
    if (k === 'tasks') continue
    const old = (have as unknown as Record<string, unknown>)[k]
    if (sameJson(old, value)) out[k] = old
  }
  const tasks = next.tasks.map(t => { const cur = taskById.get(t.id); return cur && sameTask(cur, t) ? cur : t })
  out.tasks = sameList(have.tasks, tasks) ? have.tasks : tasks
  return out as unknown as Workspace
}

/** `ids` plus every task nested under them (any depth). */
export function withDescendants(tasks: readonly Pick<Task, 'id' | 'parent_id'>[], ids: Iterable<number>): Set<number> {
  const out = new Set(ids)
  if (!out.size) return out
  const children = new Map<number, number[]>()
  for (const t of tasks) if (t.parent_id != null) { const list = children.get(t.parent_id); if (list) list.push(t.id); else children.set(t.parent_id, [t.id]) }
  if (!children.size) return out
  const queue = [...out]
  for (let id = queue.pop(); id !== undefined; id = queue.pop()) for (const c of children.get(id) ?? []) if (!out.has(c)) { out.add(c); queue.push(c) }
  return out
}

/** The ids whose ancestors aren't in `ids` too: deleting those takes the rest along. */
export function rootsOf(ids: readonly number[], taskById: ReadonlyMap<number, Pick<Task, 'parent_id'>>): number[] {
  const set = new Set(ids)
  return [...set].filter(id => {
    const seen = new Set<number>([id])
    for (let p = taskById.get(id)?.parent_id; p != null && !seen.has(p); p = taskById.get(p)?.parent_id) { if (set.has(p)) return false; seen.add(p) }
    return true
  })
}

export type Touch = 'set' | 'gone'
/**
 * Snapshot tasks corrected for what this client learned after the snapshot was requested (`touched`:
 * realtime events, answered PATCHes, deletes). The server may have read them before that change:
 * a task deleted here stays gone, one with an equal or newer version here keeps it (`updated_at` has
 * 1 s resolution; anything newer still arrives as its own event), and one that only exists here
 * (created meanwhile, in a project of this snapshot) is kept.
 */
export function mergeTouched(snapshot: Task[], local: ReadonlyMap<number, Task>, touched: ReadonlyMap<number, Touch>, hasProject: (id: number) => boolean): Task[] {
  if (!touched.size) return snapshot
  const missing = new Set(touched.keys())
  const out: Task[] = []
  for (const t of snapshot) {
    const touch = touched.get(t.id)
    if (touch) missing.delete(t.id)
    if (touch === 'gone') continue
    const cur = touch ? local.get(t.id) : undefined
    out.push(cur && cur.updated_at >= t.updated_at ? cur : t)
  }
  for (const id of missing) {
    const cur = touched.get(id) === 'set' && id > 0 ? local.get(id) : undefined
    if (cur && hasProject(cur.project_id)) out.push(cur)
  }
  return out
}
