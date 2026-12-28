// Markdown ↔ TipTap JSON without HTML in between. AI output and pasted Markdown are lexed by `marked`
// and turned straight into schema nodes, so untrusted text can only ever become nodes the editor
// knows (then `fitToSchema` checks attributes). Never render marked's HTML.
import { Marked, type Token, type Tokens } from 'marked'
import type { JSONMark, JSONNode } from './content'

// `==text==` highlight (Obsidian/Typora), which marked has no syntax for.
const lexer = new Marked({
  gfm: true,
  breaks: true,
  extensions: [{
    name: 'highlight',
    level: 'inline',
    start: (src: string) => src.indexOf('=='),
    tokenizer(src: string) {
      const match = /^==(?=\S)([^\n]*?\S)==/.exec(src)
      if (!match) return undefined
      return { type: 'highlight', raw: match[0], text: match[1], tokens: this.lexer.inlineTokens(match[1]) }
    },
  }],
})

const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ', '#39': "'" }
function decodeEntities(text: string) {
  return text.replace(/&(#x?[0-9a-f]+|[a-z]+|#39);/gi, (whole, name: string) => {
    const lower = name.toLowerCase()
    if (lower in ENTITIES) return ENTITIES[lower]
    if (lower.startsWith('#x')) { const n = parseInt(lower.slice(2), 16); return Number.isFinite(n) && n > 0 && n < 0x110000 ? String.fromCodePoint(n) : whole }
    if (lower.startsWith('#')) { const n = parseInt(lower.slice(1), 10); return Number.isFinite(n) && n > 0 && n < 0x110000 ? String.fromCodePoint(n) : whole }
    return whole
  })
}

type Inline = JSONNode
const withMark = (marks: JSONMark[], mark: JSONMark) => (marks.some(m => m.type === mark.type) ? marks : [...marks, mark])

function inlineNodes(tokens: Token[] | undefined, marks: JSONMark[] = []): Inline[] {
  const out: Inline[] = []
  const text = (value: string) => {
    if (!value) return
    out.push(marks.length ? { type: 'text', text: value, marks } : { type: 'text', text: value })
  }
  for (const token of tokens ?? []) {
    switch (token.type) {
      case 'text': {
        const t = token as Tokens.Text
        if (t.tokens?.length) out.push(...inlineNodes(t.tokens, marks))
        else text(decodeEntities(t.text))
        break
      }
      case 'escape': text((token as Tokens.Escape).text); break
      case 'strong': out.push(...inlineNodes((token as Tokens.Strong).tokens, withMark(marks, { type: 'bold' }))); break
      case 'em': out.push(...inlineNodes((token as Tokens.Em).tokens, withMark(marks, { type: 'italic' }))); break
      case 'del': out.push(...inlineNodes((token as Tokens.Del).tokens, withMark(marks, { type: 'strike' }))); break
      case 'highlight': out.push(...inlineNodes((token as Tokens.Generic).tokens, withMark(marks, { type: 'highlight' }))); break
      case 'codespan': {
        const value = (token as Tokens.Codespan).text // verbatim: entities mean nothing in code
        // Marks that can't go with `code` are settled by `fitToSchema` (content.ts `cleanMarks`).
        if (value) out.push({ type: 'text', text: value, marks: withMark(marks, { type: 'code' }) })
        break
      }
      case 'link': {
        const t = token as Tokens.Link
        out.push(...inlineNodes(t.tokens, withMark(marks, { type: 'link', attrs: { href: t.href } })))
        break
      }
      case 'image': {
        const t = token as Tokens.Image
        out.push({ type: 'image', attrs: { src: t.href, alt: t.text || null } })
        break
      }
      case 'br': out.push({ type: 'hardBreak' }); break
      case 'html': {
        const raw = (token as Tokens.HTML).text
        if (/^<br\s*\/?>$/i.test(raw.trim())) out.push({ type: 'hardBreak' })
        // Other inline HTML (<b>, <span>…) is dropped; its inner text arrives as separate text tokens.
        break
      }
      case 'checkbox': break
      default: {
        const t = token as Tokens.Generic
        if (t.tokens?.length) out.push(...inlineNodes(t.tokens, marks))
        else if (typeof t.text === 'string') text(decodeEntities(t.text))
      }
    }
  }
  return out
}

/** Inline nodes as paragraphs; images (blocks in our schema) split the paragraph around them. */
function paragraphs(inline: Inline[]): JSONNode[] {
  const out: JSONNode[] = []
  let run: Inline[] = []
  const flush = () => {
    // Trim hard breaks at the edges (a trailing "  " line end, or an image on its own line).
    while (run[0]?.type === 'hardBreak') run.shift()
    while (run[run.length - 1]?.type === 'hardBreak') run.pop()
    if (run.length) out.push({ type: 'paragraph', content: run })
    run = []
  }
  for (const node of inline) {
    if (node.type === 'image') { flush(); out.push(node) } else run.push(node)
  }
  flush()
  return out
}

function listItem(item: Tokens.ListItem, task: boolean): JSONNode {
  const content = blocks(item.tokens)
  if (content[0]?.type !== 'paragraph') content.unshift({ type: 'paragraph' })
  return task ? { type: 'taskItem', attrs: { checked: !!item.checked }, content } : { type: 'listItem', content }
}

function tableCell(cell: Tokens.TableCell, header: boolean): JSONNode {
  const content = paragraphs(inlineNodes(cell.tokens))
  return { type: header ? 'tableHeader' : 'tableCell', content: content.length ? content : [{ type: 'paragraph' }] }
}

function blocks(tokens: Token[] | undefined): JSONNode[] {
  const out: JSONNode[] = []
  for (const token of tokens ?? []) {
    switch (token.type) {
      case 'space': case 'def': case 'checkbox': break
      case 'heading': {
        const t = token as Tokens.Heading
        const content = inlineNodes(t.tokens).filter(n => n.type !== 'image')
        out.push({ type: 'heading', attrs: { level: Math.min(3, Math.max(1, t.depth)) }, ...(content.length ? { content } : {}) })
        break
      }
      case 'paragraph': out.push(...paragraphs(inlineNodes((token as Tokens.Paragraph).tokens))); break
      case 'text': {
        const t = token as Tokens.Text
        out.push(...paragraphs(t.tokens ? inlineNodes(t.tokens) : inlineNodes([{ type: 'text', raw: t.text, text: t.text } as Tokens.Text])))
        break
      }
      case 'code': {
        const t = token as Tokens.Code
        const language = (t.lang ?? '').trim().split(/\s+/)[0] || null
        out.push({ type: 'codeBlock', attrs: { language }, ...(t.text ? { content: [{ type: 'text', text: t.text }] } : {}) })
        break
      }
      case 'hr': out.push({ type: 'horizontalRule' }); break
      case 'blockquote': {
        const content = blocks((token as Tokens.Blockquote).tokens)
        out.push({ type: 'blockquote', content: content.length ? content : [{ type: 'paragraph' }] })
        break
      }
      case 'list': {
        const t = token as Tokens.List
        if (!t.items.length) break
        const task = t.items.every(i => i.task)
        const items = t.items.map(i => listItem(i, task))
        if (task) out.push({ type: 'taskList', content: items })
        else if (t.ordered) {
          const start = typeof t.start === 'number' ? t.start : 1
          out.push({ type: 'orderedList', ...(start !== 1 ? { attrs: { start } } : {}), content: items })
        } else out.push({ type: 'bulletList', content: items })
        break
      }
      case 'table': {
        const t = token as Tokens.Table
        const rows: JSONNode[] = [{ type: 'tableRow', content: t.header.map(c => tableCell(c, true)) }]
        for (const row of t.rows) rows.push({ type: 'tableRow', content: row.map(c => tableCell(c, false)) })
        out.push({ type: 'table', content: rows })
        break
      }
      case 'html': {
        // Raw HTML blocks are shown as their text, never interpreted.
        const text = (token as Tokens.HTML).text.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim()
        if (text) out.push({ type: 'paragraph', content: [{ type: 'text', text: decodeEntities(text) }] })
        break
      }
      default: {
        const t = token as Tokens.Generic
        if (t.tokens?.length) out.push(...paragraphs(inlineNodes(t.tokens)))
      }
    }
  }
  return out
}

/** Markdown → TipTap JSON doc (not yet fitted to a schema; run `fitToSchema` before inserting). */
export function markdownToDoc(markdown: string): JSONNode {
  const source = markdown.replace(/\r\n?/g, '\n')
  const content = blocks(lexer.lexer(source))
  return { type: 'doc', content: content.length ? content : [{ type: 'paragraph' }] }
}

// ---------- detection (smart paste) ----------
const MARKDOWN_SIGNALS: RegExp[] = [
  /^#{1,6}\s+\S/m, // heading
  /^\s*[-*+]\s+\S/m, // bullet (and task) list
  /^\s*\d+[.)]\s+\S/m, // numbered list
  /^>\s?\S/m, // quote
  /^(```|~~~)/m, // fence
  /^\s*([-*_])(\s*\1){2,}\s*$/m, // rule
  /^\|.+\|\s*\n\|?\s*:?-{2,}/m, // table
  /\*\*[^*\n]+\*\*/, // bold
  /(^|[^\w*/])\*\w(?:[^*\n]*\w)?\*(?![\w*/])/, // *italic*: word chars just inside the stars (not `3 * 4 * 5` or `src/*/x` globs; `_x_` is too common in identifiers)
  /~~[^~\n]+~~/, // strike
  /==[^=\n]+==/, // highlight
  /`[^`\n]+`/, // code
  /\[[^\]\n]+\]\([^)\s]+\)/, // link
]
export const looksLikeMarkdown = (text: string) => MARKDOWN_SIGNALS.some(signal => signal.test(text))

// ---------- JSON → Markdown (AI input, copy as Markdown) ----------
/** Characters that would read as inline Markdown. `_` inside a word is plain (`snake_case`, URLs), a single `~` too. */
const escapeText = (text: string) => text
  .replace(/[\\`*[\]<>]|==|(?<![\p{L}\p{N}])_|_(?![\p{L}\p{N}])|&(?=#?\w+;)|~(?=[^]*~)|(?<=~[^]*)~/gu, '\\$&')
/** Line starts of a paragraph that would read as a heading, list, rule or underlined heading. */
const escapeLineStarts = (text: string) => text
  .replace(/^(\s*)(#{1,6}(?=\s|$)|[-+](?=\s|$)|-(?=[-\s]*$)|=(?==*\s*$))/gm, '$1\\$2')
  .replace(/^(\s*\d{1,9})([.)])(?=\s|$)/gm, '$1\\$2')
/** A link target: as is, or in `<…>` when a space or an unbalanced bracket would end it early. */
function target(url: unknown): string {
  const href = String(url ?? '')
  const balanced = (href.match(/\(/g)?.length ?? 0) === (href.match(/\)/g)?.length ?? 0)
  return balanced && !/\s/.test(href) ? href : `<${href.replace(/[<>\n]/g, encodeURIComponent)}>`
}
/** Backticks for a code span / fence around `text`: one more than its longest run, at least `min`. */
const ticks = (text: string, min: number) => '`'.repeat(Math.max(min, ...(text.match(/`+/g) ?? []).map(run => run.length + 1)))

/**
 * Comment anchors (`commentAnchor` marks) are not Markdown: drop them and re-join the text they
 * split, so an anchor inside a bold word doesn't produce `**hel****lo**`.
 */
function withoutAnchors(nodes: JSONNode[] | undefined): JSONNode[] {
  const out: JSONNode[] = []
  for (const node of nodes ?? []) {
    if (node.type !== 'text') { out.push(node); continue }
    const marks = (node.marks ?? []).filter(m => m.type !== 'commentAnchor')
    const last = out[out.length - 1]
    if (last?.type === 'text' && JSON.stringify(last.marks ?? []) === JSON.stringify(marks)) {
      out[out.length - 1] = { ...last, text: (last.text ?? '') + (node.text ?? '') }
      continue
    }
    out.push(marks.length ? { ...node, marks } : { type: 'text', text: node.text })
  }
  return out
}

function inlineMarkdown(nodes: JSONNode[] | undefined): string {
  let out = ''
  // Text ending in `!` right before a link would turn the link into an image.
  const link = (label: string, url: unknown) => { out = `${out.replace(/!$/, '\\!')}[${label}](${target(url)})` }
  for (const node of withoutAnchors(nodes)) {
    if (node.type === 'hardBreak') { out += '  \n'; continue }
    if (node.type === 'mention') { out += `@${escapeText(String(node.attrs?.label ?? node.attrs?.id ?? ''))}`; continue }
    if (node.type === 'fileAttachment') { link(escapeText(String(node.attrs?.name ?? 'file')), node.attrs?.src); continue }
    if (node.type === 'image') { out += imageMarkdown(node); continue }
    if (node.type !== 'text') { out += inlineMarkdown(node.content); continue }
    const marks = node.marks ?? []
    const has = (type: string) => marks.some(m => m.type === type)
    const raw = node.text ?? ''
    if (has('code')) {
      const fence = ticks(raw, 1)
      const pad = /^`|`$/.test(raw) ? ' ' : ''
      out += `${fence}${pad}${raw}${pad}${fence}`
      continue
    }
    // Keep leading/trailing whitespace outside the markers (`** bold**` is not bold).
    const [, lead, body, trail] = /^(\s*)([\s\S]*?)(\s*)$/.exec(raw) ?? ['', '', raw, '']
    if (!body) { out += raw; continue }
    let s = has('strike') ? escapeText(body).replace(/(?<!\\)~/g, '\\~') : escapeText(body)
    if (has('highlight')) s = `==${s}==`
    if (has('strike')) s = `~~${s}~~`
    if (has('italic')) s = `*${s}*`
    if (has('bold')) s = `**${s}**`
    out += lead
    const linked = marks.find(m => m.type === 'link')
    if (linked) link(s, linked.attrs?.href)
    else out += s
    out += trail
  }
  return out
}

const imageMarkdown = (node: JSONNode) => `![${escapeText(String(node.attrs?.alt ?? ''))}](${target(node.attrs?.src)})`

const indent = (text: string, pad: string) => text.split('\n').map((line, i) => (i === 0 || !line ? line : pad + line)).join('\n')

/** `alt`: this list directly follows one it would merge with, so it gets the other marker. */
function blockMarkdown(node: JSONNode, tight = false, alt = false): string {
  switch (node.type) {
    case 'paragraph': return escapeLineStarts(inlineMarkdown(node.content))
    // A heading is one line.
    case 'heading': return `${'#'.repeat(Number(node.attrs?.level) || 1)} ${inlineMarkdown(node.content).replace(/\s*\n/g, ' ')}`
    case 'codeBlock': {
      const text = (node.content ?? []).map(c => c.text ?? '').join('')
      const fence = ticks(text, 3)
      return `${fence}${String(node.attrs?.language ?? '')}\n${text}\n${fence}`
    }
    case 'blockquote': return blocksMarkdown(node.content).split('\n').map(l => (l ? `> ${l}` : '>')).join('\n')
    case 'horizontalRule': return '---'
    case 'image': return imageMarkdown(node)
    case 'bulletList': case 'orderedList': case 'taskList': {
      const start = Number(node.attrs?.start) || 1
      return (node.content ?? []).map((item, i) => {
        const bullet = node.type === 'orderedList' ? `${start + i}${alt ? ')' : '.'} ` : alt ? '* ' : '- '
        const marker = node.type === 'taskList' ? `${bullet}[${item.attrs?.checked ? 'x' : ' '}] ` : bullet
        const body = blocksMarkdown(item.content, true)
        return marker + indent(body, ' '.repeat(node.type === 'taskList' ? 2 : marker.length))
      }).join('\n')
    }
    case 'table': {
      const rows = (node.content ?? []).map(row => (row.content ?? []).map(cell => blocksMarkdown(cell.content, true).replace(/\n+/g, ' ').replace(/\|/g, '\\|')))
      if (!rows.length) return ''
      const width = Math.max(...rows.map(r => r.length))
      const line = (cells: string[]) => `| ${Array.from({ length: width }, (_, i) => cells[i] ?? '').join(' | ')} |`
      return [line(rows[0]), line(Array.from({ length: width }, () => '---')), ...rows.slice(1).map(line)].join('\n')
    }
    default: return node.content ? blocksMarkdown(node.content, tight) : inlineMarkdown([node])
  }
}

function blocksMarkdown(nodes: JSONNode[] | undefined, tight = false): string {
  // Tight (list items, table cells): only a nested list or a code block may follow without a blank
  // line; anything else would run into the text before it.
  const listKind = (n: JSONNode | undefined) => (n?.type === 'orderedList' ? 'ordered' : n?.type === 'bulletList' || n?.type === 'taskList' ? 'bullet' : null)
  let alt = false
  return (nodes ?? []).map((n, i, all) => {
    const gap = !i ? '' : tight && /List$|^codeBlock$/.test(n.type) ? '\n' : '\n\n'
    alt = !alt && listKind(n) !== null && listKind(n) === listKind(all[i - 1])
    return gap + blockMarkdown(n, tight, alt)
  }).join('')
}

/** A JSON document (or fragment of blocks) as Markdown. */
export function docToMarkdown(doc: JSONNode | JSONNode[]): string {
  const nodes = Array.isArray(doc) ? doc : doc.type === 'doc' ? doc.content : [doc]
  const inlineOnly = (nodes ?? []).every(n => n.type === 'text' || n.type === 'mention' || n.type === 'hardBreak')
  return (inlineOnly ? inlineMarkdown(nodes) : blocksMarkdown(nodes)).trim()
}
