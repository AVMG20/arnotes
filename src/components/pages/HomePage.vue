<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { ArrowRight, AtSign, CalendarDays, FolderKanban, Lock, Sparkles } from '@lucide/vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import StatusPicker from '@/components/props/StatusPicker.vue'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import type { Task } from '@/lib/types'
import { addDays, dateLabel, isClosed, isOverdue, plainText, taskKey, timeAgo, todayISO } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { canEditTask, data, me, member, navigate, newTask, openProject, peekTaskId, project, projectRestricted, updateTask } from '@/stores/workspace'
import { describe, loadInbox, markRead, notifications } from '@/stores/inbox'

const firstName = computed(() => (me.value?.name ?? '').split(/\s+/)[0] || 'there')
const greeting = computed(() => {
  const h = new Date().getHours()
  return h < 5 ? 'Working late' : h < 12 ? 'Good morning' : h < 18 ? 'Good afternoon' : 'Good evening'
})
const today = new Intl.DateTimeFormat('en', { weekday: 'long', month: 'long', day: 'numeric' }).format(new Date())
const weekEnd = addDays(todayISO(), 6)

// ---------- my work ----------
const mine = computed(() => data.value.tasks.filter(t => t.assignee_id === me.value?.id && !isClosed(t.status)))
const byDue = (a: Task, b: Task) => (a.due_date ?? '9999').localeCompare(b.due_date ?? '9999') || a.id - b.id
const buckets = computed(() => ({
  upcoming: mine.value.filter(t => t.due_date && !isOverdue(t)).sort(byDue),
  overdue: mine.value.filter(isOverdue).sort(byDue),
  nodate: mine.value.filter(t => !t.due_date).sort((a, b) => b.updated_at.localeCompare(a.updated_at)),
}))
type Bucket = keyof typeof buckets.value
const tab = ref<Bucket>(buckets.value.overdue.length ? 'overdue' : 'upcoming')
const tabs: { id: Bucket; label: string }[] = [{ id: 'upcoming', label: 'Upcoming' }, { id: 'overdue', label: 'Overdue' }, { id: 'nodate', label: 'No date' }]
const dueThisWeek = computed(() => mine.value.filter(t => t.due_date && t.due_date >= todayISO() && t.due_date <= weekEnd).length)

// ---------- for you (latest inbox notifications) ----------
onMounted(() => { if (!notifications.value.length) void loadInbox() })
const forYou = computed(() => notifications.value.filter(n => !n.archived_at).slice(0, 6))
function openNotification(n: (typeof forYou.value)[number]) {
  peekTaskId.value = n.task_id
  if (!n.read_at) void markRead([n.id])
}

// ---------- this week agenda (open tasks due in the next 7 days, whole workspace) ----------
const agenda = computed(() => Array.from({ length: 7 }, (_, i) => {
  const iso = addDays(todayISO(), i)
  const tasks = data.value.tasks.filter(t => t.due_date === iso && !isClosed(t.status)).sort((a, b) => Number(b.assignee_id === me.value?.id) - Number(a.assignee_id === me.value?.id))
  const label = i === 0 ? 'Today' : i === 1 ? 'Tomorrow' : new Intl.DateTimeFormat('en', { weekday: 'long' }).format(new Date(`${iso}T12:00:00`))
  return { iso, label, tasks }
}))

// ---------- projects ----------
const projectRows = computed(() => data.value.projects.map(p => {
  const tasks = data.value.tasks.filter(t => t.project_id === p.id && t.parent_id === null)
  const done = tasks.filter(t => isClosed(t.status)).length
  const people = [...new Set(tasks.map(t => t.assignee_id).filter((id): id is number => id != null))].slice(0, 3).map(id => member(id))
  return { project: p, open: tasks.length - done, done, total: tasks.length, people }
}))
</script>

<template>
  <div class="min-h-0 flex-1 overflow-y-auto">
    <div class="mx-auto max-w-[1280px] px-6 py-5">
      <!-- Greeting + inline counters (no stat cards) -->
      <div class="mb-5 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h1 class="text-[15px] font-semibold">{{ greeting }}, {{ firstName }}</h1>
          <p class="text-xs text-faint">{{ today }}</p>
        </div>
        <div class="flex items-center gap-1.5 text-xs">
          <button class="chip" @click="tab = 'upcoming'"><span class="font-semibold text-foreground tabular-nums">{{ mine.length }}</span> open</button>
          <button class="chip" :class="buckets.overdue.length ? 'border-destructive/40 text-destructive' : ''" @click="tab = 'overdue'">
            <span class="font-semibold tabular-nums">{{ buckets.overdue.length }}</span> overdue
          </button>
          <button class="chip"><span class="font-semibold text-foreground tabular-nums">{{ dueThisWeek }}</span> due this week</button>
        </div>
      </div>

      <div class="grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_340px]">
        <div class="space-y-4">
          <!-- My work -->
          <section class="rounded-xl border bg-card">
            <header class="flex h-11 items-center gap-2 border-b px-3">
              <span class="text-[13px] font-semibold">My work</span>
              <nav class="ml-2 flex rounded-lg bg-muted p-0.5">
                <button v-for="t in tabs" :key="t.id" :class="cn('flex h-6 items-center gap-1.5 rounded-md px-2 text-xs font-medium text-muted-foreground hover:text-foreground', tab === t.id && 'bg-background text-foreground shadow-sm')" @click="tab = t.id">
                  {{ t.label }}
                  <span class="tabular-nums" :class="t.id === 'overdue' && buckets.overdue.length ? 'text-destructive' : 'text-faint'">{{ buckets[t.id].length }}</span>
                </button>
              </nav>
              <button class="ml-auto flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground" @click="navigate({ name: 'inbox' })">All my tasks <ArrowRight class="size-3" /></button>
            </header>
            <div v-if="!buckets[tab].length" class="flex flex-col items-center gap-2 py-10 text-center">
              <Sparkles class="size-5 text-faint" />
              <p class="text-xs text-muted-foreground">{{ tab === 'overdue' ? 'Nothing overdue — nice.' : tab === 'upcoming' ? 'No upcoming deadlines.' : 'Every task has a date.' }}</p>
              <button v-if="tab !== 'overdue'" class="chip" @click="newTask({ assignee_id: me?.id ?? null })">New task</button>
            </div>
            <ul v-else class="divide-y">
              <li v-for="t in buckets[tab].slice(0, 12)" :key="t.id" class="group flex h-10 cursor-pointer items-center gap-2.5 px-3 hover:bg-hover" :class="peekTaskId === t.id && 'bg-selected'" @click="peekTaskId = t.id">
                <span @click.stop><StatusPicker :model-value="t.state_id" :status="t.status" :project-id="t.project_id" compact :disabled="!canEditTask(t)" @update:model-value="v => updateTask(t.id, { state_id: v })" /></span>
                <span class="task-key w-14 shrink-0">{{ taskKey(t, project(t.project_id)) }}</span>
                <span class="min-w-0 flex-1 truncate text-[13px]">{{ t.title }}</span>
                <span v-if="project(t.project_id)" class="hidden items-center gap-1 text-[11px] text-muted-foreground sm:flex">
                  <ProjectIcon :project="project(t.project_id)!" :size="12" />{{ project(t.project_id)!.name }}
                </span>
                <PriorityIcon :priority="t.priority" />
                <span v-if="t.due_date" class="w-16 shrink-0 text-right text-xs tabular-nums" :class="isOverdue(t) ? 'font-medium text-destructive' : 'text-muted-foreground'">{{ dateLabel(t.due_date, { relative: true }) }}</span>
                <span v-else class="w-16 shrink-0" />
              </li>
            </ul>
          </section>

          <!-- For you: who mentioned / assigned / commented -->
          <section class="rounded-xl border bg-card">
            <header class="flex h-11 items-center gap-2 border-b px-3">
              <AtSign class="size-3.5 text-muted-foreground" />
              <span class="text-[13px] font-semibold">For you</span>
              <button class="ml-auto flex items-center gap-1 text-xs text-muted-foreground hover:text-foreground" @click="navigate({ name: 'inbox' })">Open inbox <ArrowRight class="size-3" /></button>
            </header>
            <p v-if="!forYou.length" class="py-8 text-center text-xs text-faint">No mentions or assignments yet</p>
            <ul v-else class="divide-y">
              <li v-for="n in forYou" :key="n.id" class="flex cursor-pointer gap-3 px-3 py-2.5 hover:bg-hover" @click="openNotification(n)">
                <MemberAvatar :member="member(n.actor_id)" :size="24" class="mt-0.5" />
                <div class="min-w-0 flex-1">
                  <div class="flex items-center gap-2 text-[13px]">
                    <span class="font-medium">{{ describe(n) }}</span>
                    <span class="text-[11px] text-faint">{{ timeAgo(n.created_at) }}</span>
                    <span v-if="!n.read_at" class="ml-auto size-2 shrink-0 rounded-full bg-primary" title="Unread" />
                  </div>
                  <div class="mt-0.5 flex items-center gap-1.5 text-xs text-muted-foreground">
                    <StatusIcon :status="n.task.status" :state-id="n.task.state_id" :size="12" />
                    <span class="task-key">{{ n.task.identifier }}-{{ n.task.seq }}</span>
                    <span class="truncate">{{ n.task.title }}</span>
                  </div>
                  <p v-if="n.snippet && n.kind !== 'due_soon'" class="mt-1 line-clamp-1 border-l-2 pl-2 text-xs text-faint">{{ plainText(n.snippet) }}</p>
                </div>
              </li>
            </ul>
          </section>
        </div>

        <div class="space-y-4">
          <!-- This week -->
          <section class="rounded-xl border bg-card">
            <header class="flex h-11 items-center gap-2 border-b px-3">
              <CalendarDays class="size-3.5 text-muted-foreground" />
              <span class="text-[13px] font-semibold">This week</span>
            </header>
            <div class="p-1.5">
              <div v-for="day in agenda" :key="day.iso" class="rounded-md px-1.5 py-1">
                <div class="flex h-6 items-center gap-2 text-xs">
                  <span :class="day.tasks.length ? 'font-medium text-foreground' : 'text-faint'">{{ day.label }}</span>
                  <span class="text-faint">{{ dateLabel(day.iso) }}</span>
                  <span v-if="day.tasks.length" class="ml-auto tabular-nums text-faint">{{ day.tasks.length }}</span>
                </div>
                <button v-for="t in day.tasks.slice(0, 3)" :key="t.id" class="flex h-7 w-full items-center gap-2 rounded px-1 text-left hover:bg-hover" @click="peekTaskId = t.id">
                  <StatusIcon :status="t.status" :state-id="t.state_id" :size="12" />
                  <span class="min-w-0 flex-1 truncate text-[12.5px]">{{ t.title }}</span>
                  <MemberAvatar :member="member(t.assignee_id)" :size="16" />
                </button>
                <p v-if="day.tasks.length > 3" class="px-1 text-[11px] text-faint">+{{ day.tasks.length - 3 }} more</p>
              </div>
            </div>
          </section>

          <!-- Projects -->
          <section class="rounded-xl border bg-card">
            <header class="flex h-11 items-center gap-2 border-b px-3">
              <FolderKanban class="size-3.5 text-muted-foreground" />
              <span class="text-[13px] font-semibold">Projects</span>
            </header>
            <p v-if="!projectRows.length" class="py-8 text-center text-xs text-faint">No projects yet</p>
            <div v-else class="p-1.5">
              <button v-for="row in projectRows" :key="row.project.id" class="flex w-full items-center gap-2.5 rounded-md px-1.5 py-2 text-left hover:bg-hover" @click="openProject(row.project.id)">
                <ProjectIcon :project="row.project" :size="16" />
                <div class="min-w-0 flex-1">
                  <div class="flex items-center gap-1.5">
                    <span class="truncate text-[13px] font-medium">{{ row.project.name }}</span>
                    <Lock v-if="projectRestricted(row.project.id)" class="size-3 shrink-0 text-faint" />
                    <span class="ml-auto shrink-0 text-[11px] tabular-nums text-faint">{{ row.open }} open</span>
                  </div>
                  <div class="mt-1.5 h-1 overflow-hidden rounded-full bg-muted">
                    <div class="h-full rounded-full" :style="{ width: `${row.total ? (row.done / row.total) * 100 : 0}%`, background: row.project.color }" />
                  </div>
                </div>
                <div class="flex -space-x-1">
                  <MemberAvatar v-for="p in row.people" :key="p?.id" :member="p" :size="18" class="ring-2 ring-card" />
                </div>
              </button>
            </div>
          </section>
        </div>
      </div>
    </div>
  </div>
</template>
