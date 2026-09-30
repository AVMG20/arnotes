import { describe, expect, it } from 'vitest'
import { docToText, textToDoc } from './docText'

describe('docText', () => {
  it('round-trips plain text through a TipTap document', () => {
    const doc = textToDoc('first line\n\nsecond line')
    expect(JSON.parse(doc).content).toHaveLength(3)
    expect(docToText(doc)).toBe('first line\n\nsecond line')
    expect(textToDoc('  \n ')).toBe('')
    expect(docToText('')).toBe('')
  })

  it('renders lists, checklists and mentions as text', () => {
    const doc = JSON.stringify({ type: 'doc', content: [
      { type: 'bulletList', content: [{ type: 'listItem', content: [{ type: 'paragraph', content: [{ type: 'text', text: 'one' }] }] }] },
      { type: 'taskList', content: [{ type: 'taskItem', attrs: { checked: true }, content: [{ type: 'paragraph', content: [{ type: 'text', text: 'done' }] }] }] },
      { type: 'paragraph', content: [{ type: 'mention', attrs: { id: '3', label: 'Ann' } }, { type: 'text', text: ' hi' }] },
    ] })
    expect(docToText(doc)).toBe('- one\n[x] done\n@Ann hi')
  })

  it('falls back to stripped text for legacy HTML descriptions', () => {
    expect(docToText('<p>Hello <b>world</b></p>')).toBe('Hello world')
  })
})
