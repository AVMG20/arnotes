<script setup lang="ts">
import { computed, ref } from 'vue'
import { allMembers, member, me, memberHasAccess } from '@/stores/workspace'
import OptionPicker from './OptionPicker.vue'
import MemberAvatar from './MemberAvatar.vue'

// `projectId`: only offer people with access to that project (the server rejects others).
const props = withDefaults(defineProps<{ modelValue: number | null; disabled?: boolean; compact?: boolean; placeholder?: string; projectId?: number | null }>(), { placeholder: 'Assignee', projectId: null })
const emit = defineEmits<{ 'update:modelValue': [value: number | null] }>()
// Built when the list first opens: every row of a view has one of these pickers.
const opened = ref(false)
// Current user first, then everyone else; clients cannot be assigned work.
const options = computed(() => {
  if (!opened.value) return []
  // Hidden agents only appear while they are the current assignee (so the selection still shows).
  const people = allMembers.value
    .filter(m => m.id === props.modelValue || (!m.hidden && m.role !== 'Client' && memberHasAccess(m.id, props.projectId)))
    .sort((a, b) => Number(b.id === me.value?.id) - Number(a.id === me.value?.id) || a.name.localeCompare(b.name))
  return [
    { value: null, label: 'No assignee' },
    ...people.map(m => ({
      value: m.id as number | null, label: m.name,
      hint: !memberHasAccess(m.id, props.projectId) ? 'No project access' : m.id === me.value?.id ? 'You' : undefined,
    })),
  ]
})
const current = computed(() => member(props.modelValue))
</script>

<template>
  <OptionPicker :model-value="modelValue" :options="options" placeholder="Assign to…" :disabled="disabled" @update:open="opened = true" @change="emit('update:modelValue', $event as number | null)">
    <button v-if="compact" type="button" class="grid size-6 place-items-center rounded-full hover:ring-2 hover:ring-accent" :disabled="disabled" :title="current?.name ?? 'Unassigned'">
      <MemberAvatar :member="current" :size="20" />
    </button>
    <button v-else type="button" class="chip" :disabled="disabled">
      <MemberAvatar :member="current" :size="16" />
      <span :class="current ? 'text-foreground' : ''" class="truncate">{{ current?.name ?? placeholder }}</span>
    </button>
    <template #icon="{ option }"><MemberAvatar :member="member(option.value)" :size="18" /></template>
  </OptionPicker>
</template>
