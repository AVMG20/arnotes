<script setup lang="ts">
import { computed, ref } from 'vue'
import type { BurndownSeries } from '@/lib/cycles'

/**
 * Inline-SVG burndown: dashed "ideal" guide (muted) + solid "remaining" line (accent), both 2px.
 * Hover shows a crosshair + tooltip for the day under the pointer. `mini` drops axes and legend.
 */
const props = withDefaults(defineProps<{ series: BurndownSeries; mini?: boolean; height?: number }>(), { height: 160 })

const W = 600
const pad = computed(() => (props.mini ? { l: 2, r: 2, t: 4, b: 4 } : { l: 32, r: 12, t: 10, b: 22 }))
const H = computed(() => props.height)
const max = computed(() => Math.max(1, props.series.total))
const n = computed(() => props.series.days.length)
const x = (i: number) => pad.value.l + (n.value <= 1 ? 0 : (i / (n.value - 1)) * (W - pad.value.l - pad.value.r))
const y = (v: number) => pad.value.t + (1 - v / max.value) * (H.value - pad.value.t - pad.value.b)
const path = (values: (number | null)[]) => values.map((v, i) => (v == null ? '' : `${i === 0 || values[i - 1] == null ? 'M' : 'L'}${x(i).toFixed(1)},${y(v).toFixed(1)}`)).join('')
const idealPath = computed(() => path(props.series.ideal))
const actualPath = computed(() => path(props.series.actual))
const lastActual = computed(() => { for (let i = props.series.actual.length - 1; i >= 0; i--) if (props.series.actual[i] != null) return i; return -1 })
const ticks = computed(() => [0, Math.round(max.value / 2), max.value].filter((v, i, a) => a.indexOf(v) === i))
const unitLabel = computed(() => (props.series.unit === 'points' ? 'points' : 'tasks'))
const dayLabel = (iso: string) => new Intl.DateTimeFormat('en', { month: 'short', day: 'numeric' }).format(new Date(`${iso}T12:00:00`))
const xTicks = computed(() => (n.value <= 1 ? [0] : [0, Math.floor((n.value - 1) / 2), n.value - 1]).filter((v, i, a) => a.indexOf(v) === i))

const hover = ref<number | null>(null)
const svg = ref<SVGSVGElement>()
function onMove(e: PointerEvent) {
  const box = svg.value?.getBoundingClientRect()
  if (!box || !n.value) return
  const px = ((e.clientX - box.left) / box.width) * W
  const span = W - pad.value.l - pad.value.r
  hover.value = n.value <= 1 ? 0 : Math.max(0, Math.min(n.value - 1, Math.round(((px - pad.value.l) / span) * (n.value - 1))))
}
const tip = computed(() => {
  if (hover.value == null) return null
  const i = hover.value
  return { i, left: `${(x(i) / W) * 100}%`, day: dayLabel(props.series.days[i]), remaining: props.series.actual[i], ideal: props.series.ideal[i] }
})
</script>

<template>
  <div class="relative w-full select-none">
    <svg ref="svg" :viewBox="`0 0 ${W} ${H}`" preserveAspectRatio="none" class="block w-full overflow-visible" :style="{ height: `${H}px` }"
      role="img" :aria-label="`Burndown: ${series.total} ${unitLabel} in scope, ${series.actual[lastActual] ?? series.total} remaining`"
      @pointermove="onMove" @pointerleave="hover = null">
      <template v-if="!mini">
        <line v-for="t in ticks" :key="t" :x1="pad.l" :x2="W - pad.r" :y1="y(t)" :y2="y(t)" class="stroke-border" stroke-width="1" vector-effect="non-scaling-stroke" />
      </template>
      <line v-else :x1="pad.l" :x2="W - pad.r" :y1="y(0)" :y2="y(0)" class="stroke-border" stroke-width="1" vector-effect="non-scaling-stroke" />
      <path :d="idealPath" fill="none" class="stroke-muted-foreground/60" stroke-width="2" stroke-dasharray="4 4" vector-effect="non-scaling-stroke" />
      <path :d="actualPath" fill="none" class="stroke-primary" stroke-width="2" stroke-linejoin="round" stroke-linecap="round" vector-effect="non-scaling-stroke" />
      <line v-if="tip" :x1="x(tip.i)" :x2="x(tip.i)" :y1="pad.t" :y2="H - pad.b" class="stroke-muted-foreground/50" stroke-width="1" vector-effect="non-scaling-stroke" />
    </svg>
    <!-- Markers + labels in HTML so they don't stretch with the non-uniform SVG scale. -->
    <span v-if="lastActual >= 0 && series.actual[lastActual] != null" class="pointer-events-none absolute size-2 -translate-x-1/2 -translate-y-1/2 rounded-full bg-primary ring-2 ring-background"
      :style="{ left: `${(x(lastActual) / W) * 100}%`, top: `${y(series.actual[lastActual]!)}px` }" />
    <template v-if="!mini">
      <span v-for="t in ticks" :key="`y${t}`" class="pointer-events-none absolute left-0 w-7 -translate-y-1/2 pr-1 text-right text-[10px] tabular-nums text-faint" :style="{ top: `${y(t)}px` }">{{ t }}</span>
      <span v-for="i in xTicks" :key="`x${i}`" class="pointer-events-none absolute bottom-0 whitespace-nowrap text-[10px] text-faint"
        :class="i === 0 ? '' : i === n - 1 ? '-translate-x-full' : '-translate-x-1/2'" :style="{ left: `${(x(i) / W) * 100}%` }">{{ dayLabel(series.days[i]) }}</span>
    </template>
    <div v-if="tip" class="pointer-events-none absolute top-0 z-10 -translate-x-1/2 -translate-y-full whitespace-nowrap rounded-md border bg-popover px-2 py-1 text-[11px] shadow-pop" :style="{ left: tip.left }">
      <p class="font-medium">{{ tip.day }}</p>
      <p class="tabular-nums text-muted-foreground"><span class="mr-1 inline-block h-0.5 w-2.5 bg-primary align-middle" />Remaining {{ tip.remaining ?? '—' }}</p>
      <p class="tabular-nums text-muted-foreground"><span class="mr-1 inline-block w-2.5 border-t-2 border-dashed border-muted-foreground/60 align-middle" />Ideal {{ Math.round(tip.ideal * 10) / 10 }}</p>
    </div>
  </div>
  <div v-if="!mini" class="mt-2 flex items-center gap-3 text-[11px] text-muted-foreground">
    <span class="flex items-center gap-1.5"><span class="inline-block h-0.5 w-3 rounded bg-primary" />Remaining {{ unitLabel }}</span>
    <span class="flex items-center gap-1.5"><span class="inline-block w-3 border-t-2 border-dashed border-muted-foreground/60" />Ideal</span>
  </div>
</template>
