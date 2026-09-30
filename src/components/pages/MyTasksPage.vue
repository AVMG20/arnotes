<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { ChevronDown, ListTodo, Plus } from '@lucide/vue'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import AssignedTaskRow from '@/components/inbox/AssignedTaskRow.vue'
import type { Task } from '@/lib/types'
import { isClosed } from '@/lib/meta'
import { BUCKETS, bucketOf, compareByDue, priorityRank } from '@/lib/taskBuckets'
import { cn } from '@/lib/utils'
import { data, filters, me, peekTaskId, project } from '@/stores/workspace'
import { loadMentionedTasks, mentionedTaskIds } from '@/stores/inbox'
import { useQuickAdd } from '@/components/inbox/quickAdd'

/*
 * My tasks (#/my-tasks, G M): cross-project task lists — Assigned / Mentioned / Created, open or done,
 * bucketed by due date. Clicking a task opens it in the task panel (`peekTaskId`).
 * Keys: j/k or ↑/↓ move, Enter/o open.
 */
type Tab = 'assigned' | 'mentioned' | 'created'
type Segment = 'open' | 'done'
type Sort = 'due' | 'priority' | 'project'

function readPref(key: string, fallback: string) { try { return localStorage.getItem(key) ?? fallback } catch { return fallback } }
function writePref(key: string, value: string) { try { localStorage.setItem(key, value) } catch { /* private mode */ } }

const TABS: Tab[] = ['assigned', 'mentioned', 'created']
const storedTab = readPref('arnotes-my-tasks-tab', 'assigned') as Tab
const tab = ref<Tab>(TABS.includes(storedTab) ? storedTab : 'assigned')
watch(tab, v => { writePref('arnotes-my-tasks-tab', v); selected.value = null })

const segment = ref<Segment>('open')
const storedSort = readPref('arnotes-inbox-sort', 'due') as Sort
const sort = ref<Sort>(['due', 'priority', 'project'].includes(storedSort) ? storedSort : 'due')
watch(sort, v => writePref('arnotes-inbox-sort', v))

onMounted(() => {
  loadMentionedTasks()
  window.addEventListener('keydown', onKey)
})
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

const q = computed(() => filters.search.trim().toLowerCase())
const pools = computed(() => {
  const id = me.value?.id
  const all = data.value.tasks
  return {
    assigned: all.filter(t => t.assignee_id === id),
    mentioned: all.filter(t => mentionedTaskIds.value.has(t.id)),
    created: all.filter(t => t.created_by === id),
  }
})
const tabCount = (t: Tab) => pools.value[t].filter(x => !isClosed(x.status)).length
const pool = computed(() => pools.value[tab.value].filter(t => !q.value || t.title.toLowerCase().includes(q.value)))

function compare(a: Task, b: Task) {
  if (sort.value === 'priority') return priorityRank[a.priority] - priorityRank[b.priority] || (a.due_date ?? '9999').localeCompare(b.due_date ?? '9999')
  if (sort.value === 'project') return (project(a.project_id)?.identifier ?? '').localeCompare(project(b.project_id)?.identifier ?? '') || a.seq - b.seq
  return compareByDue(a, b)
}
const sections = computed(() => {
  if (segment.value === 'done') {
    const done = pool.value.filter(t => isClosed(t.status))
      .sort((a, b) => (b.completed_at ?? b.updated_at).localeCompare(a.completed_at ?? a.updated_at))
    return done.length ? [{ id: 'done', label: 'Completed', tasks: done }] : []
  }
  const open = pool.value.filter(t => !isClosed(t.status))
  return BUCKETS.map(b => ({ ...b, tasks: open.filter(t => bucketOf(t) === b.id).sort(compare) })).filter(s => s.tasks.length)
})
const order = computed(() => sections.value.flatMap(s => s.tasks.map(t => t.id)))
const EMPTY: Record<Tab, string> = { assigned: 'Nothing assigned to you', mentioned: 'No tasks mention you yet', created: "You haven't created any tasks" }

// Quick add (Assigned tab): creates a task assigned to me.
const { options: projectOptions, projectId: addProjectId, title: addTitle, add: addTask } = useQuickAdd()

// ---------------------------------------------------------------- keyboard
const selected = ref<number | null>(null)
function typing(target: EventTarget | null) {
  const el = target as HTMLElement | null
  return !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))
}
function move(delta: number) {
  const ids = order.value
  if (!ids.length) return
  const i = selected.value == null ? -1 : ids.indexOf(selected.value)
  selected.value = ids[Math.min(ids.length - 1, Math.max(0, i === -1 ? (delta > 0 ? 0 : ids.length - 1) : i + delta))]
  // With the task panel open, the preview follows the selection.
  if (peekTaskId.value != null) peekTaskId.value = selected.value
  nextTick(() => document.querySelector(`[data-task-row="${selected.value}"]`)?.scrollIntoView({ block: 'nearest' }))
}
function onKey(e: KeyboardEvent) {
  if (e.metaKey || e.ctrlKey || e.altKey || typing(e.target)) return
  if (document.querySelector('[role=menu], [role=listbox]')) return
  if (document.querySelector('[role=dialog]') && peekTaskId.value == null) return
  const key = e.key
  if (key === 'j' || key === 'k' || key === 'ArrowDown' || key === 'ArrowUp') { e.preventDefault(); move(key === 'j' || key === 'ArrowDown' ? 1 : -1) }
  else if ((key === 'Enter' || key === 'o') && selected.value != null && peekTaskId.value == null) { e.preventDefault(); peekTaskId.value = selected.value }
}
</script>

<template>
  <div class="flex flex-1 min-h-0 flex-col">
    <div class="flex h-11 shrink-0 items-center gap-2 overflow-x-auto border-b px-4">
      <nav class="flex shrink-0 items-center rounded-lg bg-muted p-0.5" aria-label="My tasks">
        <button v-for="t in TABS" :key="t" type="button"
          :class="cn('flex h-6 items-center gap-1.5 rounded-md px-2.5 text-xs font-medium capitalize text-muted-foreground transition-colors hover:text-foreground', tab === t && 'bg-background text-foreground shadow-sm')"
          @click="tab = t">
          {{ t }}
          <span v-if="t !== 'mentioned' || mentionedTaskIds.size" class="text-[11px] tabular-nums text-faint">{{ tabCount(t) }}</span>
        </button>
      </nav>
      <div class="flex-1" />
      <nav class="flex shrink-0 items-center rounded-lg bg-muted p-0.5" aria-label="Task state">
        <button v-for="s in (['open', 'done'] as const)" :key="s" type="button"
          :class="cn('h-6 rounded-md px-2.5 text-xs font-medium capitalize text-muted-foreground transition-colors hover:text-foreground', segment === s && 'bg-background text-foreground shadow-sm')"
          @click="segment = s">{{ s }}</button>
      </nav>
      <WorkspaceSelect v-if="segment === 'open'" v-model="sort" label="Sort" :options="[{ value: 'due', label: 'Due date' }, { value: 'priority', label: 'Priority' }, { value: 'project', label: 'Project' }]" />
    </div>

    <div class="flex-1 min-h-0 overflow-y-auto px-4 py-3">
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

      <section v-for="s in sections" :key="s.id" class="mb-4">
        <p class="section-label mb-1.5 flex items-center gap-1.5" :class="s.id === 'overdue' ? 'text-destructive' : ''">{{ s.label }} <span class="text-faint">{{ s.tasks.length }}</span></p>
        <div class="divide-y rounded-md border">
          <AssignedTaskRow v-for="t in s.tasks" :key="t.id" :data-task-row="t.id" :task="t" :selected="selected === t.id" :show-assignee="tab !== 'assigned'"
            @open="selected = t.id; peekTaskId = t.id" />
        </div>
      </section>

      <div v-if="!sections.length" class="flex flex-col items-center gap-2 py-16 text-center">
        <ListTodo class="size-5 text-faint" />
        <p class="text-xs text-muted-foreground">{{ q ? 'Nothing matches your search' : segment === 'done' ? 'No completed tasks yet' : EMPTY[tab] }}</p>
        <button v-if="segment === 'done'" type="button" class="text-xs text-primary hover:underline" @click="segment = 'open'">Show open tasks</button>
      </div>
    </div>
  </div>
</template>
