<script setup lang="ts">
// Highlighter: a button that opens the colour swatches. Colours are stored by name (see schema.ts).
import { computed, ref } from 'vue'
import type { Editor } from '@tiptap/core'
import { Eraser, Highlighter } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { HIGHLIGHT_COLORS, type HighlightColor } from '@/lib/editor/content'

const props = defineProps<{ editor: Editor }>()
const open = ref(false)
const current = computed<HighlightColor | null>(() => {
  if (!props.editor.isActive('highlight')) return null
  return (props.editor.getAttributes('highlight').color as HighlightColor | null) ?? 'yellow'
})

function pick(color: HighlightColor) {
  open.value = false
  const chain = props.editor.chain().focus()
  if (current.value === color) chain.unsetHighlight().run()
  else chain.setHighlight({ color: (color === 'yellow' ? null : color) as unknown as string }).run()
}
function clear() {
  open.value = false
  props.editor.chain().focus().unsetHighlight().run()
}
</script>

<template>
  <Popover v-model:open="open">
    <PopoverTrigger as-child>
      <button type="button" class="tb-btn" :class="{ 'is-active': current }" title="Highlight" aria-label="Highlight" @mousedown.prevent>
        <Highlighter class="size-3.5" />
      </button>
    </PopoverTrigger>
    <PopoverContent class="w-auto p-1.5" align="center" :side-offset="6" data-rich-popup @open-auto-focus.prevent @close-auto-focus.prevent>
      <div class="flex items-center gap-1">
        <button v-for="c in HIGHLIGHT_COLORS" :key="c.id" type="button" class="hl-swatch" :class="{ 'is-active': current === c.id }"
          :data-color="c.id" :title="c.label" :aria-label="`${c.label} highlight`" @mousedown.prevent @click="pick(c.id)" />
        <span class="mx-0.5 h-5 w-px bg-border" />
        <button type="button" class="tb-btn" :disabled="!current" title="Remove highlight" aria-label="Remove highlight" @mousedown.prevent @click="clear">
          <Eraser class="size-3.5" />
        </button>
      </div>
    </PopoverContent>
  </Popover>
</template>
