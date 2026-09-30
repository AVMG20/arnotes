// ProseMirror-level behaviour shared by the editor presets: #tag decorations and autocomplete matching,
// block moves, upload placeholders, the AI preview slot and smart Markdown paste. No Vue in here.
import { Extension, type Editor } from '@tiptap/core'
import { Fragment, Slice, type Node as PMNode, type ResolvedPos, type Schema } from '@tiptap/pm/model'
import { NodeSelection, Plugin, PluginKey, type EditorState } from '@tiptap/pm/state'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'
import type { SuggestionMatch, Trigger } from '@tiptap/suggestion'
import { fitToSchema, type JSONNode } from './content'
import { docToMarkdown, looksLikeMarkdown, markdownToDoc } from './markdown'
import { findTags, tagQueryAt } from './tags'
import { safeLinkHref } from './urls'

// ---------- #tags ----------
const OBJECT = '￼'

/** Text of a textblock with code-marked text and inline nodes blanked, index i ↔ position start + i. */
export function textblockText(block: PMNode): string {
  let text = ''
  block.forEach(child => {
    if (child.isText) text += child.marks.some(m => m.type.name === 'code') ? OBJECT.repeat(child.nodeSize) : child.text
    else text += OBJECT.repeat(child.nodeSize)
  })
  return text
}

function tagDecorations(doc: PMNode) {
  const decorations: Decoration[] = []
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true
    if (node.type.spec.code) return false
    const text = textblockText(node)
    if (!text.includes('#')) return false
    for (const m of findTags(text)) decorations.push(Decoration.inline(pos + 1 + m.from, pos + 1 + m.to, { class: 'tag', 'data-tag': m.tag }))
    return false
  })
  return DecorationSet.create(doc, decorations)
}

export const TagHighlight = Extension.create({
  name: 'tagHighlight',
  addProseMirrorPlugins() {
    return [new Plugin<DecorationSet>({
      key: new PluginKey('tagHighlight'),
      state: {
        init: (_, state) => tagDecorations(state.doc),
        apply: (tr, set) => (tr.docChanged ? tagDecorations(tr.doc) : set),
      },
      props: { decorations(state) { return this.getState(state) } },
    })]
  },
})

/** `findSuggestionMatch` for `#tag` autocomplete (uses the shared tag grammar). */
export function findTagMatch({ $position }: Trigger): SuggestionMatch {
  const parent = $position.parent
  if (!parent.isTextblock || parent.type.spec.code) return null
  if ($position.marks().some(m => m.type.name === 'code')) return null
  const before = textblockText(parent).slice(0, $position.parentOffset)
  const hit = tagQueryAt(before)
  if (!hit) return null
  const from = $position.start() + hit.offset
  return { range: { from, to: $position.pos }, query: hit.query, text: `#${hit.query}` }
}

// ---------- selection kept visible while focus is in a toolbar field (link URL, AI prompt) ----------
export const BlurredSelection = Extension.create({
  name: 'blurredSelection',
  addProseMirrorPlugins() {
    const editor = this.editor
    return [new Plugin({
      key: new PluginKey('blurredSelection'),
      props: {
        decorations(state) {
          const { from, to, empty } = state.selection
          if (empty || editor.isFocused || !editor.isEditable) return null
          return DecorationSet.create(state.doc, [Decoration.inline(from, to, { class: 'blurred-selection' })])
        },
      },
    })]
  },
})

// ---------- blocks ----------
export const LIST_ITEMS = new Set(['listItem', 'taskItem'])

/** The list item the caret is in (so items reorder within their list), else the top-level block. */
function blockDepth($from: ResolvedPos, $to: ResolvedPos) {
  const shared = $from.sharedDepth($to.pos)
  for (let depth = shared; depth > 1; depth--) if (LIST_ITEMS.has($from.node(depth).type.name)) return depth
  return 1
}

interface BlockRange { parent: PMNode; first: number; last: number; start: number; end: number }

function selectedBlocks(state: EditorState): BlockRange | null {
  const { $from, $to } = state.selection
  // A node-selected list item (block handle) moves within its own list.
  if (state.selection instanceof NodeSelection && LIST_ITEMS.has(state.selection.node.type.name)) {
    const index = $from.index()
    return { parent: $from.parent, first: index, last: index, start: $from.pos, end: $from.pos + state.selection.node.nodeSize }
  }
  if ($from.depth === 0) {
    const first = $from.index(0)
    const last = Math.max(first, $to.indexAfter(0) - 1)
    if (first >= state.doc.childCount) return null
    return { parent: state.doc, first, last, start: $from.posAtIndex(first, 0), end: $from.posAtIndex(last + 1, 0) }
  }
  const depth = blockDepth($from, $to)
  const first = $from.index(depth - 1)
  const last = $to.index(depth - 1)
  return { parent: $from.node(depth - 1), first, last, start: $from.posAtIndex(first, depth - 1), end: $from.posAtIndex(last + 1, depth - 1) }
}

/** Moves the selected block(s) one step; the neighbour jumps over them so the selection stays put. */
export function moveBlocks(editor: Editor, direction: 'up' | 'down'): boolean {
  const range = selectedBlocks(editor.state)
  if (!range) return false
  const { parent, first, last, start, end } = range
  const { tr } = editor.state
  if (direction === 'up') {
    if (first === 0) return true
    const neighbour = parent.child(first - 1)
    tr.delete(start - neighbour.nodeSize, start)
    tr.insert(tr.mapping.map(end, -1), neighbour)
  } else {
    if (last >= parent.childCount - 1) return true
    const neighbour = parent.child(last + 1)
    tr.delete(end, end + neighbour.nodeSize)
    tr.insert(start, neighbour)
  }
  editor.view.dispatch(tr.scrollIntoView())
  return true
}

export function duplicateBlocks(editor: Editor): boolean {
  const range = selectedBlocks(editor.state)
  if (!range) return false
  const copies: PMNode[] = []
  for (let i = range.first; i <= range.last; i++) copies.push(range.parent.child(i))
  editor.view.dispatch(editor.state.tr.insert(range.end, Fragment.from(copies)).scrollIntoView())
  return true
}

/** The deepest list item on the line at `clientY` inside the list at `listPos`, or null. */
export function listItemAt(view: EditorView, listPos: number, clientY: number): number | null {
  const list = view.state.doc.nodeAt(listPos)
  if (!list || !['bulletList', 'orderedList', 'taskList'].includes(list.type.name)) return null
  // The line's far end resolves to the innermost textblock on that line, whatever the indentation.
  const box = view.dom.getBoundingClientRect()
  const hit = view.posAtCoords({ left: box.right - 4, top: clientY }) ?? view.posAtCoords({ left: box.left + 8, top: clientY })
  if (!hit) return null
  const $pos = view.state.doc.resolve(hit.pos)
  for (let depth = $pos.depth; depth > 0; depth--) {
    if (LIST_ITEMS.has($pos.node(depth).type.name) && $pos.before(depth) > listPos && $pos.before(depth) < listPos + list.nodeSize) return $pos.before(depth)
  }
  return null
}

/** Selects the block (top-level node or list item) at `pos` as a node, so block commands (move, duplicate) apply to all of it. */
export function selectBlockAt(editor: Editor, pos: number) {
  if (!editor.state.doc.nodeAt(pos)) return
  editor.view.dispatch(editor.state.tr.setSelection(NodeSelection.create(editor.state.doc, pos)))
}

export function blockMarkdownAt(editor: Editor, pos: number) {
  const node = editor.state.doc.nodeAt(pos)
  return node ? docToMarkdown([node.toJSON() as JSONNode]) : ''
}

export const BLOCK_LABELS: Record<string, string> = {
  paragraph: 'Text', listItem: 'List item', taskItem: 'Checklist item', blockquote: 'Quote', bulletList: 'Bulleted list', orderedList: 'Numbered list', taskList: 'Checklist',
  codeBlock: 'Code block', table: 'Table', image: 'Image', horizontalRule: 'Divider',
}
export function blockLabel(node: PMNode | null | undefined) {
  if (!node) return 'Block'
  if (node.type.name === 'heading') return `Heading ${node.attrs.level}`
  return BLOCK_LABELS[node.type.name] ?? 'Block'
}

/** Keyboard: Alt+Shift+↑/↓ move the block (or list item), Mod+Shift+D duplicates it. */
export const BlockShortcuts = Extension.create({
  name: 'blockShortcuts',
  addKeyboardShortcuts() {
    return {
      'Alt-Shift-ArrowUp': () => moveBlocks(this.editor, 'up'),
      'Alt-Shift-ArrowDown': () => moveBlocks(this.editor, 'down'),
      'Mod-Shift-d': () => duplicateBlocks(this.editor),
    }
  },
})

/** The top-level block under a viewport point: its position, or null. */
export function topLevelBlockAt(view: EditorView, x: number, y: number): number | null {
  const hit = view.posAtCoords({ left: x, top: y })
  if (!hit) return null
  const pos = hit.inside >= 0 ? hit.inside : hit.pos
  const $pos = view.state.doc.resolve(Math.min(pos, view.state.doc.content.size))
  if ($pos.depth >= 1) return $pos.before(1)
  const after = $pos.nodeAfter
  return after ? $pos.pos : null
}

// ---------- widgets: upload placeholders + AI preview slot ----------
export interface UploadPlaceholder { id: string; pos: number; label: string }
export interface AiSlot {
  /** Range being rewritten (highlighted); from === to for generation. */
  from: number
  to: number
  /** Where the preview region sits (between blocks). */
  anchor: number
  el: HTMLElement
}
interface WidgetState { uploads: UploadPlaceholder[]; ai: AiSlot | null }
type WidgetMeta = { addUpload?: UploadPlaceholder; removeUpload?: string; ai?: AiSlot | null }

export const widgetsKey = new PluginKey<WidgetState>('richWidgets')

function uploadWidget(label: string) {
  return () => {
    const el = document.createElement('span')
    el.className = 'upload-pending'
    el.contentEditable = 'false'
    el.textContent = `Uploading ${label}…`
    return el
  }
}

/** Upload placeholders and the AI preview slot; both follow edits made while they are pending. */
export function createWidgetsExtension(onAiKey: (key: 'Escape' | 'Mod-Enter') => boolean) {
  return Extension.create({
    name: 'richWidgets',
    priority: 1000,
    addProseMirrorPlugins() {
      return [new Plugin<WidgetState>({
        key: widgetsKey,
        state: {
          init: () => ({ uploads: [], ai: null }),
          apply(tr, value) {
            let { uploads, ai } = value
            if (tr.docChanged) {
              uploads = uploads.map(u => ({ ...u, pos: tr.mapping.map(u.pos) }))
              if (ai) ai = { ...ai, from: tr.mapping.map(ai.from, 1), to: tr.mapping.map(ai.to, -1), anchor: tr.mapping.map(ai.anchor, 1) }
              if (ai && ai.to < ai.from) ai = { ...ai, to: ai.from }
            }
            const meta = tr.getMeta(widgetsKey) as WidgetMeta | undefined
            if (meta?.addUpload) uploads = [...uploads, meta.addUpload]
            if (meta?.removeUpload) uploads = uploads.filter(u => u.id !== meta.removeUpload)
            if (meta && 'ai' in meta) ai = meta.ai ?? null
            return uploads === value.uploads && ai === value.ai ? value : { uploads, ai }
          },
        },
        props: {
          decorations(state) {
            const { uploads, ai } = widgetsKey.getState(state)!
            if (!uploads.length && !ai) return null
            const decorations = uploads.map(u => Decoration.widget(u.pos, uploadWidget(u.label), { key: `upload-${u.id}`, side: 1 }))
            if (ai) {
              if (ai.to > ai.from) decorations.push(Decoration.inline(ai.from, ai.to, { class: 'ai-source' }))
              decorations.push(Decoration.widget(ai.anchor, () => ai.el, {
                key: 'ai-preview', side: 1, ignoreSelection: true, stopEvent: () => true,
              }))
            }
            return DecorationSet.create(state.doc, decorations)
          },
          handleKeyDown(view, event) {
            if (!widgetsKey.getState(view.state)?.ai) return false
            if (event.key === 'Escape') return onAiKey('Escape')
            if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) return onAiKey('Mod-Enter')
            return false
          },
        },
      })]
    },
  })
}

export const setWidgets = (view: EditorView, meta: WidgetMeta) => view.dispatch(view.state.tr.setMeta(widgetsKey, meta).setMeta('addToHistory', false))
export const aiSlotOf = (state: EditorState) => widgetsKey.getState(state)?.ai ?? null
export const uploadPos = (state: EditorState, id: string) => widgetsKey.getState(state)?.uploads.find(u => u.id === id)?.pos ?? null

// ---------- inserting fitted content ----------
/** Markdown as nodes of `schema` (blocks). */
export function markdownNodes(markdown: string, schema: Schema): JSONNode[] {
  return fitToSchema(markdownToDoc(markdown), schema).content ?? []
}

/** Where a block should go for a caret at `pos`: replace an empty textblock, else after the top-level block. */
export function blockInsertRange(state: EditorState, pos: number): { from: number; to: number } {
  const $pos = state.doc.resolve(pos)
  if ($pos.depth === 0) return { from: pos, to: pos }
  const block = $pos.node(1)
  if (block.isTextblock && block.content.size === 0) return { from: $pos.before(1), to: $pos.after(1) }
  return { from: $pos.after(1), to: $pos.after(1) }
}

// ---------- smart paste (full preset) ----------
const URL_ONLY = /^https?:\/\/[^\s<>]+$/i
const SEMANTIC_HTML = /<(h[1-6]|ul|ol|table|blockquote|pre|strong|b|em|i|s|del|mark|a\s|img|hr|code)\b/i

/**
 * Markdown source pasted as plain text becomes what it describes; a URL over a selection links it;
 * code pasted into a code block goes in verbatim. Shift+paste (plain) skips all of this.
 */
export const SmartPaste = Extension.create({
  name: 'smartPaste',
  priority: 200,
  addProseMirrorPlugins() {
    const editor = this.editor
    return [new Plugin({
      key: new PluginKey('smartPaste'),
      props: {
        clipboardTextSerializer(slice) {
          const json = slice.content.toJSON() as JSONNode[] | null
          if (!json) return ''
          const plain = json.every(n => n.type === 'paragraph' && (n.content ?? []).every(c => c.type === 'text' && !c.marks?.length))
          if (plain) return slice.content.textBetween(0, slice.content.size, '\n\n')
          return docToMarkdown(json)
        },
        handlePaste(view, event) {
          const data = event.clipboardData
          if (!data || data.files.length) return false
          const text = data.getData('text/plain')
          const html = data.getData('text/html')
          const { $from, $to, empty } = view.state.selection
          if ($from.parent.type.spec.code && $from.sameParent($to)) {
            if (!text) return false
            view.dispatch(view.state.tr.insertText(text.replace(/\r\n?/g, '\n')).scrollIntoView())
            return true
          }
          if ((view as unknown as { input?: { shiftKey?: boolean } }).input?.shiftKey) return false
          const trimmed = text.trim()
          if (!trimmed) return false
          if (URL_ONLY.test(trimmed) && !empty && safeLinkHref(trimmed)) {
            editor.chain().focus().setLink({ href: trimmed }).run()
            return true
          }
          if (html && SEMANTIC_HTML.test(html) && !/^\|.+\|\s*$/m.test(trimmed)) return false
          if (!looksLikeMarkdown(trimmed)) return false
          const nodes = markdownNodes(text, view.state.schema)
          if (!nodes.length) return false
          const fragment = Fragment.fromArray(nodes.map(n => view.state.schema.nodeFromJSON(n)))
          const single = nodes.length === 1 && nodes[0].type === 'paragraph'
          const slice = single ? new Slice(fragment, 1, 1) : new Slice(fragment, 0, 0)
          view.dispatch(view.state.tr.replaceSelection(slice).scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste'))
          return true
        },
      },
    })]
  },
})
