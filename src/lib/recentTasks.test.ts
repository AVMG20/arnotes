import { describe, expect, it } from 'vitest'
import { latestTasks, parseRecent, pushRecent } from './recentTasks'

describe('recent tasks', () => {
  it('moves the opened task to the front, without duplicates, capped', () => {
    expect(pushRecent([], 5)).toEqual([5])
    expect(pushRecent([1, 2, 3], 2)).toEqual([2, 1, 3])
    expect(pushRecent([1, 2, 3, 4, 5, 6], 7)).toEqual([7, 1, 2, 3, 4, 5])
    expect(pushRecent([1, 2, 3], 9, 2)).toEqual([9, 1])
  })
  it('parses the stored list defensively', () => {
    expect(parseRecent(null)).toEqual([])
    expect(parseRecent('nope')).toEqual([])
    expect(parseRecent('{"a":1}')).toEqual([])
    expect(parseRecent('[3, 3, "x", -1, 2.5, 4]')).toEqual([3, 4])
    expect(parseRecent('[1,2,3,4,5,6,7,8]')).toHaveLength(6)
  })
})

describe('latestTasks', () => {
  it('gives the newest n, ties in list order', () => {
    const t = (id: number, updated_at: string) => ({ id, updated_at })
    const list = [t(1, 'b'), t(2, 'd'), t(3, 'a'), t(4, 'd'), t(5, 'c')]
    expect(latestTasks(list, 3).map(x => x.id)).toEqual([2, 4, 5])
    expect(latestTasks(list, 9).map(x => x.id)).toEqual([2, 4, 5, 1, 3])
  })
})
