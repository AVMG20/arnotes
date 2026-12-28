<script setup lang="ts">
// Small comment composer (selection bubble, note comment cards, replies): a compact RichEditor without
// toolbar, so `@` mentions work like in task comments (same suggestion list, `mentionables` = who can
// see the note). Mod+Enter saves, Esc cancels. Emits the TipTap JSON (legacy plain `initial` is fine).
// `busy`: being saved; the form stays, so the text isn't lost when that fails.
import { nextTick, onMounted, ref } from 'vue'
import type { Member } from '@/lib/types'
import RichEditor from './RichEditor.vue'

const props = withDefaults(defineProps<{ initial?: string; submitLabel?: string; placeholder?: string; autofocus?: boolean; mentionables?: Member[]; busy?: boolean }>(), {
  initial: '', submitLabel: 'Comment', placeholder: 'Add a comment…', autofocus: true, mentionables: () => [],
})
const emit = defineEmits<{ submit: [body: string]; cancel: [] }>()

const body = ref(props.initial)
const editor = ref<InstanceType<typeof RichEditor>>()
const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform)

onMounted(() => nextTick(() => { if (props.autofocus) editor.value?.focus() }))

function submit() {
  if (props.busy) return
  const text = editor.value?.editor?.getText().trim()
  if (body.value && text) emit('submit', body.value)
}
defineExpose({ focus: () => editor.value?.focus() })
</script>

<template>
  <form class="comment-form flex flex-col gap-1.5" data-rich-popup @submit.prevent="submit" @keydown.esc.stop.prevent="emit('cancel')">
    <RichEditor ref="editor" preset="simple" variant="compact" :toolbar="false" label="Comment" :placeholder="placeholder"
      :model-value="body" :mentionables="mentionables" @update:model-value="v => (body = v)" @submit="submit" />
    <div class="flex items-center justify-end gap-1">
      <span class="mr-auto text-[11px] text-faint">{{ isMac ? '⌘' : 'Ctrl' }}+Enter<template v-if="mentionables.length"> · @ to mention</template></span>
      <button type="button" class="h-6 rounded-md px-2 text-xs text-muted-foreground hover:bg-accent hover:text-foreground" @click="emit('cancel')">Cancel</button>
      <button type="submit" class="h-6 rounded-md bg-primary px-2 text-xs font-medium text-primary-foreground hover:brightness-110 disabled:opacity-50" :disabled="!body || busy">{{ submitLabel }}</button>
    </div>
  </form>
</template>
