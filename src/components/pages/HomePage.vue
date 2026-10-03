<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { ArrowRight, Bell, Plus, Sparkles } from '@lucide/vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import NotificationRow from '@/components/inbox/NotificationRow.vue'
import TaskContextMenu from '@/components/views/TaskContextMenu.vue'
import HomeTaskRow from '@/components/home/HomeTaskRow.vue'
import HomeFilterMenu from '@/components/home/HomeFilterMenu.vue'
import HomeScratchpad from '@/components/home/HomeScratchpad.vue'
import HomePinned from '@/components/home/HomePinned.vue'
import { useQuickAdd } from '@/components/home/quickAdd'
import { RENDER_PAGE, useRenderLimit } from '@/components/views/renderLimit'
import type { InboxNotification } from '@/lib/types'
import { isClosed, taskKey, todayISO } from '@/lib/meta'
import { BUCKETS, bucketOf, compareByDue, type Bucket } from '@/lib/taskBuckets'
import { groupByTask, groupKey, needsYou, type TaskGroup } from '@/lib/inboxGroups'
import { emptyHomeFilters, HOME_FILTERS_KEY, matchesHomeFilters, readHomeFilters, writeHomeFilters, type ColumnRef, type HomeFilters } from '@/lib/homeFilters'
import { data, me, peekTaskId, project, taskById, tempIdOf } from '@/stores/workspace'
import { stateById } from '@/stores/states'
import { inboxFilter, liveTask, loadInbox, markRead, notifications, openInbox, openNotification, showArchived, showSnoozed } from '@/stores/inbox'
import { recentTasks } from '@/stores/recentTasks'

/*
 * Home = my work first, on the full page width, flat sections (no cards except "Needs you").
 * Top of the left column: Pinned — the tasks I pinned (HomePinned.vue; hidden while nothing is pinned).
 * Left: My work — all my open tasks by urgency (filterable, quick add below); this IS the task list
 * (there is no separate My tasks page). Right: Needs you (unread mentions / assignments / due
 * reminders; the rest stays in the Inbox), In review, my scratchpad, recently opened tasks.
 * Everything opens in the task panel (`peekTaskId`).
 */
const LABELS: Partial<Record<Bucket, string>> = { today: 'Today & tomorrow' }

// ---------- notifications: Home reads the shared list as "unread, not archived" ----------
onMounted(() => {
  inboxFilter.value = 'all'   // Needs you keeps read items too (they must not vanish once opened)
  showArchived.value = false
  showSnoozed.value = false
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

// Everything assigned to me; which columns count (open ones by default) is part of the filters.
const assigned = computed(() => data.value.tasks.filter(t => t.assignee_id === me.value?.id))
const columnOf = (t: { state_id?: number | null }): ColumnRef | undefined => (t.state_id != null ? stateById.value.get(t.state_id) : undefined)
const visibleWith = (f: HomeFilters) => { const today = todayISO(); return assigned.value.filter(t => matchesHomeFilters(t, f, today, columnOf(t))) }
/** My open work (default columns): the base the filters narrow down, and the menu's options. */
const mine = computed(() => visibleWith(emptyHomeFilters()))
const filtered = computed(() => visibleWith(homeFilters.value))
const hidden = computed(() => { const shown = new Set(filtered.value.map(t => t.id)); return mine.value.filter(t => !shown.has(t.id)).length })
const sections = computed(() => {
  const today = todayISO()
  const sorted = [...filtered.value].sort(compareByDue)
  const open = sorted.filter(t => !isClosed(t.status))
  // Done / cancelled columns (when shown via the filters) are never "overdue": they get their own section.
  const closed = sorted.filter(t => isClosed(t.status))
  return [
    ...BUCKETS.map(b => ({ id: b.id as string, label: LABELS[b.id] ?? b.label, tasks: open.filter(t => bucketOf(t, today, 1) === b.id) })),
    { id: 'closed', label: 'Done & cancelled', tasks: closed },
  ].filter(s => s.tasks.length)
})
const { options: projectOptions, projectId: addProjectId, title: addTitle, add: addTask } = useQuickAdd()
// 20 rows per section (+ "Show more"), like the project views: thousands of assigned tasks took seconds.
const limit = useRenderLimit(() => JSON.stringify(homeFilters.value))

// ---------- needs you ----------
// Tasks that are done / cancelled need nothing any more.
// Note comment mentions (no task) always count.
const needs = computed(() => needsYou(notifications.value.filter(n => { const t = liveTask(n); return !t || !isClosed(t.status) }), 5))
const needsGroups = computed(() => groupByTask(needs.value.items))
function openNeed(g: TaskGroup<InboxNotification>) {
  openNotification(g.latest)
  // Reading it here reads the whole task's / note's unread notifications (the Inbox shows one row per task / note).
  void markRead(notifications.value.filter(n => groupKey(n) === g.key && !n.read_at).map(n => n.id))
}

// ---------- in review: open review-category tasks I'm assigned to, created, or follow (inbox updates) ----------
// Last updated first; the first REVIEW_LIMIT show, "+ N more" expands the rest in place (no separate page).
const REVIEW_LIMIT = 5
const followed = computed(() => new Set(notifications.value.map(n => n.task_id)))
const inReview = computed(() => data.value.tasks
  .filter(t => t.status === 'in_review' && (t.assignee_id === me.value?.id || t.created_by === me.value?.id || followed.value.has(t.id)))
  .sort((a, b) => b.updated_at.localeCompare(a.updated_at)))
/** Rows shown: REVIEW_LIMIT, then 20 more per click (a big workspace can have thousands in review). */
const reviewCount = ref(REVIEW_LIMIT)
const reviewShown = computed(() => inReview.value.slice(0, reviewCount.value))
</script>

<template>
  <div class="min-h-0 flex-1 overflow-y-auto">
    <div class="grid grid-cols-[minmax(0,1fr)] items-start gap-x-6 gap-y-[22px] px-4 py-5 sm:px-8 sm:py-6 lg:grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)]">
      <!-- ============ Pinned + My work ============ -->
      <section>
        <HomePinned />
        <header class="mb-1.5 flex min-h-7 flex-wrap items-center gap-1.5">
          <h2 class="mr-1 text-sm font-semibold">My work <span class="ml-1.5 font-normal text-faint">· {{ filtered.length }}</span></h2>
          <HomeFilterMenu :model-value="homeFilters" :tasks="mine" :assigned="assigned" @update:model-value="setFilters" />
        </header>

        <div v-for="s in sections" :key="s.id" class="mt-3 first:mt-0">
          <p class="section-label flex items-center gap-1.5 px-1.5 pb-1" :class="s.id === 'overdue' ? 'text-destructive' : ''">{{ s.label }} <span class="text-faint">{{ s.tasks.length }}</span></p>
          <HomeTaskRow v-for="t in limit.visible(s.id, s.tasks)" :key="tempIdOf(t.id) ?? t.id" :task="t" due />
          <button v-if="limit.hidden(s.id, s.tasks.length)" type="button" class="flex h-8 w-full items-center gap-1 px-1.5 text-xs text-muted-foreground hover:text-foreground" @click="limit.more(s.id)">
            Show {{ Math.min(RENDER_PAGE, limit.hidden(s.id, s.tasks.length)) }} more <span class="text-faint">· {{ limit.hidden(s.id, s.tasks.length) }} hidden</span>
          </button>
        </div>
        <p v-if="!sections.length" class="flex items-center gap-2 px-1.5 py-3 text-xs text-muted-foreground">
          <Sparkles class="size-3.5 text-faint" />{{ hidden ? 'Everything is hidden by your filters' : 'Nothing assigned to you' }}
        </p>
        <p v-if="hidden" class="px-1.5 pt-2 text-xs text-faint">
          {{ hidden }} hidden by filters ·
          <button type="button" class="hover:text-foreground hover:underline" @click="setFilters(emptyHomeFilters())">Show all</button>
        </p>

        <div v-if="projectOptions.length" class="mt-3 flex h-9 items-center gap-2 rounded-md border border-dashed px-2.5">
          <Plus class="size-3.5 shrink-0 text-faint" />
          <input v-model="addTitle" placeholder="Add a task for me…" aria-label="Add a task for me" class="h-full min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint" @keydown.enter.prevent="addTask" />
          <OptionPicker v-model="addProjectId" :options="projectOptions" width="w-64">
            <button type="button" class="shrink-0 rounded px-1 text-xs text-muted-foreground hover:bg-hover hover:text-foreground" title="Project for the new task">
              {{ project(addProjectId)?.name ?? 'Project' }}
            </button>
          </OptionPicker>
        </div>
      </section>

      <!-- ============ Right column ============ -->
      <div class="space-y-[22px]">
        <!-- Needs you: the one boxed element -->
        <section>
          <header class="mb-1.5 flex h-7 items-center">
            <h2 class="text-sm font-semibold">Needs you <span v-if="needsGroups.length" class="ml-1.5 font-normal text-faint">{{ needsGroups.length }}</span></h2>
            <button type="button" class="chip ml-auto h-6 px-1.5" title="Open Inbox" aria-label="Open Inbox" @click="openInbox()"><Bell class="size-3.5" /></button>
          </header>
          <div v-if="needsGroups.length || needs.others" class="divide-y overflow-hidden rounded-lg border bg-card">
            <template v-for="g in needsGroups" :key="g.key">
              <TaskContextMenu v-if="g.taskId != null && taskById.get(g.taskId)" :task="taskById.get(g.taskId)!">
                <NotificationRow :group="g" compact :selected="peekTaskId === g.taskId" @open="openNeed(g)" />
              </TaskContextMenu>
              <NotificationRow v-else :group="g" compact :selected="peekTaskId === g.taskId" @open="openNeed(g)" />
            </template>
            <button v-if="needs.others" type="button" class="flex h-9 w-full items-center gap-1 px-3 text-xs text-muted-foreground hover:bg-hover hover:text-foreground" @click="openInbox('unread')">
              + {{ needs.others }} more unread · Inbox <ArrowRight class="size-3" />
            </button>
          </div>
          <p v-else class="px-1.5 text-xs text-muted-foreground">Nothing needs you right now</p>
        </section>

        <!-- In review -->
        <section v-if="inReview.length">
          <header class="mb-1.5 flex h-7 items-center">
            <h2 class="text-sm font-semibold">In review <span class="ml-1.5 font-normal text-faint">{{ inReview.length }}</span></h2>
          </header>
          <HomeTaskRow v-for="t in reviewShown" :key="t.id" :task="t" />
          <button v-if="inReview.length > REVIEW_LIMIT" type="button" class="flex h-8 w-full items-center border-t px-1.5 text-xs text-muted-foreground hover:text-foreground"
            @click="reviewCount = reviewCount < inReview.length ? reviewCount + RENDER_PAGE : REVIEW_LIMIT">
            {{ reviewCount >= inReview.length ? 'Show less' : `+ ${inReview.length - reviewCount} more in review` }}
          </button>
        </section>

        <HomeScratchpad />

        <!-- Jump back in -->
        <section v-if="recentTasks.length">
          <header class="mb-1.5 flex h-7 items-center">
            <h2 class="text-sm font-semibold">Jump back in</h2>
          </header>
          <div class="flex flex-wrap gap-1.5">
            <button v-for="t in recentTasks" :key="t.id" type="button" class="inline-flex h-7 max-w-[16rem] items-center gap-1.5 rounded-md border px-2 text-xs hover:bg-hover"
              :title="t.title" @click="peekTaskId = t.id">
              <ProjectIcon v-if="project(t.project_id)" :project="project(t.project_id)!" :size="13" class="shrink-0" />
              <span class="task-key shrink-0">{{ taskKey(t, project(t.project_id)) }}</span>
              <span class="truncate">{{ t.title }}</span>
            </button>
          </div>
        </section>
      </div>
    </div>
  </div>
</template>
