<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Archive, CheckCheck, Inbox as InboxIcon } from '@lucide/vue'
import NotificationRow from '@/components/inbox/NotificationRow.vue'
import NotificationEvents from '@/components/inbox/NotificationEvents.vue'
import type { InboxNotification } from '@/lib/types'
import { groupByTask, type TaskGroup } from '@/lib/inboxGroups'
import { addDays, todayISO } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { filters, peekTaskId, stepTask } from '@/stores/workspace'
import {
  archive, inboxFilter, inboxLoading, liveTask, loadInbox, markAllRead, markRead, markUnread, notifications, saveInboxFilter,
  savedInboxFilter, showArchived, unarchive, unreadCount, type InboxFilter,
} from '@/stores/inbox'

/*
 * Inbox = notifications only: a centered list, one row per task (lib/inboxGroups.ts), grouped by day.
 * Opening a row opens the task in the regular task panel (TaskPeek, `peekTaskId`) and marks the task's
 * notifications read; moving the selection doesn't (unless the panel is open — then it follows).
 * A row's "+N" pill lists the individual events under it.
 * Keys: j/k or ↑/↓ move, Enter/o open, e archive, r read/unread, Shift+R mark all read.
 * No task-list tabs: my tasks are Home's My work (HomePage.vue).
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
watch([inboxFilter, showArchived], () => { selected.value = null; expanded.value = new Set(); loadInbox() })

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

/** Selected row = task id (keyboard highlight). */
const selected = ref<number | null>(null)
/** Rows whose individual events are listed under them (their "+N" pill). */
const expanded = ref(new Set<number>())
function toggleEvents(taskId: number) {
  const next = new Set(expanded.value)
  if (!next.delete(taskId)) next.add(taskId)
  expanded.value = next
}

function open(g: TaskGroup<InboxNotification>, stepping = false) {
  selected.value = g.taskId
  if (stepping) stepTask(g.taskId)
  else peekTaskId.value = g.taskId
  if (g.unread) markRead(g.unreadIds)
}
function toggleRead(g: TaskGroup<InboxNotification>) { return g.unread ? markRead(g.unreadIds) : markUnread(g.ids) }
function toggleArchive(g: TaskGroup<InboxNotification>) {
  const ids = order.value, i = ids.indexOf(g.taskId)
  const next = ids[i + 1] ?? ids[i - 1] ?? null
  void (g.latest.archived_at ? unarchive(g.ids) : archive(g.ids))
  if (selected.value !== g.taskId) return
  selected.value = next
  // With the task panel open, it moves on to the next row too.
  const n = next == null ? undefined : groupOf.value.get(next)
  if (n && peekTaskId.value != null) open(n, true)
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
  selected.value = id
  // With the task panel open, the panel follows the selection (that opens, so it reads); otherwise only the highlight moves.
  const g = groupOf.value.get(id)
  if (g && peekTaskId.value != null) open(g, true)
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
</script>

<template>
  <div class="min-h-0 flex-1 overflow-y-auto">
    <div class="mx-auto max-w-3xl px-4 pt-3 pb-6">
      <!-- Header: filter tabs + actions -->
      <div class="flex h-10 items-end gap-3 border-b">
        <nav class="flex items-end gap-3" aria-label="Inbox filter">
          <button v-for="t in TABS" :key="t.value" type="button"
            :class="cn('-mb-px flex h-10 items-center gap-1.5 border-b-2 border-transparent text-xs font-medium text-muted-foreground transition-colors hover:text-foreground',
              inboxFilter === t.value && 'border-primary text-foreground')"
            @click="setFilter(t.value)">
            {{ t.label }}
            <span v-if="t.value === 'unread' && unreadCount" class="text-[11px] tabular-nums text-faint">{{ unreadCount > 99 ? '99+' : unreadCount }}</span>
          </button>
        </nav>
        <div class="flex-1" />
        <div class="flex h-10 items-center gap-1.5">
          <button type="button" class="chip shrink-0" :disabled="!unreadCount" title="Mark all read (Shift+R)" @click="markAllRead()">
            <CheckCheck class="size-3.5" /><span class="max-sm:hidden">Mark all read</span>
          </button>
          <button type="button" :class="cn('chip shrink-0', showArchived && 'bg-selected text-foreground')" :aria-pressed="showArchived"
            :title="showArchived ? 'Back to the inbox' : 'Show archived'" @click="showArchived = !showArchived">
            <Archive class="size-3.5" /><span class="max-sm:hidden">Archived</span>
          </button>
        </div>
      </div>

      <!-- List -->
      <div class="py-1.5">
        <section v-for="d in dayGroups" :key="d.id" class="mb-2">
          <p class="section-label px-2 pt-2 pb-1">{{ d.label }}</p>
          <template v-for="g in d.items" :key="g.taskId">
            <NotificationRow :data-inbox-task="g.taskId" :group="g" :selected="selected === g.taskId" :expanded="expanded.has(g.taskId)"
              @open="open(g)" @toggle-read="toggleRead(g)" @toggle-archive="toggleArchive(g)" @toggle-events="toggleEvents(g.taskId)" />
            <NotificationEvents v-if="expanded.has(g.taskId)" :items="g.items" />
          </template>
        </section>

        <div v-if="!dayGroups.length && !inboxLoading" class="flex flex-col items-center gap-2 py-16 text-center">
          <InboxIcon class="size-5 text-faint" />
          <p class="text-xs text-muted-foreground">{{ emptyText }}</p>
          <button v-if="inboxFilter !== 'all' || showArchived" type="button" class="text-xs text-primary hover:underline" @click="setFilter('all'); showArchived = false">Show all notifications</button>
        </div>
      </div>

      <p v-if="dayGroups.length" class="flex flex-wrap justify-center gap-x-3 gap-y-1 border-t pt-3 text-[11px] text-faint max-sm:hidden">
        <span>j / k move</span><span>Enter open</span><span>e archive</span><span>r read</span><span>⇧R all read</span>
      </p>
    </div>
  </div>
</template>
