import { categoryOfStatus, statusOfCategory } from './meta'
import type { ProjectState, Task, TaskCreate, TaskPatch } from './types'

/*
 * Optimistic task creates (stores/workspace.ts createTask): a placeholder task with a negative id
 * shows up at once and is swapped for the server's task when POST /tasks answers. Pure helpers,
 * kept out of the store so the reconcile rules are unit-tested (optimisticCreate.test.ts).
 */

/** Placeholder ids are negative; server ids never are. */
export const isTempId = (id: number | null | undefined): id is number => id != null && id < 0

/**
 * The placeholder task for `input`, mirroring the server defaults (tasks.rs `create_task_as`):
 * explicit state, else the project's first state of the status' category (status follows the
 * state); position after the last task of that state. `seq` is 0 until the server assigns one
 * (`taskKey` shows "…" for placeholders).
 */
export function tempTask(id: number, input: TaskCreate, ctx: { tasks: readonly Task[]; states: readonly ProjectState[]; me: number | null; now: string }): Task {
  const status = input.status ?? 'todo'
  const own = ctx.states.filter(s => s.project_id === input.project_id)
  const state = (input.state_id != null ? own.find(s => s.id === input.state_id) : undefined)
    ?? own.filter(s => s.category === categoryOfStatus(status)).sort((a, b) => a.position - b.position || a.id - b.id)[0]
  const stateId = state?.id ?? input.state_id ?? null
  const position = input.position ?? ctx.tasks
    .filter(t => t.project_id === input.project_id && (t.state_id ?? null) === stateId)
    .reduce((max, t) => Math.max(max, t.position), 0) + 1024
  const finalStatus = state ? statusOfCategory(state.category) : status
  return {
    id, project_id: input.project_id, seq: 0, parent_id: input.parent_id ?? null,
    title: input.title.trim(), description: input.description ?? '', status: finalStatus, priority: input.priority ?? 'none',
    assignee_id: input.assignee_id ?? null, start_date: input.start_date ?? null, due_date: input.due_date ?? null,
    position, label_ids: input.label_ids ?? [], fields: input.fields ?? {},
    created_by: ctx.me, created_at: ctx.now, updated_at: ctx.now,
    completed_at: finalStatus === 'done' || finalStatus === 'cancelled' ? ctx.now : null,
    attachments: 0, state_id: stateId, estimate: input.estimate ?? null, cycle_id: input.cycle_id ?? null,
  }
}

/** Edits made to a placeholder, folded into one PATCH (later wins; custom fields merge per field). */
export function mergePatch(a: TaskPatch | null, b: TaskPatch): TaskPatch {
  if (!a) return { ...b }
  const merged: TaskPatch = { ...a, ...b }
  if (a.fields || b.fields) merged.fields = { ...a.fields, ...b.fields }
  return merged
}

/**
 * Is `task` (from the websocket or a snapshot, not yet known locally) probably the server copy of
 * this pending create? Mine, same project, parent and title. Used only to hold such a task back
 * until the POST answers with its real id, so it never shows next to its placeholder.
 */
export function matchesPending(task: Task, input: TaskCreate, me: number | null): boolean {
  return me != null && task.created_by === me && task.project_id === input.project_id
    && task.title === input.title.trim() && (task.parent_id ?? null) === (input.parent_id ?? null)
}

/**
 * Replaces placeholder `tempId` by the server task: same place in the list, sub-task placeholders
 * re-pointed to the real id. When the real task is already there (an echo got in first), the copy
 * with the newer `updated_at` stays and the placeholder just goes.
 */
export function swapTemp(tasks: readonly Task[], tempId: number, real: Task): Task[] {
  const existing = tasks.find(t => t.id === real.id)
  const winner = existing && existing.updated_at > real.updated_at ? existing : real
  const out: Task[] = []
  let placed = false
  for (const t of tasks) {
    if (t.id === tempId) { if (!placed) { out.push(winner); placed = true } continue }
    if (t.id === real.id) { if (!placed) { out.push(winner); placed = true } continue }
    out.push(t.parent_id === tempId ? { ...t, parent_id: real.id } : t)
  }
  if (!placed) out.push(winner)
  return out
}

/**
 * A fresh snapshot while creates are pending: placeholders are kept (the snapshot can't know them),
 * and snapshot tasks that look like the server copy of a pending create (and weren't known before)
 * are held back until that create's POST answers.
 */
export function mergeSnapshot(snapshot: readonly Task[], previous: readonly Task[], pending: readonly TaskCreate[], me: number | null): { tasks: Task[]; held: Task[] } {
  if (!pending.length) return { tasks: [...snapshot], held: [] }
  const known = new Set(previous.map(t => t.id))
  const held: Task[] = []
  const tasks = snapshot.filter(t => {
    if (known.has(t.id) || !pending.some(p => matchesPending(t, p, me))) return true
    held.push(t)
    return false
  })
  for (const t of previous) if (isTempId(t.id)) tasks.push(t)
  return { tasks, held }
}

/**
 * Pending creates (placeholder id → input) that end up under a removed task: their parent is in
 * `gone`, or is itself such a create (sub-task of a sub-task). Deleting a parent while a sub-task
 * create is in flight must not bring the orphan back when its POST answers.
 */
export function createsUnder(pending: ReadonlyMap<number, Pick<TaskCreate, 'parent_id'>>, gone: ReadonlySet<number>): number[] {
  const out = new Set<number>()
  let grew = true
  while (grew) {
    grew = false
    for (const [tempId, input] of pending) {
      const parent = input.parent_id
      if (out.has(tempId) || parent == null || !(gone.has(parent) || out.has(parent))) continue
      out.add(tempId)
      grew = true
    }
  }
  return [...out]
}

/** Title as the server stores it (≤ 200 characters, not UTF-16 units), so echoes still match. */
export const clampTitle = (title: string, max = 200) => [...title].slice(0, max).join('')
