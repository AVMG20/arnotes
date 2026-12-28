import { computed, reactive, ref, shallowReactive, shallowRef, toRaw, watch } from 'vue'
import { toast } from 'vue-sonner'
import { ApiError, api, del, get, patch, post, put } from '@/lib/api'
import { isClosed, statusOfCategory } from '@/lib/meta'
import { descriptionLoaded, keepLoadedDescriptions, withDescription } from '@/lib/taskDescription'
import { clampTitle, createsUnder, isTempId, matchesPending, mergePatch, mergeSnapshot, swapTemp, tempTask } from '@/lib/optimisticCreate'
import { orderedProperties } from '@/lib/propertyOrder'
import { isTyping } from '@/lib/keyboard'
import { layoutPrefs, sameLayout, sidebarLayout, toggleFavorite, type SidebarLayout } from '@/lib/sidebarOrder'
import { keepList, mergeTouched, reuseUnchanged, rootsOf, sameList, withDescendants, type Touch } from '@/lib/taskSync'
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
  // A task we don't have (opened from an old notification, or its event is still on the way): the snapshot
  // brings it, or closes the panel (applySnapshot) instead of leaving it empty.
  if (id != null && data.value.group.id && !taskMap.has(id)) queueRefresh(0)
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
/*
 * One computed per part of the snapshot. `data` gets a new wrapper object on every change (each
 * realtime task event), but an unchanged part keeps its array, so what is built on these (maps by id,
 * people, states, …) doesn't recompute and the rows reading it don't re-render. Derive from these,
 * not from `data.value.x`.
 */
const projects = computed(() => data.value.projects)
export const allMembers = computed(() => data.value.members)
const tasks = computed(() => data.value.tasks)
export const allLabels = computed(() => data.value.labels)
const fields = computed(() => data.value.fields)
const projectAccess = computed(() => data.value.project_members)

export const role = computed(() => data.value.group.role)
export const isAdmin = computed(() => role.value === 'Admin')
/** Workspace setting (Settings → Features): Done button in the task panel header, on by default. */
export const doneButtonEnabled = computed(() => data.value.group.done_button !== false)
/** Workspace Admin/Member ("employee"): may create projects and labels. */
export const isEmployee = computed(() => role.value === 'Admin' || role.value === 'Member')
export const activeProjectId = computed(() => 'projectId' in route.value ? route.value.projectId : null)
export const activeProject = computed(() => (activeProjectId.value == null ? null : projectById.value.get(activeProjectId.value) ?? null))
/** Does a project use Cycles (Project settings → Properties → Cycle; off by default)? */
export const cyclesEnabledFor = (projectId: number | null | undefined) => project(projectId)?.cycles_enabled === true
/** The open project uses Cycles (false outside a project). */
export const cyclesEnabled = computed(() => activeProject.value?.cycles_enabled === true)

// ---------- project access (see docs/openapi.yml "Project access") ----------
const ROLE_RANK: Record<ProjectRole, number> = { viewer: 0, editor: 1, admin: 2 }
const myProjectRoles = computed(() => new Map(projectAccess.value.filter(pm => pm.member_id === me.value?.id).map(pm => [pm.project_id, pm.role])))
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
  projectAccess.value.filter(pm => pm.project_id === projectId)
/** `project:member` pairs with explicit access (people pickers ask per member, per row). */
const accessPairs = computed(() => new Set(projectAccess.value.map(pm => `${pm.project_id}:${pm.member_id}`)))
/** Can this workspace member see the project? (for assignee / person pickers) */
export function memberHasAccess(memberId: number, projectId: number | null | undefined) {
  if (projectId == null) return true
  if (memberById.value.get(memberId)?.role === 'Admin') return true
  return accessPairs.value.has(`${projectId}:${memberId}`)
}
/** Projects I can create tasks in. */
export const editableProjects = computed(() => projects.value.filter(p => canEditProject(p.id)))
/** True when some non-Client workspace member can't see the project (e.g. for a lock icon in the sidebar). */
export const projectRestricted = (projectId: number) => restrictedProjects.value.has(projectId)
const restrictedProjects = computed(() => {
  const team = allMembers.value.filter(m => m.role !== 'Client' && !m.agent)
  return new Set(projects.value.filter(p => team.some(m => !memberHasAccess(m.id, p.id))).map(p => p.id))
})

export const projectById = computed(() => new Map(projects.value.map(p => [p.id, p])))
export const memberById = computed(() => new Map(allMembers.value.map(m => [m.id, m])))
/** Members for people lists and pickers: everyone except hidden agents (memberById keeps them, for authorship). */
export const people = computed(() => allMembers.value.filter(m => !m.hidden))
/** `people` plus hidden agents that still hold tasks in the open project: for grouping and filtering by assignee. */
export const assigneePeople = computed<Member[]>(old => {
  if (!allMembers.value.some(m => m.hidden)) return allMembers.value
  const assigned = new Set<number | null>()
  for (const t of tasks.value) if (t.project_id === activeProjectId.value) assigned.add(t.assignee_id)
  return keepList(old, allMembers.value.filter(m => !m.hidden || assigned.has(m.id)))
})
export const labelById = computed(() => new Map(allLabels.value.map(l => [l.id, l])))
/*
 * Task index, kept in step with `data.value.tasks` incrementally: a realtime upsert of one task sets
 * one key (readers of other ids don't re-run) instead of rebuilding a 20k-entry Map; `taskIndex`
 * finds a task's array slot in O(1) for replaceTask. `childrenOf` (sub-tasks per parent, in order)
 * follows the same way: only the parents of changed tasks get a new list.
 */
const taskMap = shallowReactive(new Map<number, Task>())
const taskIndex = new Map<number, number>()
const childrenOf = shallowReactive(new Map<number, Task[]>())
function syncTaskIndex(list: Task[]) {
  const raw = toRaw(taskMap)
  const families = new Map<number, Map<number, Task>>()
  const family = (parentId: number) => {
    let f = families.get(parentId)
    if (!f) families.set(parentId, f = new Map(toRaw(childrenOf).get(parentId)?.map(t => [t.id, t])))
    return f
  }
  for (let i = 0; i < list.length; i++) {
    const t = list[i]
    if (taskIndex.get(t.id) !== i) taskIndex.set(t.id, i)
    const old = raw.get(t.id)
    if (old === t) continue
    if (old?.parent_id != null && old.parent_id !== t.parent_id) family(old.parent_id).delete(t.id)
    if (t.parent_id != null) family(t.parent_id).set(t.id, t)
    taskMap.set(t.id, t)
  }
  if (taskIndex.size > list.length) {
    for (const [id, i] of taskIndex) if (list[i]?.id !== id) {
      const parentId = raw.get(id)?.parent_id
      if (parentId != null) family(parentId).delete(id)
      taskIndex.delete(id); taskMap.delete(id)
    }
  }
  for (const [parentId, f] of families) {
    const next = [...f.values()].sort((a, b) => a.position - b.position || a.id - b.id)
    if (!next.length) childrenOf.delete(parentId)
    else if (!sameList(toRaw(childrenOf).get(parentId), next)) childrenOf.set(parentId, next)
  }
}
watch(() => data.value.tasks, syncTaskIndex, { flush: 'sync', immediate: true })
export const taskById = computed<ReadonlyMap<number, Task>>(() => taskMap)
export const project = (id: number | null | undefined) => (id == null ? undefined : projectById.value.get(id))
export const member = (id: number | null | undefined) => (id == null ? undefined : memberById.value.get(id))
export const label = (id: number) => labelById.value.get(id)
const fieldsByProject = computed(() => {
  const map = new Map<number, Field[]>()
  for (const f of fields.value) { const list = map.get(f.project_id); if (list) list.push(f); else map.set(f.project_id, [f]) }
  for (const list of map.values()) list.sort((a, b) => a.position - b.position || a.id - b.id)
  return map
})
const NO_FIELDS: Field[] = []
/** A project's custom properties in order (shared array: don't mutate). */
export const fieldsFor = (projectId: number | null | undefined): Field[] => fieldsByProject.value.get(projectId ?? -1) ?? NO_FIELDS
const NO_TASKS: Task[] = []
/** A task's direct sub-tasks in order (shared array: don't mutate). */
export const subtasksOf = (taskId: number): Task[] => childrenOf.get(taskId) ?? NO_TASKS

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
function clearFilters() {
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
export const viewTasks = computed<Task[]>(old => keepList(old, applyFilters(tasks.value.filter(t => t.project_id === activeProjectId.value))))

/** The active project has tasks at all, whatever the filters hide. */
export const projectHasTasks = computed(() => viewTasks.value.length > 0 || tasks.value.some(t => t.project_id === activeProjectId.value))

// ---------- loading ----------
function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

/*
 * Snapshot requests overlap with each other and with everything that happens meanwhile. `refreshSeq`
 * drops an answer older than the one already applied (or from before a sign-out); `touches` remembers
 * which tasks changed here while a request was on the wire, so its answer can't undo them.
 */
let refreshSeq = 0
let appliedSeq = 0
let refreshing = 0
let touchClock = 0
const touches = new Map<number, { at: number; touch: Touch }>()
function touchTask(id: number, touch: Touch) { if (refreshing) touches.set(id, { at: ++touchClock, touch }) }
/** Tasks whose DELETE hasn't answered yet: a snapshot read before it must not bring them back. */
const deleting = new Set<number>()
let refreshRetries = 0

/** Fetches the snapshot. `required`: a failure shows the error page even when a workspace is loaded (it is the wrong one after a switch). */
export async function refresh(required = false) {
  const seq = ++refreshSeq
  const startedAt = touchClock
  refreshing++
  try {
    const snapshot = await get<Workspace>('/workspace')
    if (seq < appliedSeq) return
    appliedSeq = seq
    applySnapshot(snapshot, startedAt)
    refreshRetries = 0
    noWorkspace.value = false
    loadError.value = ''
  } catch (e) {
    if (seq < appliedSeq || !me.value) return
    if (e instanceof ApiError && e.status === 409) noWorkspace.value = true
    else if (e instanceof ApiError && e.status === 401) endSession()
    else if (required || !data.value.group.id) loadError.value = (e as Error).message
    // A background refetch that fails (network blip, server restart) keeps the page as it is and tries again.
    else queueRefresh(Math.min(2000 * 2 ** refreshRetries++, 30000))
  } finally {
    if (!--refreshing) touches.clear()
    if (seq === refreshSeq) loading.value = false
  }
}
function applySnapshot(snapshot: Workspace, startedAt: number) {
  const have = data.value
  const sameGroup = snapshot.group.id === have.group.id
  const projectIds = new Set(snapshot.projects.map(p => p.id))
  // Creates in flight: keep their placeholders, hold back their server copies (lib/optimisticCreate.ts).
  const placeholders = have.tasks.filter(t => t.id > 0 || projectIds.has(t.project_id))
  const merged = mergeSnapshot(snapshot.tasks, placeholders, [...pendingCreates.values()].map(p => p.input), me.value?.id ?? null)
  for (const t of merged.held) heldTasks.set(t.id, t)
  // Changes the server may not have had yet when it read the snapshot.
  const touched = new Map<number, Touch>()
  for (const [id, t] of touches) if (t.at > startedAt && !edits.has(id)) touched.set(id, t.touch)
  for (const id of withDescendants(snapshot.tasks, deleting)) touched.set(id, 'gone')
  // Descriptions aren't in the snapshot (lib/taskDescription.ts): keep the ones already loaded.
  let next = keepLoadedDescriptions(mergeTouched(merged.tasks, toRaw(taskMap), touched, id => projectIds.has(id)), have.tasks)
  // PATCHes in flight: the snapshot's copy becomes the version they apply to.
  if (edits.size) next = next.map(t => {
    const edit = edits.get(t.id)
    if (!edit) return t
    const settledMeanwhile = (touches.get(t.id)?.at ?? 0) > startedAt
    if (!edit.base || t.updated_at > edit.base.updated_at || (!settledMeanwhile && t.updated_at === edit.base.updated_at)) edit.base = t
    return edit.changes.reduce(withChanges, edit.base)
  })
  data.value = reuseUnchanged(sameGroup ? have : empty(), { ...snapshot, tasks: next, project_members: snapshot.project_members ?? [] }, toRaw(taskMap))
  // The open task is gone (deleted or access lost while we weren't listening, or a dead link): no empty panel.
  const open = peekTaskId.value
  if (open != null && !taskMap.has(open) && !heldTasks.has(open)) { peekTaskId.value = null; toast('This task is not available') }
}
/** Signed out here, or the session ended on the server: nothing of this account may stay behind. */
function endSession() {
  disconnectRealtime()
  clearTimeout(refreshQueued); refreshQueued = undefined
  appliedSeq = ++refreshSeq // answers still on the wire are for the old session
  me.value = null
  instanceAdmin.value = false
  noWorkspace.value = false
  data.value = empty()
  groups.value = []
}
// Another workspace (or account): ids of labels, people, states … mean nothing there.
watch(() => data.value.group.id, () => {
  clearFilters()
  edits.clear(); touches.clear(); deleting.clear(); heldTasks.clear()
  archivedProjects.value = []; archivedLoaded = false
  createDraft.value = null
  for (const undo of [...pendingUndos]) dropUndo(undo)
}, { flush: 'sync' })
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
  connectRealtime() // before the snapshot: changes made while it loads must reach us
  await Promise.all([refresh(), loadGroups().catch(() => {})])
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
  endSession()
  peekTaskId.value = null
}

// ---------- workspaces ----------
/** Resolves true when created (and switched to). */
export async function createGroup(name: string) {
  try { await post<Group>('/groups', { name }); await switchReload(); return true } catch (e) { fail(e); return false }
}
export async function switchGroup(id: number) {
  // A failed switch usually means the workspace was deleted or I was removed while I was elsewhere
  // (realtime events only reach sockets of the active workspace): refresh the switcher's list.
  try { await post(`/groups/${id}/activate`); await switchReload(); navigate({ name: 'home' }) } catch (e) { fail(e); void loadGroups().catch(() => {}) }
}
async function switchReload() {
  peekTaskId.value = null
  disconnectRealtime(); connectRealtime() // the socket follows the session's active workspace
  await Promise.all([refresh(true), loadGroups().catch(() => {})])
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
  touchTask(task.id, 'set')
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
  wroteHere(server.id)
  // The workspace was switched (or its project went away) meanwhile: the task belongs elsewhere.
  if (!projectById.value.has(real.project_id)) { if (entry) entry.deleted = true; return dropCreate(tempId) }
  if (entry?.deleted || removedRemotely) {
    touchTask(server.id, 'gone')
    data.value = { ...data.value, tasks: data.value.tasks.filter(t => t.id !== tempId && t.id !== server.id) }
    if (!removedRemotely) del(`/tasks/${server.id}`).catch(fail)
    if (entry) entry.deleted = true
    if (peekTaskId.value === tempId) peekTaskId.value = null
    swapCreated(tempId, null)
  } else {
    resolvedTemp.set(tempId, server.id)
    tempOfReal.set(server.id, tempId)
    touchTask(server.id, 'set')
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
/*
 * PATCHes not answered yet, per task. The shown task is always `base` (the server's last copy) with
 * the open `changes` on top, so an answer or a failure of one edit never drops another one. They
 * are sent one after the other: over parallel connections two edits could reach the server swapped.
 */
interface TaskEdits { base: Task | undefined; changes: TaskPatch[]; tail: Promise<unknown> }
const edits = new Map<number, TaskEdits>()
/** Tasks someone else changed while my PATCH was in flight: refetched once it is answered. */
const remoteWhilePending = new Set<number>()
/** When this tab last got an answer to its own write of a task (performance.now()), to tell its echo from my other tabs' edits. */
const wroteAt = new Map<number, number>()
const ECHO_MS = 5000
function wroteHere(id: number) {
  const now = performance.now()
  if (wroteAt.size > 200) for (const [k, t] of wroteAt) if (now - t >= ECHO_MS) wroteAt.delete(k)
  wroteAt.set(id, now)
}
const echoPossible = (id: number) => performance.now() - (wroteAt.get(id) ?? -Infinity) < ECHO_MS
/** `before` with a PATCH applied locally (custom fields merge; status and workflow state follow each other). */
function withChanges(before: Task, changes: TaskPatch): Task { // also a reducer over `edits[].changes`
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
  const edit: TaskEdits = edits.get(id) ?? { base: before, changes: [], tail: Promise.resolve() }
  edits.set(id, edit)
  const send = () => patch<Task>(`/tasks/${id}`, changes)
  const request = edit.changes.length ? edit.tail.then(send) : send()
  edit.changes.push(changes)
  edit.tail = request.catch(() => {})
  try {
    const task = await request
    wroteHere(id)
    edit.base = task
    return task
  } catch (e) {
    fail(e)
  } finally {
    edit.changes = edit.changes.filter(c => c !== changes)
    // (Another workspace or account by now: `edits` was cleared and nothing here may change.)
    if (edits.get(id) === edit) {
      // Deleted meanwhile: stays gone. A task we didn't have (`before` unset) shows up with the answer.
      if (edit.base && (!before || taskById.value.has(id))) replaceTask(edit.changes.reduce(withChanges, edit.base))
      if (!edit.changes.length) {
        edits.delete(id)
        if (remoteWhilePending.delete(id)) void reloadTask(id)
      }
    }
  }
}
/** Someone else changed the task while our PATCH was in flight: fetch the merged truth. */
async function reloadTask(id: number) {
  const shown = taskById.value.get(id)
  if (!shown) return
  try {
    const full = await get<Task>(`/tasks/${id}`)
    if (edits.has(id)) remoteWhilePending.add(id) // edited again: checked after that answer
    else if (taskById.value.get(id) === shown) replaceTask(full)
    else queueRefresh()
  } catch { queueRefresh() } // gone or no access any more: the snapshot knows
}
/**
 * Apply a `task_changed` payload from the websocket without refetching. A late echo of this tab's own
 * write (`mine`, not newer) is ignored, my other tabs' edits are applied, and nothing overrides a
 * task with an in-flight optimistic PATCH. `updated_at` has 1 s resolution, hence `echoPossible`.
 */
export function applyRemoteTask(task: Task, mine = false) {
  // My echo of a create whose POST hasn't answered yet: hold it back (see createTask).
  if (heldTasks.has(task.id) || (mine && pendingCreates.size && !taskById.value.has(task.id)
    && [...pendingCreates.values()].some(p => matchesPending(task, p.input, me.value?.id ?? null)))) {
    const held = heldTasks.get(task.id)
    if (!held || held.updated_at <= task.updated_at) heldTasks.set(task.id, task)
    return
  }
  if (deleting.has(task.id)) return // e.g. the echo of an edit made just before I deleted it
  if (edits.has(task.id)) { if (!mine) remoteWhilePending.add(task.id); return }
  const current = taskById.value.get(task.id)
  if (current && (task.updated_at < current.updated_at || (mine && task.updated_at === current.updated_at && echoPossible(task.id)))) return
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
    replaceTask(!edits.has(id) && full.updated_at >= cur.updated_at ? full : withDescription(cur, full.description))
  }).catch(fail).finally(() => descriptionLoads.delete(id))
  descriptionLoads.set(id, load)
  return load
}
export function removeRemoteTask(id: number) {
  heldTasks.delete(id) // a held echo of a create must not come back once the task is deleted
  if (pendingCreates.size) removedWhileCreating.add(id)
  dropTasks([id])
}
/** Takes tasks out of the store, with everything nested under them (the server trashes those too). Returns what went. */
function dropTasks(ids: Iterable<number>) {
  const gone = withDescendants(data.value.tasks, ids)
  for (const id of gone) touchTask(id, 'gone')
  if (data.value.tasks.some(t => gone.has(t.id))) data.value = { ...data.value, tasks: data.value.tasks.filter(t => !gone.has(t.id)) }
  return gone
}
export const deleteTask = (id: number) => deleteTasks([id])
/**
 * Deletes are soft (server trash, see trash.rs): tasks disappear optimistically, then one toast
 * offers "Undo" for 6 s (also Ctrl/Cmd+Z), which restores them. Sub-tasks go (and come back) with
 * their parent, so only the topmost of `ids` are deleted themselves. Returns the ids actually deleted.
 */
export async function deleteTasks(ids: number[]) {
  const title = ids.length === 1 ? taskById.value.get(ids[0])?.title : undefined
  const roots = rootsOf(ids, taskById.value)
  const done = await removeTasks(roots)
  if (!done.length) return done
  const count = done.length === roots.length ? new Set(ids).size : done.length
  offerUndo(count === 1 ? (title ? `Deleted "${title.length > 40 ? `${title.slice(0, 40)}…` : title}"` : 'Task deleted') : `Deleted ${count} tasks`,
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
  const gone = dropTasks([...ids, ...creating])
  if (peekTaskId.value != null && gone.has(peekTaskId.value)) peekTaskId.value = null
  if (!ids.length) return []
  for (const id of ids) deleting.add(id)
  const results = await Promise.allSettled(ids.map(id => del(`/tasks/${id}`)))
  for (const id of ids) deleting.delete(id)
  const failed = results.find((r): r is PromiseRejectedResult => r.status === 'rejected')
  if (failed) { fail(failed.reason); await refresh() }
  return ids.filter((_, i) => results[i].status === 'fulfilled')
}
/** Brings tasks back from the trash (with the sub-tasks deleted together with them). */
export async function restoreTasks(ids: number[]) {
  const results = await Promise.allSettled(ids.map(id => post<Task>(`/tasks/${id}/restore`)))
  for (const r of results) if (r.status === 'fulfilled' && projectById.value.has(r.value.project_id)) replaceTask(r.value)
  const failed = results.find((r): r is PromiseRejectedResult => r.status === 'rejected')
  if (failed) fail(failed.reason)
  else toast.success(ids.length === 1 ? 'Task restored' : `Restored ${ids.length} tasks`)
  queueRefresh() // sub-tasks restored alongside arrive via task_changed; refetch to be safe
}

// ---------- undo (toast action + Ctrl/Cmd+Z while the toast is up) ----------
const UNDO_MS = 6000
interface Undo { run: () => unknown; until: number; toastId?: string | number; used?: boolean }
/** Undo toasts still up, oldest first: each toast's button undoes its own change, the shortcut the latest. */
const pendingUndos: Undo[] = []
export function offerUndo(message: string, run: () => unknown) {
  const undo: Undo = { run, until: Date.now() + UNDO_MS }
  pendingUndos.push(undo)
  undo.toastId = toast(message, { duration: UNDO_MS, action: { label: 'Undo', onClick: () => runUndo(undo) } })
}
function runUndo(undo: Undo) {
  if (undo.used) return
  dropUndo(undo)
  undo.run()
}
function dropUndo(undo: Undo) {
  undo.used = true
  const i = pendingUndos.indexOf(undo)
  if (i !== -1) pendingUndos.splice(i, 1)
  toast.dismiss(undo.toastId)
}
window.addEventListener('keydown', e => {
  if (e.shiftKey || e.altKey || !(e.ctrlKey || e.metaKey) || e.key.toLowerCase() !== 'z' || isTyping(e.target)) return // (native text undo)
  while (pendingUndos.length && pendingUndos[0].until < Date.now()) pendingUndos.shift()
  const latest = pendingUndos.at(-1)
  if (!latest) return
  e.preventDefault()
  runUndo(latest)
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
const hiddenByProject = computed(() => new Map(projects.value.map(p => [p.id, new Set(p.hidden_properties ?? [])])))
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
const projectPrefs = computed(() => data.value.project_prefs)
export const sidebarProjects = computed(() => sidebarLayout(projects.value, projectPrefs.value))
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
let queuedSince = 0
/**
 * Coalesce bursts of change events (e.g. drag reorder, bulk edits) into one snapshot fetch. A steady
 * stream of events still gets one every second.
 */
export function queueRefresh(delay = 120) {
  const now = Date.now()
  if (!refreshQueued) queuedSince = now
  clearTimeout(refreshQueued)
  refreshQueued = setTimeout(() => { refreshQueued = undefined; if (me.value) void refresh() }, delay > 1000 ? delay : Math.max(0, Math.min(delay, queuedSince + 1000 - now)))
}
