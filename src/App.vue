<script setup lang="ts">
import { computed, h, onMounted, onUnmounted, ref, watch } from 'vue'
import { Loader2 } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Toaster } from '@/components/ui/sonner'
import { TooltipProvider } from '@/components/ui/tooltip'
import { Button } from '@/components/ui/button'
import AppSidebar from '@/components/shell/AppSidebar.vue'
import TopBar from '@/components/shell/TopBar.vue'
import WorkspaceSkeleton from '@/components/shell/WorkspaceSkeleton.vue'
import AuthScreen from '@/components/shell/AuthScreen.vue'
import Onboarding from '@/components/shell/Onboarding.vue'
import QuickCreate from '@/components/shell/QuickCreate.vue'
import CommandPalette from '@/components/shell/CommandPalette.vue'
import ShortcutsDialog from '@/components/shell/ShortcutsDialog.vue'
import ConfirmDialog from '@/components/shell/ConfirmDialog.vue'
import TaskTransferDialogs from '@/components/task/TaskTransferDialogs.vue'
import '@/stores/recentTasks' // keeps the "Jump back in" list (Home) as tasks open
import { isTyping, overlayOpen } from '@/lib/keyboard'
import { lazy, prefetchIdle } from '@/lib/lazy'
import { get, post } from '@/lib/api'
import '@/stores/inboxAlerts'
import { cn } from '@/lib/utils'
import {
  activeProject, authReady, boot, commandOpen, cyclesEnabled, dark, data, isEmployee, loadError, loading, loadGroups, me, navigate, newTask,
  noWorkspace, openProject, peekTaskId, refresh, route,
} from '@/stores/workspace'

// ---------- chunks (lib/lazy.ts): what the open page doesn't need loads later ----------
const chunks = {
  list: () => import('@/components/views/ListView.vue'),
  board: () => import('@/components/views/BoardView.vue'),
  table: () => import('@/components/views/TableView.vue'),
  calendar: () => import('@/components/views/CalendarView.vue'),
  timeline: () => import('@/components/views/TimelineView.vue'),
  home: () => import('@/components/pages/HomePage.vue'),
  inbox: () => import('@/components/pages/InboxPage.vue'),
  notes: () => import('@/components/notes/NotesPage.vue'),
  cycles: () => import('@/components/cycles/CyclesPage.vue'),
  'project-settings': () => import('@/components/pages/ProjectSettings.vue'),
  members: () => import('@/components/pages/MembersPage.vue'),
  settings: () => import('@/components/pages/WorkspaceSettings.vue'),
  profile: () => import('@/components/pages/ProfilePage.vue'),
  admin: () => import('@/components/pages/SystemAdminPage.vue'),
}
const taskPeekChunk = () => import('@/components/task/TaskPeek.vue')
const page = { loading: WorkspaceSkeleton }
const views = { list: lazy(chunks.list, page), board: lazy(chunks.board, page), table: lazy(chunks.table, page), calendar: lazy(chunks.calendar, page), timeline: lazy(chunks.timeline, page) }
const HomePage = lazy(chunks.home, page)
const InboxPage = lazy(chunks.inbox, page)
const NotesPage = lazy(chunks.notes, page)
const CyclesPage = lazy(chunks.cycles, page)
const ProjectSettings = lazy(chunks['project-settings'], page)
const MembersPage = lazy(chunks.members, page)
const WorkspaceSettings = lazy(chunks.settings, page)
const ProfilePage = lazy(chunks.profile, page)
const SystemAdminPage = lazy(chunks.admin, page)
// (Continues the start-up spinner, so the page doesn't blink.)
const Spinner = () => h('div', { class: 'grid h-full place-items-center bg-sidebar text-muted-foreground' }, h(Loader2, { class: 'size-5 animate-spin' }))
const LandingPage = lazy(() => import('@/components/shell/LandingPage.vue'), { loading: Spinner, delay: 0 })
const TaskPeek = lazy(taskPeekChunk)
/** The task panel mounts with the first task opened, then stays (it animates out when closing). */
const peekUsed = ref(false)
watch(peekTaskId, id => { if (id != null) peekUsed.value = true }, { immediate: true })
// Signed in: get the open page's code next to the workspace data, not after it.
watch(me, value => {
  if (!value) return
  void chunks[route.value.name === 'project' ? route.value.view : route.value.name]().catch(() => {})
  if (peekTaskId.value != null) void taskPeekChunk().catch(() => {})
})
// First screen up: fetch the rest, likeliest first.
const stopPrefetch = watch(() => !!me.value && !loading.value && !!data.value.group.id, ready => {
  if (!ready) return
  stopPrefetch()
  const { admin: _admin, ...rest } = chunks // (one person's page)
  prefetchIdle([taskPeekChunk, ...Object.values(rest)])
})
const collapsed = ref(readCollapsed())
function readCollapsed() { try { return localStorage.getItem('arnotes-sidebar') === 'collapsed' } catch { return false } }
watch(collapsed, v => { try { localStorage.setItem('arnotes-sidebar', v ? 'collapsed' : 'open') } catch { /* ignore */ } })
const mobileNav = ref(false)
// Logged-out visitors: the landing page exists only on the public demo (ARNOTES_DEMO=1), where `#/login`
// (or a pending invite) opens the sign-in form; a real instance goes straight to sign-in. null = not known yet.
const demo = ref<boolean | null>(null)
const wantsLogin = ref(location.hash.startsWith('#/login'))
const onHashChange = () => { wantsLogin.value = location.hash.startsWith('#/login') }
const shortcutsOpen = ref(false)

// A project route pointing at a deleted / foreign project falls back to Home.
watch([() => data.value.projects, route], () => {
  if (!loading.value && 'projectId' in route.value && data.value.group.id && !activeProject.value) navigate({ name: 'home' })
})
watch(route, () => { mobileNav.value = false })
// Cycles are a per-project feature (Project settings → Properties): the cycles route falls back to the project list while it is off.
watch([route, cyclesEnabled, activeProject], () => {
  const r = route.value
  if (r.name === 'cycles' && activeProject.value && !cyclesEnabled.value) openProject(r.projectId, 'list')
}, { immediate: true })
// Notes are for the team (server/src/notes.rs refuses Clients): a Client landing on #/notes goes home.
watch([route, () => data.value.group.id], () => {
  if (route.value.name === 'notes' && data.value.group.id && !isEmployee.value) navigate({ name: 'home' })
}, { immediate: true })

// ---------- invite links: /invite/{token} ----------
const inviteToken = ref<string | null>(null)
const inviteGroup = ref<string | null>(null)
async function readInvite() {
  const match = location.pathname.match(/^\/invite\/([^/]+)$/)
  const token = match?.[1] ?? sessionStorage.getItem('arnotes-invite')
  if (!token) return
  try {
    const info = await get<{ group_name: string }>(`/invites/${token}`)
    inviteToken.value = token; inviteGroup.value = info.group_name
    sessionStorage.setItem('arnotes-invite', token)
    if (me.value) void acceptInvite()
  } catch {
    sessionStorage.removeItem('arnotes-invite')
    toast.error('This invite link is invalid or expired')
  }
  if (match) history.replaceState(null, '', '/#/')
}
let accepting = false
async function acceptInvite() {
  if (!inviteToken.value || !me.value || accepting) return
  accepting = true
  try {
    await post(`/invites/${inviteToken.value}/accept`)
    toast.success(`Joined ${inviteGroup.value}`)
    await Promise.all([refresh(true), loadGroups()])
    navigate({ name: 'home' })
  } catch (e) { toast.error((e as Error).message) }
  finally { sessionStorage.removeItem('arnotes-invite'); inviteToken.value = null; accepting = false }
}
watch(me, value => { if (value && inviteToken.value) void acceptInvite() })
// After signing in from #/login, land on Home instead of keeping the login hash around.
watch(me, value => { if (value && location.hash.startsWith('#/login')) navigate({ name: 'home' }) })

// ---------- keyboard ----------
let pendingG = false
let gTimer: ReturnType<typeof setTimeout> | undefined
function onKey(e: KeyboardEvent) {
  if (!me.value || noWorkspace.value) return
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') { e.preventDefault(); commandOpen.value = !commandOpen.value; return }
  if (e.metaKey || e.ctrlKey || e.altKey || isTyping(e.target) || overlayOpen()) return
  const key = e.key.toLowerCase()
  if (pendingG) {
    pendingG = false
    if (key === 'h') navigate({ name: 'home' })
    else if (key === 's') navigate({ name: 'settings' })
    else if (key === 'i') navigate({ name: 'inbox' })
    else if (key === 'n' && isEmployee.value) navigate({ name: 'notes' })
    return
  }
  if (key === 'g') { pendingG = true; clearTimeout(gTimer); gTimer = setTimeout(() => (pendingG = false), 800); return }
  if (e.key === '?') { e.preventDefault(); shortcutsOpen.value = true }
  else if (route.value.name === 'notes' && (key === 'c' || key === '/')) return // NotesPage: new note / focus search
  else if (key === 'c') { e.preventDefault(); newTask() }
  else if (key === '/') { e.preventDefault(); commandOpen.value = true }
  else if (key === '[') collapsed.value = !collapsed.value
  else if (route.value.name === 'project' && activeProject.value && '12345'.includes(key)) {
    openProject(activeProject.value.id, (['list', 'board', 'table', 'calendar', 'timeline'] as const)[Number(key) - 1])
  }
}
onMounted(() => {
  window.addEventListener('keydown', onKey); window.addEventListener('hashchange', onHashChange); void readInvite(); void boot()
  get<{ demo: boolean }>('/auth/config').then(c => { demo.value = c.demo }, () => { demo.value = false })
})
onUnmounted(() => { window.removeEventListener('keydown', onKey); window.removeEventListener('hashchange', onHashChange) })

const currentView = computed(() => (route.value.name === 'project' ? views[route.value.view] : null))
</script>

<template>
  <TooltipProvider :delay-duration="300">
    <Toaster :theme="dark ? 'dark' : 'light'" position="bottom-right" rich-colors close-button />

    <Spinner v-if="!authReady || (!me && demo === null)" />
    <template v-else-if="!me">
      <div v-if="wantsLogin || inviteGroup || !demo" class="relative h-full">
        <a v-if="demo" href="#/" class="absolute top-4 left-4 z-10 text-xs text-muted-foreground hover:text-foreground">← Back to home</a>
        <AuthScreen :invite-group="inviteGroup" />
      </div>
      <LandingPage v-else />
    </template>
    <Onboarding v-else-if="noWorkspace" />

    <div v-else class="flex h-full overflow-hidden bg-sidebar">
      <!-- Sidebar: docked on desktop, drawer on mobile -->
      <div v-if="mobileNav" class="fixed inset-0 z-40 bg-black/50 md:hidden" @click="mobileNav = false" />
      <div :class="cn('z-50 shrink-0 transition-[width,transform] duration-200',
        'fixed inset-y-0 left-0 w-[244px] md:static md:translate-x-0',
        mobileNav ? 'translate-x-0' : '-translate-x-full',
        collapsed ? 'md:w-0 md:overflow-hidden' : 'md:w-[244px]')">
        <AppSidebar @collapse="collapsed = true; mobileNav = false" />
      </div>

      <!-- Main surface: an inset card on the sidebar colour, Linear-style -->
      <main :class="cn('flex min-w-0 flex-1 flex-col overflow-hidden bg-background md:my-2 md:mr-2 md:rounded-xl md:border', collapsed && 'md:ml-2')">
        <div class="flex items-center md:contents">
          <button class="ml-2 grid size-8 place-items-center rounded-md hover:bg-accent md:hidden" aria-label="Open navigation" @click="mobileNav = true">
            <svg viewBox="0 0 16 16" class="size-4" fill="none" stroke="currentColor" stroke-width="1.6"><path d="M2 4h12M2 8h12M2 12h12" /></svg>
          </button>
          <TopBar class="min-w-0 flex-1 md:flex-none" :collapsed="collapsed" @expand="collapsed = false" />
        </div>

        <WorkspaceSkeleton v-if="loading" />
        <div v-else-if="loadError" class="grid flex-1 place-items-center">
          <div class="text-center">
            <p class="font-medium">Couldn't load the workspace</p>
            <p class="mt-1 text-xs text-muted-foreground">{{ loadError }}</p>
            <Button size="sm" variant="outline" class="mt-3" @click="refresh(true)">Retry</Button>
          </div>
        </div>
        <div v-else class="flex min-h-0 flex-1 flex-col">
          <component :is="currentView" v-if="currentView && activeProject" :key="activeProject.id" />
          <ProjectSettings v-else-if="route.name === 'project-settings' && activeProject" :key="`s${activeProject.id}`" />
          <CyclesPage v-else-if="route.name === 'cycles' && activeProject" :key="`c${activeProject.id}`" />
          <InboxPage v-else-if="route.name === 'inbox'" />
          <NotesPage v-else-if="route.name === 'notes' && isEmployee" />
          <ProfilePage v-else-if="route.name === 'profile'" />
          <SystemAdminPage v-else-if="route.name === 'admin'" />
          <MembersPage v-else-if="route.name === 'members'" />
          <WorkspaceSettings v-else-if="route.name === 'settings'" />
          <HomePage v-else />
        </div>
      </main>

      <TaskPeek v-if="peekUsed" />
      <QuickCreate />
      <CommandPalette />
      <ShortcutsDialog v-model:open="shortcutsOpen" />
      <ConfirmDialog />
      <TaskTransferDialogs />
    </div>
  </TooltipProvider>
</template>
