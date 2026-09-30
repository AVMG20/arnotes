import type { ProjectPref } from '@/lib/types'

/** The sidebar's two project lists, top to bottom (project ids). */
export interface SidebarLayout { favorites: number[]; others: number[] }
export type SidebarList = keyof SidebarLayout

/**
 * Splits `projects` (default order = creation order) into the favourites and the other projects
 * using the user's saved prefs: saved places first (by `position`), projects without a saved place
 * after them in default order. Prefs of projects that are not in `projects` are ignored.
 */
export function sidebarLayout(projects: { id: number }[], prefs: ProjectPref[] | undefined): SidebarLayout {
  const byProject = new Map((prefs ?? []).map(p => [p.project_id, p]))
  const defaultIndex = new Map(projects.map((p, i) => [p.id, i]))
  const rank = (id: number) => byProject.get(id)?.position ?? Number.MAX_SAFE_INTEGER
  const order = (a: number, b: number) => rank(a) - rank(b) || defaultIndex.get(a)! - defaultIndex.get(b)!
  const ids = projects.map(p => p.id)
  return {
    favorites: ids.filter(id => byProject.get(id)?.favorite).sort(order),
    others: ids.filter(id => !byProject.get(id)?.favorite).sort(order),
  }
}

/** The prefs a layout stands for (what the server stores): position = index inside its list. */
export function layoutPrefs(layout: SidebarLayout): ProjectPref[] {
  return [
    ...layout.favorites.map((project_id, position) => ({ project_id, favorite: true, position })),
    ...layout.others.map((project_id, position) => ({ project_id, favorite: false, position })),
  ]
}

/**
 * Moves project `id` into list `to`, in front of `beforeId` (`null` = at the end). Works inside a
 * list and between the two (which favourites / un-favourites it). An unknown `beforeId` means the
 * end; dropping a project onto itself does nothing. Returns the same object when nothing changes.
 */
export function moveProject(layout: SidebarLayout, id: number, to: SidebarList, beforeId: number | null): SidebarLayout {
  if (beforeId === id || (!layout.favorites.includes(id) && !layout.others.includes(id))) return layout
  const next: SidebarLayout = { favorites: layout.favorites.filter(p => p !== id), others: layout.others.filter(p => p !== id) }
  const at = beforeId == null ? -1 : next[to].indexOf(beforeId)
  next[to].splice(at < 0 ? next[to].length : at, 0, id)
  return sameLayout(layout, next) ? layout : next
}

/** Favourite <-> not: a new favourite goes to the end of the favourites, an un-favourited project to the top of the others. */
export function toggleFavorite(layout: SidebarLayout, id: number): SidebarLayout {
  const favorite = layout.favorites.includes(id)
  return favorite ? moveProject(layout, id, 'others', layout.others[0] ?? null) : moveProject(layout, id, 'favorites', null)
}

export function sameLayout(a: SidebarLayout, b: SidebarLayout): boolean {
  const same = (x: number[], y: number[]) => x.length === y.length && x.every((v, i) => v === y[i])
  return same(a.favorites, b.favorites) && same(a.others, b.others)
}
