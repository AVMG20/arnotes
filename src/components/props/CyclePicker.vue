<script setup lang="ts">
import { computed } from 'vue'
import { IterationCw } from '@lucide/vue'
import { cycleRange, cycleStatus } from '@/lib/cycles'
import { todayISO } from '@/lib/meta'
import { cycleById, openCyclesFor } from '@/stores/cycles'
import OptionPicker from './OptionPicker.vue'

/** Cycle of a task: open cycles of its project (completed ones take no new tasks). */
const props = withDefaults(defineProps<{ modelValue: number | null | undefined; projectId: number; disabled?: boolean; compact?: boolean }>(), {})
const emit = defineEmits<{ 'update:modelValue': [value: number | null] }>()
const current = computed(() => (props.modelValue != null ? cycleById.value.get(props.modelValue) : undefined))
const options = computed(() => {
  const today = todayISO()
  return [
    { value: null as number | null, label: 'No cycle' },
    ...openCyclesFor(props.projectId).map(c => ({ value: c.id as number | null, label: c.name, hint: cycleStatus(c, today) === 'current' ? 'Current' : cycleRange(c) })),
  ]
})
</script>

<template>
  <OptionPicker :model-value="modelValue ?? null" :options="options" placeholder="Move to cycle…" :disabled="disabled" @change="emit('update:modelValue', $event as number | null)">
    <button type="button" :class="compact ? 'chip max-w-36 px-1.5' : 'chip'" :disabled="disabled" :title="current ? `Cycle: ${current.name}` : 'Cycle'">
      <IterationCw class="size-3 shrink-0" />
      <span v-if="current" class="truncate text-foreground">{{ current.name }}</span>
      <span v-else-if="!compact">Cycle</span>
    </button>
    <template #icon><IterationCw class="size-3 text-faint" /></template>
  </OptionPicker>
</template>
