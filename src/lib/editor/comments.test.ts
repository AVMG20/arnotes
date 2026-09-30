import { describe, expect, it } from 'vitest'
import { EditorState } from '@tiptap/pm/state'
import { Slice } from '@tiptap/pm/model'
import { anchorOrder, anchorRanges, isAnchorId, isAnchored, newAnchorId, orderComments, quoteOf, removeAnchor, stripAnchors } from './comments'
import { fitToSchema, type JSONNode } from './content'
import { docToMarkdown } from './markdown'
import { schemaFor } from './schema'

const full = schemaFor('full')
const simple = schemaFor('simple')
const anchor = (id: unknown) => ({ type: 'commentAnchor', attrs: { id } })
const text = (t: string, marks?: JSONNode['marks']): JSONNode => (marks ? { type: 'text', text: t, marks } : { type: 'text', text: t })
const doc = (...paragraphs: JSONNode[][]): JSONNode => ({ type: 'doc', content: paragraphs.map(content => ({ type: 'paragraph', content })) })

describe('commentAnchor sanitizing', () => {
  it('keeps valid anchors in the full preset', () => {
    const fitted = fitToSchema(doc([text('a '), text('quoted', [{ type: 'bold' }, anchor('c_abc-123')])]), full)
    expect(fitted.content?.[0].content?.[1].marks).toEqual([{ type: 'bold' }, { type: 'commentAnchor', attrs: { id: 'c_abc-123' } }])
  })
  it('drops anchors with invalid ids, but keeps the text', () => {
    for (const bad of ['short', 'has space!', 'x'.repeat(41), '<script>', 42, null, undefined]) {
      const fitted = fitToSchema(doc([text('kept', [anchor(bad)])]), full)
      expect(fitted.content?.[0].content).toEqual([{ type: 'text', text: 'kept' }])
    }
  })
  it('keeps overlapping anchors, one per id', () => {
    const fitted = fitToSchema(doc([text('both', [anchor('first_1'), anchor('second_2'), anchor('first_1')])]), full)
    expect(fitted.content?.[0].content?.[0].marks).toEqual([anchor('first_1'), anchor('second_2')])
  })
  it('is not part of the simple preset', () => {
    const fitted = fitToSchema(doc([text('plain', [anchor('abcdef')])]), simple)
    expect(fitted.content?.[0].content).toEqual([{ type: 'text', text: 'plain' }])
  })
  it('makes valid ids', () => {
    const ids = new Set(Array.from({ length: 50 }, newAnchorId))
    expect(ids.size).toBe(50)
    for (const id of ids) expect(isAnchorId(id)).toBe(true)
  })
})

describe('comment ordering', () => {
  const d = doc([text('one', [anchor('bbbbbb')]), text(' two '), text('three', [anchor('aaaaaa')])], [text('four', [anchor('bbbbbb')]), text('five', [anchor('cccccc')])])
  it('lists anchors in document order, first occurrence wins', () => {
    expect(anchorOrder(d)).toEqual(['bbbbbb', 'aaaaaa', 'cccccc'])
    expect(anchorOrder(null)).toEqual([])
  })
  it('sorts anchored comments by position, the rest oldest first', () => {
    const c = (id: number, a: string | null, created: string) => ({ id, anchor: a, created_at: created })
    const comments = [
      c(1, null, '2026-09-30 10:00:03'),
      c(2, 'cccccc', '2026-09-30 10:00:00'),
      c(3, 'gone00', '2026-09-30 10:00:01'),
      c(4, 'bbbbbb', '2026-09-30 10:00:05'),
      c(5, 'aaaaaa', '2026-09-30 10:00:04'),
    ]
    const order = anchorOrder(d)
    expect(orderComments(comments, order).map(x => x.id)).toEqual([4, 5, 2, 3, 1])
    expect(comments.map(x => isAnchored(x, order))).toEqual([false, true, false, true, true])
  })
  it('quotes selections compactly', () => {
    expect(quoteOf('  two\n\n lines ')).toBe('two lines')
    expect(quoteOf('x'.repeat(600))).toHaveLength(500)
  })
})

describe('anchors in the editor state', () => {
  const state = () => EditorState.create({ schema: full, doc: full.nodeFromJSON(fitToSchema(doc([text('ab'), text('cd', [anchor('target')]), text('ef', [{ type: 'bold' }, anchor('target')]), text('gh', [anchor('other1')])]), full)) })
  it('finds the ranges of an anchor', () => {
    expect(anchorRanges(state().doc, 'target')).toEqual([{ from: 3, to: 7 }])
    expect(anchorRanges(state().doc, 'nope00')).toEqual([])
  })
  it('removes one anchor and nothing else', () => {
    const s = state()
    const tr = removeAnchor(s, 'target')!
    const json = tr.doc.toJSON() as JSONNode
    expect(anchorOrder(json)).toEqual(['other1'])
    expect(json.content?.[0].content?.find(n => n.text === 'ef')?.marks).toEqual([{ type: 'bold' }])
    expect(removeAnchor(s, 'nope00')).toBeNull()
  })
  it('strips anchors from pasted slices', () => {
    const s = state()
    const slice = s.doc.slice(1, 9)
    const stripped = stripAnchors(slice)
    expect(stripped).toBeInstanceOf(Slice)
    expect(anchorOrder({ type: 'doc', content: stripped.content.toJSON() as JSONNode[] })).toEqual([])
    expect(stripped.content.textBetween(0, stripped.content.size)).toBe('abcdefgh')
  })
})

describe('Markdown without anchors', () => {
  it('re-joins text split by an anchor', () => {
    const d = doc([text('hel', [{ type: 'bold' }]), text('lo', [{ type: 'bold' }, anchor('abcdef')]), text(' there', [anchor('abcdef')])])
    expect(docToMarkdown(d)).toBe('**hello** there')
  })
})
