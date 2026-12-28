import { reactive, ref } from 'vue'
import { toast } from 'vue-sonner'
import { del, get, post, put } from '@/lib/api'
import { addDays, taskKey, todayISO } from '@/lib/meta'
import { clampTitle, isTempId } from '@/lib/optimisticCreate'
import { endOfSubtasks, nestBlocker, positionAfterParent } from '@/lib/reparent'
import { descriptionLoaded } from '@/lib/taskDescription'
import type { FieldValue, Priority, Status, Task } from '@/lib/types'
import { onServerEvent } from '@/stores/realtime'
import { clearSelection } from '@/components/views/selection'
import { addRelation, removeRelation } from '@/stores/states'
import { applyRemoteTask, canEditProject, canEditTask, createTask, data, offerUndo, peekTaskId, project, refresh, taskById, updateTask } from '@/stores/workspace'

/*
 * Move / duplicate tasks, task templates, CSV/JSON export + CSV import (docs/openapi.yml → "Move, duplicate,
 * templates, import / export"). Kept out of stores/workspace.ts on purpose; it only builds on its exports.
 */
const fail = (e: unknown) => toast.error(e instanceof Error ? e.message : String(e))

// ---------- dialogs (mounted once in App.vue via TaskTransferDialogs.vue) ----------
/** Task ids waiting for a destination project (opens the "Move to project" picker). */
export const moveRequest = ref<number[] | null>(null)
/** Task waiting for a template name (opens the "Save as template" dialog). */
export const templateRequest = ref<number | null>(null)
/** Task waiting for a new parent (opens the "Make sub-task of…" picker). */
export const nestRequest = ref<number | null>(null)

/** Drops tasks I can't edit and sub-tasks whose parent is moving too (they follow their parent). */
function movable(ids: number[]) {
  const set = new Set(ids)
  return ids.filter(id => {
    const t = taskById.value.get(id)
    if (!t || !canEditTask(t)) return false
    for (let p = t.parent_id, n = 0; p != null && n < 32; n++) { if (set.has(p)) return false; p = taskById.value.get(p)?.parent_id ?? null }
    return true
  })
}
export function requestMove(ids: number[]) {
  const list = movable(ids)
  if (!list.length) { toast.error("You can't move these tasks"); return }
  moveRequest.value = list
}
export function requestSaveTemplate(taskId: number) { templateRequest.value = taskId }
export function requestNest(taskId: number) { nestRequest.value = taskId }

// ---------- sub-task <-> task ----------
const keyOf = (t: Task) => taskKey(t, project(t.project_id))
/**
 * Nests a task under another one of the same project (at the end of its sub-tasks). A relation between
 * the two (blocked by, related…) is superseded by the parent link and removed; Undo puts both back.
 */
export async function makeSubtask(childId: number, parentId: number) {
  const tasks = taskById.value
  const child = tasks.get(childId)
  const parent = tasks.get(parentId)
  if (!child || !parent || !canEditTask(child)) return
  const blocker = nestBlocker(tasks, childId, parentId)
  if (blocker) { toast.error(blocker); return }
  const before = { parent_id: child.parent_id, position: child.position }
  const links = (data.value.relations ?? []).filter(r =>
    (r.task_id === childId && r.related_id === parentId) || (r.task_id === parentId && r.related_id === childId))
  if (!await updateTask(childId, { parent_id: parentId, position: endOfSubtasks(tasks, parentId, childId) })) return
  await Promise.all(links.map(r => removeRelation(r.id)))
  offerUndo(`${keyOf(child)} is now a sub-task of ${keyOf(parent)}${links.length ? ' (relation removed)' : ''}`, async () => {
    await updateTask(childId, before)
    for (const r of links) await addRelation(r.task_id, r.related_id, r.kind)
  })
}
/** Turns a sub-task (at any depth) into a top-level task, placed right after the task it was nested in. */
export async function convertToTask(id: number) {
  const tasks = taskById.value
  const task = tasks.get(id)
  if (!task || task.parent_id == null || !canEditTask(task)) return
  let root = tasks.get(task.parent_id)
  for (let n = 0; root?.parent_id != null && n < 64; n++) root = tasks.get(root.parent_id) ?? root
  const before = { parent_id: task.parent_id, position: task.position }
  if (!await updateTask(id, { parent_id: null, position: root ? positionAfterParent(tasks, root) : task.position })) return
  offerUndo(`${keyOf(task)} is now a separate task`, () => updateTask(id, before))
}

/** Moves tasks (with their sub-tasks) into another project: state by category, properties by name. */
export async function moveTasks(ids: number[], projectId: number) {
  const list = movable(ids)
  const results = await Promise.all(list.map(id => updateTask(id, { project_id: projectId })))
  const moved = results.filter((t): t is Task => !!t)
  if (moved.length) {
    clearSelection()
    await refresh() // sub-tasks moved along with their parents
    toast.success(moved.length === 1 ? `Moved to ${project(projectId)?.name ?? 'project'}` : `Moved ${moved.length} tasks to ${project(projectId)?.name ?? 'project'}`)
  }
  return moved
}

export interface DuplicateResult { task: Task; subtasks: Task[] }
/** Copies a task (with its sub-tasks unless `includeSubtasks` is false) into the same or another project. */
export async function duplicateTask(id: number, opts: { projectId?: number; includeSubtasks?: boolean } = {}) {
  const src = taskById.value.get(id)
  if (!src || isTempId(id)) return
  // Optimistic: a placeholder of the copy (server rules: transfer.rs `duplicate`) until the copy exists.
  const target = opts.projectId ?? src.project_id
  const same = target === src.project_id
  let res: DuplicateResult | undefined
  const task = await createTask({
    project_id: target, parent_id: same ? src.parent_id : null, title: clampTitle(same ? `${src.title} (copy)` : src.title),
    description: src.description, priority: src.priority, assignee_id: src.assignee_id, label_ids: src.label_ids,
    start_date: src.start_date, due_date: src.due_date, status: src.status, ...(same && src.state_id != null ? { state_id: src.state_id } : {}),
    ...(same ? { fields: src.fields, estimate: src.estimate ?? null, cycle_id: src.cycle_id ?? null } : {}),
  }, async () => (res = await post<DuplicateResult>(`/tasks/${id}/duplicate`, { project_id: opts.projectId, include_subtasks: opts.includeSubtasks })).task,
  // Source description not loaded (snapshot): the placeholder carries its summary, which keeps the
  // description read-only until the copy exists — an early edit can't PATCH the copied text away.
  descriptionLoaded(src) ? undefined : { has_description: src.has_description, ...(src.checklist ? { checklist: src.checklist } : {}) })
  if (!task || !res) return
  for (const s of res.subtasks) applyRemoteTask(s)
  announceCreated(res, 'Duplicated as')
  return task
}
function announceCreated(res: DuplicateResult, verb: string) {
  const key = taskKey(res.task, project(res.task.project_id))
  toast.success(`${verb} ${key}`, { action: { label: 'Open', onClick: () => { peekTaskId.value = res.task.id } } })
}

// ---------- templates ----------
export interface TemplateSubtask { title: string; description: string; priority: Priority; status: Status }
export interface TemplatePayload {
  title: string; description: string; priority: Priority; status: Status
  assignee_id: number | null; label_ids: number[]; fields: Record<string, FieldValue>
  due_in_days: number | null; subtasks: TemplateSubtask[]
}
export interface TaskTemplate { id: number; project_id: number; name: string; payload: TemplatePayload; created_by: number | null; created_at: string }
export const blankPayload = (): TemplatePayload => ({
  title: '', description: '', priority: 'none', status: 'todo', assignee_id: null, label_ids: [], fields: {}, due_in_days: null, subtasks: [],
})

const cache = reactive(new Map<number, TaskTemplate[]>())
const loading = new Map<number, Promise<void>>()
const stale = new Set<number>()
/** Templates of a project (editors only; call `loadTemplates` to fill/refresh). */
export const templatesFor = (projectId: number | null | undefined): TaskTemplate[] => (projectId == null ? [] : cache.get(projectId) ?? [])
export function loadTemplates(projectId: number): Promise<void> {
  if (!canEditProject(projectId)) return Promise.resolve()
  const running = loading.get(projectId)
  if (running) { stale.add(projectId); return running } // it may have read the list before the change: goes again
  const load = (async () => {
    do {
      stale.delete(projectId)
      try { cache.set(projectId, await get<TaskTemplate[]>(`/projects/${projectId}/templates`)) }
      catch { /* no access / offline: keep what we have */ }
    } while (stale.has(projectId))
  })().finally(() => { loading.delete(projectId) })
  loading.set(projectId, load)
  return load
}
let reloadTimer: ReturnType<typeof setTimeout> | undefined
onServerEvent(m => {
  if (m.type !== 'template_changed' || m.project_id == null || !cache.has(m.project_id)) return
  const id = m.project_id
  clearTimeout(reloadTimer)
  reloadTimer = setTimeout(() => loadTemplates(id), 100)
})

export async function saveTemplateFromTask(taskId: number, name: string, includeSubtasks: boolean) {
  const task = taskById.value.get(taskId)
  if (!task) return
  try {
    const t = await post<TaskTemplate>(`/projects/${task.project_id}/templates`, { name, task_id: taskId, include_subtasks: includeSubtasks })
    await loadTemplates(task.project_id)
    toast.success(`Saved template "${t.name}"`)
    return t
  } catch (e) { fail(e) }
}
export async function createTemplate(projectId: number, name: string, payload: TemplatePayload) {
  try { const t = await post<TaskTemplate>(`/projects/${projectId}/templates`, { name, payload }); await loadTemplates(projectId); return t } catch (e) { fail(e) }
}
export async function updateTemplate(t: TaskTemplate, changes: { name?: string; payload?: TemplatePayload }) {
  try { const r = await put<TaskTemplate>(`/templates/${t.id}`, changes); await loadTemplates(t.project_id); return r } catch (e) { fail(e) }
}
export async function deleteTemplate(t: TaskTemplate) {
  try { await del(`/templates/${t.id}`); await loadTemplates(t.project_id); return true } catch (e) { fail(e); return false }
}
/** Creates a task (+ sub-tasks) from a template and opens it. */
export async function useTemplate(t: TaskTemplate, title?: string) {
  // Optimistic: the placeholder opens at once (server rules: templates.rs `use_template`); sub-tasks follow.
  const p = t.payload
  let res: DuplicateResult | undefined
  const created = createTask({
    project_id: t.project_id, title: title?.trim() || p.title.trim() || t.name, description: p.description, priority: p.priority, status: p.status,
    assignee_id: p.assignee_id, label_ids: p.label_ids, due_date: p.due_in_days != null ? addDays(todayISO(), p.due_in_days) : null,
  }, async () => (res = await post<DuplicateResult>(`/templates/${t.id}/use`, { title })).task)
  peekTaskId.value = created.tempId // follows the swap to the real id
  const task = await created
  if (!task || !res) return
  for (const s of res.subtasks) applyRemoteTask(s)
  announceCreated(res, 'Created')
  return task
}

// ---------- export / import ----------
/** Downloads the project's tasks (server sets Content-Disposition: attachment; same-origin cookie auth). */
export function exportProject(projectId: number, format: 'csv' | 'json') {
  const a = document.createElement('a')
  a.href = `/api/projects/${projectId}/export?format=${format}`
  a.rel = 'noopener'
  document.body.appendChild(a)
  a.click()
  a.remove()
}

export interface ImportMapping {
  title?: number | null; description?: number | null; status?: number | null; priority?: number | null
  assignee?: number | null; start_date?: number | null; due_date?: number | null; labels?: number | null
  fields: Record<string, number>
}
export interface ImportReport {
  columns: string[]; sample: string[][]; suggested: ImportMapping
  total: number; created: number; skipped: number; labels_created: number; dry_run: boolean
  errors: { row: number; message: string }[]
}
/** Without a mapping: parse only (columns, sample, suggested mapping). With one: validate (`dryRun`) or import. */
export function importCsv(projectId: number, csv: string, opts: { mapping?: ImportMapping; dryRun?: boolean; createLabels?: boolean } = {}) {
  return post<ImportReport>(`/projects/${projectId}/import`, { csv, mapping: opts.mapping, dry_run: !!opts.dryRun, create_labels: !!opts.createLabels })
}
