<script setup lang="ts">
// Table controls (full preset): a compact bar above the table the caret is in — add/delete rows and
// columns, header row toggle, merge/split, delete table.
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue'
import type { Editor } from '@tiptap/core'
import { findTable } from '@tiptap/pm/tables'
import {
  BetweenHorizontalEnd, BetweenHorizontalStart, BetweenVerticalEnd, BetweenVerticalStart, Columns3, Combine, Heading,
  Rows3, Split, Trash2,
} from '@lucide/vue'

const props = defineProps<{ editor: Editor; root: HTMLElement | undefined }>()
const style = ref<Record<string, string> | null>(null)
const tick = shallowRef(0)

function update() {
  tick.value++
  const e = props.editor
  if (!e.isEditable || !props.root) { style.value = null; return }
  const table = findTable(e.state.selection.$from)
  if (!table) { style.value = null; return }
  const dom = e.view.nodeDOM(table.pos) as HTMLElement | null
  if (!dom) { style.value = null; return }
  const rect = dom.getBoundingClientRect()
  const host = props.root.getBoundingClientRect()
  style.value = { top: `${rect.top - host.top - 34}px`, left: `${Math.max(0, rect.left - host.left)}px` }
}

onMounted(() => {
  props.editor.on('selectionUpdate', update)
  props.editor.on('transaction', update)
  props.editor.on('blur', hideSoon)
})
onBeforeUnmount(() => {
  props.editor.off('selectionUpdate', update)
  props.editor.off('transaction', update)
  props.editor.off('blur', hideSoon)
})
let blurTimer: ReturnType<typeof setTimeout> | undefined
function hideSoon() {
  clearTimeout(blurTimer)
  blurTimer = setTimeout(() => { if (!props.editor.isFocused) style.value = null }, 150)
}

const can = computed(() => {
  void tick.value
  const c = props.editor.can()
  return { merge: c.mergeCells(), split: c.splitCell() }
})
const run = (fn: (e: Editor) => boolean) => { fn(props.editor); props.editor.commands.focus() }
const actions = computed(() => [
  { title: 'Add row above', icon: BetweenHorizontalStart, run: () => run(e => e.chain().focus().addRowBefore().run()) },
  { title: 'Add row below', icon: BetweenHorizontalEnd, run: () => run(e => e.chain().focus().addRowAfter().run()) },
  { title: 'Delete row', icon: Rows3, danger: true, run: () => run(e => e.chain().focus().deleteRow().run()) },
  'sep',
  { title: 'Add column left', icon: BetweenVerticalStart, run: () => run(e => e.chain().focus().addColumnBefore().run()) },
  { title: 'Add column right', icon: BetweenVerticalEnd, run: () => run(e => e.chain().focus().addColumnAfter().run()) },
  { title: 'Delete column', icon: Columns3, danger: true, run: () => run(e => e.chain().focus().deleteColumn().run()) },
  'sep',
  { title: 'Toggle header row', icon: Heading, run: () => run(e => e.chain().focus().toggleHeaderRow().run()) },
  ...(can.value.merge ? [{ title: 'Merge cells', icon: Combine, run: () => run(e => e.chain().focus().mergeCells().run()) }] : []),
  ...(can.value.split ? [{ title: 'Split cell', icon: Split, run: () => run(e => e.chain().focus().splitCell().run()) }] : []),
  'sep',
  { title: 'Delete table', icon: Trash2, danger: true, run: () => run(e => e.chain().focus().deleteTable().run()) },
] as const)
</script>

<template>
  <div v-if="style" class="absolute z-30 flex items-center gap-0.5 rounded-lg border bg-popover p-0.5 shadow-pop" :style="style"
    role="toolbar" aria-label="Table" data-rich-popup @mousedown.prevent>
    <template v-for="(a, i) in actions" :key="i">
      <span v-if="a === 'sep'" class="mx-0.5 h-4 w-px bg-border" />
      <button v-else type="button" class="tb-btn" :class="'danger' in a && a.danger && 'hover:text-destructive!'" :title="a.title" :aria-label="a.title" @click="a.run()">
        <component :is="a.icon" class="size-3.5" />
      </button>
    </template>
  </div>
</template>
