<script setup lang="ts">
import type { Priority } from '@/lib/types'
import { PRIORITIES, priorityMeta } from '@/lib/meta'
import OptionPicker from './OptionPicker.vue'
import PriorityIcon from './PriorityIcon.vue'

withDefaults(defineProps<{ modelValue: Priority; disabled?: boolean; compact?: boolean }>(), {})
const emit = defineEmits<{ 'update:modelValue': [value: Priority] }>()
const options = PRIORITIES.map(p => ({ value: p.id, label: p.label }))
</script>

<template>
  <OptionPicker :model-value="modelValue" :options="options" placeholder="Set priority…" :disabled="disabled" @change="emit('update:modelValue', $event as Priority)">
    <button type="button" :class="compact ? 'chip px-1.5' : 'chip'" :disabled="disabled" :title="priorityMeta(modelValue).label">
      <PriorityIcon :priority="modelValue" />
      <span v-if="!compact" :class="modelValue === 'none' ? '' : 'text-foreground'">{{ modelValue === 'none' ? 'Priority' : priorityMeta(modelValue).label }}</span>
    </button>
    <template #icon="{ option }"><PriorityIcon :priority="option.value" /></template>
  </OptionPicker>
</template>
