<script setup lang="ts">
import { computed, ref } from 'vue'
import { GanttChartSquare } from '@lucide/vue'
import { addDays, daysBetween, taskKey, todayISO } from '@/lib/meta'
import { stateMeta } from '@/stores/states'
import type { Task } from '@/lib/types'
import { activeProject, canEdit, peekTaskId, updateTask, viewTasks } from '@/stores/workspace'
import TaskContextMenu from './TaskContextMenu.vue'

const DAY_W = 30
const LIST_W = 260
const TOTAL_DAYS = 42

// Monday of the week that starts 7 days before today, so "today" sits inside the first week.
const gridStart = computed(() => {
  const anchor = addDays(todayISO(), -7)
  const offset = (new Date(`${anchor}T12:00:00`).getDay() + 6) % 7
  return addDays(anchor, -offset)
})
const weeks = computed(() => Array.from({ length: TOTAL_DAYS / 7 }, (_, i) => addDays(gridStart.value, i * 7)))
const todayOffset = computed(() => daysBetween(gridStart.value, todayISO()))

const datedTasks = computed(() => viewTasks.value.filter(t => t.start_date || t.due_date))
const unscheduled = computed(() => viewTasks.value.filter(t => !t.start_date && !t.due_date))

const dragPreview = ref<{ id: number; start?: string; due?: string } | null>(null)

function barRange(task: Task) {
  const preview = dragPreview.value?.id === task.id ? dragPreview.value : null
  const start = preview?.start ?? task.start_date ?? task.due_date!
  const due = preview?.due ?? task.due_date ?? task.start_date!
  return { start, due }
}
function barStyle(task: Task) {
  const { start, due } = barRange(task)
  let offset = daysBetween(gridStart.value, start)
  let span = daysBetween(start, due) + 1
  if (offset < 0) { span += offset; offset = 0 }
  span = Math.max(1, Math.min(span, TOTAL_DAYS - offset))
  return { left: `${offset * DAY_W}px`, width: `${Math.max(span * DAY_W - 4, DAY_W - 4)}px`, background: stateMeta(task).color }
}

function startMove(task: Task, e: MouseEvent) {
  if (!canEdit.value) return
  e.preventDefault()
  const startX = e.clientX
  const origStart = task.start_date ?? task.due_date!
  const origDue = task.due_date ?? task.start_date!
  function onMove(ev: MouseEvent) {
    const delta = Math.round((ev.clientX - startX) / DAY_W)
    dragPreview.value = { id: task.id, start: addDays(origStart, delta), due: addDays(origDue, delta) }
  }
  function onUp() {
    window.removeEventListener('mousemove', onMove)
    window.removeEventListener('mouseup', onUp)
    if (dragPreview.value) updateTask(task.id, { start_date: dragPreview.value.start, due_date: dragPreview.value.due })
    dragPreview.value = null
  }
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
}
function startResize(task: Task, e: MouseEvent) {
  if (!canEdit.value) return
  e.preventDefault()
  e.stopPropagation()
  const startX = e.clientX
  const origDue = task.due_date ?? task.start_date!
  function onMove(ev: MouseEvent) {
    const delta = Math.round((ev.clientX - startX) / DAY_W)
    let due = addDays(origDue, delta)
    if (task.start_date && due < task.start_date) due = task.start_date
    dragPreview.value = { id: task.id, due }
  }
  function onUp() {
    window.removeEventListener('mousemove', onMove)
    window.removeEventListener('mouseup', onUp)
    if (dragPreview.value?.due) updateTask(task.id, { due_date: dragPreview.value.due })
    dragPreview.value = null
  }
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
}
function schedule(task: Task) {
  if (!canEdit.value) return
  updateTask(task.id, { start_date: todayISO(), due_date: addDays(todayISO(), 3) })
}
</script>

<template>
  <div v-if="!viewTasks.length" class="flex h-full flex-col items-center justify-center gap-2 text-center">
    <GanttChartSquare class="size-6 text-faint" />
    <p class="text-[13px] text-muted-foreground">No tasks yet</p>
  </div>

  <div v-else class="h-full overflow-auto">
    <div class="flex flex-col" :style="{ width: `${LIST_W + TOTAL_DAYS * DAY_W}px` }">
      <div class="sticky top-0 z-20 flex h-8 border-b bg-background">
        <div class="sticky left-0 z-30 shrink-0 border-r bg-background" :style="{ width: `${LIST_W}px` }" />
        <div class="flex">
          <div v-for="w in weeks" :key="w" class="flex shrink-0 items-center justify-center border-r text-[11px] text-faint" :style="{ width: `${7 * DAY_W}px` }">
            {{ new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' }).format(new Date(`${w}T12:00:00`)) }}
          </div>
        </div>
      </div>

      <div class="relative">
        <div v-if="todayOffset >= 0 && todayOffset < TOTAL_DAYS" class="pointer-events-none absolute top-0 bottom-0 z-10 w-px bg-primary" :style="{ left: `${LIST_W + todayOffset * DAY_W}px` }" />

        <TaskContextMenu v-for="task in datedTasks" :key="task.id" :task="task">
          <div class="group flex h-9 items-center border-b" :class="peekTaskId === task.id && 'bg-selected'">
            <div class="sticky left-0 z-10 flex shrink-0 items-center gap-1.5 overflow-hidden border-r px-2" :class="peekTaskId === task.id ? 'bg-selected' : 'bg-background group-hover:bg-hover'" :style="{ width: `${LIST_W}px` }">
              <span class="task-key shrink-0">{{ taskKey(task, activeProject ?? undefined) }}</span>
              <span class="cursor-pointer truncate text-[13px]" @click="peekTaskId = task.id">{{ task.title }}</span>
            </div>
            <div class="relative h-full shrink-0" :style="{ width: `${TOTAL_DAYS * DAY_W}px` }">
              <div class="absolute inset-0 flex">
                <div v-for="d in TOTAL_DAYS" :key="d" class="h-full shrink-0 border-r border-border/40" :style="{ width: `${DAY_W}px` }" />
              </div>
              <div
                class="absolute top-1/2 h-5 -translate-y-1/2 cursor-grab rounded active:cursor-grabbing"
                :style="barStyle(task)"
                :title="task.title"
                @mousedown="startMove(task, $event)"
                @click.stop="peekTaskId = task.id"
              >
                <div v-if="canEdit" class="absolute top-0 right-0 h-full w-1.5 cursor-ew-resize" @mousedown="startResize(task, $event)" />
              </div>
            </div>
          </div>
        </TaskContextMenu>
      </div>

      <div v-if="unscheduled.length" class="border-t">
        <div class="sticky left-0 z-10 flex h-7 w-fit items-center bg-background px-2 text-[11px] font-semibold text-faint">No dates</div>
        <TaskContextMenu v-for="task in unscheduled" :key="task.id" :task="task">
          <div class="flex h-9 items-center gap-2 border-t px-2" :style="{ width: `${LIST_W}px` }">
            <span class="task-key shrink-0">{{ taskKey(task, activeProject ?? undefined) }}</span>
            <span class="min-w-0 flex-1 cursor-pointer truncate text-[13px]" @click="peekTaskId = task.id">{{ task.title }}</span>
            <button v-if="canEdit" type="button" class="chip chip-ghost h-6 shrink-0 text-xs" @click="schedule(task)">Schedule</button>
          </div>
        </TaskContextMenu>
      </div>
    </div>
  </div>
</template>
