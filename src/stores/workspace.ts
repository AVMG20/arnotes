import { computed, reactive, ref, shallowReactive, shallowRef, toRaw, watch } from 'vue'
import { toast } from 'vue-sonner'
import { ApiError, api, del, get, patch, post, put } from '@/lib/api'
import { isClosed, statusOfCategory } from '@/lib/meta'
import { descriptionLoaded, keepLoadedDescriptions, withDescription } from '@/lib/taskDescription'
import { clampTitle, createsUnder, isTempId, matchesPending, mergePatch, mergeSnapshot, swapTemp, tempTask } from '@/lib/optimisticCreate'
import { orderedProperties } from '@/lib/propertyOrder'
import { layoutPrefs, sameLayout, sidebarLayout, toggleFavorite, type SidebarLayout } from '@/lib/sidebarOrder'
import { connectRealtime, disconnectRealtime } from '@/stores/realtime'
import type {
  ArchivedProject, Field, FieldKind, FieldOption, Filters, GroupBy, Group, Label, Member, PendingInvite, Project, ProjectMember, ProjectPref, ProjectRole, Route,
  Task, TaskCreate, TaskPatch, ViewKind, Workspace,
} from '@/lib/types'

/*
 * One app-wide store. Snapshots from GET /workspace replace `data` wholesale (shallowRef);
 * task edits are applied optimistically and then reconciled with the server response.
 */
const empty = (): Workspace => ({ group: { id: 0, name: '', role: 'Member' }, projects: [], members: [], tasks: [], labels: [], fields: [], project_members: [] })

export const data = shallowRef<Workspace>(empty())
export const me = ref<Member | null>(null)
/** May open the instance admin page (#/admin; server: ARNOTES_ADMIN_EMAILS, else the first account). */
export const instanceAdmin = ref(false)
export const groups = ref<Group[]>([])
export const authReady = ref(false)
export const loading = ref(true)
export const noWorkspace = ref(false)
export const loadError = ref('')
export const connected = ref(false)
export const peekTaskId = ref<number | null>(null)
export const commandOpen = ref(false)
/** Set by views / buttons: opens the quick-create dialog with these defaults. */
export const createDraft = ref<Partial<TaskCreate> | null>(null)

// ---------- theme ----------
export { dark, themeMode } from '@/lib/theme'  // light / dark / system: see lib/theme.ts

function readPref(key: string, fallback: string) { try { return localStorage.getItem(key) ?? fallback } catch { return fallback } }
function writePref(key: string, value: string) { try { localStorage.setItem(key, value) } catch { /* private mode */ } }

// ---------- route (hash based: #/p/3/board, #/inbox, ...) ----------
export const route = ref<Route>(parseHash())
function parseHash(): Route {
  const parts = location.hash.replace(/^#\/?/, '').split('?')[0].split('/').filter(Boolean)
  if (parts[0] === 'p' && parts[1]) {
    const projectId = Number(parts[1])
    if (parts[2] === 'settings') return { name: 'project-settings', projectId, ...(parts[3] ? { tab: parts[3] } : {}) }
    if (parts[2] === 'cycles') return { name: 'cycles', projectId, ...(Number(parts[3]) > 0 ? { cycleId: Number(parts[3]) } : {}) }
    const view = (['list', 'board', 'table', 'calendar', 'timeline'].includes(parts[2]) ? parts[2] : readPref('arnotes-view', 'list')) as ViewKind
    return { name: 'project', projectId, view }
  }
  if (parts[0] === 'my-tasks') return { name: 'home' } // old My tasks links (the page is gone: Home's My work is the list)
  if (parts[0] === 'members') return { name: 'members' }
  if (parts[0] === 'settings') return { name: 'settings' }
  if (parts[0] === 'inbox') return { name: 'inbox' }
  if (parts[0] === 'profile') return { name: 'profile' }
  if (parts[0] === 'admin') return { name: 'admin' }
  if (parts[0] === 'notes') {
    if (parts[1] === 'trash') return { name: 'notes', trash: true }
    const noteId = Number(parts[1])
    return { name: 'notes', noteId: noteId > 0 ? noteId : null }
  }
  return { name: 'home' }
}
function routeHash(r: Route) {
  switch (r.name) {
    case 'project': return `#/p/${r.projectId}/${r.view}`
    case 'project-settings': return `#/p/${r.projectId}/settings${r.tab ? `/${r.tab}` : ''}`
    case 'cycles': return `#/p/${r.projectId}/cycles${r.cycleId ? `/${r.cycleId}` : ''}`
    case 'home': return '#/'
    case 'notes': return r.trash ? '#/notes/trash' : r.noteId ? `#/notes/${r.noteId}` : '#/notes'
    default: return `#/${r.name}`
  }
}
/** Full hash incl. the open task panel (`?task=12`) so task links are shareable. */
const fullHash = (r: Route) => `${routeHash(r)}${peekTaskId.value ? `?task=${peekTaskId.value}` : ''}`
function hashTask() {
  const id = Number(new URLSearchParams(location.hash.split('?')[1] ?? '').get('task'))
  return id > 0 ? id : null
}
peekTaskId.value = hashTask()
export function navigate(r: Route) {
  route.value = r
  if (r.name === 'project') writePref('arnotes-view', r.view)
  if (location.hash !== fullHash(r)) history.pushState(null, '', fullHash(r))
}
/*
 * Task panel ↔ history: opening a task pushes an entry, so Back closes the panel (or returns to the parent
 * after opening a sub-task); closing unwinds the entries the panel pushed, so Back then leaves the page.
 * `history.state.peek` counts the panel entries stacked on a task-less entry (0 = nothing to unwind).
 */
const peekDepth = () => (history.state as { peek?: number } | null)?.peek ?? 0
let peekStepping = false
/** Swaps the open task without a history entry (prev/next and j/k stepping through a list). */
export function stepTask(id: number) {
  if (peekTaskId.value === id) return // no change, no watcher run: the flag would leak into the next open
  peekStepping = true
  peekTaskId.value = id
}
watch(peekTaskId, (id, old) => {
  const stepping = peekStepping
  peekStepping = false
  const hash = fullHash(route.value)
  if (location.hash === hash) return // navigate() or popstate already wrote it
  const depth = peekDepth()
  if (id == null) {
    if (depth > 0) history.go(-depth)
    else history.replaceState({ peek: 0 }, '', hash)
  } else if (stepping && old != null) history.replaceState(history.state, '', hash)
  else history.pushState({ peek: old == null ? 1 : depth > 0 ? depth + 1 : 0 }, '', hash)
})
// A fresh landing on a task link gets a task-less entry underneath, so Back closes the panel first.
if (peekTaskId.value != null && history.state == null) {
  history.replaceState({ peek: 0 }, '', routeHash(route.value))
  history.pushState({ peek: 1 }, '', fullHash(route.value))
}
window.addEventListener('popstate', () => {
  route.value = parseHash()
  peekTaskId.value = hashTask()
  // A typed / pasted link (`#/p/3?task=12`, no view) gets its canonical hash in place: otherwise the
  // watcher pushes a second entry, and closing the panel goes back to the link, which reopens it.
  // (Only with a task open: other hashes, e.g. #/login, are left alone.)
  if (peekTaskId.value != null && location.hash !== fullHash(route.value)) history.replaceState(history.state, '', fullHash(route.value))
})
/** Shareable URL for a task: opens its panel over its project, in the reader's own preferred view (no view in the link). */
export const taskUrl = (task: { id: number; project_id: number }) => `${location.origin}/#/p/${task.project_id}?task=${task.id}`
/** Opens a task's project (in my preferred view) with the task panel on top. */
export function openTaskInProject(task: { id: number; project_id: number }) {
  peekTaskId.value = task.id
  openProject(task.project_id)
}
export const openProject = (projectId: number, view?: ViewKind) =>
  navigate({ name: 'project', projectId, view: view ?? (readPref('arnotes-view', 'list') as ViewKind) })

// ---------- derived ----------
export const role = computed(() => data.value.group.role)
export const isAdmin = computed(() => role.value === 'Admin')
/** Workspace setting (Settings → Features): Done button in the task panel header, on by default. */
export const doneButtonEnabled = computed(() => data.value.group.done_button !== false)
/** Workspace Admin/Member ("employee"): may create projects and labels. */
export const isEmployee = computed(() => role.value === 'Admin' || role.value === 'Member')
export const activeProjectId = computed(() => 'projectId' in route.value ? route.value.projectId : null)
export const activeProject = computed(() => data.value.projects.find(p => p.id === activeProjectId.value) ?? null)
/** Does a project use Cycles (Project settings → Properties → Cycle; off by default)? */
export const cyclesEnabledFor = (projectId: number | null | undefined) => data.value.projects.some(p => p.id === projectId && p.cycles_enabled === true)
/** The open project uses Cycles (false outside a project). */
export const cyclesEnabled = computed(() => activeProject.value?.cycles_enabled === true)

// ---------- project access (see docs/openapi.yml "Project access") ----------
const ROLE_RANK: Record<ProjectRole, number> = { viewer: 0, editor: 1, admin: 2 }
const myProjectRoles = computed(() => new Map(data.value.project_members.filter(pm => pm.member_id === me.value?.id).map(pm => [pm.project_id, pm.role])))
/** My effective role on a project: workspace Admin → admin, Clients never above viewer, null = no access. */
export function projectRole(projectId: number | null | undefined): ProjectRole | null {
  if (projectId == null || !projectById.value.has(projectId)) return null
  if (role.value === 'Admin') return 'admin'
  const r = myProjectRoles.value.get(projectId) ?? null
  return r && role.value === 'Client' ? 'viewer' : r
}
export function canEditProject(projectId: number | null | undefined) {
  const r = projectRole(projectId)
  return r !== null && ROLE_RANK[r] >= ROLE_RANK.editor
}
export const canAdminProject = (projectId: number | null | undefined) => projectRole(projectId) === 'admin'
/** For panels showing tasks from any project (TaskPeek, Inbox, Home). */
export const canEditTask = (task: { project_id: number } | null | undefined) => !!task && canEditProject(task.project_id)
/** "Can edit in the current context": project routes → editor+ on the active project; elsewhere → workspace Admin/Member. */
export const canEdit = computed(() => (activeProjectId.value != null ? canEditProject(activeProjectId.value) : isEmployee.value))
/** Explicit access rows of a project (workspace Admins have implicit access and may be absent). */
export const projectMembers = (projectId: number | null | undefined): ProjectMember[] =>
  data.value.project_members.filter(pm => pm.project_id === projectId)
/** Can this workspace member see the project? (for assignee / person pickers) */
export function memberHasAccess(memberId: number, projectId: number | null | undefined) {
  if (projectId == null) return true
  if (memberById.value.get(memberId)?.role === 'Admin') return true
  return data.value.project_members.some(pm => pm.project_id === projectId && pm.member_id === memberId)
}
/** Projects I can create tasks in. */
export const editableProjects = computed(() => data.value.projects.filter(p => canEditProject(p.id)))
/** True when some non-Client workspace member can't see the project (e.g. for a lock icon in the sidebar). */
export const projectRestricted = (projectId: number) =>
  data.value.members.some(m => m.role !== 'Client' && !m.agent && !memberHasAccess(m.id, projectId))

export const projectById = computed(() => new Map(data.value.projects.map(p => [p.id, p])))
export const memberById = computed(() => new Map(data.value.members.map(m => [m.id, m])))
/** Members for people lists and pickers: everyone except hidden agents (memberById keeps them, for authorship). */
export const people = computed(() => data.value.members.filter(m => !m.hidden))
/** `people` plus hidden agents that still hold tasks in the open project: for grouping and filtering by assignee. */
export const assigneePeople = computed(() => {
  const assigned = new Set(data.value.tasks.filter(t => t.project_id === activeProjectId.value).map(t => t.assignee_id))
  return data.value.members.filter(m => !m.hidden || assigned.has(m.id))
})
export const labelById = computed(() => new Map(data.value.labels.map(l => [l.id, l])))
/*
 * Task index, kept in step with `data.value.tasks` incrementally: a realtime upsert of one task sets
 * one key (readers of other ids don't re-run) instead of rebuilding a 20k-entry Map; `taskIndex`
 * finds a task's array slot in O(1) for replaceTask.
 */
const taskMap = shallowReactive(new Map<number, Task>())
const taskIndex = new Map<number, number>()
function syncTaskIndex(tasks: Task[]) {
  const raw = toRaw(taskMap)
  for (let i = 0; i < tasks.length; i++) {
    const t = tasks[i]
    if (taskIndex.get(t.id) !== i) taskIndex.set(t.id, i)
    if (raw.get(t.id) !== t) taskMap.set(t.id, t)
  }
  if (taskIndex.size > tasks.length) {
    for (const [id, i] of taskIndex) if (tasks[i]?.id !== id) { taskIndex.delete(id); taskMap.delete(id) }
  }
}
watch(() => data.value.tasks, syncTaskIndex, { flush: 'sync', immediate: true })
export const taskById = computed<ReadonlyMap<number, Task>>(() => taskMap)
export const project = (id: number | null | undefined) => (id == null ? undefined : projectById.value.get(id))
export const member = (id: number | null | undefined) => (id == null ? undefined : memberById.value.get(id))
export const label = (id: number) => labelById.value.get(id)
export const fieldsFor = (projectId: number | null | undefined) =>
  data.value.fields.filter(f => f.project_id === projectId).sort((a, b) => a.position - b.position || a.id - b.id)
/** Sub-tasks per parent, built once per change (cards ask for every task's sub-tasks on each render). */
const childrenByParent = computed(() => {
  const map = new Map<number, Task[]>()
  for (const t of data.value.tasks) if (t.parent_id != null) { const list = map.get(t.parent_id); if (list) list.push(t); else map.set(t.parent_id, [t]) }
  for (const list of map.values()) list.sort((a, b) => a.position - b.position || a.id - b.id)
  return map
})
export const subtasksOf = (taskId: number): Task[] => childrenByParent.value.get(taskId)?.slice() ?? []

// ---------- filters & display (per session, shared by all views) ----------
export const filters = reactive<Filters>({ search: '', statuses: [], states: [], cycles: [], priorities: [], assignees: [], labels: [], showCompleted: true, showSubtasks: false })
export const groupBy = ref<GroupBy>((readPref('arnotes-group', 'status') as GroupBy))
watch(groupBy, v => writePref('arnotes-group', v))
/**
 * The grouping the open project's views use: "group by cycle" falls back to status in a project without
 * Cycles. `groupBy` itself (global, remembered) is left alone, so a project with Cycles gets it back.
 */
export const viewGroupBy = computed<GroupBy>(() => (groupBy.value === 'cycle' && !cyclesEnabled.value ? 'status' : groupBy.value))
// A project without Cycles: a cycle filter must not linger (only on a loaded project page).
watch([activeProject, cyclesEnabled, () => filters.cycles?.length], () => {
  if (activeProject.value && !cyclesEnabled.value && filters.cycles?.length) filters.cycles = []
}, { immediate: true })
export const filtersActive = computed(() => !!(filters.search || filters.statuses.length || filters.states?.length || filters.cycles?.length || filters.priorities.length || filters.assignees.length || filters.labels.length || !filters.showCompleted))
export function clearFilters() {
  Object.assign(filters, { search: '', statuses: [], states: [], cycles: [], priorities: [], assignees: [], labels: [], showCompleted: true })
}
export function applyFilters(tasks: Task[]) {
  const q = filters.search.trim().toLowerCase()
  return tasks.filter(t =>
    (filters.showSubtasks || t.parent_id === null) &&
    (filters.showCompleted || !isClosed(t.status)) &&
    (!filters.statuses.length || filters.statuses.includes(t.status)) &&
    (!filters.states?.length || (t.state_id != null && filters.states.includes(t.state_id))) &&
    (!filters.cycles?.length || filters.cycles.includes(t.cycle_id ?? null)) &&
    (!filters.priorities.length || filters.priorities.includes(t.priority)) &&
    (!filters.assignees.length || filters.assignees.includes(t.assignee_id)) &&
    (!filters.labels.length || t.label_ids.some(id => filters.labels.includes(id))) &&
    (!q || t.title.toLowerCase().includes(q)),
  ).sort((a, b) => a.position - b.position || a.id - b.id)
}
/** Filtered tasks of the active project — what every project view renders. */
export const viewTasks = computed(() => applyFilters(data.value.tasks.filter(t => t.project_id === activeProjectId.value)))

// ---------- loading ----------
function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

export async function refresh() {
  try {
    const snapshot = await get<Workspace>('/workspace')
    // Creates in flight: keep their placeholders, hold back their server copies (lib/optimisticCreate.ts).
    const merged = mergeSnapshot(snapshot.tasks, data.value.tasks, [...pendingCreates.values()].map(p => p.input), me.value?.id ?? null)
    for (const t of merged.held) heldTasks.set(t.id, t)
    // Descriptions aren't in the snapshot (lib/taskDescription.ts): keep the ones already loaded.
    data.value = { ...snapshot, tasks: keepLoadedDescriptions(merged.tasks, data.value.tasks), project_members: snapshot.project_members ?? [] }
    noWorkspace.value = false
    loadError.value = ''
  } catch (e) {
    if (e instanceof ApiError && e.status === 409) noWorkspace.value = true
    else if (e instanceof ApiError && e.status === 401) me.value = null
    else loadError.value = (e as Error).message
  } finally { loading.value = false }
}
export async function loadGroups() {
  const result = await get<{ groups: Group[]; active_group_id: number | null }>('/groups')
  groups.value = result.groups
}
export async function boot() {
  try {
    const session = await get<{ member: Member | null; instance_admin?: boolean }>('/auth/me')
    me.value = session.member
    instanceAdmin.value = !!session.instance_admin
    if (session.member) await afterSignIn()
  } catch (e) { loadError.value = (e as Error).message }
  finally { authReady.value = true; loading.value = false }
}
async function afterSignIn() {
  loading.value = true
  await Promise.all([refresh(), loadGroups().catch(() => {})])
  connectRealtime()
}
export async function signIn(email: string, password: string) {
  const session = await post<{ member: Member; instance_admin?: boolean }>('/auth/login', { email, password })
  me.value = session.member
  instanceAdmin.value = !!session.instance_admin
  await afterSignIn()
}
export async function register(name: string, email: string, password: string) {
  // Invite-only instances (ARNOTES_ALLOW_SIGNUP=0) accept a registration that carries a valid invite token.
  let invite: string | null = null
  try { invite = sessionStorage.getItem('arnotes-invite') } catch { /* storage blocked */ }
  const session = await post<{ member: Member; instance_admin?: boolean }>('/auth/register', { name, email, password, invite })
  me.value = session.member
  instanceAdmin.value = !!session.instance_admin
  await afterSignIn()
}
export async function signOut() {
  await post('/auth/logout').catch(() => {})
  disconnectRealtime()
  me.value = null
  instanceAdmin.value = false
  data.value = empty()
  peekTaskId.value = null
}

// ---------- workspaces ----------
export async function createGroup(name: string) {
  try { await post<Group>('/groups', { name }); await switchReload() } catch (e) { fail(e) }
}
export async function switchGroup(id: number) {
  // A failed switch usually means the workspace was deleted or I was removed while I was elsewhere
  // (realtime events only reach sockets of the active workspace): refresh the switcher's list.
  try { await post(`/groups/${id}/activate`); await switchReload(); navigate({ name: 'home' }) } catch (e) { fail(e); void loadGroups().catch(() => {}) }
}
async function switchReload() {
  peekTaskId.value = null
  await Promise.all([refresh(), loadGroups()])
  disconnectRealtime(); connectRealtime()
}
export async function renameGroup(name: string) {
  try { await put(`/groups/${data.value.group.id}`, { name }); await Promise.all([refresh(), loadGroups()]); toast.success('Workspace renamed') } catch (e) { fail(e) }
}
/** Turns Cycles on/off for one project (project admin); optimistic, rolled back on failure. */
export async function setCyclesEnabled(projectId: number, on: boolean) {
  const apply = (cycles_enabled: boolean) => { data.value = { ...data.value, projects: data.value.projects.map(p => (p.id === projectId ? { ...p, cycles_enabled } : p)) } }
  apply(on)
  try { await put(`/projects/${projectId}/cycles-enabled`, { enabled: on }) } catch (e) { apply(!on); fail(e) }
}
export async function setDoneButtonEnabled(on: boolean) {
  try { await put(`/groups/${data.value.group.id}`, { done_button: on }); await Promise.all([refresh(), loadGroups()]) } catch (e) { fail(e) }
}
export async function createInvite(email?: string) {
  return post<{ token: string; email: string | null; expires_at: string; invite_url: string }>(`/groups/${data.value.group.id}/invites`, { email: email || null })
}
export const listInvites = () => get<PendingInvite[]>(`/groups/${data.value.group.id}/invites`)
export const revokeInvite = (inviteId: number) => del(`/groups/${data.value.group.id}/invites/${inviteId}`)

/** I left / the workspace was deleted: the server already made another workspace active (or none). */
async function afterWorkspaceGone() {
  await switchReload()
  if (noWorkspace.value) data.value = empty()
  navigate({ name: 'home' })
}
const departing = new Set<number>()
export async function leaveWorkspace() {
  const { id, name } = data.value.group
  departing.add(id)
  try { await post(`/groups/${id}/leave`); toast.success(`You left "${name}"`); await afterWorkspaceGone() } catch (e) { departing.delete(id); fail(e) }
}
/** Admins; the server requires the exact workspace name. Resolves true when deleted. */
export async function deleteWorkspace(typedName: string) {
  const { id, name } = data.value.group
  departing.add(id)
  try { await api(`/groups/${id}`, { method: 'DELETE', json: { name: typedName } }); toast.success(`Workspace "${name}" deleted`); await afterWorkspaceGone(); return true } catch (e) { departing.delete(id); fail(e); return false }
}
/** Realtime `group_deleted`: another admin deleted a workspace (mine, or one I only listed). */
export function onWorkspaceDeleted(groupId: number) {
  if (departing.has(groupId)) return // my own leave/delete is already switching
  if (groupId !== data.value.group.id) { void loadGroups().catch(() => {}); return }
  toast(`"${data.value.group.name}" was deleted`)
  void afterWorkspaceGone()
}

// ---------- tasks ----------
function replaceTask(task: Task) {
  const tasks = data.value.tasks.slice()
  const i = taskIndex.get(task.id)
  if (i !== undefined && tasks[i]?.id === task.id) tasks[i] = task
  else tasks.push(task)
  data.value = { ...data.value, tasks }
}
/*
 * Optimistic creates (pure rules: lib/optimisticCreate.ts). A placeholder with a negative id shows at
 * once; the POST's answer replaces it (same place, open panel / selection follow the id). Edits to a
 * placeholder are applied locally and replayed as one PATCH on the real id; deleting it deletes the
 * real task once it exists. My own `task_changed` echo (or a snapshot row) that looks like a pending
 * create is held back until the POST answers, so the task never shows twice.
 */
interface PendingCreate { input: TaskCreate; patch: TaskPatch | null; deleted: boolean; replay?: Promise<Task | undefined>; done?: Promise<Task | undefined> }
const pendingCreates = new Map<number, PendingCreate>()
/** Placeholder id → server id, for late callers (a description saved on blur after the swap). */
const resolvedTemp = new Map<number, number>()
const tempOfReal = new Map<number, number>()
const heldTasks = new Map<number, Task>()
/** Tasks deleted (realtime) while creates were in flight: a POST answering with one of them must not re-add it. */
const removedWhileCreating = new Set<number>()
let tempSeq = 0
/** Tasks created in this session (placeholder ids, then real ids): views keep them visible past their render cap. */
export const createdHere = shallowRef(new Set<number>())
function swapCreated(from: number, to: number | null) {
  const next = new Set(createdHere.value)
  next.delete(from)
  if (to != null) next.add(to)
  createdHere.value = next
}
const idSwapListeners = new Set<(tempId: number, realId: number) => void>()
/** Called when a placeholder becomes the server task (e.g. views/selection.ts swaps selected ids). */
export function onTaskIdSwap(fn: (tempId: number, realId: number) => void) { idSwapListeners.add(fn); return () => { idSwapListeners.delete(fn) } }
/** The placeholder id a server task replaced in this session, if any (stable keys across the swap). */
export const tempIdOf = (id: number) => tempOfReal.get(id)
/** When I last completed a task here: its status icon pops, also where the row moved (grouped views remount it). */
const completedAt = new Map<number, number>()
const COMPLETE_POP_MS = 600
function markCompleted(id: number) {
  const now = performance.now()
  for (const [k, t] of completedAt) if (now - t >= COMPLETE_POP_MS) completedAt.delete(k)
  completedAt.set(id, now)
}
/** I completed `id` a moment ago, and not as part of a bulk change (more than 8 at once stay quiet). */
export const justCompleted = (id: number) => completedAt.size <= 8 && performance.now() - (completedAt.get(id) ?? -Infinity) < COMPLETE_POP_MS
/** When each placeholder was made (performance.now()), for the "just created" row flash. */
const createdAt = new Map<number, number>()
/** A task I created in the last moment (placeholder or its server copy): rows flash once where it landed (style.css `.row-fresh`). */
const FRESH_MS = 1500
export const isFreshTask = (id: number) => {
  const t = createdAt.get(tempIdOf(id) ?? id)
  return t != null && performance.now() - t < FRESH_MS
}
/** True while `id` is a placeholder whose POST hasn't answered (no comments, uploads, relations yet). */
export const isPendingTask = (id: number | null | undefined) => id != null && pendingCreates.has(id)
/** The server id of a placeholder that has been swapped; any other id unchanged. */
export const realIdOf = (id: number) => resolvedTemp.get(id) ?? id

function releaseHeld() {
  if (!pendingCreates.size) removedWhileCreating.clear()
  const pending = [...pendingCreates.values()].map(p => p.input)
  for (const [id, task] of heldTasks) {
    if (pending.some(p => matchesPending(task, p, me.value?.id ?? null))) continue
    heldTasks.delete(id)
    const current = taskById.value.get(id)
    if (!current || current.updated_at < task.updated_at) replaceTask(task)
  }
}
function settleCreate(tempId: number, server: Task) {
  const entry = pendingCreates.get(tempId)
  pendingCreates.delete(tempId)
  const held = heldTasks.get(server.id)
  heldTasks.delete(server.id)
  const real = held && held.updated_at > server.updated_at ? held : server
  const removedRemotely = removedWhileCreating.has(server.id)
  if (entry?.deleted || removedRemotely) {
    data.value = { ...data.value, tasks: data.value.tasks.filter(t => t.id !== tempId && t.id !== server.id) }
    if (!removedRemotely) del(`/tasks/${server.id}`).catch(fail)
    if (entry) entry.deleted = true
    if (peekTaskId.value === tempId) peekTaskId.value = null
    swapCreated(tempId, null)
  } else {
    resolvedTemp.set(tempId, server.id)
    tempOfReal.set(server.id, tempId)
    data.value = { ...data.value, tasks: swapTemp(data.value.tasks, tempId, real) }
    if (peekTaskId.value === tempId) stepTask(server.id)
    swapCreated(tempId, server.id)
    for (const fn of idSwapListeners) { try { fn(tempId, server.id) } catch (e) { console.error(e) } }
    if (entry?.patch) entry.replay = updateTask(server.id, entry.patch)
  }
  releaseHeld()
}
function dropCreate(tempId: number) {
  pendingCreates.delete(tempId)
  swapCreated(tempId, null)
  data.value = { ...data.value, tasks: data.value.tasks.filter(t => t.id !== tempId) }
  if (peekTaskId.value === tempId) peekTaskId.value = null
  releaseHeld()
}
/**
 * Creates a task optimistically; resolves to the server task (undefined after a failure toast).
 * `send` replaces the plain POST /tasks for other creating requests (duplicate, template), with
 * `input` describing the placeholder; `placeholder` overrides placeholder fields (e.g. a copy's
 * not-yet-loaded description summary, so its description can't be edited before the copy exists).
 */
export function createTask(input: TaskCreate, send?: (body: TaskCreate) => Promise<Task>, placeholder?: Partial<Task>): Promise<Task | undefined> & { tempId: number } {
  const tempId = --tempSeq
  input = { ...input, title: clampTitle(input.title.trim()) }
  replaceTask({ ...tempTask(tempId, input, { tasks: data.value.tasks, states: data.value.states ?? [], me: me.value?.id ?? null, now: new Date().toISOString().replace('T', ' ').slice(0, 19) }), ...placeholder })
  const entry: PendingCreate = { input, patch: null, deleted: false }
  pendingCreates.set(tempId, entry)
  createdHere.value = new Set(createdHere.value).add(tempId)
  const now = performance.now()
  for (const [k, t] of createdAt) if (now - t >= FRESH_MS) createdAt.delete(k)
  createdAt.set(tempId, now)
  entry.done = (async () => {
    try {
      let body = input
      // A sub-task of a placeholder waits for its parent's real id.
      if (isTempId(input.parent_id)) {
        const parentEntry = pendingCreates.get(input.parent_id)
        const parent = resolvedTemp.get(input.parent_id) ?? (await parentEntry?.done)?.id
        if (parent == null && parentEntry?.deleted) { dropCreate(tempId); return }
        if (parent == null) throw new Error('The parent task could not be created')
        body = { ...input, parent_id: parent }
        entry.input = body
      }
      const task = await (send ? send(body) : post<Task>('/tasks', body))
      settleCreate(tempId, task)
      return entry.deleted ? undefined : task
    } catch (e) { dropCreate(tempId); if (!entry.deleted) fail(e) } // a removed placeholder's failure is moot
  })()
  return Object.assign(entry.done, { tempId })
}
// In-flight PATCHes per task: realtime payloads for these tasks must not clobber optimistic state.
const pendingPatches = new Map<number, number>()
const remoteWhilePending = new Set<number>()
/** `before` with a PATCH applied locally (custom fields merge; status and workflow state follow each other). */
function withChanges(before: Task, changes: TaskPatch): Task {
  let optimistic: Task = { ...before, ...changes, fields: changes.fields ? { ...before.fields, ...changes.fields } : before.fields } as Task
  if (changes.description !== undefined) optimistic = withDescription(optimistic, changes.description)
  // Workflow states: status follows the state's category (stores/states.ts).
  const state = changes.state_id != null ? data.value.states?.find(s => s.id === changes.state_id) : undefined
  if (state) optimistic.status = statusOfCategory(state.category)
  else if (changes.status && changes.status !== before.status) {
    const first = (data.value.states ?? []).filter(s => s.project_id === optimistic.project_id && statusOfCategory(s.category) === changes.status)
      .sort((a, b) => a.position - b.position || a.id - b.id)[0]
    if (first) optimistic.state_id = first.id
  }
  return optimistic
}
export async function updateTask(id: number, changes: TaskPatch): Promise<Task | undefined> {
  id = realIdOf(id)
  const creating = pendingCreates.get(id)
  if (creating) {
    // Placeholder: show the edit now, send it as one PATCH once the task exists.
    creating.patch = mergePatch(creating.patch, changes)
    const before = taskById.value.get(id)
    if (before) replaceTask(withChanges(before, changes))
    return creating.done!.then(() => creating.replay)
  }
  const before = taskById.value.get(id)
  if (before) {
    const optimistic = withChanges(before, changes)
    replaceTask(optimistic)
    // Closing a task that still has open blockers: warn, don't block.
    if (!isClosed(before.status) && optimistic.status === 'done') {
      markCompleted(id)
      const blockers = (data.value.relations ?? []).filter(r => r.kind === 'blocks' && r.related_id === id)
        .map(r => taskById.value.get(r.task_id)).filter(t => t && !isClosed(t.status))
      if (blockers.length) toast.warning(`Completed while blocked by ${blockers.length} open task${blockers.length === 1 ? '' : 's'}`, { description: blockers.map(t => t!.title).slice(0, 3).join(', ') })
    }
  }
  pendingPatches.set(id, (pendingPatches.get(id) ?? 0) + 1)
  try {
    const task = await patch<Task>(`/tasks/${id}`, changes)
    replaceTask(task)
    return task
  } catch (e) {
    if (before) replaceTask(before)
    fail(e)
  } finally {
    const left = (pendingPatches.get(id) ?? 1) - 1
    if (left > 0) pendingPatches.set(id, left)
    else {
      pendingPatches.delete(id)
      // Someone else changed the task while our PATCH was in flight: fetch the merged truth.
      if (remoteWhilePending.delete(id)) queueRefresh()
    }
  }
}
/**
 * Apply a `task_changed` payload from the websocket without refetching. Own events (`mine`) are
 * only applied when strictly newer (another tab of mine); a late echo of my own PATCH is ignored,
 * and nothing overrides a task with an in-flight optimistic PATCH.
 */
export function applyRemoteTask(task: Task, mine = false) {
  // My echo of a create whose POST hasn't answered yet: hold it back (see createTask).
  if (heldTasks.has(task.id) || (mine && pendingCreates.size && !taskById.value.has(task.id)
    && [...pendingCreates.values()].some(p => matchesPending(task, p.input, me.value?.id ?? null)))) {
    const held = heldTasks.get(task.id)
    if (!held || held.updated_at <= task.updated_at) heldTasks.set(task.id, task)
    return
  }
  if (pendingPatches.has(task.id)) { if (!mine) remoteWhilePending.add(task.id); return }
  const current = taskById.value.get(task.id)
  if (current && (mine ? task.updated_at <= current.updated_at : task.updated_at < current.updated_at)) return
  replaceTask(task)
}
const descriptionLoads = new Map<number, Promise<void>>()
/**
 * Fetches a task's description (the snapshot leaves them out, lib/taskDescription.ts) — called by
 * the task panel. A newer server copy replaces the task; otherwise only the description is filled in.
 */
export function loadTaskDescription(id: number): Promise<void> {
  const running = descriptionLoads.get(id)
  if (running) return running
  const load = get<Task>(`/tasks/${id}`).then(full => {
    const cur = taskById.value.get(id)
    if (!cur || descriptionLoaded(cur)) return
    replaceTask(!pendingPatches.has(id) && full.updated_at >= cur.updated_at ? full : withDescription(cur, full.description))
  }).catch(fail).finally(() => descriptionLoads.delete(id))
  descriptionLoads.set(id, load)
  return load
}
export function removeRemoteTask(id: number) {
  heldTasks.delete(id) // a held echo of a create must not come back once the task is deleted
  if (pendingCreates.size) removedWhileCreating.add(id)
  const tasks = data.value.tasks
  if (tasks.some(t => t.id === id || t.parent_id === id)) data.value = { ...data.value, tasks: tasks.filter(t => t.id !== id && t.parent_id !== id) }
}
/** `silent`: skip the per-task toast — callers deleting many tasks at once show their own summary. */
export async function deleteTask(id: number, silent = false) {
  if (silent) return removeTasks([id])
  return deleteTasks([id])
}
/**
 * Deletes are soft (server trash, see trash.rs): tasks disappear optimistically, then one toast
 * offers "Undo" for 6 s (also Ctrl/Cmd+Z), which restores them. Returns the ids actually deleted.
 */
export async function deleteTasks(ids: number[]) {
  const title = ids.length === 1 ? taskById.value.get(ids[0])?.title : undefined
  const done = await removeTasks(ids)
  if (!done.length) return done
  offerUndo(done.length === 1 ? (title ? `Deleted "${title.length > 40 ? `${title.slice(0, 40)}…` : title}"` : 'Task deleted') : `Deleted ${done.length} tasks`,
    () => restoreTasks(done))
  return done
}
async function removeTasks(ids: number[]) {
  ids = ids.map(realIdOf)
  // Placeholders: gone now, the real task is deleted when its POST answers (no undo for those).
  const creating = ids.filter(id => pendingCreates.has(id))
  if (creating.length) ids = ids.filter(id => !pendingCreates.has(id))
  // Sub-task creates still in flight under a removed task go with it (lib/optimisticCreate.ts).
  const pendingInputs = new Map([...pendingCreates].map(([id, p]) => [id, p.input]))
  creating.push(...createsUnder(pendingInputs, new Set([...ids, ...creating])).filter(id => !creating.includes(id)))
  for (const id of creating) pendingCreates.get(id)!.deleted = true
  const gone = new Set([...ids, ...creating])
  const snapshot = data.value
  data.value = { ...snapshot, tasks: snapshot.tasks.filter(t => !gone.has(t.id) && !(t.parent_id != null && gone.has(t.parent_id))) }
  if (peekTaskId.value != null && gone.has(peekTaskId.value)) peekTaskId.value = null
  if (!ids.length) return []
  const results = await Promise.allSettled(ids.map(id => del(`/tasks/${id}`)))
  const failed = results.find((r): r is PromiseRejectedResult => r.status === 'rejected')
  if (failed) { fail(failed.reason); await refresh() }
  return ids.filter((_, i) => results[i].status === 'fulfilled')
}
/** Brings tasks back from the trash (with the sub-tasks deleted together with them). */
export async function restoreTasks(ids: number[]) {
  const results = await Promise.allSettled(ids.map(id => post<Task>(`/tasks/${id}/restore`)))
  for (const r of results) if (r.status === 'fulfilled') replaceTask(r.value)
  const failed = results.find((r): r is PromiseRejectedResult => r.status === 'rejected')
  if (failed) fail(failed.reason)
  else toast.success(ids.length === 1 ? 'Task restored' : `Restored ${ids.length} tasks`)
  queueRefresh() // sub-tasks restored alongside arrive via task_changed; refetch to be safe
}

// ---------- undo (toast action + Ctrl/Cmd+Z while the toast is up) ----------
const UNDO_MS = 6000
let pendingUndo: { run: () => unknown; until: number; toastId: string | number } | null = null
export function offerUndo(message: string, run: () => unknown) {
  const toastId = toast(message, { duration: UNDO_MS, action: { label: 'Undo', onClick: () => runUndo() } })
  pendingUndo = { run, until: Date.now() + UNDO_MS, toastId }
}
function runUndo() {
  const u = pendingUndo
  pendingUndo = null
  if (!u || Date.now() > u.until) return false
  toast.dismiss(u.toastId)
  u.run()
  return true
}
window.addEventListener('keydown', e => {
  if (!pendingUndo || e.shiftKey || e.altKey || !(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== 'z') return
  const el = e.target as HTMLElement | null
  if (el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))) return // native text undo
  if (runUndo()) e.preventDefault()
})
export function newTask(defaults: Partial<TaskCreate> = {}) {
  // Prefer the requested / active project when I may edit it, else my first editable project.
  const preferred = defaults.project_id ?? activeProjectId.value
  const projectId = canEditProject(preferred) ? preferred : editableProjects.value[0]?.id
  if (projectId == null) return
  createDraft.value = { ...defaults, project_id: projectId }
}

// ---------- projects ----------
type ProjectInput = Pick<Project, 'name' | 'description' | 'color' | 'icon'> & { identifier?: string; lead_id?: number | null }
/** Creates a project (creator becomes its admin) and optionally grants `invite` members access (editor; Clients viewer). */
export async function createProject(input: ProjectInput, invite: number[] = []) {
  try {
    const p = await post<Project>('/projects', input)
    for (const memberId of invite) {
      const role: ProjectRole = member(memberId)?.role === 'Client' ? 'viewer' : 'editor'
      await post(`/projects/${p.id}/members`, { member_id: memberId, role }).catch(fail)
    }
    await refresh(); openProject(p.id); return p
  } catch (e) { fail(e) }
}
export async function updateProject(id: number, input: ProjectInput) {
  try { const p = await put<Project>(`/projects/${id}`, input); await refresh(); return p } catch (e) { fail(e) }
}
export async function deleteProject(id: number) {
  try { await del(`/projects/${id}`); if (activeProjectId.value === id) navigate({ name: 'home' }); await Promise.all([refresh(), refreshArchivedIfLoaded()]); toast('Project deleted') } catch (e) { fail(e) }
}

// ---------- archived projects (server archive.rs; admins only) ----------
/** Archived projects the signed-in admin may restore / delete (Workspace settings → Archived projects). */
export const archivedProjects = ref<ArchivedProject[]>([])
let archivedLoaded = false
export async function loadArchivedProjects() {
  try { archivedProjects.value = await get<ArchivedProject[]>('/projects/archived'); archivedLoaded = true } catch (e) { fail(e) }
}
/** Realtime hook: keeps the archived list current once it has been opened. */
export function refreshArchivedIfLoaded() { return archivedLoaded ? loadArchivedProjects() : Promise.resolve() }
/** Soft-archives a project (project admin): it disappears from the sidebar and snapshot, and can be restored. */
export async function archiveProject(id: number) {
  const name = projectById.value.get(id)?.name
  try {
    await post<ArchivedProject>(`/projects/${id}/archive`)
    if (activeProjectId.value === id) navigate({ name: 'home' })
    await Promise.all([refresh(), refreshArchivedIfLoaded()])
    offerUndo(name ? `Archived "${name}"` : 'Project archived', () => restoreProject(id))
    return true
  } catch (e) { fail(e); return false }
}
export async function restoreProject(id: number) {
  try {
    await post<Project>(`/projects/${id}/restore`)
    archivedProjects.value = archivedProjects.value.filter(p => p.id !== id)
    await Promise.all([refresh(), refreshArchivedIfLoaded()])
    toast.success('Project restored')
    return true
  } catch (e) { fail(e); return false }
}

// ---------- project access ----------
export async function addProjectMember(projectId: number, memberId: number, role: ProjectRole) {
  try { await post<ProjectMember>(`/projects/${projectId}/members`, { member_id: memberId, role }); await refresh(); return true } catch (e) { fail(e); return false }
}
export async function setProjectMemberRole(projectId: number, memberId: number, role: ProjectRole) {
  try { await put<ProjectMember>(`/projects/${projectId}/members/${memberId}`, { role }); await refresh() } catch (e) { fail(e) }
}
export async function removeProjectMember(projectId: number, memberId: number) {
  try {
    await del(`/projects/${projectId}/members/${memberId}`)
    await refresh()
    // Removed myself from a project I can no longer see → leave its routes.
    if (activeProjectId.value === projectId && !projectById.value.has(projectId)) navigate({ name: 'home' })
  } catch (e) { fail(e) }
}

// ---------- custom fields ----------
export async function createField(projectId: number, input: { name: string; kind: FieldKind; options?: FieldOption[] }) {
  try { const f = await post<Field>(`/projects/${projectId}/fields`, input); await refresh(); return f } catch (e) { fail(e) }
}
export async function updateField(id: number, input: { name: string; options?: FieldOption[]; position?: number }) {
  try { const f = await put<Field>(`/fields/${id}`, input); await refresh(); return f } catch (e) { fail(e) }
}
export async function deleteField(id: number) {
  try { await del(`/fields/${id}`); await refresh() } catch (e) { fail(e) }
}

// ---------- property order (server property_order.rs) ----------
/** Built-in + custom properties of a project in its saved display order (lib/propertyOrder.ts). */
export const propertiesFor = (projectId: number | null | undefined) => orderedProperties(projectById.value.get(projectId ?? -1), fieldsFor(projectId))
/** Saves the full order (project admin): optimistic, rolled back with a toast on failure. */
export async function setPropertyOrder(projectId: number, order: string[]) {
  const before = projectById.value.get(projectId)?.property_order ?? null
  const apply = (property_order: string[] | null) => { data.value = { ...data.value, projects: data.value.projects.map(p => (p.id === projectId ? { ...p, property_order } : p)) } }
  apply(order)
  try { await put(`/projects/${projectId}/property-order`, { order }) } catch (e) { apply(before); fail(e) }
}

// ---------- hidden properties (server property_order.rs) ----------
const hiddenByProject = computed(() => new Map(data.value.projects.map(p => [p.id, new Set(p.hidden_properties ?? [])])))
const NONE_HIDDEN = new Set<string>()
/** Property keys a project keeps out of list rows, board cards and Table columns (Project settings → Properties). */
export const hiddenPropertiesFor = (projectId: number | null | undefined): ReadonlySet<string> => hiddenByProject.value.get(projectId ?? -1) ?? NONE_HIDDEN
/**
 * Shows/hides one property in the views (project admin). Optimistic; the server toggles just this key
 * against its stored list and its reply wins, so quick toggles can't undo each other. On failure only
 * this key is reverted (other toggles in flight keep their state).
 */
export async function setPropertyHidden(projectId: number, key: string, hide: boolean) {
  const apply = (update: (list: string[]) => string[]) => {
    data.value = { ...data.value, projects: data.value.projects.map(p => (p.id === projectId ? { ...p, hidden_properties: update(p.hidden_properties ?? []) } : p)) }
  }
  const toggle = (on: boolean) => (list: string[]) => (on ? [...list.filter(k => k !== key), key] : list.filter(k => k !== key))
  apply(toggle(hide))
  try {
    const res = await put<{ hidden_properties: string[] }>(`/projects/${projectId}/hidden-properties`, { key, hide })
    apply(() => res.hidden_properties)
  } catch (e) { apply(toggle(!hide)); fail(e) }
}

// ---------- favourite projects + sidebar order (per user; server project_prefs.rs) ----------
/** The sidebar's favourites and other projects in the signed-in user's saved order (lib/sidebarOrder.ts). */
export const sidebarProjects = computed(() => sidebarLayout(data.value.projects, data.value.project_prefs))
// Saves run one at a time and only the newest layout is sent, so quick drags can't reach the
// server out of order; a failure reloads the server's layout instead of restoring a stale snapshot.
let prefsSeq = 0
let prefsChain: Promise<void> = Promise.resolve()
/** Saves the whole layout: optimistic, serialized, the server's reply wins; a toast on failure. */
export function setSidebarLayout(layout: SidebarLayout) {
  if (sameLayout(layout, sidebarProjects.value)) return prefsChain
  data.value = { ...data.value, project_prefs: layoutPrefs(layout) }
  const mine = ++prefsSeq
  prefsChain = prefsChain.then(async () => {
    if (mine !== prefsSeq) return   // a newer layout is queued; it carries this change too
    try {
      const saved = await put<ProjectPref[]>('/projects/prefs', layout)
      if (mine === prefsSeq) data.value = { ...data.value, project_prefs: saved }
    } catch (e) { fail(e); if (mine === prefsSeq) void refresh() }
  })
  return prefsChain
}
export const toggleFavoriteProject = (projectId: number) => setSidebarLayout(toggleFavorite(sidebarProjects.value, projectId))

// ---------- labels ----------
export async function createLabel(name: string, color: string) {
  try { const l = await post<Label>('/labels', { name, color }); await refresh(); return l } catch (e) { fail(e) }
}
export async function updateLabel(id: number, name: string, color: string) {
  try { await put(`/labels/${id}`, { name, color }); await refresh() } catch (e) { fail(e) }
}
export async function deleteLabel(id: number) {
  try { await del(`/labels/${id}`); await refresh() } catch (e) { fail(e) }
}

// ---------- members ----------
export async function addMember(input: { name: string; email: string; color: string; role: string; password: string }) {
  try { await post('/members', input); await refresh(); toast.success('Member added'); return true } catch (e) { fail(e); return false }
}
export async function setMemberRole(id: number, role: string) {
  try { await put(`/members/${id}`, { role }); await refresh() } catch (e) { fail(e) }
}
export async function removeMember(id: number) {
  try { await del(`/members/${id}`); await refresh(); toast('Member removed') } catch (e) { fail(e) }
}

// ---------- realtime ----------
// Socket, presence, typing and live drafts live in stores/realtime.ts; re-exported here so the
// store's public API stays stable.
/** Increments on activity-relevant realtime events (details: realtime.lastActivityEvent). */
export const activityBus = ref(0)
export { connectRealtime, disconnectRealtime }
let refreshQueued: ReturnType<typeof setTimeout> | undefined
/** Coalesce bursts of change events (e.g. drag reorder, bulk edits) into one snapshot fetch. */
export function queueRefresh(delay = 120) {
  clearTimeout(refreshQueued)
  refreshQueued = setTimeout(refresh, delay)
}
