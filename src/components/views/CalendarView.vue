<script setup lang="ts">
import { computed, ref } from 'vue'
import { CalendarDays, ChevronLeft, ChevronRight, Inbox, PanelRightClose, PanelRightOpen, Plus } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { addDays, priorityMeta, taskKey, todayISO } from '@/lib/meta'
import type { Task } from '@/lib/types'
import { isNarrow } from '@/lib/viewport'
import { activeProject, canEdit, filters, newTask, peekTaskId, updateTask, viewTasks } from '@/stores/workspace'
import TaskContextMenu from './TaskContextMenu.vue'
import { RENDER_PAGE, useRenderLimit } from './renderLimit'

const cursor = ref(todayISO())
const monthStart = computed(() => `${cursor.value.slice(0, 7)}-01`)
const monthLabel = computed(() => new Intl.DateTimeFormat('en', { month: 'long', year: 'numeric' }).format(new Date(`${monthStart.value}T12:00:00`)))
const days = computed(() => {
  const first = new Date(`${monthStart.value}T12:00:00`)
  const offset = (first.getDay() + 6) % 7
  const start = addDays(monthStart.value, -offset)
  return Array.from({ length: 42 }, (_, i) => addDays(start, i))
})
function shiftMonth(n: number) {
  const d = new Date(`${monthStart.value}T12:00:00`)
  d.setMonth(d.getMonth() + n)
  cursor.value = d.toLocaleDateString('en-CA')
}
function goToday() { cursor.value = todayISO() }

// Phones: a one-week agenda list instead of the 7x6 month grid.
const weekDays = computed(() => {
  const offset = (new Date(`${cursor.value}T12:00:00`).getDay() + 6) % 7
  const start = addDays(cursor.value, -offset)
  return Array.from({ length: 7 }, (_, i) => addDays(start, i))
})
const fmt = (d: string, o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat('en', o).format(new Date(`${d}T12:00:00`))
const headerLabel = computed(() => (isNarrow.value ? `${fmt(weekDays.value[0], { month: 'short', day: 'numeric' })} – ${fmt(weekDays.value[6], { month: 'short', day: 'numeric' })}` : monthLabel.value))
function shift(n: number) { isNarrow.value ? (cursor.value = addDays(cursor.value, n * 7)) : shiftMonth(n) }

const tasksByDate = computed(() => {
  const map = new Map<string, Task[]>()
  for (const t of viewTasks.value) {
    if (!t.due_date) continue
    const arr = map.get(t.due_date) ?? []
    arr.push(t)
    map.set(t.due_date, arr)
  }
  return map
})
const noDueDate = computed(() => viewTasks.value.filter(t => !t.due_date))
const sideOpen = ref(true)
// Only the no-due-date lists render 20 at a time; every dated task of the month is shown (month cells: 3 + a "+N more" popover with all).
const limit = useRenderLimit(() => [activeProject.value?.id, JSON.stringify(filters), cursor.value])

const dragTask = ref<Task | null>(null)
function onDragStart(e: DragEvent, t: Task) {
  dragTask.value = t
  if (e.dataTransfer) { e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', taskKey(t, activeProject.value ?? undefined)) }
}
function onDragOver(e: DragEvent) { if (dragTask.value) e.preventDefault() } // only our tasks can be dropped, not files or text
function onDrop(e: DragEvent, day: string) {
  const task = dragTask.value
  dragTask.value = null
  if (!task) return
  e.preventDefault()
  if (task.due_date !== day) updateTask(task.id, { due_date: day })
}
function addOnDay(day: string) {
  if (!canEdit.value || !activeProject.value) return
  newTask({ project_id: activeProject.value.id, due_date: day })
}
</script>

<template>
  <div class="flex h-full">
    <div class="flex min-w-0 flex-1 flex-col">
      <div class="flex h-9 shrink-0 items-center gap-1.5 border-b px-3">
        <CalendarDays class="size-3.5 text-faint" />
        <span class="text-[13px] font-semibold">{{ headerLabel }}</span>
        <div class="ml-1 flex gap-0.5">
          <button type="button" class="grid size-6 place-items-center rounded hover:bg-accent" @click="shift(-1)"><ChevronLeft class="size-3.5" /></button>
          <button type="button" class="grid size-6 place-items-center rounded hover:bg-accent" @click="shift(1)"><ChevronRight class="size-3.5" /></button>
        </div>
        <button type="button" class="chip chip-ghost h-6" @click="goToday">Today</button>
        <button v-if="!isNarrow" type="button" class="ml-auto grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" :title="sideOpen ? 'Hide unscheduled' : 'Show unscheduled'" @click="sideOpen = !sideOpen">
          <PanelRightClose v-if="sideOpen" class="size-3.5" />
          <PanelRightOpen v-else class="size-3.5" />
        </button>
      </div>

      <div v-if="isNarrow" class="min-h-0 flex-1 overflow-y-auto">
        <section v-for="day in weekDays" :key="day" class="border-b">
          <div class="sticky top-0 z-10 flex h-8 items-center gap-2 bg-background px-3">
            <span class="grid size-5 place-items-center rounded-full text-[11px] tabular-nums" :class="day === todayISO() ? 'bg-primary font-semibold text-primary-foreground' : 'text-muted-foreground'">{{ Number(day.slice(8)) }}</span>
            <span class="text-xs font-medium" :class="day === todayISO() ? 'text-foreground' : 'text-muted-foreground'">{{ fmt(day, { weekday: 'long' }) }}</span>
            <button v-if="canEdit" type="button" class="ml-auto grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" aria-label="Add task" @click="addOnDay(day)"><Plus class="size-3.5" /></button>
          </div>
          <TaskContextMenu v-for="t in tasksByDate.get(day) ?? []" :key="t.id" :task="t">
            <button type="button" class="flex h-9 w-full items-center gap-2 border-l-2 px-3 text-left text-[13px] hover:bg-hover" :style="{ borderLeftColor: priorityMeta(t.priority).color }" @click="peekTaskId = t.id">
              <StatusIcon :status="t.status" :state-id="t.state_id" />
              <span class="min-w-0 flex-1 truncate">{{ t.title }}</span>
              <span class="task-key shrink-0">{{ taskKey(t, activeProject ?? undefined) }}</span>
            </button>
          </TaskContextMenu>
          <p v-if="!(tasksByDate.get(day)?.length)" class="px-3 pb-2 text-xs text-faint">No tasks</p>
        </section>
        <div v-if="noDueDate.length" class="pb-4">
          <p class="flex h-8 items-center gap-1.5 px-3 text-xs font-semibold"><Inbox class="size-3.5 text-faint" /> No due date <span class="text-faint">({{ noDueDate.length }})</span></p>
          <TaskContextMenu v-for="t in limit.visible('none', noDueDate)" :key="t.id" :task="t">
            <button type="button" class="flex h-9 w-full items-center gap-2 px-3 text-left text-[13px] hover:bg-hover" @click="peekTaskId = t.id">
              <StatusIcon :status="t.status" :state-id="t.state_id" /><span class="truncate">{{ t.title }}</span>
            </button>
          </TaskContextMenu>
          <button v-if="limit.hidden('none', noDueDate.length)" type="button" class="flex h-8 w-full items-center gap-1 px-3 text-xs text-muted-foreground hover:text-foreground" @click="limit.more('none')">
            Show {{ Math.min(RENDER_PAGE, limit.hidden('none', noDueDate.length)) }} more <span class="text-faint">· {{ limit.hidden('none', noDueDate.length) }} hidden</span>
          </button>
        </div>
      </div>

      <div v-if="!isNarrow" class="grid shrink-0 grid-cols-7 border-b text-center text-[11px] text-faint">
        <span v-for="d in ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun']" :key="d" class="py-1">{{ d }}</span>
      </div>

      <div v-if="!isNarrow" class="grid min-h-0 flex-1 grid-cols-7" style="grid-template-rows: repeat(6, 1fr);">
        <div
          v-for="day in days" :key="day"
          class="group flex min-h-0 flex-col overflow-hidden border-r border-b p-1 last:border-r-0"
          :class="day.slice(0, 7) !== monthStart.slice(0, 7) && 'bg-muted/20'"
          @dragover="onDragOver"
          @drop="onDrop($event, day)"
          @dblclick="addOnDay(day)"
        >
          <div class="mb-1 flex shrink-0 items-center justify-between">
            <span class="grid size-5 place-items-center rounded-full text-[11px] tabular-nums" :class="day === todayISO() ? 'bg-primary font-semibold text-primary-foreground' : day.slice(0, 7) !== monthStart.slice(0, 7) ? 'text-faint' : 'text-muted-foreground'">
              {{ Number(day.slice(8)) }}
            </span>
            <button v-if="canEdit" type="button" class="grid size-5 place-items-center rounded text-faint opacity-0 hover:bg-accent hover:text-foreground group-hover:opacity-100 hover:opacity-100" @click="addOnDay(day)">
              <Plus class="size-3" />
            </button>
          </div>
          <div class="flex min-h-0 flex-1 flex-col gap-0.5 overflow-y-auto">
            <TaskContextMenu v-for="t in (tasksByDate.get(day) ?? []).slice(0, 3)" :key="t.id" :task="t">
              <div
                class="flex cursor-pointer items-center gap-1 truncate rounded border-l-2 bg-accent/60 px-1 py-0.5 text-[11px] hover:bg-accent"
                :style="{ borderLeftColor: priorityMeta(t.priority).color }"
                :draggable="canEdit"
                @dragstart="onDragStart($event, t)" @dragend="dragTask = null"
                @click.stop="peekTaskId = t.id"
              >
                <StatusIcon :status="t.status" :state-id="t.state_id" :size="10" />
                <span class="truncate">{{ t.title }}</span>
              </div>
            </TaskContextMenu>
            <Popover v-if="(tasksByDate.get(day)?.length ?? 0) > 3">
              <PopoverTrigger as-child>
                <button type="button" class="px-1 text-left text-[10.5px] text-faint hover:text-foreground" @click.stop>+{{ (tasksByDate.get(day)?.length ?? 0) - 3 }} more</button>
              </PopoverTrigger>
              <PopoverContent align="start" class="w-64 max-h-72 overflow-y-auto p-1.5 shadow-pop">
                <p class="section-label px-1.5 pb-1">{{ day }}</p>
                <TaskContextMenu v-for="t in tasksByDate.get(day)" :key="t.id" :task="t">
                  <button type="button" class="menu-item justify-between" @click="peekTaskId = t.id">
                    <span class="flex min-w-0 items-center gap-1.5"><StatusIcon :status="t.status" :state-id="t.state_id" :size="11" /><span class="truncate">{{ t.title }}</span></span>
                    <span class="task-key">{{ taskKey(t, activeProject ?? undefined) }}</span>
                  </button>
                </TaskContextMenu>
              </PopoverContent>
            </Popover>
          </div>
        </div>
      </div>
    </div>

    <div v-if="sideOpen && !isNarrow" class="flex w-64 shrink-0 flex-col border-l">
      <div class="flex h-9 shrink-0 items-center gap-1.5 border-b px-3 text-[12.5px] font-semibold">
        <Inbox class="size-3.5 text-faint" /> No due date <span class="text-faint">({{ noDueDate.length }})</span>
      </div>
      <div class="min-h-0 flex-1 overflow-y-auto p-1.5">
        <p v-if="!noDueDate.length" class="py-6 text-center text-xs text-faint">Nothing here</p>
        <TaskContextMenu v-for="t in limit.visible('side', noDueDate)" :key="t.id" :task="t">
          <button type="button" class="menu-item justify-start gap-2" :draggable="canEdit" @dragstart="onDragStart($event, t)" @dragend="dragTask = null" @click="peekTaskId = t.id">
            <StatusIcon :status="t.status" :state-id="t.state_id" />
            <span class="truncate text-[12.5px]">{{ t.title }}</span>
          </button>
        </TaskContextMenu>
        <button v-if="limit.hidden('side', noDueDate.length)" type="button" class="flex h-8 w-full items-center gap-1 px-2 text-xs text-muted-foreground hover:text-foreground" @click="limit.more('side')">
            Show {{ Math.min(RENDER_PAGE, limit.hidden('side', noDueDate.length)) }} more <span class="text-faint">· {{ limit.hidden('side', noDueDate.length) }} hidden</span>
          </button>
      </div>
    </div>
  </div>
</template>
