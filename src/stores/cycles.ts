import { computed, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { del, post, put } from '@/lib/api'
import type { Cycle, EstimateScale } from '@/lib/types'
import { activeProjectId, data, filters, refresh } from './workspace'

/*
 * Cycles (sprints) + estimate scales per project (server: cycles.rs, docs/openapi.yml → "Cycles & estimates").
 * `cycle_changed` / `project_changed` events refetch the snapshot (stores/realtime.ts default case).
 */

// Cycle filters are per project: drop them when switching projects.
watch(activeProjectId, () => { if (filters.cycles?.length) filters.cycles = [] })

/** Open dialogs (mounted once by CyclesPage.vue): create/edit a cycle, complete a cycle. */
export const cycleEditor = ref<{ projectId: number; cycle: Cycle | null } | null>(null)
export const completingCycle = ref<Cycle | null>(null)

function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

const cycles = computed(() => data.value.cycles) // stable while unchanged (see stores/workspace.ts "derived")
export const cycleById = computed(() => new Map((cycles.value ?? []).map(c => [c.id, c])))
const cyclesByProject = computed(() => {
  const map = new Map<number, Cycle[]>()
  for (const c of cycles.value ?? []) { const list = map.get(c.project_id); if (list) list.push(c); else map.set(c.project_id, [c]) }
  for (const list of map.values()) list.sort((a, b) => a.start_date.localeCompare(b.start_date) || a.id - b.id)
  return map
})
const NO_CYCLES: Cycle[] = []
/** A project's cycles by start date (shared array: don't mutate). */
export const cyclesFor = (projectId: number | null | undefined): Cycle[] => cyclesByProject.value.get(projectId ?? -1) ?? NO_CYCLES
/** Cycles tasks can still be added to (not completed). */
export const openCyclesFor = (projectId: number | null | undefined) => cyclesFor(projectId).filter(c => !c.completed_at)
const scales = computed(() => data.value.estimate_scales)
export const estimateScale = (projectId: number | null | undefined): EstimateScale =>
  (projectId == null ? 'off' : (scales.value?.[String(projectId)] ?? 'off'))

function setCycles(next: Cycle[]) { data.value = { ...data.value, cycles: next } }

export async function createCycle(projectId: number, input: { name: string; start_date: string; end_date: string }) {
  try {
    const c = await post<Cycle>(`/projects/${projectId}/cycles`, input)
    setCycles([...(data.value.cycles ?? []).filter(x => x.id !== c.id), c])
    return c
  } catch (e) { fail(e) }
}
export async function updateCycle(id: number, input: Partial<Pick<Cycle, 'name' | 'start_date' | 'end_date'>>) {
  try {
    const c = await put<Cycle>(`/cycles/${id}`, input)
    setCycles((data.value.cycles ?? []).map(x => (x.id === id ? c : x)))
    return c
  } catch (e) { fail(e) }
}
export async function deleteCycle(id: number) {
  try { await del(`/cycles/${id}`); await refresh(); return true } catch (e) { fail(e); return false }
}
/** Completes a cycle; unfinished tasks move to `moveTo` (another open cycle) or out of any cycle. */
export async function completeCycle(id: number, moveTo: number | null) {
  try {
    const res = await post<{ cycle: Cycle; moved: number }>(`/cycles/${id}/complete`, { move_to: moveTo })
    await refresh()
    toast.success(`Completed ${res.cycle.name}`, { description: res.moved ? `${res.moved} unfinished task${res.moved === 1 ? '' : 's'} moved` : undefined })
    return res
  } catch (e) { fail(e) }
}
export async function setEstimateScale(projectId: number, scale: EstimateScale) {
  const before = estimateScale(projectId)
  const apply = (value: EstimateScale) => { data.value = { ...data.value, estimate_scales: { ...data.value.estimate_scales, [String(projectId)]: value } } }
  apply(scale)
  try { await put(`/projects/${projectId}/estimates`, { scale }) } catch (e) { apply(before); fail(e) }
}
