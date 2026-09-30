// Read-only rendering: JSON → ProseMirror nodes (via the preset schema) → DOM through the schema's own
// `renderHTML`. No HTML strings are ever parsed, so stored content cannot inject markup.
import { DOMSerializer, type Schema } from '@tiptap/pm/model'
import type { JSONNode } from './content'
import { languagesLoaded, lowlight } from './highlight'
import { findTags } from './tags'

type Hast = { type: string; value?: string; tagName?: string; properties?: { className?: string[] | string }; children?: Hast[] }

function hastToDom(node: Hast, doc: Document): globalThis.Node | null {
  if (node.type === 'text') return doc.createTextNode(node.value ?? '')
  if (node.type !== 'element' && node.type !== 'root') return null
  const el = node.type === 'root' ? doc.createDocumentFragment() : doc.createElement('span')
  const cls = node.properties?.className
  if (el instanceof HTMLElement && cls) el.className = (Array.isArray(cls) ? cls : [cls]).filter(c => /^hljs-[\w-]+$/.test(c) || /^[\w-]+_$/.test(c)).join(' ')
  for (const child of node.children ?? []) {
    const dom = hastToDom(child, doc)
    if (dom) el.appendChild(dom)
  }
  return el
}

/** Syntax-highlights `<pre><code>` blocks in place (grammars must be loaded; see `loadLanguages`). */
export function highlightCodeBlocks(root: HTMLElement) {
  if (!languagesLoaded()) return
  for (const code of root.querySelectorAll<HTMLElement>('pre > code')) {
    const lang = /language-([\w+#.-]+)/.exec(code.className)?.[1]
    const text = code.textContent ?? ''
    if (!text) continue
    try {
      const tree = lang && lowlight.registered(lang) ? lowlight.highlight(lang, text) : lowlight.highlightAuto(text)
      const dom = hastToDom(tree as unknown as Hast, root.ownerDocument)
      if (dom) code.replaceChildren(dom)
      code.classList.add('hljs')
    } catch { /* leave it plain */ }
  }
}

/** Wraps `#tags` in text nodes (outside code) with `<span class="tag">`. */
export function decorateTags(root: HTMLElement) {
  const walker = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: n => (n.parentElement?.closest('code, pre, a, .mention') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
  })
  const targets: Text[] = []
  while (walker.nextNode()) if ((walker.currentNode as Text).data.includes('#')) targets.push(walker.currentNode as Text)
  for (const text of targets) {
    const matches = findTags(text.data)
    if (!matches.length) continue
    const frag = root.ownerDocument.createDocumentFragment()
    let last = 0
    for (const m of matches) {
      if (m.from > last) frag.appendChild(root.ownerDocument.createTextNode(text.data.slice(last, m.from)))
      const span = root.ownerDocument.createElement('span')
      span.className = 'tag'
      span.dataset.tag = m.tag
      span.textContent = text.data.slice(m.from, m.to)
      frag.appendChild(span)
      last = m.to
    }
    if (last < text.data.length) frag.appendChild(root.ownerDocument.createTextNode(text.data.slice(last)))
    text.replaceWith(frag)
  }
}

/** Renders a (fitted) JSON doc into `target`, replacing its children. */
export function renderDoc(target: HTMLElement, doc: JSONNode, schema: Schema, options: { tags?: boolean; meId?: string | number | null } = {}) {
  const node = schema.nodeFromJSON(doc)
  const fragment = DOMSerializer.fromSchema(schema).serializeFragment(node.content, { document: target.ownerDocument })
  const holder = target.ownerDocument.createElement('div')
  holder.appendChild(fragment)
  holder.querySelectorAll<HTMLInputElement>('input[type="checkbox"]').forEach(input => { input.disabled = true; input.tabIndex = -1 })
  if (options.meId != null) holder.querySelectorAll<HTMLElement>('.mention').forEach(el => el.classList.toggle('mention-me', el.dataset.id === String(options.meId)))
  highlightCodeBlocks(holder)
  if (options.tags !== false) decorateTags(holder)
  target.replaceChildren(...holder.childNodes)
}
