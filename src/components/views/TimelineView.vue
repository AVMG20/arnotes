<script setup lang="ts">
import { computed, ref } from 'vue'
import { GanttChartSquare } from '@lucide/vue'
import { addDays, daysBetween, taskKey, todayISO } from '@/lib/meta'
import { dependencyArrows, type BarBox } from '@/lib/timelineArrows'
import { stateMeta } from '@/stores/states'
import type { Task } from '@/lib/types'
import { isNarrow } from '@/lib/viewport'
import { activeProject, canEdit, data, filters, peekTaskId, updateTask, viewTasks } from '@/stores/workspace'
import TaskContextMenu from './TaskContextMenu.vue'
import { RENDER_PAGE, useRenderLimit } from './renderLimit'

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
const gridEnd = computed(() => addDays(gridStart.value, totalDays.value - 1))
/** Dated tasks with a bar inside the visible range: always all of them (an accurate timeline beats speed). */
const inRange = computed(() => datedTasks.value.filter(t => {
  const start = t.start_date ?? t.due_date!, due = t.due_date ?? t.start_date!
  return start <= gridEnd.value && due >= gridStart.value
}))
/** Dated tasks entirely before / after the range: 20 at a time below them. */
const outOfRange = computed(() => { const shown = new Set(inRange.value.map(t => t.id)); return datedTasks.value.filter(t => !shown.has(t.id)) })
const unscheduled = computed(() => viewTasks.value.filter(t => !t.start_date && !t.due_date))
// Only rows that draw nothing in the range (out-of-range dates, no dates) render 20 at a time (+ "Show more").
const limit = useRenderLimit(() => [activeProject.value?.id, JSON.stringify(filters), zoom.value])
const shownTasks = computed(() => [...inRange.value, ...limit.visible('dated', outOfRange.value)])
const shownUnscheduled = computed(() => limit.visible('unscheduled', unscheduled.value))
/** Day grid as one background per row (a div per day per row was ~140k nodes at 2,500 rows). */
const gridStyle = computed(() => ({ backgroundImage: 'linear-gradient(to right, transparent calc(100% - 1px), color-mix(in oklab, var(--border) 40%, transparent) 0)', backgroundSize: `${dayW.value}px 100%` }))

const dragPreview = ref<{ id: number; start?: string; due?: string } | null>(null)

function barRange(task: Task) {
  const preview = dragPreview.value?.id === task.id ? dragPreview.value : null
  const start = preview?.start ?? task.start_date ?? task.due_date!
  const due = preview?.due ?? task.due_date ?? task.start_date!
  return { start, due }
}
const ROW_H = 36 // h-9 rows
/** Bar geometry per dated task, computed once per change (zoom, dates, drag preview) — the template and the arrows read it. */
const bars = computed(() => {
  const out = new Map<number, BarBox>()
  shownTasks.value.forEach((task, row) => {
    const { start, due } = barRange(task)
    let offset = daysBetween(gridStart.value, start)
    let span = daysBetween(start, due) + 1
    if (offset < 0) { span += offset; offset = 0 }
    span = Math.max(1, Math.min(span, totalDays.value - offset))
    const width = Math.max(span * dayW.value - 4, dayW.value - 4, 4)
    out.set(task.id, { x0: offset * dayW.value, x1: offset * dayW.value + width, y: row * ROW_H + ROW_H / 2, start, due, done: task.status === 'done' || task.status === 'cancelled' })
  })
  return out
})
function barStyle(task: Task) {
  const b = bars.value.get(task.id)!
  return { left: `${b.x0}px`, width: `${b.x1 - b.x0}px`, background: stateMeta(task).color }
}
/** Bars wide enough hold their title; narrower ones show it just to the right. */
function labelInside(task: Task) { const b = bars.value.get(task.id)!; return b.x1 - b.x0 >= 90 }
function barEnd(task: Task) { return `${bars.value.get(task.id)!.x1 + 6}px` }

// ---------- dependency arrows ("blocks" relations, lib/timelineArrows.ts) ----------
/** Bar under the pointer: its arrows are highlighted (and drawn on top). */
const hovered = ref<number | null>(null)
const arrows = computed(() => dependencyArrows(data.value.relations, bars.value, ROW_H))
const arrowsDrawn = computed(() => {
  const h = hovered.value
  if (h == null) return arrows.value.map(a => ({ ...a, hot: false }))
  const hot = (a: { from: number; to: number }) => a.from === h || a.to === h
  return [...arrows.value.filter(a => !hot(a)).map(a => ({ ...a, hot: false })), ...arrows.value.filter(hot).map(a => ({ ...a, hot: true }))]
})

/** The click that ends a drag must not open the task. */
let dragged = false
function openTask(task: Task) { if (!dragged) peekTaskId.value = task.id }
/** Follows a horizontal drag in whole days; `preview` gives the bar's dates for an offset, null = as they are. */
function dragBar(task: Task, e: MouseEvent, preview: (days: number) => { start?: string; due?: string } | null) {
  if (!canEdit.value || e.button !== 0) return
  e.preventDefault()
  dragged = false
  const startX = e.clientX
  function onMove(ev: MouseEvent) {
    const days = Math.round((ev.clientX - startX) / dayW.value)
    if (days) dragged = true
    const dates = days ? preview(days) : null
    dragPreview.value = dates && { id: task.id, ...dates }
  }
  function onUp() {
    window.removeEventListener('mousemove', onMove)
    window.removeEventListener('mouseup', onUp)
    const p = dragPreview.value
    dragPreview.value = null
    if (p) updateTask(task.id, { ...(p.start ? { start_date: p.start } : {}), ...(p.due ? { due_date: p.due } : {}) })
  }
  window.addEventListener('mousemove', onMove)
  window.addEventListener('mouseup', onUp)
}
function startMove(task: Task, e: MouseEvent) {
  const start = task.start_date ?? task.due_date!, due = task.due_date ?? task.start_date!
  dragBar(task, e, days => ({ start: addDays(start, days), due: addDays(due, days) }))
}
function startResize(task: Task, e: MouseEvent) {
  e.stopPropagation()
  const from = task.due_date ?? task.start_date!
  dragBar(task, e, days => {
    const due = addDays(from, days)
    return { due: task.start_date && due < task.start_date ? task.start_date : due }
  })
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
        <!-- Dependency arrows: over the bars, under the sticky task column (z-10); never takes the pointer. -->
        <svg v-if="arrows.length" class="pointer-events-none absolute top-0 z-[5] overflow-visible" :style="{ left: `${listW}px` }"
          :width="totalDays * dayW" :height="shownTasks.length * ROW_H" aria-hidden="true">
          <g v-for="a in arrowsDrawn" :key="a.id"
            :class="a.conflict ? 'text-destructive' : a.hot ? 'text-foreground' : 'text-faint'" :opacity="hovered != null && !a.hot ? 0.45 : 1">
            <path :d="a.path" fill="none" stroke="currentColor" :stroke-width="a.hot ? 1.75 : 1.25" stroke-linejoin="round" />
            <path :d="a.head" fill="currentColor" />
          </g>
        </svg>

        <TaskContextMenu v-for="task in shownTasks" :key="task.id" :task="task">
          <div class="group flex h-9 items-center border-b" :class="peekTaskId === task.id && 'bg-selected'">
            <div class="sticky left-0 z-10 flex shrink-0 items-center gap-1.5 self-stretch -mb-px overflow-hidden border-r border-b px-2" :class="peekTaskId === task.id ? 'bg-selected' : 'bg-background group-hover:bg-hover'" :style="{ width: `${listW}px` }">
              <span class="task-key shrink-0">{{ taskKey(task, activeProject ?? undefined) }}</span>
              <span class="cursor-pointer truncate text-[13px]" @click="peekTaskId = task.id">{{ task.title }}</span>
            </div>
            <div class="relative h-full shrink-0" :style="{ width: `${totalDays * dayW}px` }">
              <div v-if="zoom !== 'month'" class="absolute inset-0" :style="gridStyle" />
              <div
                class="absolute top-1/2 h-5 -translate-y-1/2 cursor-grab rounded active:cursor-grabbing"
                :style="barStyle(task)"
                :title="task.title"
                @mousedown="startMove(task, $event)"
                @click.stop="openTask(task)"
                @mouseenter="hovered = task.id"
                @mouseleave="hovered === task.id && (hovered = null)"
              >
                <span v-if="labelInside(task)" class="pointer-events-none block truncate px-1.5 text-[11px] leading-5 text-white [text-shadow:0_0_3px_rgb(0_0_0/.55)]">{{ task.title }}</span>
                <div v-if="canEdit" class="absolute top-0 right-0 h-full w-1.5 cursor-ew-resize" @mousedown="startResize(task, $event)" />
              </div>
              <span v-if="!labelInside(task)" class="pointer-events-none absolute top-1/2 max-w-48 -translate-y-1/2 truncate text-[11px] text-muted-foreground" :style="{ left: barEnd(task) }">{{ task.title }}</span>
            </div>
          </div>
        </TaskContextMenu>
      </div>
      <button v-if="limit.hidden('dated', outOfRange.length)" type="button" class="sticky left-0 flex h-8 w-fit items-center gap-1 px-2 text-xs text-muted-foreground hover:text-foreground" @click="limit.more('dated')">
        Show {{ Math.min(RENDER_PAGE, limit.hidden('dated', outOfRange.length)) }} more <span class="text-faint">· {{ limit.hidden('dated', outOfRange.length) }} outside this range</span>
      </button>

      <div v-if="unscheduled.length" class="border-t">
        <div class="sticky left-0 z-10 flex h-7 w-fit items-center bg-background px-2 text-[11px] font-semibold text-faint">No dates</div>
        <TaskContextMenu v-for="task in shownUnscheduled" :key="task.id" :task="task">
          <div class="flex h-9 items-center gap-2 border-t px-2" :style="{ width: `${listW}px` }">
            <span class="task-key shrink-0">{{ taskKey(task, activeProject ?? undefined) }}</span>
            <span class="min-w-0 flex-1 cursor-pointer truncate text-[13px]" @click="peekTaskId = task.id">{{ task.title }}</span>
            <button v-if="canEdit" type="button" class="chip chip-ghost h-6 shrink-0 text-xs" @click="schedule(task)">Schedule</button>
          </div>
        </TaskContextMenu>
        <button v-if="limit.hidden('unscheduled', unscheduled.length)" type="button" class="sticky left-0 flex h-8 w-fit items-center gap-1 border-t px-2 text-xs text-muted-foreground hover:text-foreground" @click="limit.more('unscheduled')">
          Show {{ Math.min(RENDER_PAGE, limit.hidden('unscheduled', unscheduled.length)) }} more <span class="text-faint">· {{ limit.hidden('unscheduled', unscheduled.length) }} hidden</span>
        </button>
      </div>
    </div>
  </div>
</template>
