import { describe, expect, it } from 'vitest'
import { replaceMediaSrcs, serializeDoc, singleLine, stripTags } from './content'
import { schemaFor } from './schema'

const doc = (...content: unknown[]) => JSON.stringify({ type: 'doc', content })
const img = (src: string) => ({ type: 'image', attrs: { src, alt: 'a' } })
const para = (text: string) => ({ type: 'paragraph', content: [{ type: 'text', text }] })

describe('replaceMediaSrcs', () => {
  it('swaps and drops media srcs', () => {
    const value = doc(para('hi'), img('blob:x'), { type: 'paragraph', content: [{ type: 'fileAttachment', attrs: { src: 'blob:y', name: 'f' } }] })
    const out = replaceMediaSrcs(value, src => (src === 'blob:x' ? '/api/attachments/1' : null))
    expect(JSON.parse(out).content).toEqual([para('hi'), img('/api/attachments/1'), { type: 'paragraph', content: [] }])
  })
  it('returns empty when only dropped media remain', () => {
    expect(replaceMediaSrcs(doc(img('blob:x'), { type: 'paragraph' }), () => null)).toBe('')
  })
  it('leaves legacy text alone', () => {
    expect(replaceMediaSrcs('plain', () => null)).toBe('plain')
  })
})

describe('stripTags', () => {
  it('drops HTML tags from legacy text and keeps other angle brackets', () => {
    expect(stripTags('<p class="x">Hi <b>there</b></p>')).toBe('Hi  there')
    expect(stripTags('if a < b && c > d use Vec<String>, List<T>')).toBe('if a < b && c > d use Vec<String>, List<T>')
  })
})

describe('what the server accepts', () => {
  it('escapes DEL and C1 controls in stored documents', () => {
    const json = { type: 'doc', content: [para('a\u0092b\u007fc')] }
    const value = serializeDoc(schemaFor('simple').nodeFromJSON(json))
    expect(value).not.toMatch(/[\u007f-\u009f]/)
    expect(JSON.parse(value)).toEqual(json)
  })
  it('makes a pasted title one line of at most the allowed length', () => {
    expect(singleLine('Two\r\nlines\tand a tab', 200)).toBe('Two lines and a tab')
    expect(singleLine('x'.repeat(300), 200)).toHaveLength(200)
    expect(singleLine(`${'x'.repeat(199)}😀😀`, 200)).toBe(`${'x'.repeat(199)}😀`)
  })
})
