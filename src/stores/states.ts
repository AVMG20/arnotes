import { computed, watch } from 'vue'
import { toast } from 'vue-sonner'
import { del, post, put } from '@/lib/api'
import { between, categoryOfStatus, isClosed, isClosedCategory, statusMeta, statusOfCategory } from '@/lib/meta'
import type { ProjectState, RelationKind, StateCategory, Status, Task, TaskRelation } from '@/lib/types'
import { activeProjectId, data, filters, refresh, taskById, updateTask } from './workspace'

/*
 * Custom workflow states per project + task relations (server: states.rs, docs/openapi.yml → "Workflow states", "Task relations").
 * Every task has `state_id`; `task.status` stays the legacy status of the state's category, so
 * `isClosed(task.status)` etc. keep working. Use `stateMeta(task)` for the name + colour to show.
 */

// State filters are per project: drop them when switching projects.
watch(activeProjectId, () => { if (filters.states?.length) filters.states = [] })

function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

// ---------- states ----------
const states = computed(() => data.value.states) // stable while unchanged (see stores/workspace.ts "derived")
export const stateById = computed(() => new Map((states.value ?? []).map(s => [s.id, s])))
const statesByProject = computed(() => {
  const map = new Map<number, ProjectState[]>()
  for (const s of states.value ?? []) {
    const list = map.get(s.project_id)
    if (list) list.push(s); else map.set(s.project_id, [s])
  }
  for (const list of map.values()) list.sort((a, b) => a.position - b.position || a.id - b.id)
  return map
})
/** A project's states in workflow order. */
export const statesFor = (projectId: number | null | undefined): ProjectState[] => (projectId == null ? [] : statesByProject.value.get(projectId) ?? [])

export interface StateView { id: number | null; name: string; color: string; category: StateCategory; status: Status }
/** Name/colour/category of a task's state (falls back to the legacy status when unknown). */
export function stateMeta(task: { status: Status; state_id?: number | null } | null | undefined): StateView {
  const s = task?.state_id != null ? stateById.value.get(task.state_id) : undefined
  if (s) return { id: s.id, name: s.name, color: s.color, category: s.category, status: statusOfCategory(s.category) }
  const status = task?.status ?? 'todo'
  const m = statusMeta(status)
  return { id: null, name: m.label, color: m.color, category: categoryOfStatus(status), status }
}
/** First state of a category in a project, else one of the same open/closed class, else the first. */
export function stateForCategory(projectId: number, category: StateCategory): ProjectState | undefined {
  const list = statesFor(projectId)
  return list.find(s => s.category === category) ?? list.find(s => isClosedCategory(s.category) === isClosedCategory(category)) ?? list[0]
}
/** Move a task to done: its project's first 'completed' state (legacy status 'done' when the project has none). */
export function markTaskDone(task: Pick<Task, 'id' | 'project_id'>) {
  const done = statesFor(task.project_id).find(s => s.category === 'completed')
  return updateTask(task.id, done ? { state_id: done.id } : { status: 'done' })
}
/** Tasks of a project currently in a state. */
export const taskCountInState = (stateId: number) => data.value.tasks.filter(t => t.state_id === stateId).length

function setStates(next: ProjectState[]) { data.value = { ...data.value, states: next } }

export async function createState(projectId: number, input: { name: string; color: string; category: StateCategory; position?: number }) {
  try {
    const s = await post<ProjectState>(`/projects/${projectId}/states`, input)
    setStates([...(data.value.states ?? []).filter(x => x.id !== s.id), s])
    return s
  } catch (e) { fail(e) }
}
/** Optimistic rename/recolour/reorder; a category change also re-derives task statuses (refetch). */
export async function updateState(id: number, input: Partial<Pick<ProjectState, 'name' | 'color' | 'category' | 'position'>>) {
  const before = data.value.states ?? []
  const old = before.find(s => s.id === id)
  if (!old) return
  setStates(before.map(s => (s.id === id ? { ...s, ...input } : s)))
  try {
    const s = await put<ProjectState>(`/states/${id}`, input)
    setStates((data.value.states ?? []).map(x => (x.id === id ? s : x)))
    if (input.category && input.category !== old.category) await refresh()
    return s
  } catch (e) {
    // Only what this call changed: other states may have changed (or gone) meanwhile.
    const undo = Object.fromEntries(Object.keys(input).map(k => [k, old[k as keyof ProjectState]]))
    setStates((data.value.states ?? []).map(s => (s.id === id ? { ...s, ...undo } : s)))
    fail(e)
  }
}
/** Deletes a state; its tasks move to `moveTo` (required when it has tasks). */
export async function deleteState(id: number, moveTo?: number | null) {
  try {
    await del(`/states/${id}${moveTo != null ? `?move_to=${moveTo}` : ''}`)
    await refresh()
    return true
  } catch (e) { fail(e); return false }
}
/** Move a state one slot left/right within its project (position between neighbours). */
export function moveState(id: number, dir: -1 | 1) {
  const s = stateById.value.get(id)
  if (!s) return
  const list = statesFor(s.project_id)
  const i = list.findIndex(x => x.id === id)
  const j = i + dir
  if (j < 0 || j >= list.length) return
  const a = list[j], b = list[j + dir]
  const position = b ? (a.position + b.position) / 2 : a.position + dir * 1024
  return updateState(id, { position })
}
/** Puts a state at its slot in `order` (state ids, first to last): position between its new neighbours. */
export function placeState(id: number, order: number[]) {
  const i = order.indexOf(id)
  if (i < 0) return
  const prev = stateById.value.get(order[i - 1])
  const next = stateById.value.get(order[i + 1])
  return updateState(id, { position: between(prev?.position, next?.position) })
}

// ---------- relations ----------
const allRelations = computed(() => data.value.relations)
const relations = computed(() => (allRelations.value ?? []).filter(r => taskById.value.has(r.task_id) && taskById.value.has(r.related_id)))
export interface RelatedTask { relation: TaskRelation; task: Task }
export interface RelationGroups { blockedBy: RelatedTask[]; blocking: RelatedTask[]; related: RelatedTask[]; duplicateOf: RelatedTask[]; duplicates: RelatedTask[] }
/** A task's relations from its own point of view ("blocked by" = someone else's `blocks`). */
export function relationGroups(taskId: number): RelationGroups {
  const out: RelationGroups = { blockedBy: [], blocking: [], related: [], duplicateOf: [], duplicates: [] }
  for (const r of relations.value) {
    const outgoing = r.task_id === taskId
    if (!outgoing && r.related_id !== taskId) continue
    const task = taskById.value.get(outgoing ? r.related_id : r.task_id)!
    const entry = { relation: r, task }
    if (r.kind === 'blocks') (outgoing ? out.blocking : out.blockedBy).push(entry)
    else if (r.kind === 'duplicate_of') (outgoing ? out.duplicateOf : out.duplicates).push(entry)
    else out.related.push(entry)
  }
  return out
}
/** Ids of tasks with at least one open (not done/cancelled) blocker — for the "Blocked" chip. */
export const blockedTaskIds = computed<Set<number>>(old => {
  const ids = new Set<number>()
  for (const r of relations.value) {
    if (r.kind !== 'blocks') continue
    const blocker = taskById.value.get(r.task_id)
    if (blocker && !isClosed(blocker.status)) ids.add(r.related_id)
  }
  // Read by every row: the same set again when an edit of a blocker didn't change who is blocked.
  return old && old.size === ids.size && [...ids].every(id => old.has(id)) ? old : ids
})

export async function addRelation(taskId: number, relatedId: number, kind: RelationKind | 'blocked_by') {
  try {
    const r = await post<TaskRelation>(`/tasks/${taskId}/relations`, { related_id: relatedId, kind })
    data.value = { ...data.value, relations: [...(data.value.relations ?? []).filter(x => x.id !== r.id), r] }
    return r
  } catch (e) { fail(e) }
}
export async function removeRelation(id: number) {
  const before = data.value.relations ?? []
  const removed = before.filter(r => r.id === id)
  data.value = { ...data.value, relations: before.filter(r => r.id !== id) }
  try { await del(`/relations/${id}`) } catch (e) {
    data.value = { ...data.value, relations: [...(data.value.relations ?? []).filter(r => r.id !== id), ...removed] }
    fail(e)
  }
}
