// Inline note comments (server/src/note_comments.rs, docs/openapi.yml → "Note comments").
// A comment is anchored to the text it was made on by a `commentAnchor {id}` mark (full preset
// only; `<span data-comment-id>`). The mark carries nothing but the id: the comment itself (body,
// resolved state, author) lives on the server, and the editor learns what to highlight through a
// small plugin fed with `{anchorId: 'open' | 'resolved'}` + the active anchor.
import { Mark, mergeAttributes } from '@tiptap/core'
import { Plugin, PluginKey, TextSelection, type EditorState, type Transaction } from '@tiptap/pm/state'
import { Decoration, DecorationSet, type EditorView } from '@tiptap/pm/view'
import { Fragment, Slice, type Node as PMNode } from '@tiptap/pm/model'
import type { JSONNode } from './content'

export const COMMENT_ANCHOR = 'commentAnchor'
export const ANCHOR_ID = /^[A-Za-z0-9_-]{6,40}$/
export const isAnchorId = (value: unknown): value is string => typeof value === 'string' && ANCHOR_ID.test(value)
export const MAX_QUOTE = 500

/** A fresh, URL-safe anchor id (`c` + 15 random base-36 chars). */
export function newAnchorId(): string {
  const bytes = new Uint8Array(15)
  crypto.getRandomValues(bytes)
  return `c${Array.from(bytes, b => (b % 36).toString(36)).join('')}`
}

export type CommentState = Record<string, 'open' | 'resolved'>

/**
 * The anchor mark. Non-inclusive (typing at its edges doesn't extend it) and non-exclusive, so
 * comments on overlapping text each keep their own mark. Ids are validated on parse and render.
 */
export const CommentAnchor = Mark.create({
  name: COMMENT_ANCHOR,
  inclusive: false,
  excludes: '',
  spanning: true,
  addAttributes() {
    return {
      id: {
        default: null,
        parseHTML: el => (isAnchorId(el.getAttribute('data-comment-id')) ? el.getAttribute('data-comment-id') : null),
        renderHTML: attrs => (isAnchorId(attrs.id) ? { 'data-comment-id': attrs.id } : {}),
      },
    }
  },
  parseHTML() {
    return [{ tag: 'span[data-comment-id]', getAttrs: el => (isAnchorId((el as HTMLElement).getAttribute('data-comment-id')) ? null : false) }]
  },
  renderHTML({ HTMLAttributes }) {
    return ['span', mergeAttributes(HTMLAttributes, { class: 'comment-anchor' }), 0]
  },
})

// ---------- document helpers ----------

/** Anchor ids in document order (first occurrence), from a JSON document. */
export function anchorOrder(doc: JSONNode | null | undefined): string[] {
  const seen = new Set<string>()
  const walk = (node: JSONNode) => {
    for (const mark of node.marks ?? []) if (mark.type === COMMENT_ANCHOR && isAnchorId(mark.attrs?.id)) seen.add(mark.attrs.id as string)
    node.content?.forEach(walk)
  }
  if (doc) walk(doc)
  return [...seen]
}

export interface Orderable { id: number; anchor: string | null; created_at: string }
/**
 * Comments in reading order: those whose anchor is in the document by anchor position, then the
 * rest (made without editing rights, or whose text was deleted) oldest first.
 */
export function orderComments<T extends Orderable>(comments: readonly T[], order: readonly string[]): T[] {
  const index = new Map(order.map((id, i) => [id, i]))
  const rank = (c: T) => (c.anchor != null && index.has(c.anchor) ? index.get(c.anchor)! : Number.POSITIVE_INFINITY)
  return [...comments].sort((a, b) => rank(a) - rank(b) || a.created_at.localeCompare(b.created_at) || a.id - b.id)
}
/** True when the comment's anchor is present in the document. */
export const isAnchored = (c: Orderable, order: readonly string[]) => c.anchor != null && order.includes(c.anchor)

/** Selected text as a quote: whitespace collapsed, at most 500 characters. */
export function quoteOf(text: string): string {
  const q = text.replace(/\s+/g, ' ').trim()
  return q.length > MAX_QUOTE ? `${q.slice(0, MAX_QUOTE - 1)}…` : q
}

/** Ranges (from, to) covered by the anchor `id`, in document order. */
export function anchorRanges(doc: PMNode, id: string): { from: number; to: number }[] {
  const out: { from: number; to: number }[] = []
  doc.descendants((node, pos) => {
    if (!node.isText) return true
    if (!node.marks.some(m => m.type.name === COMMENT_ANCHOR && m.attrs.id === id)) return false
    const last = out[out.length - 1]
    if (last && last.to === pos) last.to = pos + node.nodeSize
    else out.push({ from: pos, to: pos + node.nodeSize })
    return false
  })
  return out
}

/** Transaction step: removes every mark of anchor `id`. */
export function removeAnchor(state: EditorState, id: string): Transaction | null {
  const type = state.schema.marks[COMMENT_ANCHOR]
  if (!type) return null
  const tr = state.tr
  state.doc.descendants((node, pos) => {
    if (!node.isText) return true
    const mark = node.marks.find(m => m.type === type && m.attrs.id === id)
    if (mark) tr.removeMark(pos, pos + node.nodeSize, mark)
    return false
  })
  return tr.steps.length ? tr : null
}

/** Selects the anchor's text (without focusing) and returns its first DOM element, if any. */
export function selectAnchor(view: EditorView, id: string): HTMLElement | null {
  const ranges = anchorRanges(view.state.doc, id)
  if (!ranges.length) return null
  const { from } = ranges[0]
  const { to } = ranges[ranges.length - 1]
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, from, to)).setMeta('addToHistory', false))
  return view.dom.querySelector<HTMLElement>(`[data-comment-id="${id}"]`)
}

/** Drops anchor marks from a slice (pasting copied text must not duplicate an anchor). */
export function stripAnchors(slice: Slice): Slice {
  const strip = (fragment: Fragment): Fragment => {
    const nodes: PMNode[] = []
    fragment.forEach(node => {
      if (node.isText) nodes.push(node.mark(node.marks.filter(m => m.type.name !== COMMENT_ANCHOR)))
      else nodes.push(node.copy(strip(node.content)))
    })
    return Fragment.fromArray(nodes)
  }
  return new Slice(strip(slice.content), slice.openStart, slice.openEnd)
}

// ---------- highlighting ----------

export const commentPluginKey = new PluginKey<DecorationSet>('commentAnchors')
export interface CommentHighlight { state: CommentState; active: string | null }

function decorations(doc: PMNode, highlight: CommentHighlight): DecorationSet {
  const decos: Decoration[] = []
  doc.descendants((node, pos) => {
    if (!node.isText) return true
    for (const mark of node.marks) {
      if (mark.type.name !== COMMENT_ANCHOR) continue
      const id = mark.attrs.id as string
      if (highlight.state[id] !== 'open') continue
      decos.push(Decoration.inline(pos, pos + node.nodeSize, { class: id === highlight.active ? 'comment-mark is-active' : 'comment-mark' }))
    }
    return false
  })
  return DecorationSet.create(doc, decos)
}

/**
 * Highlights open comments (active one stronger), keeps pasted text free of anchors. `get` is read
 * whenever the document changes or a transaction carries the `commentPluginKey` meta (dispatch one
 * after the comment state changes).
 */
export function commentPlugin(get: () => CommentHighlight) {
  return new Plugin<DecorationSet>({
    key: commentPluginKey,
    state: {
      init: (_, state) => decorations(state.doc, get()),
      apply: (tr, set) => (tr.docChanged || tr.getMeta(commentPluginKey) ? decorations(tr.doc, get()) : set),
    },
    props: {
      decorations(state) { return this.getState(state) },
      // A move (drag within the editor) keeps its anchors; copies and external pastes don't.
      transformPasted: (slice, view) => (view.dragging?.move ? slice : stripAnchors(slice)),
    },
  })
}

/** Applies the highlight to rendered read-only HTML (RichView). */
export function decorateAnchors(root: HTMLElement, highlight: CommentHighlight) {
  root.querySelectorAll<HTMLElement>('[data-comment-id]').forEach(el => {
    const id = el.dataset.commentId ?? ''
    const open = highlight.state[id] === 'open'
    el.classList.toggle('comment-mark', open)
    el.classList.toggle('is-active', open && id === highlight.active)
  })
}
