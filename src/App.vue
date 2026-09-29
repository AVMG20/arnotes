<script setup lang="ts">
import { computed, defineAsyncComponent, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import TaskRichView from './components/TaskRichView.vue'
import {
  ArrowDown, ArrowLeft, ArrowRight, Bell, CalendarDays, Check, CheckCircle2, ChevronDown,
  ChevronLeft, ChevronRight, Circle, Clock3, Ellipsis, FolderKanban, GripVertical,
  LayoutDashboard, LayoutGrid, List, Menu, MessageCircle, MoreHorizontal, Plus,
  Search, Settings2, SlidersHorizontal, Sparkles, Users, X, Zap,
  LockKeyhole, Send, MessageSquareText, Activity,
  Moon, Sun, LogOut,
} from 'lucide-vue-next'

type Status = 'backlog' | 'todo' | 'in_progress' | 'done'
type Priority = 'low' | 'medium' | 'high'
interface Project { id: number; name: string; description: string; color: string; icon: string; created_at: string }
interface Member { id: number; name: string; email: string; color: string; role: string }
interface Task { id: number; project_id: number; title: string; description: string; status: Status; priority: Priority; assignee_id: number | null; due_date: string | null; position: number; created_at: string }
interface ActivityItem { id: number; task_id: number; member_id: number | null; content: string; created_at: string }
interface TaskActivity { updates: ActivityItem[]; comments: ActivityItem[] }
interface Workspace { projects: Project[]; members: Member[]; tasks: Task[] }

// API snapshots are replaced as a whole; avoid proxying every task and member.
const data = shallowRef<Workspace>({ projects: [], members: [], tasks: [] })
const loading = ref(true)
const error = ref('')
const sessionMember = ref<Member | null>(null)
const authReady = ref(false)
const signInEmail = ref('olivia@folio.team')
const signInPassword = ref('folio-demo')
const signInBusy = ref(false)
const signInError = ref('')
const toast = ref('')
const page = ref<'project' | 'home' | 'mine' | 'people'>('project')
const activeProjectId = ref<number | null>(null)
const view = ref<'board' | 'list' | 'overview'>('board')
const search = ref('')
const darkMode = ref(localStorage.getItem('folio-theme') !== 'light')
const showSearch = ref(false)
const showProjectModal = ref(false)
const editingProjectId = ref<number | null>(null)
const projectForm = ref({ name: '', description: '', color: '#8c7be8', icon: 'layers' })
const showTaskModal = ref(false)
const editingTaskId = ref<number | null>(null)
const taskForm = ref({ project_id: 0, title: '', description: '', private_description: '', status: 'todo' as Status, priority: 'medium' as Priority, assignee_id: null as number | null, due_date: '', position: 0 })
const taskActivity = shallowRef<TaskActivity>({ updates: [], comments: [] })
const originalPrivateDescription = ref('')
const privateEditing = ref(false)
const activityTab = ref<'comments' | 'updates'>('comments')
const activityDraft = ref('')
const activityLoading = ref(false)
const sendingActivity = ref(false)
const realtimeConnected = ref(false)
const TaskRichEditor = defineAsyncComponent(() => import('./components/TaskRichEditor.vue'))
let socket: WebSocket | null = null
let reconnectTimer: ReturnType<typeof setTimeout> | undefined
let reconnectAttempt = 0
let intentionallyClosed = false
const showMemberModal = ref(false)
const memberForm = ref({ name: '', email: '', color: '#9b8fe6', role: 'Member' })
const dragId = ref<number | null>(null)
const dragOver = ref<Status | null>(null)
const mobileNav = ref(false)
const priorityFilter = ref<'all' | Priority>('all')
const statusFilter = ref<'all' | Status>('all')
const assigneeFilter = ref<'all' | 'mine'>('all')
let toastTimer: ReturnType<typeof setTimeout> | undefined

watch(showTaskModal, isOpen => {
  if (isOpen) return
  editingTaskId.value = null
  taskForm.value.description = ''
  taskForm.value.private_description = ''
  originalPrivateDescription.value = ''
  privateEditing.value = false
  taskActivity.value = { updates: [], comments: [] }
  activityDraft.value = ''
})

const columns: { id: Status; label: string; tone: string }[] = [
  { id: 'backlog', label: 'Backlog', tone: 'gray' },
  { id: 'todo', label: 'To do', tone: 'purple' },
  { id: 'in_progress', label: 'In progress', tone: 'orange' },
  { id: 'done', label: 'Complete', tone: 'green' },
]
const colors = ['#8c7be8', '#e3a278', '#79b4aa', '#8aa6dc', '#d98fa8', '#aab46e']

async function request<T>(path: string, options?: RequestInit): Promise<T> {
  const response = await fetch(`/api${path}`, { headers: { 'Content-Type': 'application/json' }, credentials: 'include', ...options })
  if (!response.ok) {
    const body = await response.json().catch(() => ({}))
    throw new Error(body.error || `Request failed (${response.status})`)
  }
  if (response.status === 204) return undefined as T
  return response.json()
}
async function refresh() {
  try {
    const workspace = await request<Workspace>('/workspace')
    if (!sessionMember.value) return
    data.value = workspace
    if (activeProjectId.value === null || !data.value.projects.some(p => p.id === activeProjectId.value)) {
      activeProjectId.value = data.value.projects[0]?.id ?? null
    }
    error.value = ''
  } catch (e) { error.value = (e as Error).message }
  finally { loading.value = false }
}
function notify(message: string) {
  toast.value = message
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => toast.value = '', 3200)
}
function toggleTheme() {
  darkMode.value = !darkMode.value
  localStorage.setItem('folio-theme', darkMode.value ? 'dark' : 'light')
}
function plainText(value: string | null | undefined) {
  if (!value) return ''
  try {
    const doc = JSON.parse(value)
    const walk = (node: { text?: string; content?: Array<unknown> }): string => `${node.text || ''}${(node.content || []).map(child => walk(child as typeof node)).join(' ')}`
    return walk(doc).replace(/\s+/g, ' ').trim()
  } catch { return value.replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').trim() }
}
function formatActivityDate(value: string) {
  return new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }).format(new Date(value))
}
async function loadTaskActivity(id: number) {
  activityLoading.value = true
  try {
    const result = await request<TaskActivity>(`/tasks/${id}/activity`)
    if (editingTaskId.value === id) taskActivity.value = result
  }
  catch (e) { notify((e as Error).message) }
  finally { activityLoading.value = false }
}
async function loadPrivateDescription(id: number) {
  if (!canSeePrivate.value) return
  try {
    const result = await request<{ content: string }>(`/tasks/${id}/private-description`)
    if (editingTaskId.value === id) {
      taskForm.value.private_description = result.content || ''
      originalPrivateDescription.value = result.content || ''
    }
  } catch (e) { notify((e as Error).message) }
}
async function postActivity() {
  const content = activityDraft.value.trim()
  const id = editingTaskId.value
  if (!content || id === null || sendingActivity.value || (activityTab.value === 'updates' && !canSeePrivate.value)) return
  sendingActivity.value = true
  try {
    await request(`/tasks/${id}/${activityTab.value}`, { method: 'POST', body: JSON.stringify({ content }) })
    activityDraft.value = ''
    await loadTaskActivity(id)
  } catch (e) { notify((e as Error).message) }
  finally { sendingActivity.value = false }
}
function connectRealtime() {
  if (intentionallyClosed || !sessionMember.value || socket?.readyState === WebSocket.OPEN || socket?.readyState === WebSocket.CONNECTING) return
  clearTimeout(reconnectTimer)
  reconnectTimer = undefined
  const protocol = location.protocol === 'https:' ? 'wss:' : 'ws:'
  const connection = new WebSocket(`${protocol}//${location.host}/api/ws`)
  socket = connection
  connection.onopen = () => { realtimeConnected.value = true; reconnectAttempt = 0 }
  connection.onmessage = async event => {
    try {
      const message = JSON.parse(event.data)
      if (message.type === 'hello') return
      const openTaskId = editingTaskId.value
      if (message.type === 'task_deleted' && openTaskId !== null && openTaskId === message.task_id) {
        showTaskModal.value = false
        editingTaskId.value = null
        notify('This task was deleted')
      }
      if ((message.type === 'comment' || message.type === 'task_update') && openTaskId !== null && openTaskId === message.task_id) await loadTaskActivity(openTaskId)
      if (message.type === 'private_description_changed' && openTaskId !== null && openTaskId === message.task_id && canSeePrivate.value) await loadPrivateDescription(openTaskId)
      if (['workspace_changed', 'task_changed', 'task_deleted', 'project_changed', 'project_deleted', 'member_changed'].includes(message.type)) await refresh()
    } catch { /* Ignore unknown events. */ }
  }
  connection.onclose = () => {
    if (socket !== connection) return
    realtimeConnected.value = false
    socket = null
    if (!intentionallyClosed && sessionMember.value) reconnectTimer = setTimeout(connectRealtime, Math.min(1000 * 2 ** reconnectAttempt++, 15000))
  }
  connection.onerror = () => connection.close()
}
async function mutate(action: () => Promise<unknown>, message: string) {
  try { await action(); await refresh(); notify(message); return true }
  catch (e) { notify((e as Error).message); return false }
}
async function initialize() {
  try {
    const session = await request<{ member: Member | null }>('/auth/me')
    sessionMember.value = session.member
    if (session.member) { await refresh(); connectRealtime() }
  } catch (e) { signInError.value = (e as Error).message }
  finally { authReady.value = true; loading.value = false }
}
async function signIn() {
  signInBusy.value = true; signInError.value = ''
  try {
    const session = await request<{ member: Member }>('/auth/login', { method: 'POST', body: JSON.stringify({ email: signInEmail.value.trim(), password: signInPassword.value }) })
    sessionMember.value = session.member
    assigneeFilter.value = 'all'; statusFilter.value = 'all'; priorityFilter.value = 'all'
    await refresh()
    connectRealtime()
  } catch (e) { signInError.value = (e as Error).message }
  finally { signInBusy.value = false }
}
async function signOut() {
  await request('/auth/logout', { method: 'POST' })
  clearTimeout(reconnectTimer)
  reconnectTimer = undefined
  socket?.close()
  socket = null
  sessionMember.value = null
  assigneeFilter.value = 'all'; statusFilter.value = 'all'; priorityFilter.value = 'all'
  data.value = { projects: [], members: [], tasks: [] }
  showTaskModal.value = false
  realtimeConnected.value = false
}
onMounted(initialize)
onUnmounted(() => { intentionallyClosed = true; socket?.close(); clearTimeout(reconnectTimer); clearTimeout(toastTimer) })

const activeProject = computed(() => data.value.projects.find(p => p.id === activeProjectId.value))
const projectTasks = computed(() => data.value.tasks.filter(t => t.project_id === activeProjectId.value))
const visibleTasks = computed(() => {
  let tasks = page.value === 'mine' ? data.value.tasks.filter(t => t.assignee_id === sessionMember.value?.id) : projectTasks.value
  if (priorityFilter.value !== 'all') tasks = tasks.filter(t => t.priority === priorityFilter.value)
  if (statusFilter.value !== 'all') tasks = tasks.filter(t => t.status === statusFilter.value)
  if (assigneeFilter.value === 'mine') tasks = tasks.filter(t => t.assignee_id === sessionMember.value?.id)
  return [...tasks].sort((a, b) => a.position - b.position || a.id - b.id)
})
const searchTerm = computed(() => search.value.trim().toLowerCase())
const searchProjects = computed(() => data.value.projects.filter(p => !searchTerm.value || `${p.name} ${p.description}`.toLowerCase().includes(searchTerm.value)).slice(0, 6))
const searchTasks = computed(() => data.value.tasks.filter(t => !searchTerm.value || `${t.title} ${plainText(t.description)} ${project(t.project_id)?.name || ''}`.toLowerCase().includes(searchTerm.value)).slice(0, 8))
const totalTasks = computed(() => data.value.tasks.length)
const completedTasks = computed(() => data.value.tasks.filter(t => t.status === 'done').length)
const completedPercent = computed(() => totalTasks.value ? Math.round(completedTasks.value / totalTasks.value * 100) : 0)
const projectPercent = computed(() => projectTasks.value.length ? Math.round(projectTasks.value.filter(t => t.status === 'done').length / projectTasks.value.length * 100) : 0)
const currentUser = computed(() => sessionMember.value || data.value.members[0])
const canSeePrivate = computed(() => sessionMember.value?.role === 'Admin' || sessionMember.value?.role === 'Member')
const canManageMembers = computed(() => sessionMember.value?.role === 'Admin')
const projectMembers = computed(() => data.value.members.filter(m => projectTasks.value.some(t => t.assignee_id === m.id)))
const upcomingTasks = computed(() => data.value.tasks.filter(t => t.status !== 'done' && t.due_date).sort((a, b) => (a.due_date || '').localeCompare(b.due_date || '')).slice(0, 4))

function initials(name: string) { return name.split(/\s+/).map(part => part[0]).slice(0, 2).join('').toUpperCase() }
function member(id: number | null) { return data.value.members.find(m => m.id === id) }
function project(id: number) { return data.value.projects.find(p => p.id === id) }
function taskCount(id: number) { return data.value.tasks.filter(t => t.project_id === id).length }
function dateLabel(value: string | null) {
  if (!value) return ''
  const date = new Date(`${value}T12:00:00`)
  return new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' }).format(date)
}
function isOverdue(value: string | null, status: Status) {
  if (!value || status === 'done') return false
  return value < new Date().toLocaleDateString('en-CA')
}
function selectProject(id: number) { activeProjectId.value = id; page.value = 'project'; view.value = 'board'; mobileNav.value = false }
function selectPage(next: 'home' | 'mine' | 'people') { page.value = next; if (next === 'mine' && view.value === 'overview') view.value = 'board'; mobileNav.value = false }
function openProject(project?: Project) {
  editingProjectId.value = project?.id ?? null
  projectForm.value = project ? { name: project.name, description: project.description, color: project.color, icon: project.icon } : { name: '', description: '', color: '#8c7be8', icon: 'layers' }
  showProjectModal.value = true
}
async function saveProject() {
  if (!projectForm.value.name.trim()) return notify('Give your project a name')
  const editing = editingProjectId.value
  try {
    const result = await request<Project>(editing ? `/projects/${editing}` : '/projects', { method: editing ? 'PUT' : 'POST', body: JSON.stringify(projectForm.value) })
    await refresh()
    selectProject(result.id)
    showProjectModal.value = false
    notify(editing ? 'Project updated' : 'Project created')
  } catch (e) { notify((e as Error).message) }
}
async function removeProject() {
  if (editingProjectId.value === null || !confirm('Delete this project and all of its tasks?')) return
  const id = editingProjectId.value
  if (await mutate(() => request(`/projects/${id}`, { method: 'DELETE' }), 'Project deleted')) { showProjectModal.value = false; page.value = 'home' }
}
function openTask(task?: Task, status: Status = 'todo') {
  if (!task && !canSeePrivate.value) return notify('Only employees can create tasks')
  editingTaskId.value = task?.id ?? null
  taskForm.value = task ? {
    project_id: task.project_id, title: task.title, description: task.description, private_description: '',
    status: task.status, priority: task.priority, assignee_id: task.assignee_id,
    due_date: task.due_date || '', position: task.position,
  } : {
    project_id: activeProjectId.value || data.value.projects[0]?.id || 0,
    title: '', description: '', private_description: '', status, priority: 'medium', assignee_id: null,
    due_date: '', position: projectTasks.value.filter(t => t.status === status).length,
  }
  originalPrivateDescription.value = ''
  privateEditing.value = false
  taskActivity.value = { updates: [], comments: [] }
  activityTab.value = 'comments'
  activityDraft.value = ''
  if (task) {
    void loadTaskActivity(task.id)
    if (canSeePrivate.value) void loadPrivateDescription(task.id)
  }
  showTaskModal.value = true
}
async function saveTask() {
  if (!canSeePrivate.value) return notify('Only employees can edit tasks')
  if (!taskForm.value.title.trim()) return notify('Give your task a title')
  if (!taskForm.value.project_id) return notify('Create a project first')
  const editing = editingTaskId.value
  try {
    const { private_description, ...publicFields } = taskForm.value
    const task = await request<Task>(`/tasks${editing ? `/${editing}` : ''}`, {
      method: editing ? 'PUT' : 'POST', body: JSON.stringify({ ...publicFields, due_date: publicFields.due_date || null }),
    })
    if (canSeePrivate.value && private_description !== originalPrivateDescription.value) {
      await request(`/tasks/${task.id}/private-description`, { method: 'PUT', body: JSON.stringify({ content: private_description }) })
    }
    await refresh()
    showTaskModal.value = false
    notify(editing ? 'Task updated' : 'Task created')
  } catch (e) { notify((e as Error).message) }
}
async function removeTask() {
  if (editingTaskId.value === null || !confirm('Delete this task?')) return
  if (await mutate(() => request(`/tasks/${editingTaskId.value}`, { method: 'DELETE' }), 'Task deleted')) showTaskModal.value = false
}
async function moveTask(task: Task, status: Status) {
  if (!canSeePrivate.value) return
  if (task.status === status) return
  const nextPosition = Math.max(0, ...data.value.tasks.filter(t => t.project_id === task.project_id && t.status === status).map(t => t.position)) + 1
  await mutate(() => request(`/tasks/${task.id}`, { method: 'PUT', body: JSON.stringify({ ...task, status, position: nextPosition }) }), 'Task moved')
}
function onDrop(status: Status) {
  const task = data.value.tasks.find(t => t.id === dragId.value)
  dragOver.value = null; dragId.value = null
  if (task) moveTask(task, status)
}
async function addMember() {
  if (!memberForm.value.name.trim() || !memberForm.value.email.trim()) return notify('Add a name and email')
  const done = await mutate(() => request('/members', { method: 'POST', body: JSON.stringify(memberForm.value) }), 'Member added')
  if (done) { memberForm.value = { name: '', email: '', color: '#9b8fe6', role: 'Member' }; showMemberModal.value = false }
}
async function removeMember(id: number) {
  if (!confirm('Remove this member from the workspace?')) return
  await mutate(() => request(`/members/${id}`, { method: 'DELETE' }), 'Member removed')
}
function handleKey(e: KeyboardEvent) {
  if (e.key === 'Escape') { showTaskModal.value = false; showProjectModal.value = false; showMemberModal.value = false; showSearch.value = false }
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); showSearch.value = true; setTimeout(() => document.querySelector<HTMLInputElement>('.global-search-input')?.focus(), 0) }
}
onMounted(() => window.addEventListener('keydown', handleKey))
onUnmounted(() => window.removeEventListener('keydown', handleKey))
</script>

<template>
  <div v-if="!authReady" class="auth-screen" :class="{ dark: darkMode }"><div class="loader"></div><span>Opening your workspace...</span></div>
  <div v-else-if="!sessionMember" class="auth-screen" :class="{ dark: darkMode }">
    <form class="auth-panel" @submit.prevent="signIn">
      <div class="auth-brand"><div class="brand-mark"><span></span><span></span><span></span><span></span></div><span>folio<span class="brand-dot">.</span></span></div>
      <h1>Welcome back</h1><p>Sign in to your workspace to get moving.</p>
      <label class="field-label">Email address<input v-model="signInEmail" type="email" autocomplete="username" required /></label>
      <label class="field-label">Password<input v-model="signInPassword" type="password" autocomplete="current-password" required /></label>
      <div v-if="signInError" class="auth-error" role="alert">{{ signInError }}</div>
      <button class="primary-button auth-submit" type="submit" :disabled="signInBusy">{{ signInBusy ? 'Signing in…' : 'Sign in' }} <ArrowRight :size="17" /></button>
      <div class="auth-credentials"><span>Demo access · password <code>folio-demo</code></span><div><button type="button" @click="signInEmail = 'olivia@folio.team'; signInPassword = 'folio-demo'">Employee</button><button type="button" @click="signInEmail = 'client@folio.team'; signInPassword = 'folio-demo'">Client view</button></div></div>
    </form>
  </div>
  <div v-else class="app-shell" :class="{ dark: darkMode }">
    <button class="mobile-menu icon-button" @click="mobileNav = !mobileNav" aria-label="Toggle menu"><Menu :size="21" /></button>
    <aside class="sidebar" :class="{ 'sidebar-open': mobileNav }">
      <div class="brand" @click="selectPage('home')">
        <div class="brand-mark"><span></span><span></span><span></span><span></span></div>
        <span>folio<span class="brand-dot">.</span></span>
      </div>
      <div class="workspace-switch"><div class="workspace-icon">S</div><div class="workspace-label"><strong>Studio North</strong><span>Free workspace</span></div><ChevronDown :size="15" /></div>
      <div class="sidebar-scroll">
        <div class="nav-group-label">WORKSPACE</div>
        <nav class="nav-list">
          <button :class="['nav-item', { active: page === 'home' }]" @click="selectPage('home')"><LayoutDashboard :size="18" /> <span>Overview</span></button>
          <button :class="['nav-item', { active: page === 'mine' }]" @click="selectPage('mine')"><CheckCircle2 :size="18" /> <span>My tasks</span><span class="nav-count">{{ data.tasks.filter(t => t.assignee_id === sessionMember?.id && t.status !== 'done').length }}</span></button>
          <button :class="['nav-item', { active: page === 'people' }]" @click="selectPage('people')"><Users :size="18" /> <span>People</span></button>
        </nav>
        <div class="sidebar-section"><div class="nav-group-label">PROJECTS</div><button v-if="canSeePrivate" class="small-icon" @click="openProject()" title="New project"><Plus :size="17" /></button></div>
        <nav class="nav-list projects-nav">
          <button v-for="p in data.projects" :key="p.id" :class="['nav-item', { active: page === 'project' && activeProjectId === p.id }]" @click="selectProject(p.id)">
            <span class="project-nav-icon" :style="{ background: p.color }"><Sparkles v-if="p.icon === 'sparkles'" :size="13" /><LayoutGrid v-else-if="p.icon === 'layers'" :size="13" /><Zap v-else :size="13" /></span>
            <span class="truncate">{{ p.name }}</span>
          </button>
        </nav>
        <button v-if="canSeePrivate" class="new-project-link" @click="openProject()"><Plus :size="16" /> New project</button>
      </div>
      <div class="sidebar-bottom"><div class="sidebar-stats"><span class="live-dot" :class="{ connected: realtimeConnected }"></span><span>{{ realtimeConnected ? 'Live workspace' : 'Reconnecting…' }}</span><strong>{{ data.projects.length }} projects</strong></div><button class="profile" @click="selectPage('people')"><span class="avatar avatar-large" :style="{ background: currentUser?.color || '#9b8fe6' }">{{ initials(currentUser?.name || 'You') }}</span><span class="profile-name"><strong>{{ currentUser?.name || 'Your workspace' }}</strong><small>{{ currentUser?.role || 'Member' }}</small></span><MoreHorizontal :size="17" /></button></div>
    </aside>

    <main class="main-area">
      <header class="topbar"><div class="topbar-left"><span class="breadcrumb-muted">Studio North</span><ChevronRight :size="15" /><span>{{ page === 'project' ? 'Projects' : page === 'home' ? 'Overview' : page === 'mine' ? 'My tasks' : 'People' }}</span></div><div class="topbar-actions"><button class="search-trigger" @click="showSearch = true"><Search :size="17" /><span>Search anything</span><kbd>⌘ K</kbd></button><button class="top-icon" @click="toggleTheme" :title="darkMode ? 'Use light theme' : 'Use dark theme'" :aria-label="darkMode ? 'Use light theme' : 'Use dark theme'"><Sun v-if="darkMode" :size="19" /><Moon v-else :size="19" /></button><button class="top-icon" @click="signOut" title="Sign out" aria-label="Sign out"><LogOut :size="19" /></button><span class="top-divider"></span><span class="avatar top-avatar" :style="{ background: currentUser?.color || '#9b8fe6' }">{{ initials(currentUser?.name || 'You') }}</span></div></header>

      <div v-if="loading" class="loading-screen"><div class="loader"></div><span>Opening your workspace...</span></div>
      <div v-else-if="error" class="error-screen"><strong>Couldn’t load your workspace</strong><p>{{ error }}</p><button class="primary-button" @click="refresh">Try again</button></div>
      <template v-else>
        <div v-if="page === 'project' && activeProject" class="page-content">
          <div class="project-header compact-project-header"><div class="project-heading"><div><h1>{{ activeProject.name }}</h1><p>{{ projectTasks.length }} tasks · {{ projectPercent }}% complete</p></div></div><button v-if="canSeePrivate" class="outline-button settings-button" @click="openProject(activeProject)"><Settings2 :size="16" /> Settings</button></div>
          <div class="view-toolbar"><div class="view-tabs"><button :class="{ selected: view === 'board' }" @click="view = 'board'"><LayoutGrid :size="17" /> Board</button><button :class="{ selected: view === 'list' }" @click="view = 'list'"><List :size="17" /> Table</button><button :class="{ selected: view === 'overview' }" @click="view = 'overview'"><LayoutDashboard :size="17" /> Overview</button></div><div class="toolbar-right filter-row"><select class="filter-select" v-model="assigneeFilter" aria-label="Assignee filter"><option value="all">Everyone</option><option value="mine">Assigned to me</option></select><select class="filter-select" v-model="statusFilter" aria-label="Status filter"><option value="all">Any status</option><option value="backlog">Backlog</option><option value="todo">To do</option><option value="in_progress">In progress</option><option value="done">Complete</option></select><select class="filter-select" v-model="priorityFilter" aria-label="Priority filter"><option value="all">Any priority</option><option value="high">High</option><option value="medium">Medium</option><option value="low">Low</option></select><button v-if="canSeePrivate" class="primary-button add-task-top" @click="openTask()"><Plus :size="18" /> Add task</button></div></div>
          <div v-if="view === 'board'" class="kanban-board"><div v-for="column in columns" :key="column.id" class="kanban-column" :class="{ 'drag-over': dragOver === column.id }" @dragover.prevent="dragOver = column.id" @dragleave="dragOver = null" @drop.prevent="onDrop(column.id)"><div class="column-header"><div class="column-title"><span :class="['status-dot', column.tone]"></span><strong>{{ column.label }}</strong><span class="column-count">{{ visibleTasks.filter(t => t.status === column.id).length }}</span></div><button v-if="canSeePrivate" class="small-icon" @click="openTask(undefined, column.id)" :title="`Add task to ${column.label}`"><Plus :size="18" /></button></div><div class="column-cards"><button v-for="task in visibleTasks.filter(t => t.status === column.id)" :key="task.id" class="task-card" :draggable="canSeePrivate" @dragstart="dragId = task.id" @dragend="dragId = null; dragOver = null" @click="openTask(task)"><div class="task-card-main"><CheckCircle2 v-if="task.status === 'done'" class="task-complete" :size="16" /><Circle v-else class="task-incomplete" :size="16" /><h3>{{ task.title }}</h3></div><div class="task-card-footer"><span v-if="task.due_date" :class="['due-date', { overdue: isOverdue(task.due_date, task.status) }]"><CalendarDays :size="13" />{{ dateLabel(task.due_date) }}</span><span class="task-priority" :class="task.priority">{{ task.priority }}</span><span v-if="member(task.assignee_id)" class="avatar card-avatar" :style="{ background: member(task.assignee_id)?.color }" :title="member(task.assignee_id)?.name">{{ initials(member(task.assignee_id)?.name || '') }}</span><span v-else class="avatar card-avatar unassigned"><Users :size="13" /></span></div></button><button v-if="canSeePrivate" class="add-card" @click="openTask(undefined, column.id)"><Plus :size="17" /> Add task</button></div></div></div>
          <div v-else-if="view === 'list'" class="list-panel"><div class="list-head"><span>Task</span><span>Assignee</span><span>Due date</span><span>Priority</span><span>Status</span></div><button v-for="task in visibleTasks" :key="task.id" class="list-row" @click="openTask(task)"><span class="list-title"><CheckCircle2 v-if="task.status === 'done'" class="done-check" :size="19" /><Circle v-else :size="19" />{{ task.title }}</span><span class="list-person"><span v-if="member(task.assignee_id)" class="avatar mini-avatar" :style="{ background: member(task.assignee_id)?.color }">{{ initials(member(task.assignee_id)?.name || '') }}</span>{{ member(task.assignee_id)?.name || 'Unassigned' }}</span><span>{{ dateLabel(task.due_date) || '—' }}</span><span><i :class="['priority-pill', task.priority]"><span></span>{{ task.priority }}</i></span><span class="list-status">{{ columns.find(c => c.id === task.status)?.label }}</span></button><button v-if="canSeePrivate" class="list-add" @click="openTask()"><Plus :size="17" /> Add a task</button></div>
          <div v-else class="project-overview"><div class="overview-panel"><div class="panel-icon lavender"><LayoutGrid :size="21" /></div><h2>About this project</h2><p>{{ activeProject.description || 'Add a description to tell your team what this project is about.' }}</p><div class="overview-meta"><span>Created</span><strong>{{ dateLabel(activeProject.created_at.slice(0, 10)) }}</strong></div><div class="overview-meta"><span>Team members</span><strong>{{ projectMembers.length }}</strong></div></div><div class="overview-panel"><div class="panel-icon mint"><CheckCircle2 :size="21" /></div><h2>At a glance</h2><div v-for="column in columns" :key="column.id" class="overview-stat"><span :class="['status-dot', column.tone]"></span><span>{{ column.label }}</span><strong>{{ projectTasks.filter(t => t.status === column.id).length }}</strong></div></div></div>
        </div>

        <div v-else-if="page === 'home'" class="page-content dashboard-page"><div class="dashboard-welcome"><div><h1>Workspace overview</h1><p>Projects and upcoming work across your team.</p></div><button v-if="canSeePrivate" class="primary-button" @click="openProject()"><Plus :size="18" /> New project</button></div><div class="dashboard-stats"><div class="stat-card"><div class="stat-icon lavender"><FolderKanban :size="20" /></div><span>Active projects</span><strong>{{ data.projects.length }}</strong><small>In this workspace</small></div><div class="stat-card"><div class="stat-icon peach"><LayoutGrid :size="20" /></div><span>Total tasks</span><strong>{{ totalTasks }}</strong><small>Across all projects</small></div><div class="stat-card"><div class="stat-icon mint"><CheckCircle2 :size="20" /></div><span>Completed</span><strong>{{ completedPercent }}%</strong><small>{{ completedTasks }} tasks finished</small></div></div><div class="dashboard-grid"><section class="dashboard-panel"><div class="panel-heading"><div><h2>Your projects</h2><p>All workspace projects</p></div><button v-if="canSeePrivate" @click="openProject()"><Plus :size="17" /></button></div><div class="project-list"><button v-for="p in data.projects" :key="p.id" class="project-list-item" @click="selectProject(p.id)"><span class="project-list-icon" :style="{ background: p.color }"><Sparkles :size="18" /></span><span class="project-list-copy"><strong>{{ p.name }}</strong><small>{{ taskCount(p.id) }} {{ taskCount(p.id) === 1 ? 'task' : 'tasks' }} · {{ p.description }}</small></span><ChevronRight :size="18" /></button></div></section><section class="dashboard-panel upcoming-panel"><div class="panel-heading"><div><h2>Coming up</h2><p>Open tasks with due dates</p></div><CalendarDays :size="19" /></div><button v-for="task in upcomingTasks" :key="task.id" class="upcoming-task" @click="openTask(task)"><span :class="['upcoming-dot', task.status]"></span><span><strong>{{ task.title }}</strong><small>{{ project(task.project_id)?.name }}</small></span><em>{{ dateLabel(task.due_date) }}</em></button><div v-if="!upcomingTasks.length" class="empty-note">No upcoming deadlines</div></section></div></div>

        <div v-else-if="page === 'mine'" class="page-content simple-page"><div class="simple-heading"><div class="eyebrow">PERSONAL WORKSPACE</div><h1>My tasks</h1><p>Tasks assigned to you across all projects.</p></div><div class="view-toolbar"><div class="view-tabs"><button :class="{ selected: view === 'board' }" @click="view = 'board'"><LayoutGrid :size="17" /> Board</button><button :class="{ selected: view === 'list' }" @click="view = 'list'"><List :size="17" /> Table</button></div><div class="toolbar-right filter-row"><select class="filter-select" v-model="statusFilter" aria-label="Status filter"><option value="all">Any status</option><option value="backlog">Backlog</option><option value="todo">To do</option><option value="in_progress">In progress</option><option value="done">Complete</option></select><select class="filter-select" v-model="priorityFilter" aria-label="Priority filter"><option value="all">Any priority</option><option value="high">High</option><option value="medium">Medium</option><option value="low">Low</option></select><button v-if="canSeePrivate" class="primary-button" @click="openTask()"><Plus :size="18" /> Add task</button></div></div><div v-if="view === 'board'" class="kanban-board"><div v-for="column in columns" :key="column.id" class="kanban-column" :class="{ 'drag-over': dragOver === column.id }" @dragover.prevent="dragOver = column.id" @dragleave="dragOver = null" @drop.prevent="onDrop(column.id)"><div class="column-header"><div class="column-title"><span :class="['status-dot', column.tone]"></span><strong>{{ column.label }}</strong><span class="column-count">{{ visibleTasks.filter(t => t.status === column.id).length }}</span></div></div><div class="column-cards"><button v-for="task in visibleTasks.filter(t => t.status === column.id)" :key="task.id" class="task-card" :draggable="canSeePrivate" @dragstart="dragId = task.id" @dragend="dragId = null; dragOver = null" @click="openTask(task)"><div class="task-project-tag" :style="{ color: project(task.project_id)?.color }">{{ project(task.project_id)?.name }}</div><div class="task-card-main"><CheckCircle2 v-if="task.status === 'done'" class="task-complete" :size="16" /><Circle v-else class="task-incomplete" :size="16" /><h3>{{ task.title }}</h3></div><div class="task-card-footer"><span v-if="task.due_date" :class="['due-date', { overdue: isOverdue(task.due_date, task.status) }]"><CalendarDays :size="13" />{{ dateLabel(task.due_date) }}</span><span v-else class="task-priority" :class="task.priority">{{ task.priority }}</span><span v-if="member(task.assignee_id)" class="avatar card-avatar" :style="{ background: member(task.assignee_id)?.color }">{{ initials(member(task.assignee_id)?.name || '') }}</span></div></button></div></div></div><div v-else class="list-panel"><button v-for="task in visibleTasks" :key="task.id" class="list-row mine-row" @click="openTask(task)"><span class="list-title"><CheckCircle2 v-if="task.status === 'done'" class="done-check" :size="19" /><Circle v-else :size="19" />{{ task.title }}</span><span>{{ project(task.project_id)?.name }}</span><span>{{ dateLabel(task.due_date) || '—' }}</span><span class="list-status">{{ columns.find(c => c.id === task.status)?.label }}</span></button></div></div>

        <div v-else class="page-content people-page"><div class="people-heading"><div><div class="eyebrow">THE PEOPLE BEHIND THE WORK</div><h1>People</h1><p>Manage people and workspace access.</p></div><button v-if="canManageMembers" class="primary-button" @click="showMemberModal = true"><Plus :size="18" /> Add member</button></div><div class="people-banner"><div class="people-banner-icon"><Users :size="22" /></div><div><strong>Workspace members</strong><span>{{ data.members.length }} people have access to Studio North.</span></div><div class="avatar-stack"><span v-for="m in data.members.slice(0, 4)" :key="m.id" class="avatar" :style="{ background: m.color }">{{ initials(m.name) }}</span></div></div><div class="members-grid"><div v-for="m in data.members" :key="m.id" class="member-card"><div class="member-card-top"><span class="avatar member-avatar" :style="{ background: m.color }">{{ initials(m.name) }}</span><button v-if="canManageMembers" class="small-icon" @click="removeMember(m.id)" :title="`Remove ${m.name}`"><MoreHorizontal :size="18" /></button></div><h3>{{ m.name }}</h3><p>{{ m.email }}</p><span class="role-pill">{{ m.role }}</span><span class="member-task-count">{{ data.tasks.filter(t => t.assignee_id === m.id).length }} assigned tasks</span></div><button v-if="canManageMembers" class="invite-card" @click="showMemberModal = true"><span><Plus :size="24" /></span><strong>Add a member</strong><small>Create a workspace member</small></button></div></div>
      </template>
    </main>

    <div v-if="showSearch" class="modal-backdrop search-backdrop" @click.self="showSearch = false"><div class="search-modal"><div class="search-modal-input"><Search :size="21" /><input class="global-search-input" v-model="search" placeholder="Search all projects and tasks…" autofocus /><kbd>ESC</kbd></div><div class="search-results"><div class="search-result-label">PROJECTS</div><button v-for="p in searchProjects" :key="`p${p.id}`" @click="selectProject(p.id); showSearch = false"><span class="search-result-icon" :style="{ background: p.color }"><LayoutGrid :size="15" /></span><span>{{ p.name }}</span><small>{{ taskCount(p.id) }} {{ taskCount(p.id) === 1 ? 'task' : 'tasks' }}</small><ArrowRight :size="15" /></button><div class="search-result-label">TASKS</div><button v-for="t in searchTasks" :key="`t${t.id}`" @click="openTask(t); showSearch = false"><span class="search-result-icon task-result-icon"><CheckCircle2 :size="15" /></span><span>{{ t.title }}</span><small>{{ project(t.project_id)?.name }}</small><ArrowRight :size="15" /></button><div v-if="!searchTasks.length && !searchProjects.length" class="empty-note">No projects or tasks found</div></div><div class="search-footer">Searches every project and task · press <kbd>⌘ K</kbd> to open</div></div></div>

    <div v-if="showProjectModal" class="modal-backdrop" @click.self="showProjectModal = false"><form class="dialog" @submit.prevent="saveProject"><div class="dialog-head"><div><span class="eyebrow">PROJECT SPACE</span><h2>{{ editingProjectId ? 'Project settings' : 'Create a project' }}</h2></div><button type="button" class="small-icon" @click="showProjectModal = false"><X :size="20" /></button></div><p class="dialog-subtitle">Set up a space for related tasks.</p><label class="field-label">Project name<input v-model="projectForm.name" placeholder="e.g. Website refresh" maxlength="80" required autofocus /></label><label class="field-label">Description<textarea v-model="projectForm.description" placeholder="What’s this project about?" rows="3"></textarea></label><div class="field-label">Project color<div class="color-picker"><button v-for="color in colors" :key="color" type="button" :class="{ picked: projectForm.color === color }" :style="{ background: color }" @click="projectForm.color = color"><Check v-if="projectForm.color === color" :size="16" /></button></div></div><div class="dialog-actions"><button v-if="editingProjectId" type="button" class="danger-link" @click="removeProject">Delete project</button><span></span><button type="button" class="outline-button" @click="showProjectModal = false">Cancel</button><button type="submit" class="primary-button">{{ editingProjectId ? 'Save changes' : 'Create project' }}</button></div></form></div>

    <div v-if="showTaskModal" class="modal-backdrop" @click.self="showTaskModal = false">
      <form class="dialog task-dialog" @submit.prevent="saveTask">
        <div class="dialog-head"><div><div class="task-drawer-path">{{ project(taskForm.project_id)?.name || 'Workspace' }} <span v-if="editingTaskId">/ #{{ editingTaskId }}</span></div><h2>{{ editingTaskId ? 'Task details' : 'Create a task' }}</h2></div><button type="button" class="small-icon" @click="showTaskModal = false" aria-label="Close task"><X :size="20" /></button></div>
        <div class="task-dialog-body">
          <label class="field-label">Task name<input v-model="taskForm.title" placeholder="What needs to be done?" maxlength="160" required autofocus :disabled="!canSeePrivate" /></label>
          <div class="form-grid"><label class="field-label">Project<select v-model.number="taskForm.project_id" :disabled="!canSeePrivate"><option v-for="p in data.projects" :key="p.id" :value="p.id">{{ p.name }}</option></select></label><label class="field-label">Status<select v-model="taskForm.status" :disabled="!canSeePrivate"><option value="backlog">Backlog</option><option value="todo">To do</option><option value="in_progress">In progress</option><option value="done">Complete</option></select></label><label class="field-label">Assignee<select v-model.number="taskForm.assignee_id" :disabled="!canSeePrivate"><option :value="null">Unassigned</option><option v-for="m in data.members" :key="m.id" :value="m.id">{{ m.name }}</option></select></label><label class="field-label">Due date<input v-model="taskForm.due_date" type="date" :disabled="!canSeePrivate" /></label><label class="field-label">Priority<select v-model="taskForm.priority" :disabled="!canSeePrivate"><option value="low">Low</option><option value="medium">Medium</option><option value="high">High</option></select></label></div>
          <section class="task-rich-section"><div class="rich-heading"><div><strong>Description</strong><small>Visible to everyone on this task</small></div></div><TaskRichEditor v-if="canSeePrivate" v-model="taskForm.description" placeholder="Add details, links, and context for this task…" label="Description formatting" /><TaskRichView v-else :content="taskForm.description" /></section>
          <section v-if="canSeePrivate" class="task-rich-section private-section"><div class="rich-heading"><div><strong><LockKeyhole :size="15" /> Private description</strong><small>Only employees can see these notes. Clients cannot access them.</small></div><button v-if="!privateEditing" type="button" class="private-edit-button" @click="privateEditing = true">{{ taskForm.private_description ? 'Edit' : 'Add notes' }}</button></div><TaskRichEditor v-if="privateEditing" v-model="taskForm.private_description" placeholder="Notes for employees only…" label="Private description formatting" /><TaskRichView v-else-if="taskForm.private_description" :content="taskForm.private_description" /><p v-else class="private-empty">Keep internal context and handoff notes here.</p></section>
          <section v-if="editingTaskId" class="activity-panel"><div class="activity-tabs"><button type="button" :class="{ selected: activityTab === 'comments' }" @click="activityTab = 'comments'; activityDraft = ''"><MessageSquareText :size="14" /> Comments <span>{{ taskActivity.comments.length }}</span></button><button type="button" :class="{ selected: activityTab === 'updates' }" @click="activityTab = 'updates'; activityDraft = ''"><Activity :size="14" /> Status updates <span>{{ taskActivity.updates.length }}</span></button><span class="realtime-indicator" :class="{ connected: realtimeConnected }">{{ realtimeConnected ? 'Live' : 'Connecting' }}</span></div><div class="activity-feed"><div v-if="activityLoading" class="empty-note">Loading activity…</div><template v-else><div v-for="item in taskActivity[activityTab]" :key="item.id" class="activity-item"><span class="avatar" :style="{ background: member(item.member_id)?.color || '#9b8fe6' }">{{ initials(member(item.member_id)?.name || 'Member') }}</span><div><strong>{{ member(item.member_id)?.name || 'Member' }}</strong> <time>{{ formatActivityDate(item.created_at) }}</time><p>{{ item.content }}</p></div></div><div v-if="!taskActivity[activityTab].length" class="empty-note">{{ activityTab === 'comments' ? 'No comments yet. Start the conversation.' : 'No status updates yet.' }}</div></template></div><div v-if="canSeePrivate || activityTab === 'comments'" class="activity-composer"><textarea v-model="activityDraft" :placeholder="activityTab === 'comments' ? 'Write a comment…' : 'Share a status update…'" rows="2" @keydown.meta.enter.prevent="postActivity" @keydown.ctrl.enter.prevent="postActivity"></textarea><button type="button" class="primary-button" :disabled="!activityDraft.trim() || sendingActivity" @click="postActivity"><Send :size="15" /> Post</button></div></section>
        </div>
        <div class="dialog-actions"><button v-if="editingTaskId && canSeePrivate" type="button" class="danger-link" @click="removeTask">Delete task</button><span></span><button type="button" class="outline-button" @click="showTaskModal = false">Cancel</button><button v-if="canSeePrivate" type="submit" class="primary-button">{{ editingTaskId ? 'Save changes' : 'Create task' }}</button></div>
      </form>
    </div>

    <div v-if="showMemberModal" class="modal-backdrop" @click.self="showMemberModal = false"><form class="dialog" @submit.prevent="addMember"><div class="dialog-head"><div><span class="eyebrow">GROW THE TEAM</span><h2>Add a member</h2></div><button type="button" class="small-icon" @click="showMemberModal = false"><X :size="20" /></button></div><p class="dialog-subtitle">Add someone to collaborate on your projects.</p><label class="field-label">Full name<input v-model="memberForm.name" placeholder="e.g. Alex Morgan" required autofocus /></label><label class="field-label">Email address<input v-model="memberForm.email" type="email" placeholder="alex@company.com" required /></label><label class="field-label">Role<select v-model="memberForm.role"><option>Member</option><option>Admin</option><option>Client</option></select></label><div class="field-label">Avatar color<div class="color-picker"><button v-for="color in colors" :key="color" type="button" :class="{ picked: memberForm.color === color }" :style="{ background: color }" @click="memberForm.color = color"><Check v-if="memberForm.color === color" :size="16" /></button></div></div><div class="dialog-actions"><span></span><button type="button" class="outline-button" @click="showMemberModal = false">Cancel</button><button type="submit" class="primary-button">Add member</button></div></form></div>
    <div v-if="toast" class="toast"><CheckCircle2 :size="18" />{{ toast }}</div>
  </div>
</template>
