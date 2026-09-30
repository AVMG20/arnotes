<script setup lang="ts">
// The pending AI result, shown in the document flow (inside a widget decoration) until the writer
// decides: Replace / Insert below / Discard / Retry, or Stop while it streams. The Markdown is rendered
// through the editor schema (never as HTML), exactly as it will look once accepted.
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import type { Schema } from '@tiptap/pm/model'
import { Check, CornerDownLeft, LoaderCircle, RotateCcw, Sparkles, Square, TriangleAlert, X } from '@lucide/vue'
import { fitToSchema } from '@/lib/editor/content'
import { markdownToDoc } from '@/lib/editor/markdown'
import { renderDoc } from '@/lib/editor/render'
import type { AiSession } from './useEditorAi'

const props = defineProps<{ session: AiSession; schema: Schema }>()
const emit = defineEmits<{ accept: [mode: 'replace' | 'insert']; discard: []; retry: []; stop: [] }>()

const body = ref<HTMLElement>()
let frame = 0
function paint() {
  frame = 0
  if (!body.value) return
  try { renderDoc(body.value, fitToSchema(markdownToDoc(props.session.text), props.schema), props.schema) } catch { body.value.textContent = props.session.text }
}
watch(() => props.session.text, () => { if (!frame) frame = requestAnimationFrame(paint) }, { flush: 'post' })
watch(body, el => { if (el) paint() })
onBeforeUnmount(() => cancelAnimationFrame(frame))

const isMac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent)
const streaming = computed(() => props.session.status === 'streaming')
const ready = computed(() => (props.session.status === 'done' || props.session.status === 'stopped') && !!props.session.text.trim())
const detail = computed(() => props.session.request.instruction && props.session.request.action !== 'translate' ? props.session.request.instruction : '')
</script>

<template>
  <div class="ai-preview" :class="{ 'is-streaming': streaming }" role="region" :aria-label="`AI ${session.label}`" :aria-busy="streaming">
    <div class="ai-preview__head">
      <Sparkles class="size-3.5 shrink-0 text-primary" />
      <span class="font-medium text-foreground">{{ session.label }}<template v-if="session.request.action === 'translate'"> → {{ session.request.instruction }}</template></span>
      <span v-if="detail" class="min-w-0 truncate text-faint">“{{ detail }}”</span>
      <span class="ml-auto flex shrink-0 items-center gap-1 text-faint" aria-live="polite">
        <template v-if="streaming"><LoaderCircle class="size-3 animate-spin" /> Writing…</template>
        <template v-else-if="session.status === 'stopped'">Stopped</template>
      </span>
    </div>

    <div v-if="session.status === 'error'" class="flex items-center gap-2 px-3 py-2 text-xs text-destructive">
      <TriangleAlert class="size-3.5 shrink-0" /> {{ session.error }}
    </div>
    <div v-else-if="!session.text && streaming" class="ai-preview__skeleton" aria-hidden="true"><i /><i /><i /></div>
    <div v-show="session.text" ref="body" class="ai-preview__body ProseMirror" />

    <div class="ai-preview__actions">
      <template v-if="streaming">
        <button type="button" class="ai-btn" @click="emit('stop')"><Square class="size-3" /> Stop</button>
        <span class="ml-auto text-[11px] text-faint">Esc to stop</span>
      </template>
      <template v-else>
        <template v-if="ready">
          <button v-if="session.kind === 'rewrite'" type="button" class="ai-btn ai-btn--primary" @click="emit('accept', 'replace')"><Check class="size-3.5" /> Replace</button>
          <button type="button" class="ai-btn" :class="session.kind === 'insert' && 'ai-btn--primary'" @click="emit('accept', 'insert')">
            <CornerDownLeft class="size-3.5" /> {{ session.kind === 'rewrite' ? 'Insert below' : 'Insert' }}
          </button>
        </template>
        <button type="button" class="ai-btn" @click="emit('retry')"><RotateCcw class="size-3.5" /> Retry</button>
        <button type="button" class="ai-btn" @click="emit('discard')"><X class="size-3.5" /> Discard</button>
        <span class="ml-auto hidden text-[11px] text-faint sm:inline">{{ ready ? `${isMac ? '⌘' : 'Ctrl'}+Enter to ${session.kind === 'rewrite' ? 'replace' : 'insert'} · ` : '' }}Esc to discard</span>
      </template>
    </div>
  </div>
</template>
