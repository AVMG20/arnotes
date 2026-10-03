<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import type { StateCategory, Status } from '@/lib/types'
import { categoryMeta, categoryOfStatus, statusMeta } from '@/lib/meta'
import { stateById } from '@/stores/states'
import { reducedMotion } from '@/lib/motion'
import { justCompleted } from '@/stores/workspace'

// Linear/Plane-style status glyphs: the ring fills up as work progresses. The shape comes from the
// workflow state's category, the colour from the state (pass `stateId`), else the legacy status.
const props = withDefaults(defineProps<{ status?: Status; stateId?: number | null; category?: StateCategory; color?: string; size?: number; taskId?: number }>(), { size: 14 })
const state = computed(() => (props.stateId != null ? stateById.value.get(props.stateId) : undefined))
const cat = computed<StateCategory>(() => props.category ?? state.value?.category ?? categoryOfStatus(props.status ?? 'todo'))
const color = computed(() => props.color ?? state.value?.color ?? (props.status ? statusMeta(props.status).color : categoryMeta(cat.value).color))
const label = computed(() => state.value?.name ?? (props.status ? statusMeta(props.status).label : categoryMeta(cat.value).label))
const fill = computed(() => ({ backlog: 0, unstarted: 0, started: .5, review: .75, completed: 1, cancelled: 1 }[cat.value]))
// When I just completed task `taskId` its icon plays a short pop + check draw (style.css `.status-pop`):
// in place, or on mount where the row landed (grouped views remount it). Not when the icon merely shows
// another task (the task panel reuses it on j/k), for others' realtime changes, or for bulk changes.
const popping = ref(false)
let popTimer: ReturnType<typeof setTimeout> | undefined
function pop() {
  if (cat.value !== 'completed' || props.taskId == null || !justCompleted(props.taskId) || reducedMotion()) return
  popping.value = true
  clearTimeout(popTimer)
  popTimer = setTimeout(() => { popping.value = false }, 350) // not animationend: it never fires while hidden
}
pop()
watch(cat, (now, before) => { if (before !== 'completed') pop(); else if (now !== 'completed') popping.value = false })
onBeforeUnmount(() => clearTimeout(popTimer))
// Pie wedge path for partial progress, drawn inside a 14x14 box around (7,7) with r=3.5.
const wedge = computed(() => {
  const angle = fill.value * Math.PI * 2 - Math.PI / 2
  const x = 7 + 3.5 * Math.cos(angle), y = 7 + 3.5 * Math.sin(angle)
  return `M7 7 L7 3.5 A3.5 3.5 0 ${fill.value > .5 ? 1 : 0} 1 ${x.toFixed(2)} ${y.toFixed(2)} Z`
})
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 14 14" fill="none" :class="['shrink-0', popping && 'status-pop']" :aria-label="label" role="img">
    <template v-if="cat === 'completed'">
      <circle cx="7" cy="7" r="6.25" :fill="color" />
      <path d="M4.4 7.2 6.2 9 9.7 5.3" pathLength="1" stroke="#fff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
    </template>
    <template v-else-if="cat === 'cancelled'">
      <circle cx="7" cy="7" r="6.25" :fill="color" />
      <path d="m4.9 4.9 4.2 4.2m0-4.2L4.9 9.1" stroke="#fff" stroke-width="1.6" stroke-linecap="round" />
    </template>
    <template v-else>
      <circle cx="7" cy="7" r="5.75" :stroke="color" stroke-width="1.5" :stroke-dasharray="cat === 'backlog' ? '2.2 1.8' : undefined" />
      <path v-if="fill > 0" :d="wedge" :fill="color" />
    </template>
  </svg>
</template>
