<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import {
  Archive, ArchiveRestore, ArrowUpRight, AtSign, Check, CheckCheck, ChevronDown, CircleDot, Clock, Inbox as InboxIcon,
  MailOpen, MessageSquare, Plus, UserPlus,
} from '@lucide/vue'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import StatusPicker from '@/components/props/StatusPicker.vue'
import PriorityPicker from '@/components/props/PriorityPicker.vue'
import DatePicker from '@/components/props/DatePicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import type { InboxNotification, NotificationKind, Priority, Task } from '@/lib/types'
import { addDays, isClosed, isOverdue, taskKey, timeAgo, todayISO } from '@/lib/meta'
import { cn } from '@/lib/utils'
import {
  canEditTask, createTask, data, editableProjects, filters, me, member, peekTaskId, project, taskById, updateTask,
} from '@/stores/workspace'
import {
  archive, describe, inboxFilter, inboxLoading, loadInbox, loadMentionedTasks, markAllRead, markRead, markUnread,
  mentionedTaskIds, notifications, showArchived, unarchive, unreadCount, type InboxFilter,
} from '@/stores/inbox'

/*
 * Personal hub: Activity (notification cards) + cross-project task lists (Assigned / Mentioned /
 * Created). Clicking anything opens the task in the TaskPeek panel (`peekTaskId`).
 * Keys: j/k move, Enter/o open, e archive, r read/unread, Shift+R mark all read.
 */
type Tab = 'activity' | 'assigned' | 'mentioned' | 'created'
const props = defineProps<{ tab?: Tab }>()

function readPref(key: string, fallback: string) { try { return localStorage.getItem(key) ?? fallback } catch { return fallback } }
function writePref(key: string, value: string) { try { localStorage.setItem(key, value) } catch { /* private mode */ } }

const TABS: Tab[] = ['activity', 'assigned', 'mentioned', 'created']
const tab = ref<Tab>(props.tab ?? (TABS.includes(readPref('folio-inbox-tab', 'activity') as Tab) ? readPref('folio-inbox-tab', 'activity') as Tab : 'activity'))
watch(() => props.tab, v => { if (v) tab.value = v })
watch(tab, v => { writePref('folio-inbox-tab', v); selected.value = null })

onMounted(() => {
  loadInbox()
  loadMentionedTasks()
  window.addEventListener('keydown', onKey)
})
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
watch([inboxFilter, showArchived], () => { selected.value = null; loadInbox() })

const q = computed(() => filters.search.trim().toLowerCase())

// ---------------------------------------------------------------- activity
const FILTERS: { value: InboxFilter; label: string }[] = [
  { value: 'all', label: 'All activity' }, { value: 'unread', label: 'Unread' },
  { value: 'mentions', label: 'Mentions' }, { value: 'assigned', label: 'Assigned' },
]
const KIND_ICON: Record<NotificationKind, typeof AtSign> = {
  mentioned: AtSign, assigned: UserPlus, commented: MessageSquare, status_changed: CircleDot, due_soon: Clock,
}
/** Live task data when the snapshot has it (title/status may have changed since). */
const liveTask = (n: InboxNotification) => taskById.value.get(n.task_id) ?? n.task
const keyOf = (n: InboxNotification) => `${project(liveTask(n).project_id)?.identifier ?? n.task.identifier}-${liveTask(n).seq}`

const visible = computed(() => notifications.value.filter(n =>
  !q.value || liveTask(n).title.toLowerCase().includes(q.value) || n.snippet.toLowerCase().includes(q.value)))

function localDay(value: string) {
  return new Date(value.includes('T') ? value : `${value.replace(' ', 'T')}Z`).toLocaleDateString('en-CA')
}
const dayGroups = computed(() => {
  const today = todayISO(), yesterday = addDays(today, -1)
  const groups: { id: string; label: string; items: InboxNotification[] }[] = [
    { id: 'today', label: 'Today', items: [] }, { id: 'yesterday', label: 'Yesterday', items: [] }, { id: 'earlier', label: 'Earlier', items: [] },
  ]
  for (const n of visible.value) {
    const d = localDay(n.created_at)
    groups[d === today ? 0 : d === yesterday ? 1 : 2].items.push(n)
  }
  return groups.filter(g => g.items.length)
})

/** Snippet split so "@Me" can be highlighted. */
function quoteParts(n: InboxNotification) {
  const handle = me.value ? `@${me.value.name}` : ''
  if (!handle || !n.snippet.includes(handle)) return [{ text: n.snippet, me: false }]
  return n.snippet.split(handle).flatMap((text, i) => (i ? [{ text: handle, me: true }, { text, me: false }] : [{ text, me: false }]))
}
const hasQuote = (n: InboxNotification) => !!n.snippet && (n.kind === 'mentioned' || n.kind === 'commented')

function openNotification(n: InboxNotification) {
  selected.value = n.id
  peekTaskId.value = n.task_id
  if (!n.read_at) markRead([n.id])
}
function toggleRead(n: InboxNotification) { return n.read_at ? markUnread([n.id]) : markRead([n.id]) }
function toggleArchive(n: InboxNotification) { return n.archived_at ? unarchive([n.id]) : archive([n.id]) }

// ---------------------------------------------------------------- task tabs
type Segment = 'open' | 'done'
type Sort = 'due' | 'priority' | 'project'
const segment = ref<Segment>('open')
const sort = ref<Sort>((['due', 'priority', 'project'].includes(readPref('folio-inbox-sort', 'due')) ? readPref('folio-inbox-sort', 'due') : 'due') as Sort)
watch(sort, v => writePref('folio-inbox-sort', v))

const pools = computed(() => {
  const id = me.value?.id
  const all = data.value.tasks
  return {
    assigned: all.filter(t => t.assignee_id === id),
    mentioned: all.filter(t => mentionedTaskIds.value.has(t.id)),
    created: all.filter(t => t.created_by === id),
  }
})
const tabCount = (t: Tab) => (t === 'activity' ? 0 : pools.value[t].filter(x => !isClosed(x.status)).length)
const pool = computed(() => (tab.value === 'activity' ? [] : pools.value[tab.value]).filter(t => !q.value || t.title.toLowerCase().includes(q.value)))

const priorityRank: Record<Priority, number> = { urgent: 0, high: 1, medium: 2, low: 3, none: 4 }
function compare(a: Task, b: Task) {
  if (sort.value === 'priority') return priorityRank[a.priority] - priorityRank[b.priority] || (a.due_date ?? '9999').localeCompare(b.due_date ?? '9999')
  if (sort.value === 'project') return (project(a.project_id)?.identifier ?? '').localeCompare(project(b.project_id)?.identifier ?? '') || a.seq - b.seq
  return (a.due_date ?? '9999-12-31').localeCompare(b.due_date ?? '9999-12-31') || priorityRank[a.priority] - priorityRank[b.priority]
}
type Bucket = 'overdue' | 'today' | 'week' | 'later' | 'nodate'
function bucketOf(t: Task): Bucket {
  if (!t.due_date) return 'nodate'
  const today = todayISO()
  if (t.due_date === today) return 'today'
  if (t.due_date < today) return 'overdue'
  return t.due_date <= addDays(today, 7) ? 'week' : 'later'
}
const BUCKETS: { id: Bucket; label: string }[] = [
  { id: 'overdue', label: 'Overdue' }, { id: 'today', label: 'Today' }, { id: 'week', label: 'Next 7 days' },
  { id: 'later', label: 'Later' }, { id: 'nodate', label: 'No date' },
]
const taskSections = computed(() => {
  if (segment.value === 'done') {
    const done = pool.value.filter(t => isClosed(t.status))
      .sort((a, b) => (b.completed_at ?? b.updated_at).localeCompare(a.completed_at ?? a.updated_at))
    return done.length ? [{ id: 'done', label: 'Completed', tasks: done }] : []
  }
  const open = pool.value.filter(t => !isClosed(t.status))
  return BUCKETS.map(b => ({ ...b, tasks: open.filter(t => bucketOf(t) === b.id).sort(compare) })).filter(s => s.tasks.length)
})
const taskOrder = computed(() => taskSections.value.flatMap(s => s.tasks))
const EMPTY: Record<Tab, string> = {
  activity: '',
  assigned: 'Nothing assigned to you', mentioned: 'No tasks mention you yet', created: "You haven't created any tasks",
}

// Quick add (Assigned tab): creates a task assigned to me.
const projectOptions = computed(() => editableProjects.value.map(p => ({ value: p.id, label: `${p.identifier} — ${p.name}` })))
const addProjectId = ref<number | null>(null)
watch(projectOptions, opts => { if (!opts.some(o => o.value === addProjectId.value)) addProjectId.value = opts[0]?.value ?? null }, { immediate: true })
const addTitle = ref('')
async function addTask() {
  const title = addTitle.value.trim()
  if (!title || !addProjectId.value) return
  addTitle.value = ''
  await createTask({ project_id: addProjectId.value, assignee_id: me.value?.id ?? null, title })
}

// ---------------------------------------------------------------- keyboard
/** Selected notification id (activity) or task id (task tabs). */
const selected = ref<number | null>(null)
const order = computed<number[]>(() => (tab.value === 'activity' ? dayGroups.value.flatMap(g => g.items.map(n => n.id)) : taskOrder.value.map(t => t.id)))
function typing(target: EventTarget | null) {
  const el = target as HTMLElement | null
  return !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))
}
function openSelected() {
  if (selected.value == null) return
  if (tab.value === 'activity') { const n = notifications.value.find(x => x.id === selected.value); if (n) openNotification(n) }
  else peekTaskId.value = selected.value
}
function move(delta: number) {
  const ids = order.value
  if (!ids.length) return
  const i = selected.value == null ? -1 : ids.indexOf(selected.value)
  selected.value = ids[Math.min(ids.length - 1, Math.max(0, i === -1 ? (delta > 0 ? 0 : ids.length - 1) : i + delta))]
  // With the task panel open, the preview follows the selection.
  if (peekTaskId.value != null) openSelected()
  nextTick(() => document.querySelector(`[data-inbox-id="${selected.value}"]`)?.scrollIntoView({ block: 'nearest' }))
}
function onKey(e: KeyboardEvent) {
  if (e.metaKey || e.ctrlKey || e.altKey || typing(e.target)) return
  if (document.querySelector('[role=menu], [role=listbox]')) return
  // Other dialogs block us; the task panel doesn't (so j/k can step through the inbox).
  if (document.querySelector('[role=dialog]') && peekTaskId.value == null) return
  const key = e.key
  if (key === 'j' || key === 'k') { e.preventDefault(); move(key === 'j' ? 1 : -1); return }
  if ((key === 'Enter' || key === 'o') && selected.value != null && peekTaskId.value == null) { e.preventDefault(); openSelected(); return }
  if (tab.value !== 'activity') return
  if (key === 'R') { e.preventDefault(); markAllRead(); return }
  const n = notifications.value.find(x => x.id === selected.value)
  if (!n) return
  if (key === 'r') { e.preventDefault(); toggleRead(n) }
  else if (key === 'e') {
    e.preventDefault()
    const ids = order.value, i = ids.indexOf(n.id)
    const next = ids[i + 1] ?? ids[i - 1] ?? null
    toggleArchive(n)
    selected.value = next
    if (peekTaskId.value != null && next != null) openSelected()
  }
}
</script>

<template>
  <div class="flex flex-1 min-h-0 flex-col">
    <!-- Toolbar -->
    <div class="flex h-11 shrink-0 items-center gap-2 overflow-x-auto border-b px-4">
      <nav class="flex shrink-0 items-center rounded-lg bg-muted p-0.5" aria-label="Inbox sections">
        <button v-for="t in TABS" :key="t" type="button"
          :class="cn('flex h-6 items-center gap-1.5 rounded-md px-2.5 text-xs font-medium capitalize text-muted-foreground transition-colors hover:text-foreground', tab === t && 'bg-background text-foreground shadow-sm')"
          @click="tab = t">
          {{ t }}
          <span v-if="t === 'activity' && unreadCount" class="grid h-4 min-w-4 place-items-center rounded-full bg-primary px-1 text-[10px] font-semibold leading-none text-primary-foreground">{{ unreadCount > 99 ? '99+' : unreadCount }}</span>
          <span v-else-if="t !== 'activity' && (t !== 'mentioned' || mentionedTaskIds.size)" class="text-[11px] tabular-nums text-faint">{{ tabCount(t) }}</span>
        </button>
      </nav>
      <div class="flex-1" />
      <template v-if="tab === 'activity'">
        <WorkspaceSelect v-model="inboxFilter" label="Filter" :options="FILTERS" />
        <button type="button" :class="cn('chip shrink-0', showArchived && 'bg-selected text-foreground')" :aria-pressed="showArchived" title="Show archived" @click="showArchived = !showArchived">
          <Archive class="size-3.5" /> Archived
        </button>
        <button type="button" class="chip shrink-0" :disabled="!unreadCount" title="Mark all read (Shift+R)" @click="markAllRead()">
          <CheckCheck class="size-3.5" /> Mark all read
        </button>
      </template>
      <template v-else>
        <nav class="flex shrink-0 items-center rounded-lg bg-muted p-0.5" aria-label="Task state">
          <button v-for="s in (['open', 'done'] as const)" :key="s" type="button"
            :class="cn('h-6 rounded-md px-2.5 text-xs font-medium capitalize text-muted-foreground transition-colors hover:text-foreground', segment === s && 'bg-background text-foreground shadow-sm')"
            @click="segment = s">{{ s }}</button>
        </nav>
        <WorkspaceSelect v-if="segment === 'open'" v-model="sort" label="Sort" :options="[{ value: 'due', label: 'Due date' }, { value: 'priority', label: 'Priority' }, { value: 'project', label: 'Project' }]" />
      </template>
    </div>

    <div class="flex-1 min-h-0 overflow-y-auto">
      <!-- ============ Activity ============ -->
      <div v-if="tab === 'activity'" class="mx-auto max-w-3xl px-4 py-3">
        <section v-for="g in dayGroups" :key="g.id" class="mb-4">
          <p class="section-label mb-1.5">{{ g.label }}</p>
          <div class="space-y-1.5">
            <div v-for="n in g.items" :key="n.id" :data-inbox-id="n.id" role="button" tabindex="-1"
              :class="cn('group relative flex cursor-pointer gap-3 overflow-hidden rounded-lg border bg-card py-2.5 pr-3 pl-3.5 transition-colors hover:bg-hover',
                selected === n.id && 'border-ring/50 bg-selected hover:bg-selected',
                peekTaskId === n.task_id && selected === n.id && 'ring-1 ring-ring/40')"
              @click="openNotification(n)">
              <span v-if="!n.read_at" class="absolute inset-y-0 left-0 w-[3px] bg-primary" aria-label="Unread" />
              <!-- actor + kind badge -->
              <div class="relative mt-0.5 size-6 shrink-0 self-start">
                <span v-if="n.kind === 'due_soon' || !member(n.actor_id)" class="grid size-6 place-items-center rounded-full bg-muted text-muted-foreground"><Clock class="size-3.5" /></span>
                <MemberAvatar v-else :member="member(n.actor_id)" :size="24" show-status />
                <span v-if="n.kind !== 'due_soon'" class="absolute -right-1.5 -bottom-1 grid size-3.5 place-items-center rounded-full bg-card ring-1 ring-border">
                  <component :is="KIND_ICON[n.kind]" class="size-2.5" :class="n.kind === 'mentioned' ? 'text-primary' : 'text-muted-foreground'" />
                </span>
              </div>
              <div class="min-w-0 flex-1">
                <div class="flex items-center gap-2 text-[13px] leading-5">
                  <span :class="n.read_at ? 'text-muted-foreground' : 'font-semibold text-foreground'" class="truncate">{{ describe(n) }}</span>
                  <span class="shrink-0 text-xs text-faint">{{ timeAgo(n.created_at) }}</span>
                </div>
                <div class="mt-0.5 flex min-w-0 items-center gap-1.5">
                  <ProjectIcon v-if="project(liveTask(n).project_id)" :project="project(liveTask(n).project_id)!" :size="12" />
                  <span class="task-key shrink-0">{{ keyOf(n) }}</span>
                  <StatusIcon :status="liveTask(n).status" :state-id="liveTask(n).state_id" :size="12" />
                  <span class="truncate text-[13px]" :class="n.read_at ? 'text-muted-foreground' : ''">{{ liveTask(n).title }}</span>
                </div>
                <p v-if="hasQuote(n)" class="mt-1.5 line-clamp-2 border-l-2 pl-2 text-xs leading-[1.45] text-muted-foreground">
                  <template v-for="(part, i) in quoteParts(n)" :key="i"><span v-if="part.me" class="rounded-sm bg-primary/15 px-0.5 font-medium text-primary">{{ part.text }}</span><template v-else>{{ part.text }}</template></template>
                </p>
                <p v-else-if="n.kind === 'status_changed' && n.snippet" class="mt-1 text-xs text-muted-foreground">{{ n.snippet }}</p>
              </div>
              <!-- hover actions -->
              <div class="absolute top-1.5 right-1.5 hidden items-center gap-0.5 rounded-md border bg-popover p-0.5 shadow-sm group-hover:flex" @click.stop>
                <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" :title="n.read_at ? 'Mark unread (r)' : 'Mark read (r)'" @click="toggleRead(n)">
                  <MailOpen v-if="n.read_at" class="size-3.5" /><Check v-else class="size-3.5" />
                </button>
                <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" :title="n.archived_at ? 'Unarchive (e)' : 'Archive (e)'" @click="toggleArchive(n)">
                  <ArchiveRestore v-if="n.archived_at" class="size-3.5" /><Archive v-else class="size-3.5" />
                </button>
                <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" title="Open (Enter)" @click="openNotification(n)">
                  <ArrowUpRight class="size-3.5" />
                </button>
              </div>
            </div>
          </div>
        </section>

        <div v-if="!dayGroups.length && !inboxLoading" class="flex flex-col items-center gap-2 py-16 text-center">
          <InboxIcon class="size-5 text-faint" />
          <p class="text-xs text-muted-foreground">
            {{ q ? 'Nothing matches your search' : showArchived ? 'No archived notifications' : inboxFilter === 'all' ? "You're all caught up" : 'Nothing here' }}
          </p>
          <button v-if="inboxFilter !== 'all' || showArchived" type="button" class="text-xs text-primary hover:underline" @click="inboxFilter = 'all'; showArchived = false">Show all activity</button>
        </div>
        <p v-if="dayGroups.length" class="mt-4 flex flex-wrap justify-center gap-x-3 gap-y-1 text-[11px] text-faint">
          <span><span class="kbd">J</span> <span class="kbd">K</span> move</span><span><span class="kbd">Enter</span> open</span>
          <span><span class="kbd">E</span> archive</span><span><span class="kbd">R</span> read</span><span><span class="kbd">Shift</span> <span class="kbd">R</span> all read</span>
        </p>
      </div>

      <!-- ============ Task tabs ============ -->
      <div v-else class="px-4 py-3">
        <div v-if="tab === 'assigned' && segment === 'open' && projectOptions.length" class="mb-3 flex h-9 items-center gap-2 rounded-md border border-dashed px-2">
          <OptionPicker v-model="addProjectId" :options="projectOptions" width="w-64">
            <button type="button" class="chip chip-ghost shrink-0">
              <ProjectIcon v-if="project(addProjectId)" :project="project(addProjectId)!" :size="12" />
              {{ project(addProjectId)?.identifier ?? 'Project' }}<ChevronDown class="size-3" />
            </button>
          </OptionPicker>
          <Plus class="size-3.5 shrink-0 text-faint" />
          <input v-model="addTitle" placeholder="Add a task assigned to you…" class="h-full flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint" @keydown.enter.prevent="addTask" />
        </div>

        <section v-for="s in taskSections" :key="s.id" class="mb-4">
          <p class="section-label mb-1.5 flex items-center gap-1.5" :class="s.id === 'overdue' ? 'text-destructive' : ''">{{ s.label }} <span class="text-faint">{{ s.tasks.length }}</span></p>
          <div class="divide-y rounded-md border">
            <div v-for="t in s.tasks" :key="t.id" :data-inbox-id="t.id"
              :class="cn('flex h-9 items-center gap-2 px-2 hover:bg-hover', selected === t.id && 'bg-selected hover:bg-selected')">
              <span v-if="project(t.project_id)" class="chip chip-ghost h-6 shrink-0 gap-1 px-1.5" :title="project(t.project_id)!.name">
                <ProjectIcon :project="project(t.project_id)!" :size="12" />{{ taskKey(t, project(t.project_id)) }}
              </span>
              <StatusPicker :model-value="t.state_id" :project-id="t.project_id" :status="t.status" compact :disabled="!canEditTask(t)" @update:model-value="updateTask(t.id, { state_id: $event })" />
              <button type="button" class="min-w-0 flex-1 truncate text-left text-[13px]" :class="isClosed(t.status) ? 'text-muted-foreground line-through' : ''" @click="selected = t.id; peekTaskId = t.id">{{ t.title }}</button>
              <PriorityPicker :model-value="t.priority" compact :disabled="!canEditTask(t)" @update:model-value="updateTask(t.id, { priority: $event })" />
              <DatePicker :model-value="t.due_date" compact :overdue="isOverdue(t)" :disabled="!canEditTask(t)" @update:model-value="updateTask(t.id, { due_date: $event })" />
              <AssigneePicker v-if="tab !== 'assigned'" :model-value="t.assignee_id" compact :project-id="t.project_id" :disabled="!canEditTask(t)" @update:model-value="updateTask(t.id, { assignee_id: $event })" />
            </div>
          </div>
        </section>

        <div v-if="!taskSections.length" class="flex flex-col items-center gap-2 py-16 text-center">
          <InboxIcon class="size-5 text-faint" />
          <p class="text-xs text-muted-foreground">{{ q ? 'Nothing matches your search' : segment === 'done' ? 'No completed tasks yet' : EMPTY[tab] }}</p>
          <button v-if="tab === 'mentioned' || segment === 'done'" type="button" class="text-xs text-primary hover:underline" @click="segment === 'done' ? (segment = 'open') : (tab = 'activity')">
            {{ segment === 'done' ? 'Show open tasks' : 'Go to activity' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
