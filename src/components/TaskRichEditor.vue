<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, shallowRef, watch, type Component } from 'vue'
import { EditorContent, useEditor } from '@tiptap/vue-3'
import { BubbleMenu } from '@tiptap/vue-3/menus'
import { Extension, type Editor, type Range } from '@tiptap/core'
import { PluginKey } from '@tiptap/pm/state'
import StarterKit from '@tiptap/starter-kit'
import { TaskItem, TaskList } from '@tiptap/extension-list'
import { Placeholder } from '@tiptap/extensions'
import Mention from '@tiptap/extension-mention'
import Suggestion, { type SuggestionKeyDownProps, type SuggestionProps } from '@tiptap/suggestion'
import {
  Bold, Check, Code, Heading1, Heading2, Heading3, Italic, Link2, List, ListChecks, ListOrdered, Minus, Pilcrow, Quote,
  SquareCode, Strikethrough, Unlink,
} from '@lucide/vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import type { Member } from '@/lib/types'
import { me } from '@/stores/workspace'

/*
 * Rich text editor for task descriptions (variant "document": borderless, reads like the page) and
 * comments (variant "compact": bordered composer, Ctrl/Cmd+Enter submits). Formatting lives in a
 * selection bubble; "/" opens block commands (document only); "@" mentions members.
 * Value is a TipTap JSON string ('' when empty); legacy plain-text values are accepted.
 * Mention nodes: {type:'mention', attrs:{id:'<member id>', label:'<name>'}} (parsed server-side).
 */
const SAFE_LINK = /^(https?:\/\/|mailto:)[^\u0000-\u001f]*$/i
const props = withDefaults(defineProps<{
  modelValue: string
  placeholder: string
  label: string
  variant?: 'document' | 'compact'
  editable?: boolean
  mentionables?: Member[]
}>(), { variant: 'document', editable: true, mentionables: () => [] })
const emit = defineEmits<{ 'update:modelValue': [value: string]; focus: []; blur: []; submit: [] }>()

function editorContent(value: string) {
  if (!value) return ''
  try {
    const parsed = JSON.parse(value)
    if (parsed?.type === 'doc') return parsed
  } catch { /* plain text */ }
  return { type: 'doc', content: value.split('\n').map(line => ({ type: 'paragraph', content: line ? [{ type: 'text', text: line }] : [] })) }
}
const serialize = (e: Editor) => (e.isEmpty ? '' : JSON.stringify(e.getJSON()))

// ---------- suggestion popups (mentions + slash commands) ----------
interface SuggestItem { id: string; label: string; member?: Member; icon?: Component; hint?: string; run?: (editor: Editor, range: Range) => void }
interface Popup { kind: 'mention' | 'slash'; items: SuggestItem[]; index: number; pos: Record<string, string>; command: (item: SuggestItem) => void }
const root = ref<HTMLElement>()
const popup = shallowRef<Popup | null>(null)

function place(rect: DOMRect | null | undefined): Record<string, string> {
  const host = root.value?.getBoundingClientRect()
  if (!rect || !host) return { top: '0px', left: '0px' }
  const left = `${Math.max(0, Math.min(rect.left - host.left, host.width - 248))}px`
  return window.innerHeight - rect.bottom > 300 ? { left, top: `${rect.bottom - host.top + 6}px` } : { left, bottom: `${host.bottom - rect.top + 6}px` }
}
function renderer(kind: Popup['kind']) {
  return () => {
    const show = (p: SuggestionProps<SuggestItem, SuggestItem>) => {
      const index = popup.value?.kind === kind ? Math.min(popup.value.index, Math.max(0, p.items.length - 1)) : 0
      popup.value = { kind, items: p.items, index, pos: place(p.clientRect?.()), command: item => p.command(item) }
    }
    return {
      onStart: show,
      onUpdate: show,
      onKeyDown: ({ event }: SuggestionKeyDownProps) => {
        const p = popup.value
        if (!p) return false
        if (event.key === 'Escape') { popup.value = null; return true }
        if (!p.items.length) return false
        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
          const delta = event.key === 'ArrowDown' ? 1 : -1
          popup.value = { ...p, index: (p.index + delta + p.items.length) % p.items.length }
          return true
        }
        if (event.key === 'Enter' || event.key === 'Tab') { choose(p.index); return true }
        return false
      },
      onExit: () => { popup.value = null },
    }
  }
}
function choose(index: number) {
  const p = popup.value
  const item = p?.items[index]
  if (!p || !item) return
  p.command(item)
  popup.value = null
}
function hover(index: number) { if (popup.value) popup.value = { ...popup.value, index } }

const BLOCKS: SuggestItem[] = [
  { id: 'text', label: 'Text', icon: Pilcrow, run: (e, r) => e.chain().focus().deleteRange(r).setParagraph().run() },
  { id: 'h1', label: 'Heading 1', icon: Heading1, hint: '#', run: (e, r) => e.chain().focus().deleteRange(r).setHeading({ level: 1 }).run() },
  { id: 'h2', label: 'Heading 2', icon: Heading2, hint: '##', run: (e, r) => e.chain().focus().deleteRange(r).setHeading({ level: 2 }).run() },
  { id: 'h3', label: 'Heading 3', icon: Heading3, hint: '###', run: (e, r) => e.chain().focus().deleteRange(r).setHeading({ level: 3 }).run() },
  { id: 'bullet', label: 'Bulleted list', icon: List, hint: '-', run: (e, r) => e.chain().focus().deleteRange(r).toggleBulletList().run() },
  { id: 'ordered', label: 'Numbered list', icon: ListOrdered, hint: '1.', run: (e, r) => e.chain().focus().deleteRange(r).toggleOrderedList().run() },
  { id: 'todo', label: 'Checklist', icon: ListChecks, hint: '[ ]', run: (e, r) => e.chain().focus().deleteRange(r).toggleTaskList().run() },
  { id: 'quote', label: 'Quote', icon: Quote, hint: '>', run: (e, r) => e.chain().focus().deleteRange(r).toggleBlockquote().run() },
  { id: 'code', label: 'Code block', icon: SquareCode, hint: '```', run: (e, r) => e.chain().focus().deleteRange(r).toggleCodeBlock().run() },
  { id: 'divider', label: 'Divider', icon: Minus, hint: '---', run: (e, r) => e.chain().focus().deleteRange(r).setHorizontalRule().run() },
]

const SlashCommands = Extension.create({
  name: 'slashCommands',
  addProseMirrorPlugins() {
    return [Suggestion<SuggestItem, SuggestItem>({
      editor: this.editor,
      char: '/',
      pluginKey: new PluginKey('slashCommands'),
      allow: ({ editor }) => !editor.isActive('codeBlock'),
      items: ({ query }) => BLOCKS.filter(b => b.label.toLowerCase().includes(query.toLowerCase())),
      command: ({ editor, range, props: item }) => item.run?.(editor, range),
      render: renderer('slash'),
    })]
  },
})

const SubmitShortcut = Extension.create({
  name: 'submitShortcut',
  addKeyboardShortcuts: () => ({ 'Mod-Enter': () => { emit('submit'); return true } }),
})

const editor = useEditor({
  editable: props.editable,
  extensions: [
    StarterKit.configure({
      heading: { levels: [1, 2, 3] },
      link: {
        openOnClick: false,
        autolink: true,
        protocols: ['http', 'https', 'mailto'],
        // Applies to pasted/loaded content too: stored JSON is untrusted, so no javascript:/data: links.
        isAllowedUri: url => SAFE_LINK.test(url.trim()),
        HTMLAttributes: { rel: 'noopener noreferrer nofollow', target: '_blank' },
      },
    }),
    TaskList, TaskItem.configure({ nested: true }),
    Placeholder.configure({ placeholder: () => props.placeholder }),
    Mention.configure({
      renderHTML: ({ node }) => ['span', {
        class: node.attrs.id === String(me.value?.id) ? 'mention mention-me' : 'mention',
        'data-type': 'mention', 'data-id': node.attrs.id, 'data-label': node.attrs.label,
      }, `@${node.attrs.label ?? node.attrs.id}`],
      suggestion: {
        char: '@',
        items: ({ query }) => {
          const q = query.toLowerCase()
          return props.mentionables.filter(m => m.name.toLowerCase().includes(q) || m.email.toLowerCase().startsWith(q)).slice(0, 8)
            .map((m): SuggestItem => ({ id: String(m.id), label: m.name, member: m }))
        },
        command: ({ editor, range, props: item }) => {
          editor.chain().focus().insertContentAt(range, [
            { type: 'mention', attrs: { id: item.id, label: item.label } }, { type: 'text', text: ' ' },
          ]).run()
        },
        render: renderer('mention'),
      },
    }),
    ...(props.variant === 'document' ? [SlashCommands] : [SubmitShortcut]),
  ],
  content: editorContent(props.modelValue),
  onUpdate: ({ editor }) => emit('update:modelValue', serialize(editor as Editor)),
  onFocus: () => emit('focus'),
  onBlur: () => emit('blur'),
})

watch(() => props.modelValue, value => {
  const e = editor.value
  if (!e || serialize(e) === value) return
  e.commands.setContent(editorContent(value), { emitUpdate: false })
})
watch(() => props.editable, value => editor.value?.setEditable(value))

// ---------- bubble menu ----------
const linkMode = ref(false)
const linkUrl = ref('')
const linkInput = ref<HTMLInputElement>()
function openLink() {
  linkUrl.value = (editor.value?.getAttributes('link').href as string | undefined) ?? ''
  linkMode.value = true
  nextTick(() => linkInput.value?.focus())
}
function applyLink() {
  const e = editor.value
  if (!e) return
  let url = linkUrl.value.trim()
  if (url && !/^[a-z]+:/i.test(url)) url = `https://${url}`
  if (!url) e.chain().focus().extendMarkRange('link').unsetLink().run()
  else if (SAFE_LINK.test(url)) e.chain().focus().extendMarkRange('link').setLink({ href: url }).run()
  linkMode.value = false
}
function cancelLink() { linkMode.value = false; editor.value?.commands.focus() }

type Tool = { icon: Component; title: string; active: () => boolean; run: () => void } | 'sep'
const tools = computed<Tool[]>(() => {
  const e = editor.value
  if (!e) return []
  const c = () => e.chain().focus()
  const headings: Tool[] = props.variant === 'document' ? [
    { icon: Heading2, title: 'Heading', active: () => e.isActive('heading', { level: 2 }), run: () => c().toggleHeading({ level: 2 }).run() },
    { icon: Heading3, title: 'Subheading', active: () => e.isActive('heading', { level: 3 }), run: () => c().toggleHeading({ level: 3 }).run() },
  ] : []
  return [
    { icon: Bold, title: 'Bold', active: () => e.isActive('bold'), run: () => c().toggleBold().run() },
    { icon: Italic, title: 'Italic', active: () => e.isActive('italic'), run: () => c().toggleItalic().run() },
    { icon: Strikethrough, title: 'Strikethrough', active: () => e.isActive('strike'), run: () => c().toggleStrike().run() },
    { icon: Code, title: 'Inline code', active: () => e.isActive('code'), run: () => c().toggleCode().run() },
    { icon: Link2, title: 'Link', active: () => e.isActive('link'), run: openLink },
    'sep',
    ...headings,
    { icon: List, title: 'Bulleted list', active: () => e.isActive('bulletList'), run: () => c().toggleBulletList().run() },
    { icon: ListOrdered, title: 'Numbered list', active: () => e.isActive('orderedList'), run: () => c().toggleOrderedList().run() },
    { icon: Quote, title: 'Quote', active: () => e.isActive('blockquote'), run: () => c().toggleBlockquote().run() },
    { icon: SquareCode, title: 'Code block', active: () => e.isActive('codeBlock'), run: () => c().toggleCodeBlock().run() },
  ]
})
function onBubbleMousedown(event: MouseEvent) { if (!linkMode.value) event.preventDefault() }
const shouldShowBubble = ({ editor: e, from, to }: { editor: Editor; from: number; to: number }) =>
  linkMode.value || (from !== to && e.isEditable && !e.isActive('codeBlock'))

defineExpose({ focus: () => editor.value?.commands.focus('end') })
onBeforeUnmount(() => { popup.value = null })
</script>

<template>
  <div ref="root" class="relative" :class="variant === 'compact' ? 'rich-compact' : 'rich-document'">
    <EditorContent :editor="editor" class="rich-editor" :aria-label="label" />

    <BubbleMenu v-if="editor && editable" :editor="editor" :options="{ placement: 'top', offset: 8 }" :should-show="shouldShowBubble">
      <div class="flex items-center gap-0.5 rounded-lg border bg-popover p-1 text-popover-foreground shadow-pop" @mousedown="onBubbleMousedown">
        <template v-if="linkMode">
          <input ref="linkInput" v-model="linkUrl" placeholder="Paste a link…" class="h-7 w-56 bg-transparent px-2 text-xs outline-none placeholder:text-faint"
            @keydown.enter.prevent="applyLink" @keydown.esc.prevent="cancelLink" @blur="linkMode = false" />
          <button type="button" class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" title="Apply" @mousedown.prevent @click="applyLink"><Check class="size-3.5" /></button>
          <button v-if="editor.isActive('link')" type="button" class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" title="Remove link"
            @mousedown.prevent @click="linkUrl = ''; applyLink()"><Unlink class="size-3.5" /></button>
        </template>
        <template v-else>
          <template v-for="(tool, i) in tools" :key="i">
            <span v-if="tool === 'sep'" class="mx-0.5 h-4 w-px bg-border" />
            <button v-else type="button" :title="tool.title" :aria-label="tool.title"
              class="grid size-7 place-items-center rounded-md transition-colors"
              :class="tool.active() ? 'bg-accent text-foreground' : 'text-muted-foreground hover:bg-accent hover:text-foreground'"
              @click="tool.run()"><component :is="tool.icon" class="size-3.5" /></button>
          </template>
        </template>
      </div>
    </BubbleMenu>

    <div v-if="popup" class="absolute z-50 max-h-64 w-60 overflow-y-auto rounded-lg border bg-popover p-1 text-[13px] text-popover-foreground shadow-pop" :style="popup.pos"
      role="listbox" @mousedown.prevent>
      <div v-if="popup.kind === 'slash'" class="px-2 pt-1 pb-1.5 text-[11px] font-medium text-faint">Blocks</div>
      <div v-if="!popup.items.length" class="px-2 py-1.5 text-xs text-faint">{{ popup.kind === 'mention' ? 'No matching members' : 'No matching blocks' }}</div>
      <button v-for="(item, i) in popup.items" :key="item.id" type="button" role="option" :aria-selected="i === popup.index"
        class="flex h-8 w-full items-center gap-2 rounded-md px-2 text-left" :class="i === popup.index ? 'bg-accent text-foreground' : ''"
        @mouseenter="hover(i)" @click="choose(i)">
        <MemberAvatar v-if="item.member" :member="item.member" :size="18" />
        <component :is="item.icon" v-else-if="item.icon" class="size-4 text-muted-foreground" />
        <span class="min-w-0 flex-1 truncate">{{ item.label }}</span>
        <span v-if="item.member && item.member.id === me?.id" class="text-[11px] text-faint">you</span>
        <span v-else-if="item.hint" class="font-mono text-[11px] text-faint">{{ item.hint }}</span>
      </button>
    </div>
  </div>
</template>
