<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { Archive, CheckCheck, Inbox as InboxIcon } from '@lucide/vue'
import NotificationRow from '@/components/inbox/NotificationRow.vue'
import InboxTaskPane from '@/components/inbox/InboxTaskPane.vue'
import type { InboxNotification } from '@/lib/types'
import { groupByTask, type TaskGroup } from '@/lib/inboxGroups'
import { addDays, todayISO } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { isSplit } from '@/lib/viewport'
import { filters, peekTaskId } from '@/stores/workspace'
import { rememberTask } from '@/stores/recentTasks'
import {
  archive, inboxFilter, inboxLoading, liveTask, loadInbox, markAllRead, markRead, markUnread, notifications, saveInboxFilter,
  savedInboxFilter, showArchived, unarchive, unreadCount, type InboxFilter,
} from '@/stores/inbox'

/*
 * Inbox = notifications only, one row per task (lib/inboxGroups.ts). Wide screens: split view — the list
 * on the left, the selected task inline on the right (InboxTaskPane → TaskDetail). Below `lg` the list
 * alone; opening a row opens the task panel (TaskPeek). Opening / showing a row marks it read.
 * Keys: j/k or ↑/↓ move, Enter/o open, e archive, r read/unread, Shift+R mark all read.
 * The Assigned / Mentioned / Created task lists live on My tasks (MyTasksPage.vue).
 */
const TABS: { value: InboxFilter; label: string }[] = [
  { value: 'unread', label: 'Unread' }, { value: 'all', label: 'All' },
  { value: 'mentions', label: 'Mentions' }, { value: 'assigned', label: 'Assigned' },
]
function setFilter(v: InboxFilter) { inboxFilter.value = v; saveInboxFilter(v) }

// Home loads the shared list with its own filter; restore the Inbox's remembered tab (before the watch below).
inboxFilter.value = savedInboxFilter()
onMounted(() => {
  loadInbox()
  window.addEventListener('keydown', onKey)
})
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))
watch([inboxFilter, showArchived], () => { selected.value = null; loadInbox() })

const q = computed(() => filters.search.trim().toLowerCase())
const visible = computed(() => notifications.value.filter(n =>
  !q.value || liveTask(n).title.toLowerCase().includes(q.value) || n.snippet.toLowerCase().includes(q.value)))
const groups = computed(() => groupByTask(visible.value))
const groupOf = computed(() => new Map(groups.value.map(g => [g.taskId, g])))

function localDay(value: string) {
  return new Date(value.includes('T') ? value : `${value.replace(' ', 'T')}Z`).toLocaleDateString('en-CA')
}
const dayGroups = computed(() => {
  const today = todayISO(), yesterday = addDays(today, -1)
  const days: { id: string; label: string; items: TaskGroup<InboxNotification>[] }[] = [
    { id: 'today', label: 'Today', items: [] }, { id: 'yesterday', label: 'Yesterday', items: [] }, { id: 'earlier', label: 'Earlier', items: [] },
  ]
  for (const g of groups.value) {
    const d = localDay(g.latest.created_at)
    days[d === today ? 0 : d === yesterday ? 1 : 2].items.push(g)
  }
  return days.filter(d => d.items.length)
})
/** Row order (task ids) for the keyboard. */
const order = computed(() => dayGroups.value.flatMap(d => d.items.map(g => g.taskId)))

// ---------------------------------------------------------------- selection & the pane
/** Selected row = task id. */
const selected = ref<number | null>(null)
/** Last known group of the selected task: the pane keeps showing it if a reload drops the row. */
const paneGroup = shallowRef<TaskGroup<InboxNotification> | null>(null)
/** Notifications that were unread when the task was opened ("New since you last looked"). */
const paneNewIds = ref<number[]>([])
watch([selected, groups], ([sel], [oldSel]) => {
  const g = sel == null ? undefined : groupOf.value.get(sel)
  // Split view: notifications arriving for the task I'm looking at are read on arrival (and listed as new).
  if (g && sel === oldSel && isSplit.value && paneGroup.value?.taskId === sel) {
    const known = new Set(paneGroup.value.ids)
    const arrived = g.unreadIds.filter(id => !known.has(id))
    if (arrived.length) { paneNewIds.value = [...paneNewIds.value, ...arrived]; void markRead(arrived) }
  }
  if (g) paneGroup.value = g
  else if (sel == null) paneGroup.value = null
})

function open(g: TaskGroup<InboxNotification>) {
  if (selected.value !== g.taskId) paneNewIds.value = g.unreadIds
  selected.value = g.taskId
  paneGroup.value = g
  if (isSplit.value) rememberTask(g.taskId)
  else peekTaskId.value = g.taskId
  if (g.unread) markRead(g.unreadIds)
}
function toggleRead(g: TaskGroup<InboxNotification>) { return g.unread ? markRead(g.unreadIds) : markUnread(g.ids) }
function toggleArchive(g: TaskGroup<InboxNotification>) {
  const ids = order.value, i = ids.indexOf(g.taskId)
  const next = ids[i + 1] ?? ids[i - 1] ?? null
  void (g.latest.archived_at ? unarchive(g.ids) : archive(g.ids))
  if (selected.value === g.taskId) {
    selected.value = null
    const n = next == null ? undefined : groupOf.value.get(next)
    if (n && (isSplit.value || peekTaskId.value != null)) open(n)
    else selected.value = next
  }
}

// ---------------------------------------------------------------- keyboard
function typing(target: EventTarget | null) {
  const el = target as HTMLElement | null
  return !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))
}
function move(delta: number) {
  const ids = order.value
  if (!ids.length) return
  const i = selected.value == null ? -1 : ids.indexOf(selected.value)
  const id = ids[Math.min(ids.length - 1, Math.max(0, i === -1 ? (delta > 0 ? 0 : ids.length - 1) : i + delta))]
  const g = groupOf.value.get(id)
  // Split view: the pane follows the selection; narrow: so does an open task panel.
  if (g && (isSplit.value || peekTaskId.value != null)) open(g)
  else selected.value = id
  nextTick(() => document.querySelector(`[data-inbox-task="${id}"]`)?.scrollIntoView({ block: 'nearest' }))
}
function onKey(e: KeyboardEvent) {
  if (e.metaKey || e.ctrlKey || e.altKey || typing(e.target)) return
  if (document.querySelector('[role=menu], [role=listbox]')) return
  // Other dialogs block us; the task panel doesn't (so j/k and ↑/↓ can step through the inbox).
  if (document.querySelector('[role=dialog]') && peekTaskId.value == null) return
  const key = e.key
  if (key === 'j' || key === 'k' || key === 'ArrowDown' || key === 'ArrowUp') { e.preventDefault(); move(key === 'j' || key === 'ArrowDown' ? 1 : -1); return }
  if (key === 'R') { e.preventDefault(); markAllRead(); return }
  const g = selected.value == null ? undefined : groupOf.value.get(selected.value)
  if (!g) return
  if ((key === 'Enter' || key === 'o') && peekTaskId.value == null) { e.preventDefault(); open(g) }
  else if (key === 'r') { e.preventDefault(); toggleRead(g) }
  else if (key === 'e') { e.preventDefault(); toggleArchive(g) }
}

const emptyText = computed(() => (q.value ? 'Nothing matches your search' : showArchived.value ? 'No archived notifications'
  : inboxFilter.value === 'unread' || inboxFilter.value === 'all' ? "You're all caught up" : 'Nothing here'))
const paneArchived = computed(() => !!paneGroup.value?.latest.archived_at)
</script>

<template>
  <div class="flex min-h-0 flex-1">
    <!-- ============ List ============ -->
    <div class="flex min-h-0 w-full flex-col lg:w-[380px] lg:shrink-0 lg:border-r xl:w-[440px]">
      <div class="flex h-10 shrink-0 items-center gap-1.5 px-3">
        <span class="text-xs text-faint">{{ showArchived ? 'Archived' : unreadCount ? `${unreadCount} unread` : 'No unread' }}</span>
        <div class="flex-1" />
        <button type="button" class="chip shrink-0" :disabled="!unreadCount" title="Mark all read (Shift+R)" @click="markAllRead()">
          <CheckCheck class="size-3.5" /> Mark all read
        </button>
        <button type="button" :class="cn('chip shrink-0 px-1.5', showArchived && 'bg-selected text-foreground')" :aria-pressed="showArchived"
          :title="showArchived ? 'Back to the inbox' : 'Show archived'" @click="showArchived = !showArchived">
          <Archive class="size-3.5" />
        </button>
      </div>
      <nav class="flex h-9 shrink-0 items-end gap-3 border-b px-3" aria-label="Inbox filter">
        <button v-for="t in TABS" :key="t.value" type="button"
          :class="cn('-mb-px flex h-9 items-center gap-1.5 border-b-2 border-transparent text-xs font-medium text-muted-foreground transition-colors hover:text-foreground',
            inboxFilter === t.value && 'border-primary text-foreground')"
          @click="setFilter(t.value)">
          {{ t.label }}
          <span v-if="t.value === 'unread' && unreadCount" class="text-[11px] tabular-nums text-faint">{{ unreadCount > 99 ? '99+' : unreadCount }}</span>
        </button>
      </nav>

      <div class="min-h-0 flex-1 overflow-y-auto px-1.5 py-1.5">
        <section v-for="d in dayGroups" :key="d.id" class="mb-2">
          <p class="section-label px-2 pt-1.5 pb-1">{{ d.label }}</p>
          <NotificationRow v-for="g in d.items" :key="g.taskId" :data-inbox-task="g.taskId" :group="g" :selected="selected === g.taskId"
            @open="open(g)" @toggle-read="toggleRead(g)" @toggle-archive="toggleArchive(g)" />
        </section>

        <div v-if="!dayGroups.length && !inboxLoading" class="flex flex-col items-center gap-2 py-16 text-center">
          <InboxIcon class="size-5 text-faint" />
          <p class="text-xs text-muted-foreground">{{ emptyText }}</p>
          <button v-if="inboxFilter !== 'all' || showArchived" type="button" class="text-xs text-primary hover:underline" @click="setFilter('all'); showArchived = false">Show all notifications</button>
        </div>
      </div>

      <div class="flex h-8 shrink-0 items-center gap-3 border-t px-3 text-[11px] text-faint">
        <span>j / k move</span><span>e archive</span><span>r read</span><span>⇧R all read</span>
      </div>
    </div>

    <!-- ============ Selected task (wide screens) ============ -->
    <div v-if="isSplit" class="flex min-h-0 min-w-0 flex-1">
      <InboxTaskPane v-if="paneGroup" :task-id="paneGroup.taskId" :items="paneGroup.items" :new-ids="paneNewIds"
        :unread="paneGroup.unread" :archived="paneArchived" @toggle-read="toggleRead(paneGroup)" @toggle-archive="toggleArchive(paneGroup)" />
      <div v-else class="flex flex-1 flex-col items-center justify-center gap-2 text-center">
        <InboxIcon class="size-5 text-faint" />
        <p class="text-xs text-muted-foreground">{{ groups.length ? 'Select a notification' : "You're all caught up" }}</p>
        <p v-if="groups.length" class="text-[11px] text-faint"><span class="kbd">J</span> / <span class="kbd">K</span> to move through the list</p>
      </div>
    </div>
  </div>
</template>
