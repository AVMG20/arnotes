<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { ArrowRight, ChevronDown, Eye, History, Plus, Sparkles } from '@lucide/vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import AssignedTaskRow from '@/components/inbox/AssignedTaskRow.vue'
import NotificationRow from '@/components/inbox/NotificationRow.vue'
import CompactTaskRow from '@/components/home/CompactTaskRow.vue'
import HomeFilterMenu from '@/components/home/HomeFilterMenu.vue'
import HomeScratchpad from '@/components/home/HomeScratchpad.vue'
import { useQuickAdd } from '@/components/inbox/quickAdd'
import type { InboxNotification } from '@/lib/types'
import { isClosed, todayISO } from '@/lib/meta'
import { BUCKETS, bucketOf, compareByDue, type Bucket } from '@/lib/taskBuckets'
import { groupByTask, needsYou, type TaskGroup } from '@/lib/inboxGroups'
import { emptyHomeFilters, HOME_FILTERS_KEY, matchesHomeFilters, readHomeFilters, writeHomeFilters, type HomeFilters } from '@/lib/homeFilters'
import { data, me, navigate, peekTaskId, project } from '@/stores/workspace'
import { inboxFilter, loadInbox, markRead, notifications, openInbox, showArchived } from '@/stores/inbox'
import { recentTasks } from '@/stores/recentTasks'

/*
 * Home = my work first. Left: my open tasks by urgency (filterable, quick add). Right: what needs me
 * (unread mentions / assignments / due reminders — the rest stays in the Inbox), tasks in review,
 * my scratchpad, recently opened tasks. Everything opens in the task panel (`peekTaskId`).
 */
const BUCKET_LIMIT = 8
const LABELS: Partial<Record<Bucket, string>> = { today: 'Today & tomorrow' }

// ---------- notifications: Home reads the shared list as "unread, not archived" ----------
onMounted(() => {
  inboxFilter.value = 'unread'
  showArchived.value = false
  void loadInbox()
})

// ---------- my work ----------
function readFilters(groupId: number) { try { return readHomeFilters(localStorage.getItem(HOME_FILTERS_KEY), groupId) } catch { return readHomeFilters(null, groupId) } }
const homeFilters = ref<HomeFilters>(readFilters(data.value.group.id))
watch(() => data.value.group.id, id => { homeFilters.value = readFilters(id) })
function setFilters(f: HomeFilters) {
  homeFilters.value = f
  try { localStorage.setItem(HOME_FILTERS_KEY, writeHomeFilters(localStorage.getItem(HOME_FILTERS_KEY), data.value.group.id, f)) } catch { /* private mode */ }
}

const mine = computed(() => data.value.tasks.filter(t => t.assignee_id === me.value?.id && !isClosed(t.status)))
const filtered = computed(() => { const today = todayISO(); return mine.value.filter(t => matchesHomeFilters(t, homeFilters.value, today)) })
const hidden = computed(() => mine.value.length - filtered.value.length)
const expanded = ref(new Set<Bucket>())
const sections = computed(() => {
  const today = todayISO()
  const sorted = [...filtered.value].sort(compareByDue)
  return BUCKETS.map(b => {
    const all = sorted.filter(t => bucketOf(t, today, 1) === b.id)
    return { id: b.id, label: LABELS[b.id] ?? b.label, total: all.length, tasks: expanded.value.has(b.id) ? all : all.slice(0, BUCKET_LIMIT) }
  }).filter(s => s.total)
})
function expand(id: Bucket) { expanded.value = new Set([...expanded.value, id]) }
const { options: projectOptions, projectId: addProjectId, title: addTitle, add: addTask } = useQuickAdd()

// ---------- needs you ----------
const needs = computed(() => needsYou(notifications.value, 5))
const needsGroups = computed(() => groupByTask(needs.value.items))
function openNeed(g: TaskGroup<InboxNotification>) {
  peekTaskId.value = g.taskId
  // Reading it here reads the whole task's unread notifications (the Inbox shows one row per task).
  void markRead(notifications.value.filter(n => n.task_id === g.taskId && !n.read_at).map(n => n.id))
}

// ---------- in review: open review-category tasks I'm assigned to, created, or follow (inbox updates) ----------
const followed = computed(() => new Set(notifications.value.map(n => n.task_id)))
const inReview = computed(() => data.value.tasks
  .filter(t => t.status === 'in_review' && (t.assignee_id === me.value?.id || t.created_by === me.value?.id || followed.value.has(t.id)))
  .sort((a, b) => b.updated_at.localeCompare(a.updated_at))
  .slice(0, 6))
</script>

<template>
  <div class="min-h-0 flex-1 overflow-y-auto">
    <div class="mx-auto grid max-w-[1180px] grid-cols-[minmax(0,1fr)] items-start gap-4 px-4 py-4 sm:px-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
      <!-- ============ My work ============ -->
      <section class="rounded-lg border bg-card">
        <header class="flex min-h-10 flex-wrap items-center gap-1.5 border-b px-3 py-2">
          <span class="text-[13px] font-semibold">My work</span>
          <span class="mr-1 text-xs tabular-nums text-faint">· {{ filtered.length }} open</span>
          <HomeFilterMenu :model-value="homeFilters" :tasks="mine" @update:model-value="setFilters" />
          <button type="button" class="ml-auto flex shrink-0 items-center gap-1 text-xs text-muted-foreground hover:text-foreground" @click="navigate({ name: 'my-tasks' })">
            All my tasks <ArrowRight class="size-3" />
          </button>
        </header>

        <div v-if="projectOptions.length" class="flex h-9 items-center gap-2 border-b px-3">
          <Plus class="size-3.5 shrink-0 text-faint" />
          <input v-model="addTitle" placeholder="Add a task for me…" aria-label="Add a task for me" class="h-full min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint" @keydown.enter.prevent="addTask" />
          <OptionPicker v-model="addProjectId" :options="projectOptions" width="w-64">
            <button type="button" class="chip chip-ghost shrink-0" title="Project for the new task">
              <ProjectIcon v-if="project(addProjectId)" :project="project(addProjectId)!" :size="12" />
              {{ project(addProjectId)?.identifier ?? 'Project' }}<ChevronDown class="size-3" />
            </button>
          </OptionPicker>
        </div>

        <div v-if="sections.length" class="pb-1.5">
          <div v-for="s in sections" :key="s.id">
            <p class="section-label flex items-center gap-1.5 px-3 pt-3 pb-1" :class="s.id === 'overdue' ? 'text-destructive' : ''">{{ s.label }} <span class="text-faint">{{ s.total }}</span></p>
            <div class="px-1">
              <AssignedTaskRow v-for="t in s.tasks" :key="t.id" :task="t" :selected="peekTaskId === t.id" class="rounded-md" @open="peekTaskId = t.id" />
              <button v-if="s.total > s.tasks.length" type="button" class="flex h-8 w-full items-center px-2 text-xs text-muted-foreground hover:text-foreground" @click="expand(s.id)">
                Show {{ s.total - s.tasks.length }} more
              </button>
            </div>
          </div>
        </div>
        <div v-else class="flex flex-col items-center gap-2 py-10 text-center">
          <Sparkles class="size-5 text-faint" />
          <p class="text-xs text-muted-foreground">{{ hidden ? 'Everything is hidden by your filters' : 'Nothing assigned to you' }}</p>
        </div>
        <p v-if="hidden" class="border-t px-3 py-2 text-xs text-faint">
          {{ hidden }} hidden by filters ·
          <button type="button" class="hover:text-foreground hover:underline" @click="setFilters(emptyHomeFilters())">Show all</button>
        </p>
      </section>

      <!-- ============ Right column ============ -->
      <div class="space-y-4">
        <!-- Needs you -->
        <section class="rounded-lg border bg-card">
          <header class="flex h-9 items-center gap-2 border-b px-3">
            <span class="text-[13px] font-semibold">Needs you</span>
            <span v-if="needsGroups.length" class="text-xs tabular-nums text-faint">{{ needsGroups.length }}</span>
          </header>
          <div v-if="needsGroups.length" class="p-1">
            <NotificationRow v-for="g in needsGroups" :key="g.taskId" :group="g" compact :selected="peekTaskId === g.taskId" @open="openNeed(g)" />
          </div>
          <p v-else class="px-3 py-3 text-xs text-muted-foreground">Nothing needs you right now</p>
          <button v-if="needs.others" type="button" class="flex h-8 w-full items-center gap-1 border-t px-3 text-xs text-muted-foreground hover:text-foreground" @click="openInbox('unread')">
            + {{ needs.others }} other update{{ needs.others === 1 ? '' : 's' }} on tasks you follow · Inbox <ArrowRight class="size-3" />
          </button>
        </section>

        <!-- In review -->
        <section v-if="inReview.length" class="rounded-lg border bg-card">
          <header class="flex h-9 items-center gap-2 border-b px-3">
            <Eye class="size-3.5 text-muted-foreground" />
            <span class="text-[13px] font-semibold">In review</span>
            <span class="text-xs tabular-nums text-faint">{{ inReview.length }}</span>
          </header>
          <div class="p-1">
            <CompactTaskRow v-for="t in inReview" :key="t.id" :task="t" show-assignee />
          </div>
        </section>

        <HomeScratchpad />

        <!-- Jump back in -->
        <section v-if="recentTasks.length" class="rounded-lg border bg-card">
          <header class="flex h-9 items-center gap-2 border-b px-3">
            <History class="size-3.5 text-muted-foreground" />
            <span class="text-[13px] font-semibold">Jump back in</span>
          </header>
          <div class="p-1">
            <CompactTaskRow v-for="t in recentTasks" :key="t.id" :task="t" />
          </div>
        </section>
      </div>
    </div>
  </div>
</template>
