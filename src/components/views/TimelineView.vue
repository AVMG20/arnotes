<script setup lang="ts">
import { computed, ref } from 'vue'
import { GanttChartSquare } from '@lucide/vue'
import { addDays, daysBetween, taskKey, todayISO } from '@/lib/meta'
import { stateMeta } from '@/stores/states'
import type { Task } from '@/lib/types'
import { isNarrow } from '@/lib/viewport'
import { activeProject, canEdit, peekTaskId, updateTask, viewTasks } from '@/stores/workspace'
import TaskContextMenu from './TaskContextMenu.vue'

type Zoom = 'day' | 'week' | 'month'
const ZOOMS: { id: Zoom; label: string; dayW: number; days: number }[] = [
  { id: 'day', label: 'Day', dayW: 30, days: 56 },
  { id: 'week', label: 'Week', dayW: 14, days: 112 },
  { id: 'month', label: 'Month', dayW: 5, days: 240 },
]
const ZOOM_KEY = 'arnotes-timeline-zoom'
function readZoom(): Zoom { try { const v = localStorage.getItem(ZOOM_KEY); return ZOOMS.some(z => z.id === v) ? v as Zoom : 'day' } catch { return 'day' } }
const zoom = ref<Zoom>(readZoom())
function setZoom(z: Zoom) { zoom.value = z; try { localStorage.setItem(ZOOM_KEY, z) } catch { /* private mode */ } }
const zoomDef = computed(() => ZOOMS.find(z => z.id === zoom.value)!)
const dayW = computed(() => zoomDef.value.dayW)
const totalDays = computed(() => zoomDef.value.days)
const listW = computed(() => (isNarrow.value ? 130 : 260))

// Monday of the week that starts 7 days before today, so "today" sits inside the first week.
const gridStart = computed(() => {
  const anchor = addDays(todayISO(), -7)
  const offset = (new Date(`${anchor}T12:00:00`).getDay() + 6) % 7
  return addDays(anchor, -offset)
})
const fmtDate = (d: string, o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat('en', o).format(new Date(`${d}T12:00:00`))
/** Header cells for the current zoom: one per day, per week, or per month (variable width). */
const ticks = computed(() => {
  const out: { key: string; span: number; label: string; strong?: boolean }[] = []
  const total = totalDays.value
  if (zoom.value === 'day') {
    for (let i = 0; i < total; i++) {
      const d = addDays(gridStart.value, i)
      const monday = i % 7 === 0
      out.push({ key: d, span: 1, label: monday ? fmtDate(d, { day: 'numeric' }) : String(Number(d.slice(8))), strong: monday })
    }
  } else if (zoom.value === 'week') {
    for (let i = 0; i < total; i += 7) out.push({ key: `w${i}`, span: 7, label: fmtDate(addDays(gridStart.value, i), { month: 'short', day: 'numeric' }) })
  } else {
    let i = 0
    while (i < total) {
      const d = addDays(gridStart.value, i)
      const next = new Date(`${d.slice(0, 7)}-01T12:00:00`)
      next.setMonth(next.getMonth() + 1)
      const span = Math.min(daysBetween(d, next.toLocaleDateString('en-CA')), total - i)
      out.push({ key: d, span, label: span >= 12 ? fmtDate(d, { month: 'short', year: '2-digit' }) : '' })
      i += span
    }
  }
  return out
})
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
  span = Math.max(1, Math.min(span, totalDays.value - offset))
  const width = Math.max(span * dayW.value - 4, dayW.value - 4, 4)
  return { left: `${offset * dayW.value}px`, width: `${width}px`, background: stateMeta(task).color, '--bar-w': width }
}
/** Bars wide enough hold their title; narrower ones show it just to the right. */
function labelInside(task: Task) { return (barStyle(task)['--bar-w'] as number) >= 90 }
function barEnd(task: Task) { const s = barStyle(task); return `${parseFloat(s.left) + parseFloat(s.width) + 6}px` }

function startMove(task: Task, e: MouseEvent) {
  if (!canEdit.value) return
  e.preventDefault()
  const startX = e.clientX
  const origStart = task.start_date ?? task.due_date!
  const origDue = task.due_date ?? task.start_date!
  function onMove(ev: MouseEvent) {
    const delta = Math.round((ev.clientX - startX) / dayW.value)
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
    const delta = Math.round((ev.clientX - startX) / dayW.value)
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
    <div class="flex flex-col" :style="{ width: `${listW + totalDays * dayW}px` }">
      <div class="sticky top-0 z-20 flex h-8 border-b bg-background">
        <div class="sticky left-0 z-30 flex shrink-0 items-center border-r bg-background px-2" :style="{ width: `${listW}px` }">
          <div class="flex items-center rounded-md bg-muted p-0.5" role="group" aria-label="Zoom">
            <button v-for="z in ZOOMS" :key="z.id" type="button" :aria-pressed="zoom === z.id"
              class="h-5 rounded px-1.5 text-[11px] font-medium text-muted-foreground hover:text-foreground"
              :class="zoom === z.id && 'bg-background text-foreground shadow-sm'" @click="setZoom(z.id)">{{ z.label }}</button>
          </div>
        </div>
        <div class="flex">
          <div v-for="t in ticks" :key="t.key" class="flex shrink-0 items-center justify-center overflow-hidden border-r text-[11px]" :class="t.strong ? 'font-medium text-muted-foreground' : 'text-faint'" :style="{ width: `${t.span * dayW}px` }">
            {{ t.label }}
          </div>
        </div>
      </div>

      <div class="relative">
        <div v-if="todayOffset >= 0 && todayOffset < totalDays" class="pointer-events-none absolute top-0 bottom-0 z-10 w-px bg-primary" :style="{ left: `${listW + todayOffset * dayW}px` }" />

        <TaskContextMenu v-for="task in datedTasks" :key="task.id" :task="task">
          <div class="group flex h-9 items-center border-b" :class="peekTaskId === task.id && 'bg-selected'">
            <div class="sticky left-0 z-10 flex shrink-0 items-center gap-1.5 overflow-hidden border-r px-2" :class="peekTaskId === task.id ? 'bg-selected' : 'bg-background group-hover:bg-hover'" :style="{ width: `${listW}px` }">
              <span class="task-key shrink-0">{{ taskKey(task, activeProject ?? undefined) }}</span>
              <span class="cursor-pointer truncate text-[13px]" @click="peekTaskId = task.id">{{ task.title }}</span>
            </div>
            <div class="relative h-full shrink-0" :style="{ width: `${totalDays * dayW}px` }">
              <div v-if="zoom !== 'month'" class="absolute inset-0 flex">
                <div v-for="d in totalDays" :key="d" class="h-full shrink-0 border-r border-border/40" :style="{ width: `${dayW}px` }" />
              </div>
              <div
                class="absolute top-1/2 h-5 -translate-y-1/2 cursor-grab rounded active:cursor-grabbing"
                :style="barStyle(task)"
                :title="task.title"
                @mousedown="startMove(task, $event)"
                @click.stop="peekTaskId = task.id"
              >
                <span v-if="labelInside(task)" class="pointer-events-none block truncate px-1.5 text-[11px] leading-5 text-white [text-shadow:0_0_3px_rgb(0_0_0/.55)]">{{ task.title }}</span>
                <div v-if="canEdit" class="absolute top-0 right-0 h-full w-1.5 cursor-ew-resize" @mousedown="startResize(task, $event)" />
              </div>
              <span v-if="!labelInside(task)" class="pointer-events-none absolute top-1/2 max-w-48 -translate-y-1/2 truncate text-[11px] text-muted-foreground" :style="{ left: barEnd(task) }">{{ task.title }}</span>
            </div>
          </div>
        </TaskContextMenu>
      </div>

      <div v-if="unscheduled.length" class="border-t">
        <div class="sticky left-0 z-10 flex h-7 w-fit items-center bg-background px-2 text-[11px] font-semibold text-faint">No dates</div>
        <TaskContextMenu v-for="task in unscheduled" :key="task.id" :task="task">
          <div class="flex h-9 items-center gap-2 border-t px-2" :style="{ width: `${listW}px` }">
            <span class="task-key shrink-0">{{ taskKey(task, activeProject ?? undefined) }}</span>
            <span class="min-w-0 flex-1 cursor-pointer truncate text-[13px]" @click="peekTaskId = task.id">{{ task.title }}</span>
            <button v-if="canEdit" type="button" class="chip chip-ghost h-6 shrink-0 text-xs" @click="schedule(task)">Schedule</button>
          </div>
        </TaskContextMenu>
      </div>
    </div>
  </div>
</template>
