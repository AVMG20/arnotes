<script setup lang="ts">
import { computed } from 'vue'
import { IterationCw, Plus } from '@lucide/vue'
import { burndownSeries, burndownUnit, cycleProgress, cycleRange, cycleStatus, type CycleStatus } from '@/lib/cycles'
import { daysBetween, todayISO } from '@/lib/meta'
import type { Cycle } from '@/lib/types'
import { cycleById, cycleEditor, cyclesFor, estimateScale } from '@/stores/cycles'
import { activeProject, canEditProject, data, navigate, route } from '@/stores/workspace'
import BurndownChart from './BurndownChart.vue'
import CycleDetail from './CycleDetail.vue'
import CycleDialog from './CycleDialog.vue'
import CompleteCycleDialog from './CompleteCycleDialog.vue'
import CycleMenu from './CycleMenu.vue'

/** `#/p/{id}/cycles` — current / upcoming / completed cycles; `#/p/{id}/cycles/{cycleId}` — one cycle. */
const projectId = computed(() => activeProject.value!.id)
const detail = computed(() => {
  const id = route.value.name === 'cycles' ? route.value.cycleId : undefined
  const c = id != null ? cycleById.value.get(id) : undefined
  return c && c.project_id === projectId.value ? c : null
})
const today = todayISO()
const scale = computed(() => estimateScale(projectId.value))
const canEdit = computed(() => canEditProject(projectId.value))

interface Row { cycle: Cycle; status: CycleStatus; progress: ReturnType<typeof cycleProgress>; series: ReturnType<typeof burndownSeries> }
const rows = computed<Row[]>(() => cyclesFor(projectId.value).map(cycle => {
  const tasks = data.value.tasks.filter(t => t.cycle_id === cycle.id)
  return {
    cycle, status: cycleStatus(cycle, today), progress: cycleProgress(tasks),
    series: burndownSeries(tasks, cycle.start_date, cycle.end_date, today, burndownUnit(scale.value, tasks)),
  }
}))
const sections = computed(() => [
  { id: 'current', label: 'Current', rows: rows.value.filter(r => r.status === 'current' || r.status === 'ended') },
  { id: 'upcoming', label: 'Upcoming', rows: rows.value.filter(r => r.status === 'upcoming') },
  { id: 'completed', label: 'Completed', rows: rows.value.filter(r => r.status === 'completed').reverse() },
].filter(s => s.rows.length))

function when(r: Row) {
  const c = r.cycle
  if (r.status === 'current') { const d = daysBetween(today, c.end_date); return d === 0 ? 'Ends today' : `${d} day${d === 1 ? '' : 's'} left` }
  if (r.status === 'ended') return 'Ended — complete it'
  if (r.status === 'upcoming') { const d = daysBetween(today, c.start_date); return `Starts in ${d} day${d === 1 ? '' : 's'}` }
  return 'Completed'
}
const pct = (done: number, total: number) => (total ? Math.round((done / total) * 100) : 0)
const newCycle = () => { cycleEditor.value = { projectId: projectId.value, cycle: null } }
</script>

<template>
  <CycleDetail v-if="detail" :key="detail.id" :cycle="detail" />
  <div v-else class="min-h-0 flex-1 overflow-y-auto">
    <div v-if="!rows.length" class="flex h-full flex-col items-center justify-center gap-2 text-center">
      <IterationCw class="size-6 text-faint" />
      <p class="text-[13px] text-muted-foreground">No cycles yet</p>
      <p class="max-w-xs text-xs text-faint">Cycles are time-boxed sprints: plan a batch of tasks, track progress and burndown, then roll unfinished work into the next one.</p>
      <button v-if="canEdit" type="button" class="chip mt-1" @click="newCycle"><Plus class="size-3.5" /> New cycle</button>
    </div>

    <section v-for="s in sections" :key="s.id">
      <div class="sticky top-0 z-10 flex h-8 items-center gap-1.5 border-b bg-background px-3">
        <span class="text-[12.5px] font-semibold">{{ s.label }}</span>
        <span class="text-[11px] tabular-nums text-faint">{{ s.rows.length }}</span>
      </div>
      <div v-for="r in s.rows" :key="r.cycle.id" class="group flex cursor-pointer items-center gap-4 border-b px-3 py-2.5 hover:bg-hover"
        @click="navigate({ name: 'cycles', projectId, cycleId: r.cycle.id })">
        <IterationCw class="size-4 shrink-0" :class="r.status === 'current' ? 'text-primary' : 'text-faint'" />
        <div class="min-w-0 flex-1">
          <p class="truncate text-[13px] font-medium">{{ r.cycle.name }}</p>
          <p class="text-[11px] text-faint">{{ cycleRange(r.cycle) }} · <span :class="r.status === 'ended' && 'text-amber-500'">{{ when(r) }}</span></p>
        </div>
        <div class="hidden w-44 shrink-0 sm:block">
          <div class="h-1 overflow-hidden rounded-full bg-muted">
            <div class="h-full rounded-full bg-primary" :style="{ width: `${pct(r.progress.done, r.progress.total)}%` }" />
          </div>
          <p class="mt-1 text-[11px] tabular-nums text-faint">
            {{ r.progress.done }}/{{ r.progress.total }} tasks<template v-if="scale !== 'off' && r.progress.points"> · {{ r.progress.donePoints }}/{{ r.progress.points }} pts</template>
          </p>
        </div>
        <div class="hidden w-32 shrink-0 md:block" :title="`Remaining ${r.series.unit}`">
          <BurndownChart v-if="r.status !== 'upcoming' && r.series.total" :series="r.series" mini :height="28" />
        </div>
        <span class="w-10 shrink-0 text-right text-[12px] font-medium tabular-nums text-muted-foreground">{{ pct(r.progress.done, r.progress.total) }}%</span>
        <CycleMenu :cycle="r.cycle" />
      </div>
    </section>
  </div>
  <CycleDialog />
  <CompleteCycleDialog />
</template>
