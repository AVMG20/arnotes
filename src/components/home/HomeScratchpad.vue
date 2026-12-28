<script setup lang="ts">
import { h, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Check } from '@lucide/vue'
import { scratchpadSaves } from '@/components/home/scratchpadSaves'
import { get } from '@/lib/api'
import { lazy } from '@/lib/lazy'
import { data } from '@/stores/workspace'

/*
 * Home "Notes" card: a personal scratchpad (lists, checklists, bold; Markdown shortcuts like "- ", "1. ",
 * "[ ] "). No toolbar row: formatting comes from the selection bubble only (`:toolbar="false"`).
 * Server-side per member + workspace (GET/PUT /me/scratchpad, scratchpad.rs), autosaved ~600 ms
 * after the last keystroke, flushed when leaving Home or the page; a failed save is kept and retried (scratchpadSaves.ts).
 */
const RichEditor = lazy(() => import('@/components/editor/RichEditor.vue'), { loading: () => h('p', { class: 'py-1 text-xs text-faint' }, 'Loading…'), delay: 0, reload: false })
const content = ref('')
const loaded = ref(false)
const state = ref<'idle' | 'saving' | 'saved' | 'error'>('idle')
let timer: ReturnType<typeof setTimeout> | undefined
let pending: { groupId: number; value: string } | null = null
let savedTimer: ReturnType<typeof setTimeout> | undefined

async function load(groupId: number) {
  loaded.value = false
  try {
    await scratchpadSaves.idle(groupId) // don't read back the text from before a save still on its way
    const r = await get<{ content: string }>('/me/scratchpad')
    if (groupId !== data.value.group.id) return
    const unsaved = scratchpadSaves.unsaved(groupId)
    content.value = unsaved?.content ?? r.content
    state.value = 'idle'
    loaded.value = true
    if (unsaved) scratchpadSaves.retry(groupId)
  } catch { state.value = 'error' }
}
watch(() => data.value.group.id, (id, old) => {
  if (old && pending) flush()
  if (id) void load(id)
}, { immediate: true })

function onInput(value: string) {
  if (!loaded.value) return
  content.value = value
  pending = { groupId: data.value.group.id, value }
  clearTimeout(timer)
  timer = setTimeout(flush, 600)
}
function flush() {
  clearTimeout(timer)
  const job = pending
  if (!job) return
  pending = null
  if (job.groupId === data.value.group.id) state.value = 'saving'
  clearTimeout(savedTimer)
  scratchpadSaves.save(job.groupId, { content: job.value })
}
const offSettled = scratchpadSaves.onSettled(({ id, ok }) => {
  if (id !== data.value.group.id) return
  if (!ok) { state.value = 'error'; return }
  if (pending || scratchpadSaves.unsaved(id)) return
  state.value = 'saved'
  clearTimeout(savedTimer)
  savedTimer = setTimeout(() => { if (state.value === 'saved') state.value = 'idle' }, 2000)
})
const onHidden = () => { if (document.hidden) flush() }
// Capturing: the text reaches the queue before its own unload handlers run (saveOnUnload).
onMounted(() => {
  window.addEventListener('beforeunload', flush, true)
  window.addEventListener('pagehide', flush, true)
  document.addEventListener('visibilitychange', onHidden)
})
onBeforeUnmount(() => {
  window.removeEventListener('beforeunload', flush, true)
  window.removeEventListener('pagehide', flush, true)
  document.removeEventListener('visibilitychange', onHidden)
  flush(); offSettled(); clearTimeout(savedTimer)
})
</script>

<template>
  <section>
    <header class="mb-1.5 flex h-7 items-center gap-2">
      <h2 class="text-sm font-semibold">Notes <span class="ml-1.5 font-normal text-faint">· only you</span></h2>
      <span class="ml-auto flex items-center gap-1 text-[11px]" :class="state === 'error' ? 'text-destructive' : 'text-faint'" aria-live="polite">
        <template v-if="state === 'saving'">Saving…</template>
        <template v-else-if="state === 'saved'"><Check class="size-3" /> Saved</template>
        <template v-else-if="state === 'error'">Not saved</template>
      </span>
    </header>
    <div class="home-scratchpad rounded-md bg-muted/30 px-2.5 py-1.5">
      <RichEditor v-if="loaded" preset="simple" label="Notes" placeholder="Jot something down…" :toolbar="false"
        :model-value="content" @update:model-value="onInput" @blur="flush" />
      <p v-else class="py-1 text-xs text-faint">{{ state === 'error' ? 'Could not load your notes' : 'Loading…' }}</p>
    </div>
  </section>
</template>

<style scoped>
.home-scratchpad :deep(.rich-editor .ProseMirror) { font-size: 13px; line-height: 1.55; min-height: 3em; max-height: 320px; overflow-y: auto; }
</style>
