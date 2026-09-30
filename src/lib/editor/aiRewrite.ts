// In-place AI rewrite of a selection ("Improve"), ProseMirror side. No Vue in here.
//   selectionMarkdown  what is sent: the selected inline content (one textblock) or the selected
//                      blocks as Markdown (lists, headings, quotes… survive the round trip)
//   rewriteDoc         the original document with the selection replaced by (partial) Markdown
//   diffTransaction    the smallest replace step turning the current document into a target one
//   aiPendingPlugin    decorations while streaming (shimmering region, freshly arrived text fading
//                      in, AI-icon "writing" marker), the document lock and Esc
import { Fragment, Slice, type Node as PMNode } from '@tiptap/pm/model'
import { Plugin, PluginKey, type EditorState, type Transaction } from '@tiptap/pm/state'
import { Transform } from '@tiptap/pm/transform'
import { Decoration, DecorationSet } from '@tiptap/pm/view'
import type { JSONNode } from './content'
import { docToMarkdown } from './markdown'
import { markdownNodes } from './plugins'

export interface RewriteSource {
  doc: PMNode
  from: number
  to: number
  /** The selection lies inside one textblock: the result replaces inline content only. */
  inline: boolean
  /** Open depth of the selection including the containers it was wrapped in (lists, quotes). */
  openStart: number
  openEnd: number
  /** Whitespace at the selection's edges (kept: models trim it). */
  lead: string
  trail: string
  /** Mentions in the selection by label (`@Label` in the result becomes a mention again). */
  mentions: Map<string, Record<string, unknown>>
  markdown: string
}

/** Containers a multi-block selection is wrapped back into, so its Markdown keeps the list / quote. */
const WRAPPERS = new Set(['bulletList', 'orderedList', 'taskList', 'listItem', 'taskItem', 'blockquote'])

/** What an Improve request works on; null when the selection has no text. */
export function selectionSource(doc: PMNode, from: number, to: number): RewriteSource | null {
  if (from >= to) return null
  const $from = doc.resolve(from)
  const $to = doc.resolve(to)
  const inline = $from.sameParent($to) && $from.parent.isTextblock && $from.parent.type.name !== 'codeBlock'
  const slice = doc.slice(from, to)
  const mentions = new Map<string, Record<string, unknown>>()
  slice.content.descendants(node => {
    if (node.type.name === 'mention' && node.attrs.label) mentions.set(String(node.attrs.label), { ...node.attrs })
    return true
  })
  const text = doc.textBetween(from, to, '\n', ' ')
  if (!text.trim()) return null
  let json = inline
    ? [{ type: 'paragraph', content: ($from.parent.slice($from.parentOffset, $to.parentOffset).content.toJSON() ?? []) as JSONNode[] }]
    : (slice.content.toJSON() ?? []) as JSONNode[]
  // A slice across list items holds bare items: wrap them in their list (and outer lists / quotes).
  let wrap = 0
  if (!inline) {
    for (let depth = $from.sharedDepth(to); depth > 0 && WRAPPERS.has($from.node(depth).type.name); depth--, wrap++) {
      const node = $from.node(depth)
      json = [{ type: node.type.name, attrs: { ...node.attrs }, content: json }]
    }
  }
  const markdown = docToMarkdown(json).trim()
  if (!markdown) return null
  return {
    doc, from, to, inline, openStart: slice.openStart + wrap, openEnd: slice.openEnd + wrap,
    lead: inline ? (/^\s+/.exec(text)?.[0] ?? '') : '', trail: inline ? (/\s+$/.exec(text)?.[0] ?? '') : '',
    mentions, markdown,
  }
}

/** Re-creates mention nodes for `@Label` texts that were mentions in the selection. */
export function restoreMentions(nodes: JSONNode[], mentions: Map<string, Record<string, unknown>>): JSONNode[] {
  if (!mentions.size) return nodes
  const labels = [...mentions.keys()].sort((a, b) => b.length - a.length).map(l => l.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
  const pattern = new RegExp(`@(${labels.join('|')})`, 'g')
  const visit = (node: JSONNode): JSONNode[] => {
    if (node.type === 'text' && node.text && !node.marks?.some(m => m.type === 'code' || m.type === 'link')) {
      const out: JSONNode[] = []
      let last = 0
      for (const match of node.text.matchAll(pattern)) {
        if (match.index > last) out.push({ ...node, text: node.text.slice(last, match.index) })
        out.push({ type: 'mention', attrs: mentions.get(match[1]) })
        last = match.index + match[0].length
      }
      if (!out.length) return [node]
      if (last < node.text.length) out.push({ ...node, text: node.text.slice(last) })
      return out
    }
    return node.content ? [{ ...node, content: node.content.flatMap(visit) }] : [node]
  }
  return nodes.flatMap(visit)
}

/** How many levels of `node`'s leading (or trailing) edge can be left open, up to `max`. */
function openDepth(node: PMNode | null, max: number, side: 'start' | 'end') {
  let depth = 0
  while (node && depth < max && !node.isLeaf) {
    depth++
    if (node.isTextblock) break
    node = side === 'start' ? node.firstChild : node.lastChild
  }
  return depth
}

/** The content that replaces the selection for a (possibly partial) Markdown result. */
export function resultSlice(source: RewriteSource, markdown: string): Slice {
  const schema = source.doc.type.schema // never another instance of the "same" schema: node types compare by identity
  const json = restoreMentions(markdownNodes(markdown, schema), source.mentions)
  const nodes = json.map(n => schema.nodeFromJSON(n))
  if (source.inline && nodes.length === 1 && nodes[0].isTextblock) {
    let content = nodes[0].content
    if (source.lead && content.size && !/^\s/.test(content.firstChild?.text ?? '')) content = Fragment.from(schema.text(source.lead)).append(content)
    if (source.trail && content.size && !/\s$/.test(content.lastChild?.text ?? '')) content = content.append(Fragment.from(schema.text(source.trail)))
    return new Slice(content, 0, 0)
  }
  if (!nodes.length) return Slice.empty
  const fragment = Fragment.fromArray(nodes)
  const openStart = source.inline ? openDepth(fragment.firstChild, source.doc.resolve(source.from).depth, 'start') : openDepth(fragment.firstChild, source.openStart, 'start')
  const openEnd = source.inline ? openDepth(fragment.lastChild, source.doc.resolve(source.to).depth, 'end') : openDepth(fragment.lastChild, source.openEnd, 'end')
  return new Slice(fragment, openStart, openEnd)
}

/** The original document with the selection replaced; `from`/`to` = the new content's range. */
export function rewriteDoc(source: RewriteSource, markdown: string): { doc: PMNode; from: number; to: number } | null {
  try {
    const tr = new Transform(source.doc).replace(source.from, source.to, resultSlice(source, markdown))
    tr.doc.check()
    return { doc: tr.doc, from: tr.mapping.map(source.from, -1), to: tr.mapping.map(source.to, 1) }
  } catch {
    return null // partial Markdown that doesn't fit (yet)
  }
}

/** Adds the smallest replace turning `tr.doc` into `target`; the changed range in `target`, or null if equal. */
export function diffInto(tr: Transaction, target: PMNode): { from: number; to: number } | null {
  const current = tr.doc
  const start = current.content.findDiffStart(target.content)
  if (start == null) return null
  const end = current.content.findDiffEnd(target.content) ?? { a: current.content.size, b: target.content.size }
  let { a: endA, b: endB } = end
  const overlap = start - Math.min(endA, endB)
  if (overlap > 0) { endA += overlap; endB += overlap }
  tr.replace(start, endA, target.slice(start, endB))
  if (!tr.doc.eq(target)) {
    // Should not happen; fall back to replacing the whole content.
    tr.replaceWith(0, tr.doc.content.size, target.content)
  }
  return { from: start, to: endB }
}

// ---------- pending state: decorations, lock, Esc ----------
export interface AiPending {
  from: number
  to: number
  /** performance.now() at start: keeps the shimmer's phase when spans are re-rendered. */
  started: number
  /** Recently arrived text (fades in). */
  fresh: { from: number; to: number; at: number }[]
}

export const aiPendingKey = new PluginKey<AiPending | null>('aiPending')
/** Meta on the rewrite's own transactions (let through the lock). */
export const AI_TR = 'aiRewrite'
const FADE_MS = 700

function writingMarker() {
  const el = document.createElement('span')
  el.className = 'ai-writing'
  el.contentEditable = 'false'
  el.setAttribute('aria-hidden', 'true')
  // The AI icon (lucide "sparkles") instead of a label; the dots say it's still writing.
  const svg = 'http://www.w3.org/2000/svg'
  const icon = document.createElementNS(svg, 'svg')
  for (const [k, v] of Object.entries({ viewBox: '0 0 24 24', width: '11', height: '11', fill: 'none', stroke: 'currentColor', 'stroke-width': '2', 'stroke-linecap': 'round', 'stroke-linejoin': 'round' })) icon.setAttribute(k, v)
  for (const d of ['M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z', 'M20 2v4', 'M22 4h-4']) {
    const path = document.createElementNS(svg, 'path')
    path.setAttribute('d', d)
    icon.append(path)
  }
  el.append(icon)
  for (let i = 0; i < 3; i++) {
    const dot = document.createElement('i')
    dot.style.setProperty('--ai-dot', String(i))
    el.append(dot)
  }
  return el
}

export function setAiPending(tr: Transaction, pending: AiPending | null) {
  return tr.setMeta(aiPendingKey, { pending }).setMeta(AI_TR, true).setMeta('addToHistory', false)
}
export const aiPendingOf = (state: EditorState) => aiPendingKey.getState(state) ?? null

/**
 * While a rewrite streams: decorations, only the rewrite's own transactions may change the
 * document (typing, paste, undo, remote updates wait), and Esc calls `onCancel`.
 */
export function aiPendingPlugin(onCancel: () => void) {
  return new Plugin<AiPending | null>({
    key: aiPendingKey,
    state: {
      init: () => null,
      apply(tr, value) {
        const meta = tr.getMeta(aiPendingKey) as { pending: AiPending | null } | undefined
        if (meta) return meta.pending
        if (!value || !tr.docChanged) return value
        return { ...value, from: tr.mapping.map(value.from, -1), to: tr.mapping.map(value.to, 1), fresh: [] }
      },
    },
    filterTransaction(tr, state) {
      return !tr.docChanged || !aiPendingKey.getState(state) || !!tr.getMeta(AI_TR)
    },
    props: {
      decorations(state) {
        const pending = aiPendingKey.getState(state)
        if (!pending) return null
        const now = performance.now()
        const size = state.doc.content.size
        const clamp = (n: number) => Math.max(0, Math.min(n, size))
        const decorations: Decoration[] = []
        const from = clamp(pending.from), to = clamp(pending.to)
        if (to > from) decorations.push(Decoration.inline(from, to, { class: 'ai-pending', style: `--ai-t:-${Math.round(now - pending.started)}ms` }))
        for (const f of pending.fresh) {
          const age = now - f.at
          const a = clamp(f.from), b = clamp(f.to)
          if (age < FADE_MS && b > a) decorations.push(Decoration.inline(a, b, { class: 'ai-fresh', style: `--ai-f:-${Math.round(age)}ms` }))
        }
        decorations.push(Decoration.widget(to, writingMarker, { key: 'ai-writing', side: 1, ignoreSelection: true }))
        return DecorationSet.create(state.doc, decorations)
      },
      handleKeyDown(view, event) {
        if (!aiPendingKey.getState(view.state)) return false
        if (event.key === 'Escape') { event.stopPropagation(); onCancel(); return true }
        return false
      },
      attributes(state): Record<string, string> {
        return aiPendingKey.getState(state) ? { 'aria-busy': 'true', class: 'is-ai-writing' } : {}
      },
    },
  })
}
