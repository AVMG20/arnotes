import { describe, expect, it } from 'vitest'
import { dropTrailingTag, extractTagChips, groupHits, hasMatch, searchQueryString, segmentsToMarked, suggestTags, trailingTag, type SearchHit } from './search'

const hit = (type: SearchHit['type'], id: number): SearchHit =>
  ({ type, id, title: '', title_segments: [], snippet_segments: [], updated_at: '', score: 1, typos: 0 })

describe('search helpers', () => {
  it('builds the query string', () => {
    expect(searchQueryString({ q: ' plumbing ' })).toBe('q=plumbing')
    expect(searchQueryString({ q: 'x', scope: 'note', projectId: 4, tags: ['sani', 'work/client'], exact: true, limit: 30 }))
      .toBe('q=x&types=note&project_id=4&tags=sani%2Cwork%2Fclient&fuzzy=off&limit=30')
    expect(searchQueryString({ q: '', scope: 'all', tags: ['a'] })).toBe('tags=a')
  })

  it('groups hits in order of their best hit', () => {
    const groups = groupHits([hit('project', 1), hit('task', 2), hit('project', 3), hit('note', 4)])
    expect(groups.map(g => [g.label, g.hits.map(h => h.id)])).toEqual([['Projects', [1, 3]], ['Tasks', [2]], ['Notes', [4]]])
  })

  it('turns finished #tags into chips and keeps the one being typed', () => {
    expect(extractTagChips('#Sani water ', [])).toEqual({ text: 'water ', chips: ['sani'] })
    expect(extractTagChips('pipes #work/ #sani', ['work'])).toEqual({ text: 'pipes #sani', chips: ['work'] })
    expect(extractTagChips('a#b c', [])).toEqual({ text: 'a#b c', chips: [] })
  })

  it('autocompletes the trailing tag', () => {
    expect(trailingTag('water #san')).toBe('san')
    expect(trailingTag('#')).toBe('')
    expect(trailingTag('water')).toBeNull()
    expect(suggestTags('san', ['home', 'sanitair', 'sanitairkamer', 'nosan'], ['sanitair'])).toEqual(['sanitairkamer', 'nosan'])
    expect(dropTrailingTag('water #san')).toBe('water ')
    expect(dropTrailingTag('#san')).toBe('')
  })

  it('converts segments', () => {
    const segs = [{ text: 'fix ', match: false }, { text: 'pipe', match: true }]
    expect(segmentsToMarked(segs)).toBe('fix \u0001pipe\u0002')
    expect(hasMatch(segs)).toBe(true)
    expect(hasMatch([segs[0]])).toBe(false)
  })
})
