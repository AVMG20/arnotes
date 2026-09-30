<script setup lang="ts">
// "Ask AI" at the caret (Ctrl/Cmd+J, "/ai", toolbar): type an instruction or pick a quick action.
// Enter with text writes it at the caret (custom); "Ask" answers a question about the document.
import { computed, nextTick, onMounted, ref } from 'vue'
import { FileText, Lightbulb, ListTree, MessageCircleQuestion, PenLine, Sparkles } from '@lucide/vue'
import type { AiRequest } from '@/lib/editor/ai'

defineProps<{ pos: Record<string, string> }>()
const emit = defineEmits<{ run: [request: Omit<AiRequest, 'context'>]; close: [refocus: boolean] }>()

const input = ref<HTMLInputElement>()
const text = ref('')
const index = ref(0)
onMounted(() => nextTick(() => input.value?.focus()))

const QUICK = [
  { id: 'continue', label: 'Continue writing', icon: PenLine },
  { id: 'summarize', label: 'Summarize this page', icon: FileText },
  { id: 'outline', label: 'Draft an outline', icon: ListTree },
  { id: 'brainstorm', label: 'Brainstorm ideas', icon: Lightbulb },
] as const
const items = computed(() => {
  const typed = text.value.trim()
  if (!typed) return QUICK.map(q => ({ key: q.id, label: q.label, icon: q.icon, request: { action: q.id } as Omit<AiRequest, 'context'> }))
  return [
    { key: 'custom', label: `Write: “${typed}”`, icon: Sparkles, request: { action: 'custom', instruction: typed } as Omit<AiRequest, 'context'> },
    { key: 'ask', label: `Ask about this page: “${typed}”`, icon: MessageCircleQuestion, request: { action: 'ask', instruction: typed, text: typed } as Omit<AiRequest, 'context'> },
    ...QUICK.filter(q => q.label.toLowerCase().includes(typed.toLowerCase())).map(q => ({ key: q.id, label: q.label, icon: q.icon, request: { action: q.id } as Omit<AiRequest, 'context'> })),
  ]
})

function onKey(e: KeyboardEvent) {
  const list = items.value
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    index.value = (index.value + (e.key === 'ArrowDown' ? 1 : -1) + list.length) % list.length
  } else if (e.key === 'Enter') {
    e.preventDefault()
    const item = list[Math.min(index.value, list.length - 1)]
    if (item) emit('run', item.request)
  } else if (e.key === 'Escape') {
    e.preventDefault()
    e.stopPropagation()
    emit('close', true)
  }
}
function onFocusOut(e: FocusEvent) {
  const next = e.relatedTarget as Node | null
  if (next && (e.currentTarget as HTMLElement).contains(next)) return
  emit('close', false)
}
</script>

<template>
  <div class="absolute z-50 w-80 rounded-lg border bg-popover p-1 text-popover-foreground shadow-pop" :style="pos" data-rich-popup @focusout="onFocusOut">
    <div class="flex items-center gap-1.5 border-b px-2 pb-1">
      <Sparkles class="size-3.5 shrink-0 text-primary" />
      <input ref="input" v-model="text" class="h-8 min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint"
        placeholder="Ask AI to write, or ask a question…" aria-label="Ask AI" @input="index = 0" @keydown="onKey" />
    </div>
    <div class="pt-1" role="listbox" aria-label="AI actions">
      <button v-for="(item, i) in items" :key="item.key" type="button" role="option" :aria-selected="i === index"
        class="flex h-8 w-full items-center gap-2 rounded-md px-2 text-left text-[13px]" :class="i === index ? 'bg-accent text-foreground' : 'text-muted-foreground'"
        @mouseenter="index = i" @mousedown.prevent @click="emit('run', item.request)">
        <component :is="item.icon" class="size-3.5 shrink-0" /><span class="truncate">{{ item.label }}</span>
      </button>
    </div>
  </div>
</template>
