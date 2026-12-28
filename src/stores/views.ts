import { computed, ref, toRaw } from 'vue'
import { toast } from 'vue-sonner'
import { del, post, put } from '@/lib/api'
import type { Filters, GroupBy, SavedView, SavedViewConfig, ViewKind } from '@/lib/types'
import { activeProjectId, canAdminProject, canEditProject, data, filters, groupBy, me, openProject, route } from '@/stores/workspace'
import { onServerEvent } from '@/stores/realtime'

/*
 * Saved views (server: views.rs). A view stores layout + groupBy + the whole `filters` object
 * (incl. display toggles), so filters added later are saved without changes here.
 * `activeView` = the view last applied in the active project; `modified` compares the live
 * config against it.
 */

/** A fresh copy each time: `filters` is reactive and must not share arrays with the defaults (or a saved view). */
const defaultFilters = (): Filters => ({ search: '', statuses: [], states: [], cycles: [], priorities: [], assignees: [], labels: [], showCompleted: true, showSubtasks: false })

export const savedViews = computed(() => data.value.saved_views ?? [])
export const projectViews = computed(() =>
  savedViews.value.filter(v => v.project_id === activeProjectId.value).sort((a, b) => a.position - b.position || a.id - b.id))
export const myViews = computed(() => projectViews.value.filter(v => v.owner_id === me.value?.id))
export const sharedViews = computed(() => projectViews.value.filter(v => v.owner_id !== me.value?.id && v.shared))

// Loaded views belong to one project: another project shows no active view.
const loaded = ref<{ projectId: number; id: number } | null>(null)
export const activeView = computed(() =>
  (loaded.value && loaded.value.projectId === activeProjectId.value ? projectViews.value.find(v => v.id === loaded.value!.id) ?? null : null))

export function currentConfig(): SavedViewConfig {
  const layout = route.value.name === 'project' ? route.value.view : 'list'
  return { layout, groupBy: groupBy.value, filters: JSON.parse(JSON.stringify(filters)) as Filters }
}
/** Stable comparison key: sorted keys, sorted arrays, defaults filled in. */
function normalize(c: SavedViewConfig) {
  const f: Record<string, unknown> = { ...defaultFilters(), ...(c.filters ?? {}) }
  const sorted = Object.fromEntries(Object.keys(f).sort().map(k => {
    const v = f[k]
    return [k, Array.isArray(v) ? [...v].map(x => JSON.stringify(x)).sort() : v]
  }))
  return JSON.stringify({ layout: c.layout ?? 'list', groupBy: c.groupBy ?? 'status', filters: sorted })
}
export const modified = computed(() => {
  const v = activeView.value
  if (!v) return false
  return normalize(v.config) !== normalize(currentConfig())
})

export const canManage = (v: SavedView) => v.owner_id === me.value?.id || (v.shared && canAdminProject(v.project_id))
export const canShare = computed(() => canEditProject(activeProjectId.value))

export function applyView(v: SavedView) {
  const c = v.config ?? {}
  Object.assign(filters, defaultFilters(), structuredClone(toRaw(c.filters) ?? {}))
  if (c.groupBy) groupBy.value = c.groupBy as GroupBy
  openProject(v.project_id, (c.layout ?? (route.value.name === 'project' ? route.value.view : 'list')) as ViewKind)
  loaded.value = { projectId: v.project_id, id: v.id }
}
export function resetView() {
  if (activeView.value) applyView(activeView.value)
}

function upsert(view: SavedView) {
  const list = data.value.saved_views ?? []
  const i = list.findIndex(v => v.id === view.id)
  data.value = { ...data.value, saved_views: i === -1 ? [...list, view] : list.map(v => (v.id === view.id ? view : v)) }
}
function drop(id: number) {
  data.value = { ...data.value, saved_views: (data.value.saved_views ?? []).filter(v => v.id !== id) }
  if (loaded.value?.id === id) loaded.value = null
}
const fail = (e: unknown) => toast.error(e instanceof Error ? e.message : String(e))

export async function saveCurrentAs(name: string, shared: boolean) {
  const projectId = activeProjectId.value
  if (projectId == null) return
  try {
    const view = await post<SavedView>(`/projects/${projectId}/views`, { name, shared, config: currentConfig() })
    upsert(view)
    loaded.value = { projectId: view.project_id, id: view.id }
    toast.success(`Saved view "${view.name}"`)
    return view
  } catch (e) { fail(e) }
}
export async function updateView(id: number, patch: { name?: string; shared?: boolean; config?: SavedViewConfig; position?: number }) {
  try { const view = await put<SavedView>(`/views/${id}`, patch); upsert(view); return view } catch (e) { fail(e) }
}
export async function saveChanges() {
  const v = activeView.value
  if (!v) return
  if (await updateView(v.id, { config: currentConfig() })) toast.success(`Updated "${v.name}"`)
}
export async function deleteView(id: number) {
  const view = savedViews.value.find(v => v.id === id)
  drop(id)
  try { await del(`/views/${id}`) } catch (e) { if (view) upsert(view); fail(e) }
}

// Realtime: `view_changed` carries the view (or `deleted`); private views only reach their owner.
onServerEvent(m => {
  if (m.type !== 'view_changed' || m.view_id == null) return
  if (m.deleted) return drop(m.view_id)
  if (!m.view) return
  // A view that stopped being shared disappears for everyone but its owner.
  if (!m.view.shared && m.view.owner_id !== me.value?.id) return drop(m.view.id)
  upsert(m.view)
})
