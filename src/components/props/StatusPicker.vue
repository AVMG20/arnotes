<script setup lang="ts">
import { computed } from 'vue'
import type { Status } from '@/lib/types'
import { stateMeta, statesFor } from '@/stores/states'
import OptionPicker from './OptionPicker.vue'
import StatusIcon from './StatusIcon.vue'

/** Workflow state picker: v-model = state id; lists the states of `projectId` in order. */
const props = withDefaults(defineProps<{ modelValue: number | null | undefined; projectId: number; status?: Status; disabled?: boolean; compact?: boolean; taskId?: number }>(), {})
const emit = defineEmits<{ 'update:modelValue': [value: number] }>()
const options = computed(() => statesFor(props.projectId).map(s => ({ value: s.id, label: s.name })))
const current = computed(() => stateMeta({ status: props.status ?? 'todo', state_id: props.modelValue }))
</script>

<template>
  <OptionPicker :model-value="modelValue ?? null" :options="options" placeholder="Change status…" :disabled="disabled" @change="v => typeof v === 'number' && emit('update:modelValue', v)">
    <button type="button" :class="compact ? 'grid size-6 place-items-center rounded-md hover:bg-accent' : 'chip'" :disabled="disabled" :title="current.name">
      <StatusIcon :status="current.status" :state-id="modelValue" :task-id="taskId" />
      <span v-if="!compact" class="text-foreground">{{ current.name }}</span>
    </button>
    <template #icon="{ option }"><StatusIcon :state-id="option.value" /></template>
  </OptionPicker>
</template>
