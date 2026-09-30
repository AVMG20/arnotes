import { describe, expect, it } from 'vitest'
import { extractTags, findTags, rankTags, tagQueryAt } from './tags'

describe('tags', () => {
  it('finds tags at start, after spaces and punctuation', () => {
    expect(extractTags('#Design review (#ux, #ux) and #q3-plan/draft')).toEqual(['design', 'ux', 'q3-plan/draft'])
  })
  it('supports unicode letters and digits', () => {
    expect(extractTags('Notities #überblick #日本 #2026')).toEqual(['überblick', '日本', '2026'])
  })
  it('ignores URL anchors, entities and words with #', () => {
    expect(extractTags('see https://x.io/page#anchor and a#b and &#39; and ##double and /#path')).toEqual([])
  })
  it('trims trailing dashes and slashes like the server', () => {
    expect(findTags('#done- and #work/')).toEqual([
      { tag: 'done', from: 0, to: 5 },
      { tag: 'work', from: 11, to: 16 },
    ])
  })
  it('caps tag length at 63 characters', () => {
    const [m] = findTags(`#${'a'.repeat(80)}`)
    expect(m.tag).toHaveLength(63)
  })
  it('reports positions of the #', () => {
    expect(findTags('x #one two #two')).toEqual([
      { tag: 'one', from: 2, to: 6 },
      { tag: 'two', from: 11, to: 15 },
    ])
  })
  it('detects the tag being typed', () => {
    expect(tagQueryAt('hello #wor')).toEqual({ query: 'wor', offset: 6 })
    expect(tagQueryAt('#a')).toEqual({ query: 'a', offset: 0 })
    expect(tagQueryAt('hello #')).toBeNull()
    expect(tagQueryAt('hello #tag ')).toBeNull()
    expect(tagQueryAt('url/#x')).toBeNull()
  })
  it('ranks prefix matches before substring matches', () => {
    expect(rankTags(['design', 'redesign', 'Deploy', '#dev'], 'de')).toEqual(['design', 'deploy', 'dev', 'redesign'])
  })
})
