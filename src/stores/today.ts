import { computed, shallowRef, watch } from 'vue'
import { toast } from 'vue-sonner'
import { api, get, put } from '@/lib/api'
import type { Task, TodayPin } from '@/lib/types'
import { isClosed, todayISO } from '@/lib/meta'
import { todayLists } from '@/lib/today'
import { connected, data, me, taskById } from '@/stores/workspace'
import { onServerEvent } from '@/stores/realtime'

/*
 * My Home "Today" pins — backend: today.rs (`/me/today`). Loaded with the workspace (the task menus
 * need "Add to / Remove from Today" everywhere), refetched on my own `today_changed` events (other
 * tabs) and on reconnect. Writes are optimistic; every response returns the full list.
 */
export const todayPins = shallowRef<TodayPin[]>([])

type Out = { items: TodayPin[] }
function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

let seq = 0
export async function loadToday() {
  if (!me.value || !data.value.group.id) return
  const mine = ++seq
  try { const r = await get<Out>('/me/today'); if (mine === seq) todayPins.value = r.items } catch { /* Home shows nothing */ }
}

/** Pinned for today (or later): what the menus toggle. */
export const pinnedToday = computed(() => { const today = todayISO(); return new Set(todayPins.value.filter(p => p.day >= today).map(p => p.task_id)) })
export const isPinnedToday = (taskId: number) => pinnedToday.value.has(taskId)

export const todayView = computed(() => todayLists(todayPins.value, taskById.value as ReadonlyMap<number, Task>, todayISO(), t => isClosed(t.status)))

async function write(next: TodayPin[], call: () => Promise<Out>) {
  const before = todayPins.value
  todayPins.value = next
  const mine = ++seq
  try { const r = await call(); if (mine === seq) todayPins.value = r.items } catch (e) { if (mine === seq) todayPins.value = before; fail(e) }
}
const nextPos = () => Math.max(0, ...todayPins.value.map(p => p.position)) + 1

export function addToToday(taskId: number) {
  const day = todayISO()
  const have = todayPins.value.find(p => p.task_id === taskId)
  const next = have ? todayPins.value.map(p => (p.task_id === taskId ? { ...p, day } : p)) : [...todayPins.value, { task_id: taskId, day, position: nextPos() }]
  return write(next, () => put<Out>(`/me/today/${taskId}`, { day }))
}
export function removeFromToday(taskId: number) {
  return write(todayPins.value.filter(p => p.task_id !== taskId), () => api<Out>(`/me/today/${taskId}`, { method: 'DELETE' }))
}
export function toggleToday(taskId: number) {
  return isPinnedToday(taskId) ? removeFromToday(taskId) : addToToday(taskId)
}
/** Carry over: earlier-day pins move to today (keeping their order). */
export function carryOver(taskIds: number[]) {
  const day = todayISO(), ids = new Set(taskIds)
  return write(todayPins.value.map(p => (ids.has(p.task_id) ? { ...p, day } : p)), () => put<Out>('/me/today', { day, task_ids: taskIds }))
}
export async function clearPins(taskIds: number[]) {
  const ids = new Set(taskIds), before = todayPins.value
  todayPins.value = before.filter(p => !ids.has(p.task_id))
  try { await Promise.all(taskIds.map(id => api<Out>(`/me/today/${id}`, { method: 'DELETE' }))) } catch (e) { todayPins.value = before; fail(e) }
  void loadToday()
}

// ---------- lifecycle & realtime ----------
watch(() => [data.value.group.id, me.value?.id] as const, ([groupId, memberId], old) => {
  if (old && (old[0] !== groupId || old[1] !== memberId)) todayPins.value = []
  if (groupId && memberId) void loadToday()
}, { immediate: true })
watch(connected, v => { if (v) void loadToday() })
onServerEvent(m => { if (m.type === 'today_changed') void loadToday() })
