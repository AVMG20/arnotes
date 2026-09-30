import { describe, expect, it } from 'vitest'
import { layoutPrefs, moveProject, sameLayout, sidebarLayout, toggleFavorite, type SidebarLayout } from './sidebarOrder'

const projects = [1, 2, 3, 4, 5].map(id => ({ id }))
const pref = (project_id: number, favorite: boolean, position: number | null) => ({ project_id, favorite, position })

describe('sidebarLayout', () => {
  it('defaults to creation order without favourites', () => {
    expect(sidebarLayout(projects, undefined)).toEqual({ favorites: [], others: [1, 2, 3, 4, 5] })
    expect(sidebarLayout(projects, [])).toEqual({ favorites: [], others: [1, 2, 3, 4, 5] })
  })

  it('applies saved favourites and positions', () => {
    const prefs = [pref(4, true, 0), pref(2, true, 1), pref(5, false, 0), pref(1, false, 1)]
    expect(sidebarLayout(projects, prefs)).toEqual({ favorites: [4, 2], others: [5, 1, 3] })
  })

  it('puts projects without a saved place after the placed ones, in default order', () => {
    const prefs = [pref(3, false, 0), pref(5, false, 1)]
    expect(sidebarLayout(projects, prefs).others).toEqual([3, 5, 1, 2, 4])
    expect(sidebarLayout(projects, [pref(2, false, null)]).others).toEqual([1, 2, 3, 4, 5]) // null position = unplaced
  })

  it('ignores prefs of unknown projects and breaks position ties by default order', () => {
    const prefs = [pref(99, true, 0), pref(3, false, 0), pref(2, false, 0)]
    expect(sidebarLayout(projects, prefs)).toEqual({ favorites: [], others: [2, 3, 1, 4, 5] })
  })
})

describe('moveProject', () => {
  const layout: SidebarLayout = { favorites: [4, 2], others: [1, 3, 5] }

  it('reorders inside a list', () => {
    expect(moveProject(layout, 5, 'others', 1)).toEqual({ favorites: [4, 2], others: [5, 1, 3] })
    expect(moveProject(layout, 1, 'others', null)).toEqual({ favorites: [4, 2], others: [3, 5, 1] })
    expect(moveProject(layout, 2, 'favorites', 4)).toEqual({ favorites: [2, 4], others: [1, 3, 5] })
  })

  it('favourites and un-favourites by moving between the lists', () => {
    expect(moveProject(layout, 3, 'favorites', 2)).toEqual({ favorites: [4, 3, 2], others: [1, 5] })
    expect(moveProject(layout, 3, 'favorites', null)).toEqual({ favorites: [4, 2, 3], others: [1, 5] })
    expect(moveProject(layout, 4, 'others', 3)).toEqual({ favorites: [2], others: [1, 4, 3, 5] })
    expect(moveProject({ favorites: [], others: [1, 2] }, 2, 'favorites', null)).toEqual({ favorites: [2], others: [1] })
    expect(moveProject({ favorites: [7], others: [] }, 7, 'others', null)).toEqual({ favorites: [], others: [7] })
  })

  it('returns the same object when nothing moves', () => {
    expect(moveProject(layout, 1, 'others', 3)).toBe(layout) // already right before 3
    expect(moveProject(layout, 5, 'others', null)).toBe(layout) // already last
    expect(moveProject(layout, 1, 'others', 1)).toBe(layout) // onto itself
    expect(moveProject(layout, 99, 'favorites', null)).toBe(layout) // unknown project
  })

  it('treats an unknown target as the end and never mutates the input', () => {
    const before = JSON.stringify(layout)
    expect(moveProject(layout, 1, 'favorites', 99)).toEqual({ favorites: [4, 2, 1], others: [3, 5] })
    expect(JSON.stringify(layout)).toBe(before)
  })
})

describe('toggleFavorite', () => {
  const layout: SidebarLayout = { favorites: [4], others: [1, 2] }
  it('appends a new favourite and puts an un-favourited project on top of the others', () => {
    expect(toggleFavorite(layout, 2)).toEqual({ favorites: [4, 2], others: [1] })
    expect(toggleFavorite(layout, 4)).toEqual({ favorites: [], others: [4, 1, 2] })
    expect(toggleFavorite({ favorites: [4], others: [] }, 4)).toEqual({ favorites: [], others: [4] })
  })
})

describe('layoutPrefs / sameLayout', () => {
  it('numbers each list from 0 and round-trips through sidebarLayout', () => {
    const layout: SidebarLayout = { favorites: [3, 1], others: [5, 2, 4] }
    const prefs = layoutPrefs(layout)
    expect(prefs).toEqual([pref(3, true, 0), pref(1, true, 1), pref(5, false, 0), pref(2, false, 1), pref(4, false, 2)])
    expect(sidebarLayout(projects, prefs)).toEqual(layout)
  })
  it('compares lists in order', () => {
    expect(sameLayout({ favorites: [1], others: [2, 3] }, { favorites: [1], others: [2, 3] })).toBe(true)
    expect(sameLayout({ favorites: [1], others: [2, 3] }, { favorites: [1], others: [3, 2] })).toBe(false)
    expect(sameLayout({ favorites: [1], others: [] }, { favorites: [], others: [1] })).toBe(false)
  })
})
