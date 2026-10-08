import { describe, expect, it } from 'vitest'
import { replaceMediaSrcs } from './content'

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
