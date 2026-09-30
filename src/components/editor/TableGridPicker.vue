<script setup lang="ts">
// Hover a grid to pick the size of a new table (header row included). Arrow keys + Enter work too.
import { ref } from 'vue'

const props = withDefaults(defineProps<{ maxRows?: number; maxCols?: number }>(), { maxRows: 8, maxCols: 8 })
const emit = defineEmits<{ select: [size: { rows: number; cols: number }] }>()
const rows = ref(3)
const cols = ref(3)
const hovering = ref(false)

function onKey(e: KeyboardEvent) {
  const moves: Record<string, [number, number]> = { ArrowDown: [1, 0], ArrowUp: [-1, 0], ArrowRight: [0, 1], ArrowLeft: [0, -1] }
  const move = moves[e.key]
  if (move) {
    e.preventDefault()
    rows.value = Math.min(props.maxRows, Math.max(1, rows.value + move[0]))
    cols.value = Math.min(props.maxCols, Math.max(1, cols.value + move[1]))
  } else if (e.key === 'Enter') {
    e.preventDefault()
    emit('select', { rows: rows.value, cols: cols.value })
  }
}
</script>

<template>
  <div class="select-none p-2 outline-none" tabindex="0" role="grid" aria-label="Table size" @keydown="onKey" @mouseenter="hovering = true" @mouseleave="hovering = false">
    <div class="grid gap-0.5" :style="{ gridTemplateColumns: `repeat(${maxCols}, 18px)` }">
      <button v-for="i in maxRows * maxCols" :key="i" type="button" tabindex="-1"
        class="size-[18px] rounded-[3px] border transition-colors"
        :class="Math.ceil(i / maxCols) <= rows && ((i - 1) % maxCols) + 1 <= cols
          ? (Math.ceil(i / maxCols) === 1 ? 'border-primary/70 bg-primary/60' : 'border-primary/40 bg-primary/15')
          : 'bg-muted hover:border-primary/40'"
        :aria-label="`${Math.ceil(i / maxCols)} by ${((i - 1) % maxCols) + 1}`"
        @mouseenter="rows = Math.ceil(i / maxCols); cols = ((i - 1) % maxCols) + 1"
        @click="emit('select', { rows, cols })" />
    </div>
    <p class="pt-2 text-center text-xs tabular-nums text-muted-foreground">{{ rows }} × {{ cols }}</p>
  </div>
</template>
