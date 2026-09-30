<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Archive, CheckCheck, ChevronDown, Inbox as InboxIcon, Plus } from '@lucide/vue'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import NotificationCard from '@/components/inbox/NotificationCard.vue'
import AssignedTaskRow from '@/components/inbox/AssignedTaskRow.vue'
import type { InboxNotification, Task } from '@/lib/types'
import { addDays, isClosed, todayISO } from '@/lib/meta'
import { BUCKETS, bucketOf, compareByDue, priorityRank } from '@/lib/taskBuckets'
import { cn } from '@/lib/utils'
import { createTask, data, editableProjects, filters, me, peekTaskId, project } from '@/stores/workspace'
import {
  archive, inboxFilter, inboxLoading, liveTask, loadInbox, loadMentionedTasks, markAllRead, markRead, markUnread,
  mentionedTaskIds, notifications, showArchived, unarchive, unreadCount, type InboxFilter,
} from '@/stores/inbox'

/*
 * Personal hub: Activity (notification cards) + cross-project task lists (Assigned / Mentioned /
 * Created). Clicking anything opens the task in the TaskPeek panel (`peekTaskId`).
 * Keys: j/k or ↑/↓ move, Enter/o open, e archive, r read/unread, Shift+R mark all read.
 */
type Tab = 'activity' | 'assigned' | 'mentioned' | 'created'
const props = defineProps<{ tab?: Tab }>()

function readPref(key: string, fallback: string) { try { return localStorage.getItem(key) ?? fallback } catch { return fallback } }
function writePref(key: string, value: string) { try { localStorage.setItem(key, value) } catch { /* private mode */ } }

const TABS: Tab[] = ['activity', 'assigned', 'mentioned', 'created']
const tab = ref<Tab>(props.tab ?? (TABS.includes(readPref('arnotes-inbox-tab', 'activity') as Tab) ? readPref('arnotes-inbox-tab', 'activity') as Tab : 'activity'))
watch(() => props.tab, v => { if (v) tab.value = v })
watch(tab, v => { writePref('arnotes-inbox-tab', v); selected.value = null })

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
const sort = ref<Sort>((['due', 'priority', 'project'].includes(readPref('arnotes-inbox-sort', 'due')) ? readPref('arnotes-inbox-sort', 'due') : 'due') as Sort)
watch(sort, v => writePref('arnotes-inbox-sort', v))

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

function compare(a: Task, b: Task) {
  if (sort.value === 'priority') return priorityRank[a.priority] - priorityRank[b.priority] || (a.due_date ?? '9999').localeCompare(b.due_date ?? '9999')
  if (sort.value === 'project') return (project(a.project_id)?.identifier ?? '').localeCompare(project(b.project_id)?.identifier ?? '') || a.seq - b.seq
  return compareByDue(a, b)
}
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
  // Other dialogs block us; the task panel doesn't (so j/k and ↑/↓ can step through the inbox).
  if (document.querySelector('[role=dialog]') && peekTaskId.value == null) return
  const key = e.key
  if (key === 'j' || key === 'k' || key === 'ArrowDown' || key === 'ArrowUp') { e.preventDefault(); move(key === 'j' || key === 'ArrowDown' ? 1 : -1); return }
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
            <NotificationCard v-for="n in g.items" :key="n.id" :data-inbox-id="n.id" :n="n" :selected="selected === n.id" :peeking="peekTaskId === n.task_id"
              @open="openNotification(n)" @toggle-read="toggleRead(n)" @toggle-archive="toggleArchive(n)" />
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
          <span><span class="kbd">↑</span> <span class="kbd">↓</span> / <span class="kbd">J</span> <span class="kbd">K</span> move</span><span><span class="kbd">Enter</span> open</span>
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
            <AssignedTaskRow v-for="t in s.tasks" :key="t.id" :data-inbox-id="t.id" :task="t" :selected="selected === t.id" :show-assignee="tab !== 'assigned'"
              @open="selected = t.id; peekTaskId = t.id" />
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
