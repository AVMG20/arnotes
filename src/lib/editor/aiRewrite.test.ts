import { describe, expect, it } from 'vitest'
import { EditorState } from '@tiptap/pm/state'
import type { Node as PMNode } from '@tiptap/pm/model'
import { diffInto, restoreMentions, rewriteDoc, selectionSource } from './aiRewrite'
import { schemaFor } from './schema'

const schema = schemaFor('full')
const doc = (content: unknown[]) => schema.nodeFromJSON({ type: 'doc', content })
const p = (...content: unknown[]) => ({ type: 'paragraph', content: content.map(c => (typeof c === 'string' ? { type: 'text', text: c } : c)) })
const li = (text: string) => ({ type: 'listItem', content: [p(text)] })
/** Position right after the first occurrence of `text` + `offset` characters into it. */
function posOf(d: PMNode, text: string, offset = 0) {
  let found = -1
  d.descendants((node, pos) => {
    if (found < 0 && node.isText && node.text!.includes(text)) found = pos + node.text!.indexOf(text) + offset
    return found < 0
  })
  if (found < 0) throw new Error(`no ${text}`)
  return found
}
const texts = (d: PMNode) => { const out: string[] = []; d.descendants(n => { if (n.isTextblock) out.push(n.textContent); return true }); return out }

describe('selectionSource', () => {
  it('sends inline Markdown for a selection inside one textblock and keeps edge spaces', () => {
    const d = doc([p('Hello ', { type: 'text', text: 'wrld', marks: [{ type: 'bold' }] }, ' foo')])
    const from = posOf(d, 'wrld'), to = posOf(d, ' foo', 1)
    const s = selectionSource(d, from, to)!
    expect(s.inline).toBe(true)
    expect(s.markdown).toBe('**wrld**')
    expect(s.trail).toBe(' ')
    const out = rewriteDoc(s, '**world**')!
    expect(texts(out.doc)).toEqual(['Hello world foo'])
    expect(out.doc.firstChild!.child(1).marks.map(m => m.type.name)).toEqual(['bold'])
    expect(out.doc.textBetween(out.from, out.to)).toBe('world ')
  })

  it('rewrites a selection across list items in place (the list survives)', () => {
    const d = doc([p('Intro'), { type: 'bulletList', content: [li('fisrt item'), li('secnd item'), li('third')] }])
    const s = selectionSource(d, posOf(d, 'fisrt'), posOf(d, 'secnd item', 10))!
    expect(s.inline).toBe(false)
    expect(s.markdown).toBe('- fisrt item\n- secnd item')
    const out = rewriteDoc(s, '- First item\n- Second item')!
    expect(out.doc.child(1).type.name).toBe('bulletList')
    expect(texts(out.doc)).toEqual(['Intro', 'First item', 'Second item', 'third'])
  })

  it('handles paragraphs becoming a heading and partial Markdown without throwing', () => {
    const d = doc([p('one'), p('two'), p('three')])
    const s = selectionSource(d, 1, posOf(d, 'two', 3))!
    const out = rewriteDoc(s, '## One\n\nTwo')!
    expect(texts(out.doc)).toEqual(['One', 'Two', 'three'])
    for (const partial of ['-', '- ', '1.', '```', '| a |', '> ']) expect(() => rewriteDoc(s, partial)).not.toThrow()
  })

  it('keeps quotes and works on the whole document (select all)', () => {
    const d = doc([{ type: 'blockquote', content: [p('quoted one'), p('quoted two')] }, p('after')])
    const s = selectionSource(d, posOf(d, 'quoted one'), posOf(d, 'quoted two', 10))!
    expect(s.markdown.startsWith('> quoted one')).toBe(true)
    const out = rewriteDoc(s, '> Quoted one\n>\n> Quoted two')!
    expect(out.doc.firstChild!.type.name).toBe('blockquote')
    expect(texts(out.doc)).toEqual(['Quoted one', 'Quoted two', 'after'])
    const all = selectionSource(d, 0, d.content.size)!
    expect(texts(rewriteDoc(all, 'Just this')!.doc)).toEqual(['Just this'])
  })

  it('turns @Label back into the mention it was', () => {
    const mention = { type: 'mention', attrs: { id: '7', label: 'Olivia' } }
    const d = doc([p('ask ', mention, ' abuot it')])
    const s = selectionSource(d, 1, d.firstChild!.nodeSize - 1)!
    expect(s.markdown).toBe('ask @Olivia abuot it')
    const out = rewriteDoc(s, 'Ask @Olivia about it.')!
    const para = out.doc.firstChild!
    expect(para.childCount).toBe(3)
    expect(para.child(1).type.name).toBe('mention')
    expect(para.child(1).attrs.id).toBe('7')
    expect(restoreMentions([{ type: 'text', text: '@Olivia', marks: [{ type: 'code' }] }], s.mentions)[0].type).toBe('text')
  })

  it('ignores selections without text', () => {
    const d = doc([p('a'), p()])
    expect(selectionSource(d, 3, 4)).toBeNull()
    expect(selectionSource(d, 1, 1)).toBeNull()
  })
})

describe('diffInto', () => {
  it('turns the current document into the target with one small replace', () => {
    const a = doc([p('Hello world'), p('unchanged')])
    const b = doc([p('Hello brave new world'), p('unchanged')])
    const tr = EditorState.create({ doc: a }).tr
    const changed = diffInto(tr, b)!
    expect(tr.doc.eq(b)).toBe(true)
    expect(tr.steps.length).toBe(1)
    expect(b.textBetween(changed.from, changed.to)).toContain('brave new')
    expect(diffInto(EditorState.create({ doc: a }).tr, a)).toBeNull()
  })
})
