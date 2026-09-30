import { describe, expect, it } from 'vitest'
import { EditorState, TextSelection } from '@tiptap/pm/state'
import type { Node as PMNode } from '@tiptap/pm/model'
import { SmartPaste } from './plugins'
import { looksLikeMarkdown } from './markdown'
import { schemaFor } from './schema'
import type { JSONNode } from './content'

/*
 * Runs the real SmartPaste plugin against a real ProseMirror state (no DOM): the clipboard is a
 * fake `{files, getData}`, the view only needs `state`, `dispatch` and `input`.
 */
const schema = schemaFor('full')

interface Result { handled: boolean; doc: JSONNode; state: EditorState }
type PasteHandler = { props: { handlePaste: (view: unknown, event: unknown) => boolean } }

function paste(text: string, opts: { html?: string; shift?: boolean; start?: JSONNode; select?: (doc: PMNode) => [number, number] } = {}): Result {
  const plugin = (SmartPaste.config.addProseMirrorPlugins as unknown as (this: unknown) => PasteHandler[])
    .call({ editor: { chain: () => { throw new Error('link path not expected here') } } })[0]
  let state = EditorState.create({ schema, doc: schema.nodeFromJSON(opts.start ?? { type: 'doc', content: [{ type: 'paragraph' }] }) })
  if (opts.select) { const [a, b] = opts.select(state.doc); state = state.apply(state.tr.setSelection(TextSelection.create(state.doc, a, b))) }
  else state = state.apply(state.tr.setSelection(TextSelection.atEnd(state.doc)))
  const view = {
    get state() { return state },
    dispatch(tr: Parameters<EditorState['apply']>[0]) { state = state.apply(tr) },
    input: { shiftKey: !!opts.shift },
  }
  const event = { clipboardData: { files: [], getData: (type: string) => (type === 'text/plain' ? text : type === 'text/html' ? opts.html ?? '' : '') } }
  const handled = plugin.props.handlePaste(view, event)
  return { handled, doc: state.doc.toJSON() as JSONNode, state }
}

const types = (doc: JSONNode) => (doc.content ?? []).map(n => n.type)
const first = (doc: JSONNode, type: string): JSONNode | undefined => {
  const walk = (n: JSONNode): JSONNode | undefined => (n.type === type ? n : (n.content ?? []).map(walk).find(Boolean))
  return walk(doc)
}
const textOf = (n: JSONNode | undefined): string => (n ? (n.text ?? '') + (n.content ?? []).map(textOf).join('') : '')
const marksOf = (doc: JSONNode, text: string) => {
  const walk = (n: JSONNode): JSONNode | undefined => (n.text === text ? n : (n.content ?? []).map(walk).find(Boolean))
  return walk(doc)?.marks?.map(m => m.type)
}

describe('smart paste: Markdown in plain text', () => {
  it('headings', () => {
    const r = paste('# One\n\n## Two\n\n### Three')
    expect(r.handled).toBe(true)
    expect(r.doc.content?.filter(n => n.type === 'heading').map(n => n.attrs?.level)).toEqual([1, 2, 3])
  })
  it('bold, italic, strike, inline code, highlight and links', () => {
    const r = paste('Some **bold** and *italic* and ~~gone~~ and `code` and ==hi== and [site](https://example.com)')
    expect(r.handled).toBe(true)
    expect(marksOf(r.doc, 'bold')).toEqual(['bold'])
    expect(marksOf(r.doc, 'italic')).toEqual(['italic'])
    expect(marksOf(r.doc, 'gone')).toEqual(['strike'])
    expect(marksOf(r.doc, 'code')).toEqual(['code'])
    expect(marksOf(r.doc, 'hi')).toEqual(['highlight'])
    expect(marksOf(r.doc, 'site')).toEqual(['link'])
  })
  it('code fences keep the language and the raw text', () => {
    const r = paste('```ts\nconst a = **1**\n# not a heading\n```')
    expect(types(r.doc)).toContain('codeBlock')
    const block = first(r.doc, 'codeBlock')!
    expect(block.attrs?.language).toBe('ts')
    expect(textOf(block)).toBe('const a = **1**\n# not a heading')
    expect(first(r.doc, 'heading')).toBeUndefined()
  })
  it('bullet, ordered and nested lists', () => {
    const r = paste('- a\n- b\n  - b1\n  - b2\n\n1. one\n2. two')
    const bullet = first(r.doc, 'bulletList')!
    expect(bullet.content).toHaveLength(2)
    expect(first(bullet.content![1], 'bulletList')?.content).toHaveLength(2)
    expect(first(r.doc, 'orderedList')?.content).toHaveLength(2)
  })
  it('task lists', () => {
    const r = paste('- [ ] todo\n- [x] done')
    const list = first(r.doc, 'taskList')!
    expect(list.content?.map(i => i.attrs?.checked)).toEqual([false, true])
  })
  it('blockquotes and horizontal rules', () => {
    const r = paste('> quoted\n\ntext\n\n---\n\nafter')
    expect(types(r.doc)).toEqual(expect.arrayContaining(['blockquote', 'horizontalRule']))
    expect(textOf(first(r.doc, 'blockquote'))).toBe('quoted')
  })
  it('images', () => {
    const r = paste('![logo](/api/note-attachments/1)\n\n- x')
    expect(first(r.doc, 'image')?.attrs).toMatchObject({ src: '/api/note-attachments/1', alt: 'logo' })
  })
  it('tables', () => {
    const r = paste('| a | b |\n|---|---|\n| 1 | 2 |')
    const table = first(r.doc, 'table')!
    expect(table.content).toHaveLength(2)
    expect(first(table, 'tableHeader')).toBeDefined()
    expect(textOf(table.content![1])).toBe('12')
  })
  it('CRLF line endings (Windows clipboard)', () => {
    const r = paste('# Title\r\n\r\n- a\r\n- b')
    expect(types(r.doc)).toEqual(expect.arrayContaining(['heading', 'bulletList']))
  })
  it('a single inline line pastes inline into the current paragraph', () => {
    const r = paste('**bold**', { start: { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'hi ' }] }] } })
    expect(r.handled).toBe(true)
    expect(r.doc.content).toHaveLength(1)
    expect(textOf(r.doc)).toBe('hi bold')
  })
  it('unsafe links and raw HTML never survive', () => {
    const r = paste('[x](javascript:alert(1)) **b** <script>alert(1)</script>')
    expect(JSON.stringify(r.doc)).not.toContain('javascript')
    expect(JSON.stringify(r.doc)).not.toContain('<script')
  })
})

describe('smart paste: when it does NOT convert', () => {
  it('plain prose is left to the browser', () => {
    expect(paste('Just a sentence, nothing special.').handled).toBe(false)
    expect(paste('Two lines\nof plain text').handled).toBe(false)
  })
  it('Shift+paste (plain) skips conversion', () => {
    expect(paste('# Title\n- a', { shift: true }).handled).toBe(false)
  })
  it('HTML copied from a web page goes the HTML route', () => {
    const html = '<h2>Title</h2><p>Some <strong>bold</strong> text</p>'
    expect(paste('Title\nSome bold text', { html }).handled).toBe(false)
    // even when the plain-text flavour happens to look like Markdown
    expect(paste('# Title\n**bold**', { html }).handled).toBe(false)
  })
  it('HTML without semantic tags (a plain span wrapper) still allows Markdown conversion', () => {
    expect(paste('# Title\n\n- a', { html: '<meta charset="utf-8"><span>x</span>' }).handled).toBe(true)
  })
  it('code block: pasted Markdown stays raw text', () => {
    const start: JSONNode = { type: 'doc', content: [{ type: 'codeBlock', attrs: { language: null } }] }
    const r = paste('# Title\n- a\n**b**', { start })
    expect(r.handled).toBe(true)
    expect(types(r.doc)).toEqual(['codeBlock'])
    expect(textOf(r.doc)).toBe('# Title\n- a\n**b**')
  })
  it('replaces the selection when pasting Markdown over it', () => {
    const start: JSONNode = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'old text' }] }] }
    const r = paste('# New\n\n- a', { start, select: () => [1, 9] })
    expect(textOf(r.doc)).not.toContain('old')
    expect(types(r.doc)).toEqual(expect.arrayContaining(['heading', 'bulletList']))
  })
})

describe('looksLikeMarkdown heuristic', () => {
  it.each([
    ['# Heading'], ['- item'], ['* item'], ['+ item'], ['1. item'], ['2) item'], ['> quote'], ['```js\nx\n```'], ['~~~\nx\n~~~'], ['---'], ['***'],
    ['| a | b |\n|---|---|'], ['**bold**'], ['~~s~~'], ['==h=='], ['`code`'], ['[a](https://x.io)'], ['- [ ] task'],
  ])('%j is Markdown', text => expect(looksLikeMarkdown(text)).toBe(true))
  it.each([
    ['plain sentence'], ['a - b'], ['3 * 4 = 12'], ['#hashtag and #another'], ['snake_case_name'], ['email@example.com'], ['https://example.com/path'],
    ['5 > 3 is true'], ['Price: $5 [approx]'],
  ])('%j is not Markdown', text => expect(looksLikeMarkdown(text)).toBe(false))
  it('*italic* alone is a trigger (it used to paste as literal asterisks); `_x_` and spaced asterisks are not', () => {
    expect(looksLikeMarkdown('some *italic* word')).toBe(true)
    expect(looksLikeMarkdown('*x*')).toBe(true)
    expect(looksLikeMarkdown('3 * 4 * 5')).toBe(false)
    expect(looksLikeMarkdown('a_b_c and _x_')).toBe(false)
    expect(looksLikeMarkdown('glob *.ts and *.js files')).toBe(false)
    expect(looksLikeMarkdown('src/*/index.ts or lib/*/x')).toBe(false)
    expect(looksLikeMarkdown('*emphasised text*, then more')).toBe(true)
  })
  it('pasting prose with *italic* converts it', () => {
    const r = paste('an *emphasised* word')
    expect(r.handled).toBe(true)
    expect(marksOf(r.doc, 'emphasised')).toEqual(['italic'])
    expect(textOf(r.doc)).toBe('an emphasised word')
  })
})
