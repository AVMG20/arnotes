<script setup lang="ts" generic="T extends string | number | null">
import { computed } from 'vue'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from './ui/select'

const props = defineProps<{
  modelValue: T
  options: { value: T; label: string }[]
  label: string
  disabled?: boolean
  /** `sm` (default): compact h-7 for toolbars and table rows. `md`: h-9, full width — matches `<Input>` in forms. */
  size?: 'sm' | 'md'
}>()
const emit = defineEmits<{ 'update:modelValue': [value: T] }>()
const selected = computed(() => props.modelValue === null ? '__unassigned' : String(props.modelValue))
function update(value: unknown) {
  const option = props.options.find(item => (item.value === null ? '__unassigned' : String(item.value)) === value)
  if (option) emit('update:modelValue', option.value)
}
</script>

<template>
  <Select :model-value="selected" :disabled="disabled" @update:model-value="update">
    <SelectTrigger size="sm" :class="size === 'md' ? '!h-9 w-full gap-2 px-3 text-[13px] shadow-none [&_svg]:!size-4' : '!h-7 gap-1.5 px-2 text-xs shadow-none [&_svg]:!size-3.5'" :aria-label="label"><SelectValue :placeholder="label" /></SelectTrigger>
    <SelectContent position="popper" :side-offset="4" class="shadow-pop">
      <SelectItem v-for="option in options" :key="String(option.value)" :class="size === 'md' ? 'h-8 text-[13px]' : 'h-7 text-xs'" :value="option.value === null ? '__unassigned' : String(option.value)">{{ option.label }}</SelectItem>
    </SelectContent>
  </Select>
</template>
