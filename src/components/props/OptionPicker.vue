<script setup lang="ts" generic="V extends string | number | null">
import { ref } from 'vue'
import { Check } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from '@/components/ui/command'

/**
 * Searchable single/multi select in a popover — the building block for every property picker.
 * The trigger is the default slot (rendered as-child), option glyphs come from the `icon` slot.
 */
export interface PickerOption<T> { value: T; label: string; color?: string; hint?: string }

const props = withDefaults(defineProps<{
  options: PickerOption<V>[]
  modelValue: V | V[]
  multiple?: boolean
  placeholder?: string
  disabled?: boolean
  align?: 'start' | 'center' | 'end'
  width?: string
}>(), { placeholder: 'Search…', align: 'start', width: 'w-60' })
const emit = defineEmits<{ 'update:modelValue': [value: V | V[]]; change: [value: V | V[]] }>()
const open = defineModel<boolean>('open', { default: false })
const query = ref('')

const key = (v: V) => (v === null ? '__none' : String(v))
function selected(v: V) {
  return props.multiple ? (props.modelValue as V[]).includes(v) : props.modelValue === v
}
function pick(v: V) {
  let next: V | V[]
  if (props.multiple) {
    const current = props.modelValue as V[]
    next = current.includes(v) ? current.filter(x => x !== v) : [...current, v]
  } else {
    next = v
    open.value = false
  }
  emit('update:modelValue', next)
  emit('change', next)
}
</script>

<template>
  <Popover v-model:open="open" @update:open="query = ''">
    <PopoverTrigger as-child :disabled="disabled" @click.stop>
      <slot />
    </PopoverTrigger>
    <PopoverContent :align="align" :class="['p-0 shadow-pop', width]" @click.stop>
      <Command>
        <CommandInput :placeholder="placeholder" class="h-9 text-[13px]" @update:model-value="query = String($event ?? '')" />
        <CommandList class="max-h-72">
          <CommandEmpty class="py-4 text-center text-xs text-muted-foreground">Nothing found</CommandEmpty>
          <CommandGroup class="p-1">
            <CommandItem v-for="option in options" :key="key(option.value)" :value="key(option.value)" class="h-8 gap-2 text-[13px]" @select.prevent="pick(option.value)">
              <slot name="icon" :option="option">
                <span v-if="option.color" class="size-2.5 shrink-0 rounded-full" :style="{ background: option.color }" />
              </slot>
              <span class="flex-1 truncate">{{ option.label }}</span>
              <span v-if="option.hint" class="text-xs text-faint">{{ option.hint }}</span>
              <Check v-if="selected(option.value)" class="size-3.5 text-foreground" />
            </CommandItem>
          </CommandGroup>
        </CommandList>
        <slot name="footer" :query="query" :close="() => (open = false)" />
      </Command>
    </PopoverContent>
  </Popover>
</template>
