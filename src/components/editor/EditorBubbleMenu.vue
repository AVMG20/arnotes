<script setup lang="ts">
// Selection bubble. Faces: formatting (marks, highlight, link, "Improve" with AI, comment), link
// editing, caret-in-link actions and the comment composer.
// With `comment` it also shows on read-only documents, offering only "Comment". Everything stays inside the bubble
// element so focus never leaves it (a portaled menu would make the bubble hide under it).
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import type { Editor } from '@tiptap/core'
import { BubbleMenu } from '@tiptap/vue-3/menus'
import { NodeSelection, TextSelection, type EditorState } from '@tiptap/pm/state'
import { CellSelection } from '@tiptap/pm/tables'
import type { EditorView } from '@tiptap/pm/view'
import {
  Bold, ChevronDown, Code, Copy, ExternalLink, Heading1, Heading2, Heading3, Italic, Link2, List,
  ListChecks, ListOrdered, MessageSquarePlus, Pencil, Pilcrow, Quote, Sparkles, Strikethrough, Underline, Unlink,
} from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import type { Preset } from '@/lib/editor/schema'
import type { Member } from '@/lib/types'
import HighlightPicker from './HighlightPicker.vue'
import CommentForm from './CommentForm.vue'
import LinkForm from './LinkForm.vue'

const props = withDefaults(defineProps<{ editor: Editor; preset: Preset; ai: boolean; suppressed: boolean; comment?: boolean; mentionables?: Member[] }>(), { comment: false, mentionables: () => [] })
const emit = defineEmits<{ improve: []; comment: [draft: { body: string; from: number; to: number }] }>()

const PLUGIN_KEY = 'richBubble'
const commentKeys = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘⌥M' : 'Ctrl+Alt+M'
type Face = 'format' | 'link' | 'comment'
const face = ref<Face>('format')
const full = computed(() => props.preset === 'full')
const signal = (meta: 'show' | 'hide' | 'updatePosition') => {
  if (!props.editor.isDestroyed) props.editor.view.dispatch(props.editor.state.tr.setMeta(PLUGIN_KEY, meta))
}

/** Read-only documents: the DOM selection is the only signal (the view never has focus). */
function domSelectionIn(view: EditorView) {
  const sel = typeof window !== 'undefined' ? window.getSelection() : null
  return !!sel && !sel.isCollapsed && !!sel.anchorNode && view.dom.contains(sel.anchorNode)
}
function shouldShow({ editor, view, state }: { editor: Editor; view: EditorView; state: EditorState }) {
  if (props.suppressed) return false
  if (!editor.isEditable) {
    if (!props.comment) return false
    if (face.value === 'comment') return true
    const { selection } = state
    if (selection.empty || selection instanceof NodeSelection || selection instanceof CellSelection || !domSelectionIn(view)) return false
    return state.doc.textBetween(selection.from, selection.to, ' ', ' ').trim().length > 0
  }
  if (face.value !== 'format') return true
  if (!view.hasFocus()) return false
  const { selection } = state
  if (selection.empty) return editor.isActive('link')
  if (selection instanceof NodeSelection || selection instanceof CellSelection) return false
  if (editor.isActive('codeBlock') || editor.isActive('image')) return false
  return state.doc.textBetween(selection.from, selection.to, ' ', ' ').trim().length > 0
}
const floating = computed(() => {
  const boundary = props.editor.view.dom.closest('.rich-root') ?? undefined
  return { placement: 'top' as const, offset: 8, shift: { padding: 8, boundary }, flip: { padding: 8, boundary } }
})

function setFace(next: Face) {
  face.value = next
  nextTick(() => signal(next === 'format' ? 'updatePosition' : 'show'))
}
function backToText() {
  face.value = 'format'
  props.editor.commands.focus()
}
onMounted(() => {
  props.editor.on('focus', onEditorFocus)
  document.addEventListener('selectionchange', onSelectionChange)
})
onBeforeUnmount(() => {
  props.editor.off('focus', onEditorFocus)
  document.removeEventListener('selectionchange', onSelectionChange)
})
function onEditorFocus() { if (face.value !== 'format') face.value = 'format' }
/** Read-only: hide once the text selection is gone or left the document. */
function onSelectionChange() {
  if (props.editor.isDestroyed || props.editor.isEditable || face.value !== 'format' || domSelectionIn(props.editor.view)) return
  signal('hide')
}

// ---------- comment ----------
const commentRange = ref<{ from: number; to: number } | null>(null)
/** What the composer starts with: a comment that couldn't be saved. */
const commentDraft = ref('')
/** Opens the composer for the current selection; false when nothing (textual) is selected. */
function openComment(): boolean {
  const { selection, doc } = props.editor.state
  if (!props.comment || selection.empty || !doc.textBetween(selection.from, selection.to, ' ', ' ').trim()) return false
  commentRange.value = { from: selection.from, to: selection.to }
  commentDraft.value = ''
  setFace('comment')
  return true
}
/** Saving failed: the composer comes back with the text. */
function reopenComment(body: string, range: { from: number; to: number }) {
  if (face.value !== 'format') return // busy with something else by now
  const { doc, tr } = props.editor.state
  const to = Math.min(range.to, doc.content.size)
  props.editor.view.dispatch(tr.setSelection(TextSelection.between(doc.resolve(Math.min(range.from, to)), doc.resolve(to))))
  commentRange.value = { from: Math.min(range.from, to), to }
  commentDraft.value = body
  setFace('comment')
}
function submitComment(body: string) {
  const range = commentRange.value
  closeComment()
  if (range) emit('comment', { body, ...range })
}
function closeComment(refocus = false) {
  commentRange.value = null
  face.value = 'format'
  if (refocus && props.editor.isEditable) props.editor.commands.focus()
  else signal('hide')
}
function onCommentBlur(e: FocusEvent) {
  const next = e.relatedTarget as Node | null
  const bubble = (e.currentTarget as HTMLElement).closest('[data-rich-bubble]')
  if (next && bubble?.contains(next)) return
  // Keep a half-written comment when focus merely left for a moment (another window, a click on
  // the page); an empty composer just closes.
  const draft = (e.currentTarget as HTMLElement).querySelector('.ProseMirror')?.textContent?.trim()
  if (!next && draft) return
  closeComment()
}

// ---------- link ----------
const href = computed(() => (props.editor.getAttributes('link').href as string | undefined) ?? '')
const linkViewing = computed(() => face.value === 'format' && props.editor.state.selection.empty && props.editor.isActive('link'))
function editLink(): boolean {
  const e = props.editor
  if (!e.isEditable) return false
  if (e.state.selection.empty && !e.isActive('link')) return false
  if (e.isActive('link')) e.chain().extendMarkRange('link').run()
  setFace('link')
  return true
}
function applyLink(value: string) {
  face.value = 'format'
  props.editor.chain().focus().extendMarkRange('link').setLink({ href: value }).run()
}
function removeLink() {
  face.value = 'format'
  props.editor.chain().focus().extendMarkRange('link').unsetLink().run()
}
async function copyLink() {
  try { await navigator.clipboard.writeText(href.value); toast.success('Link copied') } catch { toast.error('Could not copy link') }
}
defineExpose({ editLink, openComment, reopenComment })

// ---------- formatting ----------
const marks = computed(() => {
  const e = props.editor
  const c = () => e.chain().focus()
  return [
    { icon: Bold, title: 'Bold', keys: 'Mod+B', active: e.isActive('bold'), run: () => c().toggleBold().run() },
    { icon: Italic, title: 'Italic', keys: 'Mod+I', active: e.isActive('italic'), run: () => c().toggleItalic().run() },
    ...(full.value ? [{ icon: Underline, title: 'Underline', keys: 'Mod+U', active: e.isActive('underline'), run: () => c().toggleUnderline().run() }] : []),
    { icon: Strikethrough, title: 'Strikethrough', keys: 'Mod+Shift+S', active: e.isActive('strike'), run: () => c().toggleStrike().run() },
    { icon: Code, title: 'Inline code', keys: 'Mod+E', active: e.isActive('code'), run: () => c().toggleCode().run() },
  ]
})
const turnOpen = ref(false)
const turnInto = computed(() => {
  const e = props.editor
  const c = () => e.chain().focus()
  return [
    { icon: Pilcrow, label: 'Text', active: e.isActive('paragraph') && !e.isActive('bulletList') && !e.isActive('orderedList') && !e.isActive('taskList'), run: () => c().clearNodes().run() },
    { icon: Heading1, label: 'Heading 1', active: e.isActive('heading', { level: 1 }), run: () => c().clearNodes().setHeading({ level: 1 }).run() },
    { icon: Heading2, label: 'Heading 2', active: e.isActive('heading', { level: 2 }), run: () => c().clearNodes().setHeading({ level: 2 }).run() },
    { icon: Heading3, label: 'Heading 3', active: e.isActive('heading', { level: 3 }), run: () => c().clearNodes().setHeading({ level: 3 }).run() },
    { icon: List, label: 'Bulleted list', active: e.isActive('bulletList'), run: () => c().toggleBulletList().run() },
    { icon: ListOrdered, label: 'Numbered list', active: e.isActive('orderedList'), run: () => c().toggleOrderedList().run() },
    { icon: ListChecks, label: 'Checklist', active: e.isActive('taskList'), run: () => c().toggleTaskList().run() },
    { icon: Quote, label: 'Quote', active: e.isActive('blockquote'), run: () => c().toggleBlockquote().run() },
  ]
})
const currentBlock = computed(() => turnInto.value.filter(t => t.active).pop()?.label ?? 'Text')

// ---------- AI ----------
function improve() {
  signal('hide')
  emit('improve')
}
function onLinkCancel() { backToText() }
</script>

<template>
  <BubbleMenu :editor="editor" :plugin-key="PLUGIN_KEY" :should-show="shouldShow" :update-delay="60" :options="floating" class="z-50">
    <div data-rich-bubble data-rich-popup class="rich-bubble" @mousedown="e => { if (face === 'format') e.preventDefault() }">
      <!-- Link being edited -->
      <LinkForm v-if="face === 'link'" :href="href" :removable="!!href" @apply="applyLink" @remove="removeLink" @cancel="onLinkCancel" />

      <!-- Comment composer -->
      <div v-else-if="face === 'comment'" class="w-80 p-1.5" @focusout="onCommentBlur">
        <CommentForm :initial="commentDraft" :mentionables="mentionables" @submit="submitComment" @cancel="closeComment(true)" />
      </div>

      <!-- Read-only document: commenting only -->
      <div v-else-if="!editor.isEditable" class="flex items-center">
        <button type="button" class="tb-btn w-auto! gap-1.5 px-2 text-xs font-medium" :title="`Comment (${commentKeys})`" aria-label="Comment" @click="openComment()">
          <MessageSquarePlus class="size-3.5" /> Comment
        </button>
      </div>

      <!-- Caret resting in a link -->
      <div v-else-if="linkViewing" class="flex items-center gap-0.5">
        <a :href="href" target="_blank" rel="noopener noreferrer nofollow" class="flex min-w-0 items-center gap-1.5 rounded-md px-2 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground">
          <ExternalLink class="size-3.5 shrink-0" /><span class="max-w-56 truncate">{{ href }}</span>
        </a>
        <span class="mx-0.5 h-4 w-px bg-border" />
        <button type="button" class="tb-btn" title="Edit link" aria-label="Edit link" @click="editLink()"><Pencil class="size-3.5" /></button>
        <button type="button" class="tb-btn" title="Copy link" aria-label="Copy link" @click="copyLink"><Copy class="size-3.5" /></button>
        <button type="button" class="tb-btn" title="Remove link" aria-label="Remove link" @click="removeLink"><Unlink class="size-3.5" /></button>
      </div>

      <!-- Selected text -->
      <div v-else class="flex items-center gap-0.5" role="toolbar" aria-label="Format selection">
        <Popover v-if="full" v-model:open="turnOpen">
          <PopoverTrigger as-child>
            <button type="button" class="tb-btn w-auto! gap-1 px-1.5 text-xs" title="Turn into" aria-label="Turn into">{{ currentBlock }} <ChevronDown class="size-3 text-faint" /></button>
          </PopoverTrigger>
          <PopoverContent class="w-44 p-1" align="start" :side-offset="6" data-rich-popup @open-auto-focus.prevent @close-auto-focus.prevent>
            <button v-for="t in turnInto" :key="t.label" type="button" class="menu-item h-7! text-xs" :class="t.active && 'text-primary'"
              @mousedown.prevent @click="t.run(); turnOpen = false"><component :is="t.icon" class="size-3.5" /> {{ t.label }}</button>
          </PopoverContent>
        </Popover>
        <span v-if="full" class="mx-0.5 h-4 w-px bg-border" />
        <button v-for="m in marks" :key="m.title" type="button" class="tb-btn" :class="{ 'is-active': m.active }" :title="`${m.title} (${m.keys})`" :aria-label="m.title"
          :aria-pressed="m.active" @click="m.run()"><component :is="m.icon" class="size-3.5" /></button>
        <HighlightPicker v-if="full" :editor="editor" />
        <button type="button" class="tb-btn" :class="{ 'is-active': editor.isActive('link') }" title="Link (Mod+Shift+K)" aria-label="Link" @click="editLink()"><Link2 class="size-3.5" /></button>
        <template v-if="ai">
          <span class="mx-0.5 h-4 w-px bg-border" />
          <button type="button" class="tb-btn text-primary!" title="Improve the selected text with AI (Esc cancels, undo restores)"
            aria-label="Improve with AI" @click="improve">
            <Sparkles class="size-3.5" />
          </button>
        </template>
        <template v-if="comment">
          <span class="mx-0.5 h-4 w-px bg-border" />
          <button type="button" class="tb-btn" :title="`Comment (${commentKeys})`" aria-label="Comment" @click="openComment()"><MessageSquarePlus class="size-3.5" /></button>
        </template>
      </div>
    </div>
  </BubbleMenu>
</template>
