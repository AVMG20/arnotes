<script setup lang="ts">
import { computed } from 'vue'
import { CircleCheck } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import ListView from '@/components/views/ListView.vue'
import { burndownSeries, burndownUnit, cycleProgress, cycleRange, cycleStatus } from '@/lib/cycles'
import { daysBetween, todayISO } from '@/lib/meta'
import type { Cycle } from '@/lib/types'
import { completingCycle, estimateScale } from '@/stores/cycles'
import { applyFilters, canEditProject, data } from '@/stores/workspace'
import BurndownChart from './BurndownChart.vue'

/** One cycle: stats + burndown on top, its tasks below (the List view, filtered to the cycle). */
const props = defineProps<{ cycle: Cycle }>()
const today = todayISO()
const all = computed(() => data.value.tasks.filter(t => t.cycle_id === props.cycle.id))
const tasks = computed(() => applyFilters(all.value))
const status = computed(() => cycleStatus(props.cycle, today))
const scale = computed(() => estimateScale(props.cycle.project_id))
const progress = computed(() => cycleProgress(all.value))
const series = computed(() => burndownSeries(all.value, props.cycle.start_date, props.cycle.end_date, today, burndownUnit(scale.value, all.value)))
const remaining = computed(() => {
  const plural = (n: number) => `${n} day${n === 1 ? '' : 's'}`
  if (status.value === 'upcoming') return `Starts in ${plural(daysBetween(today, props.cycle.start_date))}`
  if (status.value === 'current') { const d = daysBetween(today, props.cycle.end_date); return d === 0 ? 'Ends today' : `${plural(d)} left` }
  return status.value === 'ended' ? 'Ended' : 'Completed'
})
const defaults = computed(() => (props.cycle.completed_at ? {} : { cycle_id: props.cycle.id }))
</script>

<template>
  <div class="flex min-h-0 flex-1 flex-col">
    <div class="flex shrink-0 flex-col gap-4 border-b px-4 py-3 lg:flex-row">
      <div class="flex min-w-0 flex-col gap-3 lg:w-72 lg:shrink-0">
        <div>
          <p class="text-[11px] text-faint">{{ cycleRange(cycle) }}</p>
          <p class="text-[13px] font-medium" :class="status === 'ended' ? 'text-amber-500' : status === 'current' ? 'text-foreground' : 'text-muted-foreground'">{{ remaining }}</p>
        </div>
        <dl class="grid grid-cols-2 gap-3">
          <div>
            <dt class="text-[11px] text-faint">Tasks done</dt>
            <dd class="text-lg font-semibold tabular-nums">{{ progress.done }}<span class="text-[13px] font-normal text-faint">/{{ progress.total }}</span></dd>
          </div>
          <div v-if="scale !== 'off'">
            <dt class="text-[11px] text-faint">Points done</dt>
            <dd class="text-lg font-semibold tabular-nums">{{ progress.donePoints }}<span class="text-[13px] font-normal text-faint">/{{ progress.points }}</span></dd>
          </div>
        </dl>
        <Button v-if="!cycle.completed_at && canEditProject(cycle.project_id)" size="sm" variant="outline" class="h-7 w-fit gap-1.5 text-xs" @click="completingCycle = cycle">
          <CircleCheck class="size-3.5" /> Complete cycle
        </Button>
      </div>
      <div class="min-w-0 flex-1">
        <p class="section-label mb-1">Burndown</p>
        <BurndownChart v-if="series.total" :series="series" :height="140" />
        <p v-else class="grid h-[140px] place-items-center text-xs text-faint">Add tasks to this cycle to see its burndown</p>
      </div>
    </div>
    <div class="min-h-0 flex-1">
      <ListView :tasks="tasks" :defaults="defaults" hide-cycle />
    </div>
  </div>
</template>
