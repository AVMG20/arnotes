<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from 'vue'
import { Check, NotebookPen } from '@lucide/vue'
import RichEditor from '@/components/editor/RichEditor.vue'
import { get, put } from '@/lib/api'
import { data } from '@/stores/workspace'

/*
 * Home "Notes" card: a personal scratchpad (lists, checklists, bold; Markdown shortcuts like "- ", "1. ",
 * "[ ] "). No toolbar row: formatting comes from the selection bubble only (`:toolbar="false"`).
 * Server-side per member + workspace (GET/PUT /me/scratchpad, scratchpad.rs), autosaved ~600 ms
 * after the last keystroke, flushed when leaving Home.
 */
const content = ref('')
const loaded = ref(false)
const state = ref<'idle' | 'saving' | 'saved' | 'error'>('idle')
let timer: ReturnType<typeof setTimeout> | undefined
let pending: { groupId: number; value: string } | null = null
let savedTimer: ReturnType<typeof setTimeout> | undefined

async function load(groupId: number) {
  loaded.value = false
  try {
    const r = await get<{ content: string }>('/me/scratchpad')
    if (groupId !== data.value.group.id) return
    content.value = r.content
    loaded.value = true
  } catch { state.value = 'error' }
}
watch(() => data.value.group.id, (id, old) => {
  if (old && pending) void flush()
  if (id) void load(id)
}, { immediate: true })

function onInput(value: string) {
  if (!loaded.value) return
  content.value = value
  pending = { groupId: data.value.group.id, value }
  clearTimeout(timer)
  timer = setTimeout(flush, 600)
}
async function flush() {
  clearTimeout(timer)
  const job = pending
  if (!job) return
  pending = null
  // A save meant for a workspace I already left would land in the new one (the session's active group).
  if (job.groupId !== data.value.group.id) return
  state.value = 'saving'
  clearTimeout(savedTimer)
  try {
    await put('/me/scratchpad', { content: job.value })
    if (!pending) { state.value = 'saved'; savedTimer = setTimeout(() => { if (state.value === 'saved') state.value = 'idle' }, 2000) }
  } catch { state.value = 'error' }
}
onBeforeUnmount(() => { void flush(); clearTimeout(savedTimer) })
</script>

<template>
  <section class="rounded-lg border bg-card">
    <header class="flex h-9 items-center gap-2 border-b px-3">
      <NotebookPen class="size-3.5 text-muted-foreground" />
      <span class="text-[13px] font-semibold">Notes</span>
      <span class="text-[11px] text-faint">only you</span>
      <span class="ml-auto flex items-center gap-1 text-[11px]" :class="state === 'error' ? 'text-destructive' : 'text-faint'" aria-live="polite">
        <template v-if="state === 'saving'">Saving…</template>
        <template v-else-if="state === 'saved'"><Check class="size-3" /> Saved</template>
        <template v-else-if="state === 'error'">Not saved</template>
      </span>
    </header>
    <div class="home-scratchpad px-3 py-2">
      <RichEditor v-if="loaded" preset="simple" label="Notes" placeholder="Jot something down…" :toolbar="false"
        :model-value="content" @update:model-value="onInput" @blur="flush" />
      <p v-else class="py-2 text-xs text-faint">{{ state === 'error' ? 'Could not load your notes' : 'Loading…' }}</p>
    </div>
  </section>
</template>

<style scoped>
.home-scratchpad :deep(.rich-editor .ProseMirror) { font-size: 13px; line-height: 1.55; min-height: 4.5em; max-height: 320px; overflow-y: auto; }
</style>
