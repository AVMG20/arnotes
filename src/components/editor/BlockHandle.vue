<script setup lang="ts">
// The handle beside the block under the pointer (full preset) — a top-level block, or the individual
// list / checklist item (moves within its list), placed at that item's indentation: "+" adds a block below
// (opening the "/" menu), the grip drags the block anywhere in the document or, on click, opens the
// block menu (turn into / duplicate / copy as Markdown / move / delete).
import { onBeforeUnmount, onMounted, ref } from 'vue'
import type { Editor } from '@tiptap/core'
import { Fragment, Slice } from '@tiptap/pm/model'
import { NodeSelection } from '@tiptap/pm/state'
import {
  ArrowDown, ArrowUp, ClipboardCopy, CopyPlus, GripVertical, Heading1, Heading2, Heading3, List, ListChecks, ListOrdered, Pilcrow,
  Plus, Quote, Repeat2, SquareCode, Trash2,
} from '@lucide/vue'
import { toast } from 'vue-sonner'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuShortcut,
  DropdownMenuSub, DropdownMenuSubContent, DropdownMenuSubTrigger, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { blockLabel, blockMarkdownAt, duplicateBlocks, LIST_ITEMS, listItemAt, moveBlocks, selectBlockAt, topLevelBlockAt } from '@/lib/editor/plugins'

const props = defineProps<{ editor: Editor; root: HTMLElement | undefined }>()

const target = ref<{ pos: number; top: number; left: number; label: string; text: boolean } | null>(null)
const menuOpen = ref(false)
const isMac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent)
const ALT = isMac ? '⌥' : 'Alt+'
const SHIFT = isMac ? '⇧' : 'Shift+'
const MOD = isMac ? '⌘' : 'Ctrl+'

let hideTimer: ReturnType<typeof setTimeout> | undefined
function locate(clientX: number, clientY: number) {
  const { view } = props.editor
  if (!props.editor.isEditable || !props.root || view.isDestroyed) { target.value = null; return }
  const content = view.dom.getBoundingClientRect()
  const x = Math.min(Math.max(clientX, content.left + 8), content.right - 8)
  if (clientY < content.top || clientY > content.bottom) return
  const top = topLevelBlockAt(view, x, clientY)
  if (top == null) return
  const pos = listItemAt(view, top, clientY) ?? top
  const dom = view.nodeDOM(pos)
  if (!(dom instanceof HTMLElement)) return
  const node = view.state.doc.nodeAt(pos)
  const rect = dom.getBoundingClientRect()
  const host = props.root.getBoundingClientRect()
  const style = getComputedStyle(dom)
  const lineHeight = Number.parseFloat(style.lineHeight) || 22
  const firstLine = Math.min(rect.height, lineHeight)
  const item = !!node && LIST_ITEMS.has(node.type.name)
  // List items: sit just left of the bullet / number (checkboxes are inside the item).
  const left = item
    ? rect.left - host.left - 48 - (node!.type.name === 'taskItem' ? 4 : 18)
    : content.left - host.left + Number.parseFloat(getComputedStyle(view.dom).paddingLeft || '0') - 48
  target.value = {
    pos,
    top: rect.top - host.top + Number.parseFloat(style.paddingTop || '0') + (firstLine - 24) / 2,
    left,
    label: blockLabel(node),
    text: !!node && !item && (node.isTextblock || ['bulletList', 'orderedList', 'taskList', 'blockquote'].includes(node.type.name)),
  }
}
function onMove(e: MouseEvent) {
  clearTimeout(hideTimer)
  if (menuOpen.value || dragging) return
  locate(e.clientX, e.clientY)
}
function onLeave() {
  clearTimeout(hideTimer)
  hideTimer = setTimeout(() => { if (!menuOpen.value && !dragging) target.value = null }, 200)
}
function onKey() { if (!menuOpen.value) target.value = null }

onMounted(() => {
  props.root?.addEventListener('mousemove', onMove)
  props.root?.addEventListener('mouseleave', onLeave)
  props.editor.view.dom.addEventListener('keydown', onKey)
})
onBeforeUnmount(() => {
  clearTimeout(hideTimer)
  props.root?.removeEventListener('mousemove', onMove)
  props.root?.removeEventListener('mouseleave', onLeave)
  if (!props.editor.isDestroyed) props.editor.view.dom.removeEventListener('keydown', onKey)
})

// ---------- add below ----------
function addBelow() {
  const t = target.value
  const node = t ? props.editor.state.doc.nodeAt(t.pos) : null
  if (!t || !node) return
  const at = t.pos + node.nodeSize
  if (LIST_ITEMS.has(node.type.name)) {
    // A new sibling item right below (unchecked for checklists).
    const attrs = node.type.name === 'taskItem' ? { checked: false } : undefined
    props.editor.chain().insertContentAt(at, { type: node.type.name, attrs, content: [{ type: 'paragraph' }] }).setTextSelection(at + 2).focus().run()
    return
  }
  props.editor.chain().insertContentAt(at, { type: 'paragraph', content: [{ type: 'text', text: '/' }] }).setTextSelection(at + 2).focus().run()
}

// ---------- drag ----------
let dragging = false
function onDragStart(e: DragEvent) {
  const t = target.value
  const { view } = props.editor
  const node = t ? view.state.doc.nodeAt(t.pos) : null
  if (!t || !node || !e.dataTransfer) return
  dragging = true
  const selection = NodeSelection.create(view.state.doc, t.pos)
  view.dispatch(view.state.tr.setSelection(selection))
  const dom = view.nodeDOM(t.pos)
  e.dataTransfer.clearData()
  e.dataTransfer.setData('text/html', dom instanceof HTMLElement ? dom.outerHTML : '')
  e.dataTransfer.setData('text/plain', node.textContent)
  e.dataTransfer.effectAllowed = 'copyMove'
  if (dom instanceof HTMLElement) e.dataTransfer.setDragImage(dom, 0, 0)
  // The drop handler deletes the (node-)selected original when the move lands.
  view.dragging = { slice: new Slice(Fragment.from(node), 0, 0), move: true }
}
function onDragEnd() { dragging = false; target.value = null }

// ---------- menu ----------
function withBlock(fn: () => void) {
  const t = target.value
  if (!t) return
  selectBlockAt(props.editor, t.pos)
  fn()
}
const turnInto = [
  { label: 'Text', icon: Pilcrow, run: (e: Editor) => e.chain().focus().clearNodes().run() },
  { label: 'Heading 1', icon: Heading1, run: (e: Editor) => e.chain().focus().clearNodes().setHeading({ level: 1 }).run() },
  { label: 'Heading 2', icon: Heading2, run: (e: Editor) => e.chain().focus().clearNodes().setHeading({ level: 2 }).run() },
  { label: 'Heading 3', icon: Heading3, run: (e: Editor) => e.chain().focus().clearNodes().setHeading({ level: 3 }).run() },
  { label: 'Bulleted list', icon: List, run: (e: Editor) => e.chain().focus().clearNodes().toggleBulletList().run() },
  { label: 'Numbered list', icon: ListOrdered, run: (e: Editor) => e.chain().focus().clearNodes().toggleOrderedList().run() },
  { label: 'Checklist', icon: ListChecks, run: (e: Editor) => e.chain().focus().clearNodes().toggleTaskList().run() },
  { label: 'Quote', icon: Quote, run: (e: Editor) => e.chain().focus().clearNodes().toggleBlockquote().run() },
  { label: 'Code block', icon: SquareCode, run: (e: Editor) => e.chain().focus().clearNodes().toggleCodeBlock().run() },
]
function selectAllOfBlock() {
  const t = target.value
  const node = t ? props.editor.state.doc.nodeAt(t.pos) : null
  if (!t || !node) return
  if (node.isTextblock || ['bulletList', 'orderedList', 'taskList', 'blockquote'].includes(node.type.name)) {
    props.editor.commands.setTextSelection({ from: t.pos + 1, to: t.pos + node.nodeSize - 1 })
  }
}
async function copyMarkdown() {
  const t = target.value
  if (!t) return
  try {
    await navigator.clipboard.writeText(blockMarkdownAt(props.editor, t.pos))
    toast.success('Copied as Markdown')
  } catch { toast.error('Could not copy') }
}
function remove() {
  const t = target.value
  const node = t ? props.editor.state.doc.nodeAt(t.pos) : null
  if (!t || !node) return
  props.editor.chain().focus().deleteRange({ from: t.pos, to: t.pos + node.nodeSize }).run()
  target.value = null
}
function onMenu(open: boolean) {
  menuOpen.value = open
  if (!open) setTimeout(() => { if (!menuOpen.value) target.value = null }, 0)
}
</script>

<template>
  <div v-if="target" class="block-handle" :style="{ top: `${target.top}px`, left: `${target.left}px` }" data-rich-popup contenteditable="false">
    <button type="button" class="tb-btn size-6!" :title="target.label.endsWith('item') ? 'Add an item below' : 'Add a block below'" :aria-label="target.label.endsWith('item') ? 'Add an item below' : 'Add a block below'" @mousedown.prevent @click="addBelow">
      <Plus class="size-3.5" />
    </button>
    <DropdownMenu :modal="false" @update:open="onMenu">
      <DropdownMenuTrigger as-child>
        <button type="button" class="tb-btn size-6! cursor-grab active:cursor-grabbing" :class="{ 'is-active': menuOpen }" draggable="true"
          title="Drag to move · click for options" aria-label="Block options (drag to move)" @dragstart="onDragStart" @dragend="onDragEnd">
          <GripVertical class="size-3.5" />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent side="left" align="start" class="w-56" data-rich-popup @close-auto-focus.prevent="editor.commands.focus()">
        <DropdownMenuLabel class="text-[11px] font-medium text-faint">{{ target.label }}</DropdownMenuLabel>
        <DropdownMenuSub v-if="target.text">
          <DropdownMenuSubTrigger class="text-[13px]"><Repeat2 class="size-3.5 text-muted-foreground" /> Turn into</DropdownMenuSubTrigger>
          <DropdownMenuSubContent class="w-48" data-rich-popup>
            <DropdownMenuItem v-for="t in turnInto" :key="t.label" class="text-[13px]" @select="selectAllOfBlock(); t.run(editor)">
              <component :is="t.icon" class="size-3.5" /> {{ t.label }}
            </DropdownMenuItem>
          </DropdownMenuSubContent>
        </DropdownMenuSub>
        <DropdownMenuItem class="text-[13px]" @select="withBlock(() => duplicateBlocks(editor))">
          <CopyPlus class="size-3.5" /> Duplicate <DropdownMenuShortcut>{{ MOD }}{{ SHIFT }}D</DropdownMenuShortcut>
        </DropdownMenuItem>
        <DropdownMenuItem class="text-[13px]" @select="copyMarkdown"><ClipboardCopy class="size-3.5" /> Copy as Markdown</DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem class="text-[13px]" @select="withBlock(() => moveBlocks(editor, 'up'))">
          <ArrowUp class="size-3.5" /> Move up <DropdownMenuShortcut>{{ ALT }}{{ SHIFT }}↑</DropdownMenuShortcut>
        </DropdownMenuItem>
        <DropdownMenuItem class="text-[13px]" @select="withBlock(() => moveBlocks(editor, 'down'))">
          <ArrowDown class="size-3.5" /> Move down <DropdownMenuShortcut>{{ ALT }}{{ SHIFT }}↓</DropdownMenuShortcut>
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuItem variant="destructive" class="text-[13px]" @select="remove"><Trash2 class="size-3.5" /> Delete</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  </div>
</template>
