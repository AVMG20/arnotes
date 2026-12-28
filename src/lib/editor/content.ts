// Stored rich text ↔ editor documents. Storage format (docs/NOTES_SPEC.md §1): a TipTap JSON string,
// '' when empty, legacy plain text accepted. Everything that enters an editor or a read-only view goes
// through `fitToSchema`, so unknown nodes/marks never blank a document and unsafe attributes never render.
// Types only from ProseMirror: the app shell imports this module, the editor itself loads lazily.
import type { MarkType, Node as PMNode, NodeType, Schema } from '@tiptap/pm/model'
import { safeLinkHref, safeMediaSrc } from './urls'

export interface JSONMark { type: string; attrs?: Record<string, unknown> }
export interface JSONNode {
  type: string
  text?: string
  attrs?: Record<string, unknown>
  marks?: JSONMark[]
  content?: JSONNode[]
}

export const HIGHLIGHT_COLORS = [
  { id: 'yellow', label: 'Yellow' },
  { id: 'green', label: 'Green' },
  { id: 'blue', label: 'Blue' },
  { id: 'purple', label: 'Purple' },
  { id: 'pink', label: 'Pink' },
  { id: 'red', label: 'Red' },
] as const
export type HighlightColor = typeof HIGHLIGHT_COLORS[number]['id']
const HIGHLIGHT_IDS = new Set<string>(HIGHLIGHT_COLORS.map(c => c.id))
export const isHighlightColor = (value: unknown): value is HighlightColor => typeof value === 'string' && HIGHLIGHT_IDS.has(value)

/** The inline comment anchor mark (lib/editor/comments.ts). */
export const COMMENT_ANCHOR = 'commentAnchor'
const ANCHOR_ID = /^[A-Za-z0-9_-]{6,40}$/
export const isAnchorId = (value: unknown): value is string => typeof value === 'string' && ANCHOR_ID.test(value)

/**
 * An editor document as stored. `JSON.stringify` leaves DEL and the C1 controls (U+007F–U+009F, common
 * in text pasted from PDFs and old mail) as they are and the server refuses text holding them, so
 * every save of that document would fail: they are written as `\u00xx`, which reads back the same.
 */
export const serializeDoc = (doc: PMNode) =>
  // eslint-disable-next-line no-control-regex
  JSON.stringify(doc.toJSON()).replace(/[\u007f-\u009f]/g, c => `\\u00${c.charCodeAt(0).toString(16)}`)

/** A title as the server accepts it: control characters (a pasted line break) become spaces, at most `max` characters. */
export function singleLine(text: string, max: number): string {
  // eslint-disable-next-line no-control-regex
  const line = text.replace(/[\u0000-\u001f\u007f-\u009f]+/g, ' ')
  return line.length > max ? Array.from(line).slice(0, max).join('') : line
}

/** Plain text → one paragraph per line (how legacy descriptions/comments were written). */
export function textToDoc(text: string): JSONNode {
  return {
    type: 'doc',
    content: text.split('\n').map(line => (line ? { type: 'paragraph', content: [{ type: 'text', text: line }] } : { type: 'paragraph' })),
  }
}

/** A stored value as a document, or `{legacy}` when it is not TipTap JSON. `null` for empty. */
export function parseStored(value: string | null | undefined): { doc: JSONNode } | { legacy: string } | null {
  if (!value) return null
  const trimmed = value.trimStart()
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(value) as JSONNode
      if (parsed && typeof parsed === 'object' && parsed.type === 'doc') return { doc: parsed }
    } catch { /* not JSON: legacy text that happens to start with "{" */ }
  }
  return { legacy: value }
}

/** Legacy text without the HTML tags some of it holds; other `<…>` (`a < b`, `Vec<String>`) is text. */
const HTML_TAG = /<\/?(?:p|br|div|span|b|i|u|s|em|strong|a|ul|ol|li|h[1-6]|blockquote|code|pre|hr|img)(?:\s+[\w-]+(?:=(?:"[^"]*"|'[^']*'|[^\s"'<>]+))?)*\s*\/?>/gi
export const stripTags = (text: string) => text.replace(HTML_TAG, ' ').trim()

/** What an editor loads: sanitized JSON for the given schema. */
export function toEditorDoc(value: string | null | undefined, schema: Schema): JSONNode {
  const stored = parseStored(value)
  if (!stored) return { type: 'doc', content: [{ type: 'paragraph' }] }
  return fitToSchema('doc' in stored ? stored.doc : textToDoc(stored.legacy), schema)
}

// ---------- attribute sanitizing ----------
const CODE_LANGUAGE = /^[a-z0-9_+#.-]{1,24}$/i
const clampInt = (value: unknown, min: number, max: number) => {
  const n = typeof value === 'number' ? value : typeof value === 'string' ? Number.parseInt(value, 10) : NaN
  return Number.isFinite(n) ? Math.min(max, Math.max(min, Math.round(n))) : null
}
const str = (value: unknown, max = 500) => (typeof value === 'string' ? value.slice(0, max) : value == null ? null : String(value).slice(0, max))

/** Sanitized attrs for a node, or null when the node must be dropped. */
function nodeAttrs(node: JSONNode): Record<string, unknown> | undefined | null {
  const a = node.attrs ?? {}
  switch (node.type) {
    case 'image': {
      const src = safeMediaSrc(a.src)
      if (!src) return null
      return { src, alt: str(a.alt) ?? null, title: str(a.title) ?? null, width: clampInt(a.width, 24, 4000) }
    }
    case 'fileAttachment': {
      const src = safeMediaSrc(a.src)
      if (!src) return null
      return { src, name: str(a.name, 255) || 'file', mime: str(a.mime, 120) ?? '', size: clampInt(a.size, 0, Number.MAX_SAFE_INTEGER) ?? 0 }
    }
    case 'heading': return { ...a, level: clampInt(a.level, 1, 3) ?? 3 }
    case 'codeBlock': return { language: typeof a.language === 'string' && CODE_LANGUAGE.test(a.language) ? a.language.toLowerCase() : null }
    case 'taskItem': return { checked: a.checked === true }
    case 'orderedList': return { ...a, start: clampInt(a.start, 0, 1_000_000) ?? 1 }
    case 'mention': return { id: str(a.id, 64), label: str(a.label, 200) }
    case 'tableCell': case 'tableHeader': {
      const colwidth = Array.isArray(a.colwidth) ? a.colwidth.map(w => clampInt(w, 24, 4000)).filter((w): w is number => w != null) : null
      return { colspan: clampInt(a.colspan, 1, 50) ?? 1, rowspan: clampInt(a.rowspan, 1, 200) ?? 1, colwidth: colwidth?.length ? colwidth : null }
    }
  }
  return node.attrs
}

function markAttrs(mark: JSONMark): Record<string, unknown> | undefined | null {
  if (mark.type === 'link') {
    const href = safeLinkHref(mark.attrs?.href)
    return href ? { href } : null
  }
  if (mark.type === 'highlight') return { color: isHighlightColor(mark.attrs?.color) && mark.attrs?.color !== 'yellow' ? mark.attrs?.color : null }
  if (mark.type === COMMENT_ANCHOR) return isAnchorId(mark.attrs?.id) ? { id: mark.attrs.id } : null
  return mark.attrs
}

// ---------- structural fitting ----------
function cleanMarks(marks: JSONMark[] | undefined, schema: Schema, parent: NodeType): JSONMark[] | undefined {
  if (!Array.isArray(marks) || !marks.length) return undefined
  const out: JSONMark[] = []
  for (const mark of marks) {
    const type: MarkType | undefined = typeof mark?.type === 'string' ? schema.marks[mark.type] : undefined
    if (!type || !parent.allowsMarkType(type)) continue
    const attrs = markAttrs(mark)
    if (attrs === null) continue
    // One mark per type, except comment anchors (overlapping comments), one per id.
    if (out.some(m => m.type === mark.type && (mark.type !== COMMENT_ANCHOR || m.attrs?.id === attrs?.id))) continue
    out.push(attrs ? { type: mark.type, attrs } : { type: mark.type })
  }
  // `code` goes with no other mark, and one text breaking that rule makes the whole document invalid:
  // code wins (as on the server, mcp/markdown.rs), except over a link, whose URL would be lost.
  if (out.length > 1 && out.some(m => m.type === 'code')) {
    return out.some(m => m.type === 'link') ? out.filter(m => m.type !== 'code') : [{ type: 'code' }]
  }
  return out.length ? out : undefined
}

/** Inline content for a textblock: text + known inline nodes; anything else is flattened to its inline leaves. */
function fitInline(nodes: JSONNode[] | undefined, schema: Schema, parent: NodeType, out: JSONNode[] = []): JSONNode[] {
  for (const node of nodes ?? []) {
    if (!node || typeof node !== 'object') continue
    if (node.type === 'text') {
      if (typeof node.text !== 'string' || !node.text) continue
      const marks = cleanMarks(node.marks, schema, parent)
      out.push(marks ? { type: 'text', text: node.text, marks } : { type: 'text', text: node.text })
      continue
    }
    const type = schema.nodes[node.type]
    if (type?.isInline && parent.contentMatch.matchType(type)) {
      const attrs = nodeAttrs(node)
      if (attrs === null) {
        if (node.type === 'fileAttachment' && typeof node.attrs?.name === 'string') out.push({ type: 'text', text: node.attrs.name })
        continue
      }
      out.push(attrs ? { type: node.type, attrs } : { type: node.type })
      continue
    }
    // A textblock (or unknown node) inside a textblock: keep its words, separated by a space.
    if (out.length && node.content?.length) out.push({ type: 'text', text: ' ' })
    fitInline(node.content, schema, parent, out)
  }
  return out
}

/** Block content for a container node: known blocks, inline runs wrapped in paragraphs, unknown nodes flattened. */
function fitBlocks(nodes: JSONNode[] | undefined, schema: Schema, parent: NodeType): JSONNode[] {
  const out: JSONNode[] = []
  let run: JSONNode[] = []
  const paragraph = schema.nodes.paragraph
  const flush = () => {
    if (!run.length) return
    const content = fitInline(run, schema, paragraph)
    out.push(content.length ? { type: 'paragraph', content } : { type: 'paragraph' })
    run = []
  }
  for (const node of nodes ?? []) {
    if (!node || typeof node !== 'object' || typeof node.type !== 'string') continue
    const type = schema.nodes[node.type]
    if (node.type === 'text' || type?.isInline) { run.push(node); continue }
    flush()
    if (!type || node.type === 'doc') {
      // Unknown container (e.g. a table in the simple preset): keep what is inside it.
      out.push(...fitBlocks(node.content, schema, parent))
      continue
    }
    const fitted = fitNode(node, schema)
    if (fitted) out.push(fitted)
  }
  flush()
  return out
}

function fitNode(node: JSONNode, schema: Schema): JSONNode | null {
  const type = schema.nodes[node.type]
  if (!type) return null
  const attrs = nodeAttrs(node)
  if (attrs === null) return null
  const result: JSONNode = { type: node.type }
  if (attrs && Object.keys(attrs).length) result.attrs = attrs
  if (type.isLeaf) return result
  if (type.isTextblock) {
    const content = fitInline(node.content, schema, type)
    if (content.length) result.content = content
    return result
  }
  let content = fitBlocks(node.content, schema, type)
  // Lists hold list items: wrap stray blocks so the list stays a list.
  const itemType = listItemTypeFor(node.type)
  if (itemType && schema.nodes[itemType]) {
    content = content.flatMap(child => {
      if (child.type === itemType) return [child]
      if (child.type === 'listItem' || child.type === 'taskItem') return [{ ...child, type: itemType, attrs: itemType === 'taskItem' ? { checked: child.attrs?.checked === true } : undefined }]
      return [{ type: itemType, ...(itemType === 'taskItem' ? { attrs: { checked: false } } : {}), content: [child] }]
    })
  }
  // List items and quotes must start with a paragraph.
  if ((node.type === 'listItem' || node.type === 'taskItem' || node.type === 'tableCell' || node.type === 'tableHeader' || node.type === 'blockquote')
    && content[0]?.type !== 'paragraph' && !(node.type === 'blockquote' && content.length)) content.unshift({ type: 'paragraph' })
  if (!content.length && type.contentMatch.defaultType) content.push({ type: type.contentMatch.defaultType.name })
  if (content.length) result.content = content
  return result
}

function listItemTypeFor(type: string) {
  if (type === 'bulletList' || type === 'orderedList') return 'listItem'
  if (type === 'taskList') return 'taskItem'
  return null
}

/**
 * The document reshaped to fit `schema`: unknown nodes are flattened, unknown marks dropped, unsafe
 * link/image/file URLs removed, attributes clamped. A block that still does not validate survives as
 * paragraphs of its plain text (the blocks around it stay as they are): content is never silently lost.
 */
export function fitToSchema(doc: JSONNode, schema: Schema): JSONNode {
  const content = fitBlocks(doc?.content, schema, schema.topNodeType).flatMap(block => {
    try {
      schema.nodeFromJSON(block).check()
      return [block]
    } catch {
      return textToDoc(plainText(block)).content!
    }
  })
  return { type: 'doc', content: content.length ? content : [{ type: 'paragraph' }] }
}

/** Plain text of a JSON document: blocks separated by newlines, mentions as `@label`. */
export function plainText(node: JSONNode | null | undefined): string {
  if (!node) return ''
  if (node.type === 'text') return node.text ?? ''
  if (node.type === 'mention') return `@${String(node.attrs?.label ?? node.attrs?.id ?? '')}`
  if (node.type === 'hardBreak') return '\n'
  if (node.type === 'fileAttachment') return String(node.attrs?.name ?? '')
  const children = (node.content ?? []).map(plainText)
  const inline = node.content?.every(c => c.type === 'text' || c.type === 'mention' || c.type === 'hardBreak' || c.type === 'fileAttachment')
  return children.join(inline ? '' : '\n')
}

/** True for '' and documents without any text or media. */
export function isEmptyDoc(doc: JSONNode | null | undefined): boolean {
  if (!doc) return true
  let empty = true
  const walk = (n: JSONNode) => {
    if (!empty) return
    if ((n.type === 'text' && n.text?.trim()) || ['image', 'fileAttachment', 'mention', 'horizontalRule', 'table', 'taskItem'].includes(n.type)) { empty = false; return }
    n.content?.forEach(walk)
  }
  walk(doc)
  return empty
}

/**
 * A stored value with every image / file chip src passed through `replace` (null drops the node);
 * '' when nothing is left. Used to swap the `blob:` srcs of files staged before their task existed.
 */
export function replaceMediaSrcs(value: string, replace: (src: string) => string | null): string {
  const stored = parseStored(value)
  if (!stored || !('doc' in stored)) return value
  const walk = (n: JSONNode): JSONNode | null => {
    if (n.type === 'image' || n.type === 'fileAttachment') {
      const src = typeof n.attrs?.src === 'string' ? replace(n.attrs.src) : null
      return src ? { ...n, attrs: { ...n.attrs, src } } : null
    }
    return n.content ? { ...n, content: n.content.map(walk).filter((c): c is JSONNode => c !== null) } : n
  }
  const doc = walk(stored.doc)!
  return isEmptyDoc(doc) ? '' : JSON.stringify(doc)
}
