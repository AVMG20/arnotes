import type { Task } from './types'

/*
 * Re-parenting rules shared by "Make sub-task of…" and "Convert to task" (stores/transfer.ts). The
 * server enforces the same (tasks.rs `update`: same project, no self/cycle); these keep the menus honest.
 */

type Lookup = ReadonlyMap<number, Task>

/** True when `ancestorId` is `id`'s parent, grandparent, … */
export function isAncestor(tasks: Lookup, ancestorId: number, id: number): boolean {
  let p = tasks.get(id)?.parent_id ?? null
  for (let n = 0; p != null && n < 64; n++) {
    if (p === ancestorId) return true
    p = tasks.get(p)?.parent_id ?? null
  }
  return false
}

/** Why `childId` can't become a sub-task of `parentId` (null = it can). */
export function nestBlocker(tasks: Lookup, childId: number, parentId: number): string | null {
  const child = tasks.get(childId)
  const parent = tasks.get(parentId)
  if (!child || !parent || childId === parentId) return 'Not available'
  if (child.project_id !== parent.project_id) return 'Different project'
  if (child.parent_id === parentId) return 'Already a sub-task'
  if (isAncestor(tasks, childId, parentId)) return 'It is nested under this task'
  return null
}

/** Tasks `childId` could be nested under: same project, not itself, not its current parent or own descendants. */
export function nestTargets(tasks: Lookup, childId: number): Task[] {
  const out: Task[] = []
  for (const t of tasks.values()) if (t.id > 0 && !nestBlocker(tasks, childId, t.id)) out.push(t)
  return out.sort((a, b) => (a.parent_id === null ? 0 : 1) - (b.parent_id === null ? 0 : 1) || b.seq - a.seq)
}

/** Position at the end of `parentId`'s sub-task list. */
export function endOfSubtasks(tasks: Lookup, parentId: number, exceptId?: number): number {
  let max = 0
  for (const t of tasks.values()) if (t.parent_id === parentId && t.id !== exceptId) max = Math.max(max, t.position)
  return max + 1024
}

/** Position for a sub-task promoted to a task: right after its (former) parent among the parent's siblings. */
export function positionAfterParent(tasks: Lookup, parent: Task): number {
  let next: number | null = null
  for (const t of tasks.values()) {
    if (t.project_id !== parent.project_id || t.parent_id !== parent.parent_id || t.id === parent.id) continue
    if (t.position > parent.position && (next === null || t.position < next)) next = t.position
  }
  return next === null ? parent.position + 1024 : (parent.position + next) / 2
}
