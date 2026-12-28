import { describe, expect, it } from 'vitest'
import { docToMarkdown, looksLikeMarkdown, markdownToDoc } from './markdown'
import { fitToSchema, parseStored, plainText, toEditorDoc, type JSONNode } from './content'
import { schemaFor } from './schema'

const full = schemaFor('full')
const simple = schemaFor('simple')

describe('markdownToDoc', () => {
  it('converts headings, marks and links', () => {
    const doc = markdownToDoc('## Title\n\nSome **bold**, *it*, ~~gone~~, `code` and [a link](https://x.io) ==hi==')
    expect(doc.content?.[0]).toEqual({ type: 'heading', attrs: { level: 2 }, content: [{ type: 'text', text: 'Title' }] })
    const para = doc.content?.[1].content ?? []
    expect(para.find(n => n.text === 'bold')?.marks).toEqual([{ type: 'bold' }])
    expect(para.find(n => n.text === 'it')?.marks).toEqual([{ type: 'italic' }])
    expect(para.find(n => n.text === 'gone')?.marks).toEqual([{ type: 'strike' }])
    expect(para.find(n => n.text === 'code')?.marks).toEqual([{ type: 'code' }])
    expect(para.find(n => n.text === 'a link')?.marks).toEqual([{ type: 'link', attrs: { href: 'https://x.io' } }])
    expect(para.find(n => n.text === 'hi')?.marks).toEqual([{ type: 'highlight' }])
  })

  it('converts task lists, nested lists and ordered lists', () => {
    const doc = markdownToDoc('- [ ] one\n- [x] two\n  - nested\n\n3. a\n4. b')
    expect(doc.content?.[0].type).toBe('taskList')
    expect(doc.content?.[0].content?.map(i => i.attrs?.checked)).toEqual([false, true])
    expect(doc.content?.[0].content?.[1].content?.[1].type).toBe('bulletList')
    expect(doc.content?.[1]).toMatchObject({ type: 'orderedList', attrs: { start: 3 } })
  })

  it('converts code fences, quotes, rules and tables', () => {
    const doc = markdownToDoc('```ts\nconst a = 1 < 2\n```\n\n> quoted\n\n---\n\n| a | b |\n|---|---|\n| 1 | 2 |')
    expect(doc.content?.[0]).toEqual({ type: 'codeBlock', attrs: { language: 'ts' }, content: [{ type: 'text', text: 'const a = 1 < 2' }] })
    expect(doc.content?.[1].type).toBe('blockquote')
    expect(doc.content?.[2].type).toBe('horizontalRule')
    const table = doc.content?.[3]
    expect(table?.type).toBe('table')
    expect(table?.content?.[0].content?.[0].type).toBe('tableHeader')
    expect(table?.content?.[1].content?.[1].content?.[0].content?.[0].text).toBe('2')
  })

  it('never produces HTML: raw HTML becomes text or disappears', () => {
    const doc = markdownToDoc('<img src=x onerror=alert(1)>\n\nhi <script>alert(1)</script> there')
    const json = JSON.stringify(doc)
    expect(json).not.toContain('onerror')
    expect(json).not.toContain('<script')
    expect(plainText(doc)).toContain('hi')
  })

  it('drops unsafe links and images when fitted to the schema', () => {
    const doc = fitToSchema(markdownToDoc('[x](javascript:alert(1)) ![p](https://evil.com/a.png) ![ok](/api/attachments/1)'), full)
    const json = JSON.stringify(doc)
    expect(json).not.toContain('javascript')
    expect(json).not.toContain('evil.com')
    expect(doc.content?.some(n => n.type === 'image' && n.attrs?.src === '/api/attachments/1')).toBe(true)
  })

  it('treats single newlines as line breaks and decodes entities', () => {
    const doc = markdownToDoc('a &amp; b\nnext')
    expect(doc.content?.[0].content).toEqual([{ type: 'text', text: 'a & b' }, { type: 'hardBreak' }, { type: 'text', text: 'next' }])
  })
})

describe('docToMarkdown', () => {
  it('round-trips the common blocks', () => {
    const md = '## Plan\n\n- [ ] ship **it**\n- [x] test\n\n1. one\n2. two\n\n> note\n\n```js\nx()\n```'
    expect(docToMarkdown(markdownToDoc(md))).toBe(md)
  })
  it('renders mentions and tables', () => {
    const doc: JSONNode = { type: 'doc', content: [{ type: 'paragraph', content: [{ type: 'mention', attrs: { id: '1', label: 'Ann' } }, { type: 'text', text: ' hi' }] }] }
    expect(docToMarkdown(doc)).toBe('@Ann hi')
    expect(docToMarkdown(markdownToDoc('| a | b |\n|---|---|\n| 1 | 2 |'))).toBe('| a | b |\n| --- | --- |\n| 1 | 2 |')
  })
})

describe('Markdown round trip', () => {
  const t = (text: string, ...marks: string[]) => ({ type: 'text', text, ...(marks.length ? { marks: marks.map(type => ({ type })) } : {}) })
  const link = (text: string, href: string) => ({ type: 'text', text, marks: [{ type: 'link', attrs: { href } }] })
  const p = (...content: JSONNode[]): JSONNode => ({ type: 'paragraph', content })
  const br = { type: 'hardBreak' }
  const li = (...content: JSONNode[]): JSONNode => ({ type: 'listItem', content })
  const task = (...content: JSONNode[]): JSONNode => ({ type: 'taskItem', attrs: { checked: true }, content })
  const cases: [string, JSONNode[]][] = [
    ['text that looks like a list', [p(t('- not a list')), p(t('1. not a list')), p(t('+ x'))]],
    ['text that looks like a heading or rule', [p(t('# no heading')), p(t('---')), p(t('a'), br, t('---')), p(t('a'), br, t('='))]],
    ['entities and tildes', [p(t('a &amp; b &lt;')), p(t('a ~b~ c')), p(t('&lt;div&gt;', 'code'))]],
    ['underscores in words and URLs', [p(t('snake_case_name and _x_'))]],
    ['backticks in code', [p(t('`a', 'code')), p(t('a``b', 'code'))]],
    ['fences in code blocks', [{ type: 'codeBlock', attrs: { language: null }, content: [t('a\n```\nb\n~~~\nc')] }]],
    ['link targets and file names', [p(link('l', 'https://x.io/a b')), p(link('l', 'https://x.io/a)b')), p(t('wow!'), link('l', 'https://x.io'))]],
    ['several paragraphs in a list item', [{ type: 'bulletList', content: [li(p(t('one')), p(t('two'))), li(p(t('three')), { type: 'bulletList', content: [li(p(t('four')))] }, p(t('five')))] }]],
    ['a checklist right after a bulleted list', [{ type: 'bulletList', content: [li(p(t('a')))] }, { type: 'taskList', content: [task(p(t('b')))] }]],
  ]
  /** An escaped character comes back as a text node of its own; the same marks make it one text. */
  const joined = (node: JSONNode): JSONNode => ({ ...node, ...(node.content ? { content: node.content.map(joined).reduce<JSONNode[]>((out, n) => {
    const last = out.at(-1)
    if (n.type === 'text' && last?.type === 'text' && JSON.stringify(last.marks) === JSON.stringify(n.marks)) last.text! += n.text
    else out.push(n)
    return out
  }, []) } : {}) })
  it.each(cases)('keeps %s', (_, content) => {
    const doc = fitToSchema({ type: 'doc', content }, full)
    expect(joined(fitToSchema(markdownToDoc(docToMarkdown(doc)), full))).toEqual(doc)
  })
  it('leaves words with underscores readable', () => {
    expect(docToMarkdown([p(t('see https://x.io/a_b and snake_case'))])).toBe('see https://x.io/a_b and snake_case')
  })
  it('writes a heading on one line', () => {
    expect(docToMarkdown([{ type: 'heading', attrs: { level: 1 }, content: [t('a'), br, t('b')] }])).toBe('# a b')
  })
})

describe('looksLikeMarkdown', () => {
  it('spots Markdown source but not prose', () => {
    expect(looksLikeMarkdown('# Title\ntext')).toBe(true)
    expect(looksLikeMarkdown('- a\n- b')).toBe(true)
    expect(looksLikeMarkdown('Just a sentence, nothing more.')).toBe(false)
  })
})

describe('stored content', () => {
  it('reads legacy plain text as paragraphs', () => {
    expect(parseStored('line 1\nline 2')).toEqual({ legacy: 'line 1\nline 2' })
    expect(toEditorDoc('a\n\nb', simple)).toEqual({ type: 'doc', content: [
      { type: 'paragraph', content: [{ type: 'text', text: 'a' }] }, { type: 'paragraph' }, { type: 'paragraph', content: [{ type: 'text', text: 'b' }] },
    ] })
    expect(parseStored('')).toBeNull()
  })

  it('keeps mentions and checklists intact', () => {
    const stored: JSONNode = { type: 'doc', content: [
      { type: 'paragraph', content: [{ type: 'mention', attrs: { id: '4', label: 'Olivia' } }, { type: 'text', text: ' please check' }] },
      { type: 'taskList', content: [{ type: 'taskItem', attrs: { checked: true }, content: [{ type: 'paragraph', content: [{ type: 'text', text: 'done' }] }] }] },
    ] }
    expect(toEditorDoc(JSON.stringify(stored), simple)).toEqual(stored)
  })

  it('flattens nodes the preset does not know instead of losing the document', () => {
    const note = fitToSchema(markdownToDoc('| a | b |\n|---|---|\n| 1 | 2 |\n\n==marked== text'), simple)
    expect(note.content?.map(n => n.type)).toEqual(['paragraph', 'paragraph', 'paragraph', 'paragraph', 'paragraph'])
    expect(JSON.stringify(note)).not.toContain('highlight')
    expect(plainText(note)).toContain('marked text')
  })

  it('drops unknown marks, bad attributes and empty text', () => {
    const doc = fitToSchema({ type: 'doc', content: [
      { type: 'heading', attrs: { level: 9 }, content: [{ type: 'text', text: 'H', marks: [{ type: 'evil' }, { type: 'link', attrs: { href: 'javascript:x' } }] }, { type: 'text', text: '' }] },
      { type: 'image', attrs: { src: 'https://evil.com/x.png' } },
      { type: 'paragraph', content: [{ type: 'fileAttachment', attrs: { src: '/api/attachments/2', name: 'a.pdf', size: '12' } }] },
    ] }, full)
    expect(doc.content?.[0]).toEqual({ type: 'heading', attrs: { level: 3 }, content: [{ type: 'text', text: 'H' }] })
    expect(doc.content?.[1].content?.[0]).toEqual({ type: 'fileAttachment', attrs: { src: '/api/attachments/2', name: 'a.pdf', mime: '', size: 12 } })
    expect(doc.content).toHaveLength(2)
  })

  it('keeps the formatting of a document with a link or bold text around inline code', () => {
    // `code` excludes every other mark: one such text used to flatten the whole document to plain text.
    const doc = fitToSchema(markdownToDoc('# Title\n\n- see [`fn()`](https://x.io)\n- **`b`**'), full)
    expect(doc.content?.map(n => n.type)).toEqual(['heading', 'bulletList'])
    const texts = doc.content![1].content!.map(item => item.content![0].content!.at(-1))
    expect(texts).toEqual([{ type: 'text', text: 'fn()', marks: [{ type: 'link', attrs: { href: 'https://x.io' } }] }, { type: 'text', text: 'b', marks: [{ type: 'code' }] }])
  })

  it('turns only the block that cannot be repaired into text', () => {
    const doc = fitToSchema({ type: 'doc', content: [
      { type: 'heading', attrs: { level: 1 }, content: [{ type: 'text', text: 'H' }] },
      { type: 'table', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'not a row' }] }] },
      { type: 'image', attrs: { src: '/api/attachments/1' } },
    ] }, full)
    expect(doc.content?.map(n => n.type)).toEqual(['heading', 'paragraph', 'image'])
    expect(plainText(doc)).toContain('not a row')
  })

  it('wraps stray inline content and fixes list structure', () => {
    const doc = fitToSchema({ type: 'doc', content: [
      { type: 'text', text: 'loose' },
      { type: 'bulletList', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'item' }] }] },
    ] }, simple)
    expect(doc.content?.[0]).toEqual({ type: 'paragraph', content: [{ type: 'text', text: 'loose' }] })
    expect(doc.content?.[1].content?.[0].type).toBe('listItem')
  })
})
