<script setup lang="ts">
import { computed } from 'vue'
import { Triangle } from '@lucide/vue'
import { estimateLabel, estimateValues } from '@/lib/cycles'
import { estimateScale } from '@/stores/cycles'
import OptionPicker from './OptionPicker.vue'

/** Estimate on the project's scale (stores/cycles.ts). Renders nothing when the project has estimates off. */
const props = withDefaults(defineProps<{ modelValue: number | null | undefined; projectId: number; disabled?: boolean; compact?: boolean }>(), {})
const emit = defineEmits<{ 'update:modelValue': [value: number | null] }>()
const scale = computed(() => estimateScale(props.projectId))
const options = computed(() => [
  { value: null as number | null, label: 'No estimate' },
  ...estimateValues(scale.value).map(n => ({ value: n as number | null, label: estimateLabel(n, scale.value) })),
])
const value = computed(() => props.modelValue ?? null)
</script>

<template>
  <OptionPicker v-if="scale !== 'off'" :model-value="value" :options="options" placeholder="Estimate…" width="w-44" :disabled="disabled" @change="emit('update:modelValue', $event as number | null)">
    <button type="button" :class="compact ? 'chip px-1.5 tabular-nums' : 'chip tabular-nums'" :disabled="disabled" :title="value != null ? `Estimate: ${estimateLabel(value, scale)}` : 'Estimate'">
      <Triangle class="size-3" />
      <span v-if="value != null" class="text-foreground">{{ compact ? value : estimateLabel(value, scale) }}</span>
      <span v-else-if="!compact">Estimate</span>
    </button>
    <template #icon><Triangle class="size-3 text-faint" /></template>
  </OptionPicker>
</template>
