<script setup lang="ts">
import { ref, watch } from 'vue'
import { normalizeHex } from '@/lib/color'
import { cn } from '@/lib/utils'

/** Custom colour field: applies on Enter / blur when the text is a valid `#rrggbb`, otherwise flags it and reverts on blur. */
const props = defineProps<{ modelValue: string; class?: string }>()
const emit = defineEmits<{ 'update:modelValue': [value: string] }>()

const draft = ref(props.modelValue)
const invalid = ref(false)
watch(() => props.modelValue, v => { draft.value = v; invalid.value = false })

function commit() {
  const hex = normalizeHex(draft.value)
  if (!hex) return false
  draft.value = hex
  invalid.value = false
  if (hex !== props.modelValue.toLowerCase()) emit('update:modelValue', hex)
  return true
}
function onBlur() {
  if (!commit()) { draft.value = props.modelValue; invalid.value = false }
}
function onInput() {
  invalid.value = draft.value.trim() !== '' && normalizeHex(draft.value) === null && draft.value.replace('#', '').length >= 6
}
</script>

<template>
  <label :class="cn('flex h-7 items-center gap-1.5 rounded-md border bg-transparent px-1.5 focus-within:border-ring', invalid && 'border-destructive', props.class)">
    <span class="size-4 shrink-0 rounded-full border" :style="{ background: normalizeHex(draft) ?? modelValue }" />
    <input v-model="draft" maxlength="7" spellcheck="false" placeholder="#rrggbb" aria-label="Custom hex colour" :aria-invalid="invalid"
      class="w-full min-w-0 bg-transparent font-mono text-xs uppercase outline-none placeholder:text-faint"
      @input="onInput" @blur="onBlur" @keydown.enter.prevent.stop="commit" />
  </label>
</template>
