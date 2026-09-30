<script setup lang="ts">
// Visible formatting toolbar. simple: the handful of things a client needs (marks, lists, link,
// attach) — shown inside comment composers and while a description is focused. full: sticky bar with
// history, text style, marks, highlight, lists, blocks, table, media and AI.
import { computed, ref } from 'vue'
import type { Editor } from '@tiptap/core'
import {
  Bold, ChevronDown, Code, Heading1, Heading2, Heading3, ImagePlus, Italic, Link2, List, ListChecks, ListOrdered, Minus, Paperclip,
  Pilcrow, Quote, Redo2, Sparkles, SquareCode, Strikethrough, Table, Underline, Undo2, WandSparkles,
} from '@lucide/vue'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { REWRITE_ACTIONS, SIMPLE_ACTIONS, type AiAction } from '@/lib/editor/ai'
import type { Preset } from '@/lib/editor/schema'
import HighlightPicker from './HighlightPicker.vue'
import LinkForm from './LinkForm.vue'
import TableGridPicker from './TableGridPicker.vue'

const props = defineProps<{ editor: Editor; preset: Preset; canUpload: boolean; ai: boolean; aiBusy?: boolean; aiDraft?: string }>()
const emit = defineEmits<{ editLink: []; attach: [kind: 'image' | 'file']; ai: []; aiAction: [action: AiAction | 'draft'] }>()

const isMac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent)
const key = (k: string) => k.replace('Mod', isMac ? '⌘' : 'Ctrl').replace('Shift', isMac ? '⇧' : 'Shift').replace('Alt', isMac ? '⌥' : 'Alt').replace(/\+/g, isMac ? '' : '+')
const full = computed(() => props.preset === 'full')

type Tool = { icon: typeof Bold; title: string; keys?: string; active?: boolean; disabled?: boolean; run: () => void }
const c = () => props.editor.chain().focus()
const marks = computed<Tool[]>(() => {
  const e = props.editor
  return [
    { icon: Bold, title: 'Bold', keys: 'Mod+B', active: e.isActive('bold'), run: () => c().toggleBold().run() },
    { icon: Italic, title: 'Italic', keys: 'Mod+I', active: e.isActive('italic'), run: () => c().toggleItalic().run() },
    ...(full.value ? [{ icon: Underline, title: 'Underline', keys: 'Mod+U', active: e.isActive('underline'), run: () => c().toggleUnderline().run() }] : []),
    { icon: Strikethrough, title: 'Strikethrough', keys: 'Mod+Shift+S', active: e.isActive('strike'), run: () => c().toggleStrike().run() },
    { icon: Code, title: 'Inline code', keys: 'Mod+E', active: e.isActive('code'), run: () => c().toggleCode().run() },
  ]
})
const lists = computed<Tool[]>(() => {
  const e = props.editor
  return [
    { icon: List, title: 'Bulleted list', keys: 'Mod+Shift+8', active: e.isActive('bulletList'), run: () => c().toggleBulletList().run() },
    { icon: ListOrdered, title: 'Numbered list', keys: 'Mod+Shift+7', active: e.isActive('orderedList'), run: () => c().toggleOrderedList().run() },
    { icon: ListChecks, title: 'Checklist', keys: 'Mod+Shift+9', active: e.isActive('taskList'), run: () => c().toggleTaskList().run() },
  ]
})
const blocks = computed<Tool[]>(() => {
  const e = props.editor
  return [
    { icon: Quote, title: 'Quote', keys: 'Mod+Shift+B', active: e.isActive('blockquote'), run: () => c().toggleBlockquote().run() },
    { icon: SquareCode, title: 'Code block', keys: 'Mod+Alt+C', active: e.isActive('codeBlock'), run: () => c().toggleCodeBlock().run() },
    { icon: Minus, title: 'Divider', run: () => c().setHorizontalRule().run() },
  ]
})
const styles = computed(() => {
  const e = props.editor
  return [
    { icon: Pilcrow, label: 'Text', active: e.isActive('paragraph') && !e.isActive('blockquote'), run: () => c().clearNodes().run() },
    { icon: Heading1, label: 'Heading 1', active: e.isActive('heading', { level: 1 }), run: () => c().clearNodes().setHeading({ level: 1 }).run() },
    { icon: Heading2, label: 'Heading 2', active: e.isActive('heading', { level: 2 }), run: () => c().clearNodes().setHeading({ level: 2 }).run() },
    { icon: Heading3, label: 'Heading 3', active: e.isActive('heading', { level: 3 }), run: () => c().clearNodes().setHeading({ level: 3 }).run() },
    { icon: Quote, label: 'Quote', active: e.isActive('blockquote'), run: () => c().clearNodes().toggleBlockquote().run() },
    { icon: SquareCode, label: 'Code block', active: e.isActive('codeBlock'), run: () => c().clearNodes().toggleCodeBlock().run() },
  ]
})
const currentStyle = computed(() => styles.value.filter(s => s.active).pop() ?? styles.value[0])

// ---------- simple AI menu (task descriptions): rewrites the selection, or the whole text ----------
const simpleAi = computed(() => {
  const order: AiAction[] = ['to-checklist', ...SIMPLE_ACTIONS.filter(a => a !== 'to-checklist')]
  return order.map(id => REWRITE_ACTIONS.find(a => a.id === id)).filter(a => !!a)
})
const isEmpty = computed(() => props.editor.isEmpty)
const hasSelection = computed(() => !props.editor.state.selection.empty)

// ---------- link ----------
const linkOpen = ref(false)
function onLink() {
  const e = props.editor
  if (!e.state.selection.empty || e.isActive('link')) emit('editLink')
  else linkOpen.value = true
}
function insertLink(href: string, text: string) {
  linkOpen.value = false
  c().insertContent([{ type: 'text', text: text || href, marks: [{ type: 'link', attrs: { href } }] }, { type: 'text', text: ' ' }]).run()
}

// ---------- table ----------
const tableOpen = ref(false)
function insertTable(size: { rows: number; cols: number }) {
  tableOpen.value = false
  c().insertTable({ rows: size.rows, cols: size.cols, withHeaderRow: true }).run()
}
</script>

<template>
  <div class="rich-toolbar" :class="full ? 'rich-toolbar--full' : 'rich-toolbar--simple'" role="toolbar" aria-label="Formatting" data-rich-popup @mousedown="e => { if (!(e.target as HTMLElement).closest('input')) e.preventDefault() }">
    <template v-if="full">
      <button type="button" class="tb-btn" :disabled="!editor.can().undo()" :title="`Undo (${key('Mod+Z')})`" aria-label="Undo" @click="c().undo().run()"><Undo2 class="size-3.5" /></button>
      <button type="button" class="tb-btn" :disabled="!editor.can().redo()" :title="`Redo (${key('Mod+Shift+Z')})`" aria-label="Redo" @click="c().redo().run()"><Redo2 class="size-3.5" /></button>
      <span class="tb-sep" />
      <DropdownMenu :modal="false">
        <DropdownMenuTrigger as-child>
          <button type="button" class="tb-btn w-auto! gap-1 px-1.5 text-xs" title="Text style" aria-label="Text style">
            <component :is="currentStyle.icon" class="size-3.5" /><span class="hidden sm:inline">{{ currentStyle.label }}</span><ChevronDown class="size-3 text-faint" />
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" class="w-44" data-rich-popup @close-auto-focus.prevent="editor.commands.focus()">
          <DropdownMenuItem v-for="s in styles" :key="s.label" class="text-[13px]" :class="s.active && 'text-primary'" @select="s.run()">
            <component :is="s.icon" class="size-3.5" /> {{ s.label }}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
      <span class="tb-sep" />
    </template>

    <button v-for="t in marks" :key="t.title" type="button" class="tb-btn" :class="{ 'is-active': t.active }" :title="`${t.title} (${key(t.keys!)})`"
      :aria-label="t.title" :aria-pressed="t.active" @click="t.run()"><component :is="t.icon" class="size-3.5" /></button>
    <HighlightPicker v-if="full" :editor="editor" />
    <Popover v-model:open="linkOpen">
      <PopoverTrigger as-child>
        <button type="button" class="tb-btn" :class="{ 'is-active': editor.isActive('link') }" :title="`Link (${key('Mod+Shift+K')})`" aria-label="Link"
          @click.prevent.stop="onLink"><Link2 class="size-3.5" /></button>
      </PopoverTrigger>
      <PopoverContent class="w-auto p-1" align="start" :side-offset="6" data-rich-popup @close-auto-focus.prevent="editor.commands.focus()">
        <LinkForm with-text @apply="insertLink" @remove="linkOpen = false" @cancel="linkOpen = false" />
      </PopoverContent>
    </Popover>
    <span class="tb-sep" />
    <button v-for="t in lists" :key="t.title" type="button" class="tb-btn" :class="{ 'is-active': t.active }" :title="`${t.title} (${key(t.keys!)})`"
      :aria-label="t.title" :aria-pressed="t.active" @click="t.run()"><component :is="t.icon" class="size-3.5" /></button>

    <template v-if="full">
      <span class="tb-sep" />
      <button v-for="t in blocks" :key="t.title" type="button" class="tb-btn" :class="{ 'is-active': t.active }" :title="t.keys ? `${t.title} (${key(t.keys)})` : t.title"
        :aria-label="t.title" :aria-pressed="t.active" @click="t.run()"><component :is="t.icon" class="size-3.5" /></button>
      <Popover v-model:open="tableOpen">
        <PopoverTrigger as-child>
          <button type="button" class="tb-btn" :class="{ 'is-active': editor.isActive('table') }" title="Table" aria-label="Insert table"><Table class="size-3.5" /></button>
        </PopoverTrigger>
        <PopoverContent class="w-auto p-0" align="start" :side-offset="6" data-rich-popup @close-auto-focus.prevent="editor.commands.focus()">
          <TableGridPicker @select="insertTable" />
        </PopoverContent>
      </Popover>
    </template>

    <template v-if="canUpload">
      <span class="tb-sep" />
      <button v-if="full" type="button" class="tb-btn" title="Insert image" aria-label="Insert image" @click="emit('attach', 'image')"><ImagePlus class="size-3.5" /></button>
      <button type="button" class="tb-btn" title="Attach file or image (or paste / drop it here)" aria-label="Attach file" @click="emit('attach', 'file')"><Paperclip class="size-3.5" /></button>
    </template>

    <template v-if="ai && !full">
      <span class="tb-sep" />
      <DropdownMenu :modal="false">
        <DropdownMenuTrigger as-child>
          <button type="button" class="tb-btn w-auto! gap-1 px-1.5 text-xs font-medium text-primary!" :disabled="aiBusy" title="AI" aria-label="AI">
            <Sparkles class="size-3.5" /><span class="hidden sm:inline">AI</span>
          </button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" class="w-56" data-rich-popup @close-auto-focus.prevent="editor.commands.focus()">
          <template v-if="aiDraft && isEmpty">
            <DropdownMenuItem class="text-[13px]" @select="emit('aiAction', 'draft')"><Sparkles class="size-3.5 text-primary" /> {{ aiDraft }}</DropdownMenuItem>
            <DropdownMenuSeparator />
          </template>
          <DropdownMenuItem v-for="a in simpleAi" :key="a.id" class="text-[13px]" :disabled="isEmpty" @select="emit('aiAction', a.id)">
            <component :is="a.id === 'to-checklist' ? ListChecks : WandSparkles" class="size-3.5" /> {{ a.label }}
          </DropdownMenuItem>
          <p class="px-2 pt-1 pb-0.5 text-[11px] text-faint">{{ isEmpty ? 'Write something first' : hasSelection ? 'Applies to the selected text' : 'Applies to the whole text' }}</p>
        </DropdownMenuContent>
      </DropdownMenu>
    </template>
    <template v-if="ai && full">
      <span class="tb-sep" />
      <button type="button" class="tb-btn w-auto! gap-1 px-1.5 text-xs font-medium text-primary!" :disabled="aiBusy" :title="`Ask AI (${key('Mod+J')})`" aria-label="Ask AI" @click="emit('ai')">
        <Sparkles class="size-3.5" /><span class="hidden sm:inline">Ask AI</span>
      </button>
    </template>
    <slot />
  </div>
</template>
