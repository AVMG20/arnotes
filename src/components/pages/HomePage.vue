<script setup lang="ts">
import { computed, onMounted } from 'vue'
import { ArrowRight, Bell, CheckCheck, ListTodo, Sparkles } from '@lucide/vue'
import NotificationCard from '@/components/inbox/NotificationCard.vue'
import AssignedTaskRow from '@/components/inbox/AssignedTaskRow.vue'
import type { InboxNotification } from '@/lib/types'
import { isClosed } from '@/lib/meta'
import { BUCKETS, bucketOf, compareByDue } from '@/lib/taskBuckets'
import { data, me, newTask, peekTaskId } from '@/stores/workspace'
import {
  archive, inboxFilter, inboxLoading, markAllRead, markRead, markUnread, notifications, openInbox, loadInbox, showArchived, unarchive, unreadCount,
} from '@/stores/inbox'

/*
 * Home = a small Inbox: latest notifications (unread first) and my open tasks by urgency.
 * The full lists (filters, archive, Mentioned / Created tabs, keyboard nav) live on the Inbox page.
 */
const NOTIFICATION_LIMIT = 8
const TASK_LIMIT = 10

const firstName = computed(() => (me.value?.name ?? '').split(/\s+/)[0] || 'there')
const greeting = computed(() => {
  const h = new Date().getHours()
  return h < 5 ? 'Working late' : h < 12 ? 'Good morning' : h < 18 ? 'Good afternoon' : 'Good evening'
})
const today = new Intl.DateTimeFormat('en', { weekday: 'long', month: 'long', day: 'numeric' }).format(new Date())

// ---------- notifications ----------
// The shared list may still carry the Inbox page's filter / archived toggle: Home always shows plain activity.
onMounted(() => {
  inboxFilter.value = 'all'
  showArchived.value = false
  void loadInbox()
})
const latest = computed(() => {
  const list = notifications.value.filter(n => !n.archived_at)
  const byTime = (a: InboxNotification, b: InboxNotification) => b.created_at.localeCompare(a.created_at) || b.id - a.id
  return [...list.filter(n => !n.read_at).sort(byTime), ...list.filter(n => n.read_at).sort(byTime)].slice(0, NOTIFICATION_LIMIT)
})
function openNotification(n: InboxNotification) {
  peekTaskId.value = n.task_id
  if (!n.read_at) void markRead([n.id])
}

// ---------- assigned to me ----------
const mine = computed(() => data.value.tasks.filter(t => t.assignee_id === me.value?.id && !isClosed(t.status)))
const sections = computed(() => {
  const sorted = [...mine.value].sort(compareByDue)
  let left = TASK_LIMIT
  return BUCKETS.map(b => {
    const all = sorted.filter(t => bucketOf(t) === b.id)
    const tasks = all.slice(0, left)
    left -= tasks.length
    return { ...b, total: all.length, tasks }
  }).filter(s => s.tasks.length)
})
const shown = computed(() => sections.value.reduce((n, s) => n + s.tasks.length, 0))
</script>

<template>
  <div class="min-h-0 flex-1 overflow-y-auto">
    <div class="mx-auto max-w-[1180px] px-4 py-4 sm:px-6 sm:py-5">
      <div class="mb-4 flex items-baseline gap-2">
        <h1 class="text-[15px] font-semibold">{{ greeting }}, {{ firstName }}</h1>
        <span class="text-xs text-faint">{{ today }}</span>
      </div>

      <div class="grid grid-cols-[minmax(0,1fr)] items-start gap-4 lg:grid-cols-2">
        <!-- Notifications -->
        <section class="rounded-xl border bg-card">
          <header class="flex h-11 items-center gap-2 border-b px-3">
            <Bell class="size-3.5 text-muted-foreground" />
            <span class="text-[13px] font-semibold">Notifications</span>
            <span v-if="unreadCount" class="grid h-4 min-w-4 place-items-center rounded-full bg-primary px-1 text-[10px] font-semibold leading-none text-primary-foreground">{{ unreadCount > 99 ? '99+' : unreadCount }}</span>
            <button type="button" class="chip ml-auto shrink-0" :disabled="!unreadCount" title="Mark all read" @click="markAllRead()">
              <CheckCheck class="size-3.5" /> Mark all read
            </button>
          </header>
          <div v-if="latest.length" class="space-y-1.5 p-2">
            <NotificationCard v-for="n in latest" :key="n.id" :n="n" compact :peeking="peekTaskId === n.task_id" @open="openNotification(n)"
              @toggle-read="n.read_at ? markUnread([n.id]) : markRead([n.id])" @toggle-archive="n.archived_at ? unarchive([n.id]) : archive([n.id])" />
          </div>
          <div v-else-if="inboxLoading" class="py-10 text-center text-xs text-faint">Loading…</div>
          <div v-else class="flex flex-col items-center gap-2 py-10 text-center">
            <Sparkles class="size-5 text-faint" />
            <p class="text-xs text-muted-foreground">You're all caught up</p>
          </div>
          <footer class="border-t px-3 py-2">
            <button type="button" class="flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground" @click="openInbox('activity')">
              Open Inbox<template v-if="unreadCount"> ({{ unreadCount }} unread)</template> <ArrowRight class="size-3" />
            </button>
          </footer>
        </section>

        <!-- Assigned to me -->
        <section class="rounded-xl border bg-card">
          <header class="flex h-11 items-center gap-2 border-b px-3">
            <ListTodo class="size-3.5 text-muted-foreground" />
            <span class="text-[13px] font-semibold">Assigned to me</span>
            <span class="text-xs tabular-nums text-faint">{{ mine.length }}</span>
          </header>
          <div v-if="sections.length" class="space-y-3 p-2">
            <div v-for="s in sections" :key="s.id">
              <p class="section-label mb-1 flex items-center gap-1.5 px-1" :class="s.id === 'overdue' ? 'text-destructive' : ''">{{ s.label }} <span class="text-faint">{{ s.total }}</span></p>
              <div class="divide-y rounded-md border">
                <AssignedTaskRow v-for="t in s.tasks" :key="t.id" :task="t" :selected="peekTaskId === t.id" @open="peekTaskId = t.id" />
              </div>
            </div>
          </div>
          <div v-else class="flex flex-col items-center gap-2 py-10 text-center">
            <Sparkles class="size-5 text-faint" />
            <p class="text-xs text-muted-foreground">Nothing assigned to you</p>
            <button type="button" class="chip" @click="newTask({ assignee_id: me?.id ?? null })">New task</button>
          </div>
          <footer class="border-t px-3 py-2">
            <button type="button" class="flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground" @click="openInbox('assigned')">
              <template v-if="mine.length > shown">View all {{ mine.length }} in Inbox</template><template v-else>View all in Inbox</template> <ArrowRight class="size-3" />
            </button>
          </footer>
        </section>
      </div>
    </div>
  </div>
</template>
