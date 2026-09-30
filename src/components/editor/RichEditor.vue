<script setup lang="ts">
/*
 * Shared rich text editor (contract: docs/NOTES_SPEC.md §3).
 *   preset  simple — task descriptions + comments: visible toolbar, bubble, mentions, checklists,
 *                    "/" blocks (document variant), inline images/files via `upload`, light AI.
 *           full   — notes: sticky toolbar, highlight, code highlighting, tables, block handle,
 *                    #tags, smart Markdown paste, AI (bubble + Ctrl/Cmd+J at the caret).
 *   variant document — borderless, reads like the page; compact — bordered composer, Mod+Enter submits.
 * Comments (full preset, `comment` prop): "Comment" in the selection bubble (also on read-only
 * documents) / Mod+Alt+M wraps the selection in a `commentAnchor` mark (only when editable) and
 * hands `{anchor, quote, body}` to `comment`; `commentState` + `activeComment` drive the highlight.
 * Value: TipTap JSON string ('' when empty; legacy plain text accepted). `preset` and `variant` are read
 * once at creation.
 */
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { EditorContent, useEditor } from '@tiptap/vue-3'
import { Extension, type Editor } from '@tiptap/core'
import { PluginKey, TextSelection } from '@tiptap/pm/state'
import type { EditorView } from '@tiptap/pm/view'
import Suggestion, { type SuggestionKeyDownProps, type SuggestionProps } from '@tiptap/suggestion'
import {
  FileUp, Heading1, Heading2, Heading3, ImagePlus, List, ListChecks, ListOrdered, Minus, Pilcrow, Quote, Sparkles, SquareCode, Table,
} from '@lucide/vue'
import { toast } from 'vue-sonner'
import type { Member } from '@/lib/types'
import { namePastedFile } from '@/lib/attachments'
import { REWRITES, aiConfig, loadAiConfig, type AiAction, type AiRequest } from '@/lib/editor/ai'
import { commentPlugin, commentPluginKey, newAnchorId, quoteOf, removeAnchor, selectAnchor, COMMENT_ANCHOR, type CommentState } from '@/lib/editor/comments'
import { toEditorDoc } from '@/lib/editor/content'
import { languagesLoaded, loadLanguages } from '@/lib/editor/highlight'
import {
  BlockShortcuts, BlurredSelection, SmartPaste, TagHighlight, blockInsertRange, createWidgetsExtension, findTagMatch, setWidgets, uploadPos,
} from '@/lib/editor/plugins'
import { createExtensions, schemaFor, type Preset } from '@/lib/editor/schema'
import { extractTags, rankTags } from '@/lib/editor/tags'
import { safeMediaSrc } from '@/lib/editor/urls'
import { isEmployee, me } from '@/stores/workspace'
import AiPreview from './AiPreview.vue'
import AiPrompt from './AiPrompt.vue'
import BlockHandle from './BlockHandle.vue'
import CodeBlockView from './CodeBlockView.vue'
import EditorBubbleMenu from './EditorBubbleMenu.vue'
import EditorToolbar from './EditorToolbar.vue'
import FileChipView from './FileChipView.vue'
import ImageView from './ImageView.vue'
import SuggestPopup from './SuggestPopup.vue'
import TableControls from './TableControls.vue'
import type { CommentDraft, SuggestItem, SuggestPopupState, Uploader } from './types'
import { useEditorAi } from './useEditorAi'

const props = withDefaults(defineProps<{
  modelValue: string
  preset?: Preset
  variant?: 'document' | 'compact'
  placeholder?: string
  label: string
  editable?: boolean
  mentionables?: Member[]
  tags?: string[]
  /** Optional hint per tag shown in the `#` popup (e.g. `project` for project-name tags). */
  tagHints?: Record<string, string>
  upload?: Uploader
  ai?: boolean
  /** Simple preset: an extra "draft" entry in the toolbar AI menu while the document is empty (e.g. task description from its title). */
  aiDraft?: { label: string; request: () => AiRequest | null }
  /** Full preset: enables commenting on a selection; resolves false when the comment wasn't saved (the anchor is removed again). */
  comment?: (draft: CommentDraft) => Promise<boolean>
  /** Known comments by anchor id: open ones are highlighted, resolved ones and unknown anchors render plain. */
  commentState?: CommentState
  activeComment?: string | null
}>(), {
  preset: 'simple', variant: 'document', placeholder: '', editable: true, mentionables: () => [], tags: () => [], tagHints: () => ({}), upload: undefined,
  ai: false, aiDraft: undefined, comment: undefined, commentState: () => ({}), activeComment: null,
})
const hasUpload = computed(() => typeof props.upload === 'function')
const emit = defineEmits<{ 'update:modelValue': [value: string]; focus: []; blur: []; submit: []; 'activate-comment': [anchor: string] }>()

const full = props.preset === 'full'
const compact = props.variant === 'compact' && !full
const schema = schemaFor(props.preset)
const serialize = (e: Editor) => (e.isEmpty ? '' : JSON.stringify(e.getJSON()))
const root = ref<HTMLElement>()

// ---------- suggestion popups (mentions, "/" blocks, #tags) ----------
const popup = shallowRef<SuggestPopupState | null>(null)
function place(rect: DOMRect | null | undefined): Record<string, string> {
  const host = root.value?.getBoundingClientRect()
  if (!rect || !host) return { top: '0px', left: '0px' }
  const left = `${Math.max(0, Math.min(rect.left - host.left, host.width - 264))}px`
  return window.innerHeight - rect.bottom > 300 ? { left, top: `${rect.bottom - host.top + 6}px` } : { left, bottom: `${host.bottom - rect.top + 6}px` }
}
function renderer(kind: SuggestPopupState['kind']) {
  return () => {
    const show = (p: SuggestionProps<SuggestItem, SuggestItem>) => {
      const index = popup.value?.kind === kind ? Math.min(popup.value.index, Math.max(0, p.items.length - 1)) : 0
      popup.value = { kind, items: p.items, index, style: place(p.clientRect?.()), command: item => p.command(item) }
    }
    return {
      onStart: show,
      onUpdate: show,
      onKeyDown: ({ event }: SuggestionKeyDownProps) => {
        const p = popup.value
        if (!p) return false
        if (event.key === 'Escape') { event.stopPropagation(); popup.value = null; return true }
        if (!p.items.length) return false
        if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
          popup.value = { ...p, index: (p.index + (event.key === 'ArrowDown' ? 1 : -1) + p.items.length) % p.items.length }
          return true
        }
        if (event.key === 'Enter' || event.key === 'Tab') { choose(p.index); return true }
        return false
      },
      onExit: () => { if (popup.value?.kind === kind) popup.value = null },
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

// "/" blocks
const slashItems = computed<SuggestItem[]>(() => [
  { id: 'text', label: 'Text', icon: Pilcrow, group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).setParagraph().run() },
  { id: 'h1', label: 'Heading 1', icon: Heading1, hint: '#', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).setHeading({ level: 1 }).run() },
  { id: 'h2', label: 'Heading 2', icon: Heading2, hint: '##', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).setHeading({ level: 2 }).run() },
  { id: 'h3', label: 'Heading 3', icon: Heading3, hint: '###', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).setHeading({ level: 3 }).run() },
  { id: 'bullet', label: 'Bulleted list', icon: List, hint: '-', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).toggleBulletList().run() },
  { id: 'ordered', label: 'Numbered list', icon: ListOrdered, hint: '1.', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).toggleOrderedList().run() },
  { id: 'todo', label: 'Checklist', icon: ListChecks, hint: '[ ]', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).toggleTaskList().run() },
  { id: 'quote', label: 'Quote', icon: Quote, hint: '>', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).toggleBlockquote().run() },
  { id: 'code', label: 'Code block', icon: SquareCode, hint: '```', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).toggleCodeBlock().run() },
  { id: 'divider', label: 'Divider', icon: Minus, hint: '---', group: 'Blocks', run: (e, r) => e.chain().focus().deleteRange(r).setHorizontalRule().run() },
  ...(full ? [{ id: 'table', label: 'Table', icon: Table, group: 'Insert', run: (e, r) => e.chain().focus().deleteRange(r).insertTable({ rows: 3, cols: 3, withHeaderRow: true }).run() } as SuggestItem] : []),
  ...(props.upload ? [
    { id: 'image', label: 'Image', icon: ImagePlus, group: 'Insert', run: (e, r) => { e.chain().focus().deleteRange(r).run(); pickFiles('image') } } as SuggestItem,
    { id: 'file', label: 'File', icon: FileUp, group: 'Insert', run: (e, r) => { e.chain().focus().deleteRange(r).run(); pickFiles('file') } } as SuggestItem,
  ] : []),
  ...(caretAi.value ? [{ id: 'ai', label: 'Ask AI', icon: Sparkles, hint: '⌘J', group: 'AI', run: (e, r) => { e.chain().focus().deleteRange(r).run(); openAiPrompt() } } as SuggestItem] : []),
])
const SlashCommands = Extension.create({
  name: 'slashCommands',
  addProseMirrorPlugins() {
    return [Suggestion<SuggestItem, SuggestItem>({
      editor: this.editor,
      char: '/',
      pluginKey: new PluginKey('slashCommands'),
      allow: ({ editor }) => !editor.isActive('codeBlock'),
      items: ({ query }) => {
        const q = query.toLowerCase()
        return slashItems.value.filter(b => b.label.toLowerCase().includes(q) || b.id.startsWith(q))
      },
      command: ({ editor, range, props: item }) => item.run?.(editor, range),
      render: renderer('slash'),
    })]
  },
})

// #tags
const TagSuggest = Extension.create({
  name: 'tagSuggest',
  addProseMirrorPlugins() {
    return [Suggestion<SuggestItem, SuggestItem>({
      editor: this.editor,
      char: '#',
      pluginKey: new PluginKey('tagSuggest'),
      findSuggestionMatch: findTagMatch,
      allow: ({ editor }) => !editor.isActive('codeBlock') && !editor.isActive('code'),
      items: ({ query, editor }) => {
        const q = query.toLowerCase()
        const known = [...props.tags, ...extractTags(editor.state.doc.textBetween(0, editor.state.doc.content.size, '\n', ' '))]
        const matches = rankTags(known.filter(t => t.toLowerCase() !== q || props.tags.includes(t)), q)
        const items: SuggestItem[] = matches.map(t => ({ id: `tag:${t}`, label: `#${t}`, hint: props.tagHints[t] }))
        if (q && !matches.includes(q)) items.push({ id: `new:${q}`, label: `Create #${q}` })
        return items
      },
      command: ({ editor, range, props: item }) => {
        const tag = item.id.replace(/^(tag|new):/, '')
        editor.chain().focus().insertContentAt(range, `#${tag} `).run()
      },
      render: renderer('tag'),
    })]
  },
})

// ---------- keyboard ----------
const Keys = Extension.create({
  name: 'richKeys',
  addKeyboardShortcuts() {
    return {
      ...(compact ? { 'Mod-Enter': () => { emit('submit'); return true } } : {}),
      'Mod-j': () => { if (!caretAi.value) return false; openAiPrompt(); return true },
      'Mod-Shift-k': () => bubble.value?.editLink() ?? false,
      'Mod-Alt-m': () => bubble.value?.openComment() ?? false,
    }
  },
})

// ---------- comments ----------
const commentable = computed(() => full && typeof props.comment === 'function')
const CommentHighlight = Extension.create({
  name: 'commentHighlight',
  addProseMirrorPlugins: () => [commentPlugin(() => ({ state: props.commentState, active: props.activeComment ?? null }))],
})

// ---------- editor ----------
const editor = useEditor({
  editable: props.editable,
  extensions: [
    ...createExtensions({
      preset: props.preset,
      editable: true,
      placeholder: () => props.placeholder || (full ? 'Write something… type / for blocks, # for tags' : ''),
      meId: () => me.value?.id,
      views: { image: ImageView, fileAttachment: FileChipView, ...(full ? { codeBlock: CodeBlockView } : {}) },
      mentionSuggestion: {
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
    createWidgetsExtension(key => ai.onKey(key)),
    BlockShortcuts,
    BlurredSelection,
    Keys,
    ...(props.variant === 'document' || full ? [SlashCommands] : []),
    ...(full ? [TagHighlight, TagSuggest, SmartPaste, CommentHighlight] : []),
  ],
  content: toEditorDoc(props.modelValue, schema),
  editorProps: {
    attributes: { 'aria-label': props.label, role: 'textbox', 'aria-multiline': 'true' },
    handlePaste: (view, event) => handleFilePaste(view, event),
    handleDrop: (view, event, _slice, moved) => handleFileDrop(view, event, moved),
  },
  onUpdate: ({ editor }) => emit('update:modelValue', serialize(editor as Editor)),
})

watch(() => props.modelValue, value => {
  const e = editor.value
  if (!e || serialize(e) === value) return
  e.commands.setContent(toEditorDoc(value, schema), { emitUpdate: false })
})
watch(() => props.editable, value => editor.value?.setEditable(value))
watch(() => [props.commentState, props.activeComment], () => {
  const e = editor.value
  if (e && !e.isDestroyed) e.view.dispatch(e.state.tr.setMeta(commentPluginKey, true).setMeta('addToHistory', false))
})

/** Bubble composer → anchor the selection (when I may edit) and save the comment through `comment`. */
async function submitComment({ body, from, to }: { body: string; from: number; to: number }) {
  const e = editor.value
  if (!e || !props.comment) return
  const quote = quoteOf(e.state.doc.textBetween(from, to, ' ', ' '))
  let anchor: string | null = null
  const type = e.schema.marks[COMMENT_ANCHOR]
  if (props.editable && e.isEditable && type) {
    anchor = newAnchorId()
    // Collapse the selection after the anchor: the highlight takes over from the (blurred) selection.
    const tr = e.state.tr.addMark(from, to, type.create({ id: anchor }))
    e.view.dispatch(tr.setSelection(TextSelection.near(tr.doc.resolve(to))))
  }
  const saved = await props.comment({ anchor, quote, body })
  if (!saved && anchor && !e.isDestroyed) {
    const tr = removeAnchor(e.state, anchor)
    if (tr) e.view.dispatch(tr.setMeta('addToHistory', false))
  }
}
/** Removes a comment's anchor mark (its comment was deleted). No-op when read-only. */
function removeCommentAnchor(anchor: string) {
  const e = editor.value
  if (!e || e.isDestroyed || !e.isEditable) return false
  const tr = removeAnchor(e.state, anchor)
  if (tr) e.view.dispatch(tr)
  return !!tr
}
/** Selects a comment's anchored text (without focusing) and scrolls it into view. */
function revealCommentAnchor(anchor: string) {
  const e = editor.value
  if (!e || e.isDestroyed) return false
  const el = selectAnchor(e.view, anchor)
  el?.scrollIntoView({ block: 'center', behavior: 'smooth' })
  return !!el
}
/** Click on highlighted text → its comment (innermost open anchor under the pointer). */
function onContentClick(event: MouseEvent) {
  if (!commentable.value) return
  let el = event.target instanceof Element ? event.target.closest<HTMLElement>('[data-comment-id]') : null
  const dom = editor.value?.view.dom
  while (el && dom?.contains(el)) {
    const id = el.dataset.commentId
    if (id && props.commentState[id] === 'open') { emit('activate-comment', id); return }
    el = el.parentElement?.closest<HTMLElement>('[data-comment-id]') ?? null
  }
}
/** Read-only documents can't take keyboard shortcuts (never focused): Mod+Alt+M on the page instead. */
function onDocumentKey(event: KeyboardEvent) {
  if (props.editable || !commentable.value || event.code !== 'KeyM' || !event.altKey || !(event.metaKey || event.ctrlKey)) return
  const sel = window.getSelection()
  const dom = editor.value?.view.dom
  if (!sel?.anchorNode || !dom?.contains(sel.anchorNode)) return
  if (bubble.value?.openComment()) event.preventDefault()
}

// ---------- focus / blur of the whole editor (content, toolbar, bubble, its popovers) ----------
const focused = ref(false)
function isInside(node: EventTarget | null) {
  if (!(node instanceof Node)) return false
  if (root.value?.contains(node)) return true
  return node instanceof Element && !!node.closest('[data-rich-popup]')
}
function onFocusIn() {
  if (focused.value) return
  focused.value = true
  document.addEventListener('focusin', onDocumentFocus)
  emit('focus')
}
function leave() {
  if (!focused.value) return
  focused.value = false
  document.removeEventListener('focusin', onDocumentFocus)
  emit('blur')
}
function onFocusOut(e: FocusEvent) {
  if (isInside(e.relatedTarget)) return
  setTimeout(() => { if (!isInside(document.activeElement)) leave() })
}
function onDocumentFocus(e: FocusEvent) { if (!isInside(e.target)) leave() }

// ---------- uploads (paste, drop, toolbar, "/image") ----------
const INLINE_IMAGE = ['image/png', 'image/jpeg', 'image/gif', 'image/webp']
const fileInput = ref<HTMLInputElement>()
const pickKind = ref<'image' | 'file'>('file')
function pickFiles(kind: 'image' | 'file') {
  pickKind.value = kind
  nextTick(() => fileInput.value?.click())
}
function onPicked(e: Event) {
  const input = e.target as HTMLInputElement
  uploadFiles(Array.from(input.files ?? []))
  input.value = ''
}
let uploadSeq = 0
function uploadFiles(files: File[], at?: number) {
  const e = editor.value
  if (!e || !props.upload || !files.length) return
  const pos = Math.min(at ?? e.state.selection.from, e.state.doc.content.size)
  for (const file of files) void uploadOne(e, file, pos)
}
async function uploadOne(e: Editor, file: File, pos: number) {
  const id = `u${++uploadSeq}`
  setWidgets(e.view, { addUpload: { id, pos, label: file.name } })
  let result: Awaited<ReturnType<Uploader>> = null
  try { result = await props.upload!(file) } catch (err) {
    toast.error(`Couldn't upload "${file.name}"`, { description: err instanceof Error ? err.message : String(err) })
  }
  if (e.isDestroyed) return
  const where = uploadPos(e.state, id)
  setWidgets(e.view, { removeUpload: id })
  if (!result || where == null) return
  const src = safeMediaSrc(result.url)
  if (!src) { toast.error(`Couldn't insert "${file.name}"`); return }
  if (INLINE_IMAGE.includes(result.mime)) {
    e.chain().insertContentAt(blockInsertRange(e.state, where), { type: 'image', attrs: { src, alt: result.name } }).run()
  } else {
    e.chain().insertContentAt(where, [{ type: 'fileAttachment', attrs: { src, name: result.name, mime: result.mime, size: result.size } }, { type: 'text', text: ' ' }]).run()
  }
}
function handleFilePaste(_view: EditorView, event: ClipboardEvent) {
  const files = Array.from(event.clipboardData?.files ?? [])
  if (!props.upload || !files.length) return false
  // Office apps put a picture of copied text on the clipboard too: text wins then.
  if (event.clipboardData?.getData('text/plain').trim()) return false
  event.preventDefault()
  uploadFiles(files.map(namePastedFile))
  return true
}
function handleFileDrop(view: EditorView, event: DragEvent, moved: boolean) {
  const files = Array.from(event.dataTransfer?.files ?? [])
  if (moved || !props.upload || !files.length) return false
  event.preventDefault()
  uploadFiles(files, view.posAtCoords({ left: event.clientX, top: event.clientY })?.pos)
  return true
}

// ---------- AI ----------
const aiAvailable = computed(() => props.ai && props.editable && !!aiConfig.value?.enabled && isEmployee.value)
const caretAi = computed(() => aiAvailable.value && full)
/** Simple preset, document variant (task descriptions): a small AI menu in the toolbar. Composers stay plain. */
const toolbarAi = computed(() => aiAvailable.value && !full && !compact)
const ai = useEditorAi(editor, schema)
const aiPrompt = ref<Record<string, string> | null>(null)
function openAiPrompt() {
  const e = editor.value
  const host = root.value?.getBoundingClientRect()
  if (!e || !host || ai.session.value?.status === 'streaming') return
  const coords = e.view.coordsAtPos(e.state.selection.from)
  const left = `${Math.max(0, Math.min(coords.left - host.left, host.width - 330))}px`
  aiPrompt.value = window.innerHeight - coords.bottom > 280 ? { left, top: `${coords.bottom - host.top + 6}px` } : { left, bottom: `${host.bottom - coords.top + 6}px` }
}
function closeAiPrompt(refocus = true) {
  aiPrompt.value = null
  if (refocus) editor.value?.commands.focus()
}
function runPrompt(request: Parameters<typeof ai.runAtCaret>[0]) {
  closeAiPrompt()
  ai.runAtCaret(request)
}
function runBubbleAi(request: Parameters<typeof ai.runOnSelection>[0]) {
  editor.value?.commands.focus()
  ai.runOnSelection(request)
}
function accept(mode: 'replace' | 'insert') { ai.accept(mode) }

/**
 * Runs an AI action from outside the bubble (page headers, the simple toolbar menu). Rewrites work on
 * the selection, or on the whole document when nothing is selected; everything else generates at the
 * caret, or at the top of the document with `at: 'start'`. False when AI is unavailable.
 */
function runAi(request: AiRequest, opts: { at?: 'caret' | 'start' } = {}) {
  const e = editor.value
  if (!aiAvailable.value || !e || ai.session.value?.status === 'streaming') return false
  if (REWRITES.has(request.action)) {
    if (e.isEmpty) return false
    const { from, to } = e.state.selection
    const range = from !== to && e.state.doc.textBetween(from, to, ' ', ' ').trim() ? { from, to } : { from: 0, to: e.state.doc.content.size }
    ai.runOnSelection(request, range)
  } else {
    // Top of the document: into an empty first paragraph (replacing it on accept), else before the first block.
    const first = e.state.doc.firstChild
    const at = opts.at === 'start' ? (first?.isTextblock && !first.content.size ? 1 : 0) : undefined
    ai.runAtCaret(request, at)
  }
  if (!ai.session.value) return false
  e.commands.focus(null, { scrollIntoView: false })
  nextTick(() => ai.slot.value?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }))
  return true
}
function runToolbarAi(action: AiAction | 'draft') {
  if (action !== 'draft') { runAi({ action }); return }
  const request = props.aiDraft?.request()
  if (request) runAi(request, { at: 'start' })
}

// ---------- misc ----------
const bubble = ref<InstanceType<typeof EditorBubbleMenu>>()
const showToolbar = computed(() => props.editable && (full || compact || focused.value))

onMounted(() => {
  document.addEventListener('keydown', onDocumentKey)
  if (props.ai) void loadAiConfig()
  if (full && !languagesLoaded()) {
    void loadLanguages().then(() => {
      // Re-highlight code blocks that were rendered before the grammars arrived.
      const e = editor.value
      if (!e || e.isDestroyed) return
      const tr = e.state.tr
      e.state.doc.descendants((node, pos) => {
        if (node.type.name === 'codeBlock') tr.setNodeMarkup(pos, undefined, node.attrs)
        return !node.isBlock || node.type.name !== 'codeBlock'
      })
      if (tr.steps.length) e.view.dispatch(tr.setMeta('addToHistory', false).setMeta('preventUpdate', true))
    })
  }
})
onBeforeUnmount(() => {
  document.removeEventListener('keydown', onDocumentKey)
  popup.value = null
  ai.clear()
  document.removeEventListener('focusin', onDocumentFocus)
})

defineExpose({
  focus: () => editor.value?.commands.focus('end'),
  clear: () => editor.value?.commands.clearContent(true),
  /** Runs an AI action (e.g. `runAi({action: 'summarize'}, {at: 'start'})` from a page header); false when AI is unavailable. */
  runAi,
  /** True while an AI preview is open (streaming or waiting for Accept / Discard). */
  aiBusy: computed(() => !!ai.session.value),
  removeCommentAnchor,
  revealCommentAnchor,
  editor,
})
</script>

<template>
  <div ref="root" class="rich-root relative" :class="[`rich-${preset}`, compact ? 'rich-compact' : 'rich-document', { 'is-focused': focused, 'is-readonly': !editable }]"
    :data-rich-upload="hasUpload && editable ? '' : undefined" @focusin="onFocusIn" @focusout="onFocusOut">
    <EditorToolbar v-if="editor && showToolbar && full" :editor="editor" preset="full" :can-upload="hasUpload" :ai="caretAi"
      :ai-busy="ai.session.value?.status === 'streaming'" @edit-link="bubble?.editLink()" @attach="pickFiles" @ai="openAiPrompt" />

    <EditorContent :editor="editor" class="rich-editor" @click="onContentClick" />

    <EditorToolbar v-if="editor && showToolbar && !full" :editor="editor" preset="simple" :can-upload="hasUpload" :ai="toolbarAi"
      :ai-busy="!!ai.session.value" :ai-draft="aiDraft?.label" @edit-link="bubble?.editLink()" @attach="pickFiles" @ai-action="runToolbarAi"><slot name="toolbar" /></EditorToolbar>

    <EditorBubbleMenu v-if="editor && (editable || commentable)" ref="bubble" :editor="editor" :preset="preset" :ai="aiAvailable" :suppressed="!!ai.session.value"
      :comment="commentable" @ai="runBubbleAi" @comment="submitComment" />
    <BlockHandle v-if="editor && editable && full" :editor="editor" :root="root" />
    <TableControls v-if="editor && editable && full" :editor="editor" :root="root" />

    <SuggestPopup v-if="popup" :popup="popup" @choose="choose" @hover="hover" />
    <AiPrompt v-if="aiPrompt" :pos="aiPrompt" @run="runPrompt" @close="closeAiPrompt" />
    <Teleport v-if="ai.slot.value && ai.session.value" :to="ai.slot.value">
      <AiPreview :session="ai.session.value" :schema="schema" @accept="accept" @discard="ai.discard" @retry="ai.retry" @stop="ai.stop" />
    </Teleport>

    <input v-if="hasUpload" ref="fileInput" type="file" class="hidden" multiple :accept="pickKind === 'image' ? 'image/png,image/jpeg,image/gif,image/webp' : undefined" @change="onPicked" />
  </div>
</template>
