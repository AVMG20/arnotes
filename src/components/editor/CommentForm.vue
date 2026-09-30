<script setup lang="ts">
// Small comment composer (selection bubble, comment cards): Mod+Enter saves, Esc cancels.
import { nextTick, onMounted, ref } from 'vue'

const props = withDefaults(defineProps<{ initial?: string; submitLabel?: string; placeholder?: string; autofocus?: boolean }>(), {
  initial: '', submitLabel: 'Comment', placeholder: 'Add a comment…', autofocus: true,
})
const emit = defineEmits<{ submit: [body: string]; cancel: [] }>()

const body = ref(props.initial)
const input = ref<HTMLTextAreaElement>()
const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform)

function autosize() {
  const el = input.value
  if (!el) return
  el.style.height = 'auto'
  el.style.height = `${Math.min(el.scrollHeight + 2, 200)}px`
  el.style.overflowY = el.scrollHeight + 2 > 200 ? 'auto' : 'hidden'
}
onMounted(() => nextTick(() => {
  autosize()
  if (!props.autofocus) return
  input.value?.focus()
  const end = body.value.length
  input.value?.setSelectionRange(end, end)
}))

function submit() {
  const text = body.value.trim()
  if (text) emit('submit', text)
}
function onKey(e: KeyboardEvent) {
  if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) { e.preventDefault(); submit() }
  else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); emit('cancel') }
}
defineExpose({ focus: () => input.value?.focus() })
</script>

<template>
  <form class="flex flex-col gap-1.5" data-rich-popup @submit.prevent="submit">
    <textarea ref="input" v-model="body" rows="2" maxlength="5000" :placeholder="placeholder" aria-label="Comment"
      class="block w-full resize-none rounded-md border bg-transparent px-2 py-1.5 text-[13px] leading-snug outline-none placeholder:text-faint focus:border-ring"
      @input="autosize" @keydown="onKey" />
    <div class="flex items-center justify-end gap-1">
      <span class="mr-auto text-[11px] text-faint">{{ isMac ? '⌘' : 'Ctrl' }}+Enter</span>
      <button type="button" class="h-6 rounded-md px-2 text-xs text-muted-foreground hover:bg-accent hover:text-foreground" @click="emit('cancel')">Cancel</button>
      <button type="submit" class="h-6 rounded-md bg-primary px-2 text-xs font-medium text-primary-foreground hover:brightness-110 disabled:opacity-50" :disabled="!body.trim()">{{ submitLabel }}</button>
    </div>
  </form>
</template>
