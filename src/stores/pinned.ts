import { computed, shallowRef, watch } from 'vue'
import { toast } from 'vue-sonner'
import { api, get, put } from '@/lib/api'
import type { Task, TodayPin } from '@/lib/types'
import { isClosed, todayISO } from '@/lib/meta'
import { listMotion } from '@/lib/motion'
import { hoveredPinTask, pinnedList } from '@/lib/pinned'
import { connected, data, me, taskById } from '@/stores/workspace'
import { onServerEvent } from '@/stores/realtime'

/*
 * My Home "Pinned" tasks — backend: today.rs (`/me/today`; pins persist, `day` = when pinned). Loaded
 * with the workspace (the task menus need Pin / Unpin everywhere), refetched on my own `today_changed`
 * events (other tabs) and on reconnect. Writes are optimistic; every response returns the full list.
 * Key `T` toggles the pin of the task row under the pointer (any row wrapped in TaskContextMenu).
 */
export const pins = shallowRef<TodayPin[]>([])

type Out = { items: TodayPin[] }
function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

let seq = 0
export async function loadPins() {
  if (!me.value || !data.value.group.id) return
  const mine = ++seq
  try { const r = await get<Out>('/me/today'); if (mine === seq) pins.value = r.items } catch { /* Home shows nothing */ }
}

const pinnedIds = computed(() => new Set(pins.value.map(p => p.task_id)))
export const isPinned = (taskId: number) => pinnedIds.value.has(taskId)
export const pinnedTasks = computed(() => pinnedList(pins.value, taskById.value as ReadonlyMap<number, Task>, t => isClosed(t.status)))

/** Home "Pinned" rows (and the section itself) open / close only right after I pin or unpin. */
export const pinMotion = listMotion()

async function write(next: TodayPin[], call: () => Promise<Out>) {
  const before = pins.value
  pinMotion.arm()
  pins.value = next
  const mine = ++seq
  try { const r = await call(); if (mine === seq) pins.value = r.items } catch (e) { if (mine === seq) pins.value = before; fail(e) }
}
const nextPos = () => Math.max(0, ...pins.value.map(p => p.position)) + 1

export function pin(taskId: number) {
  if (isPinned(taskId)) return Promise.resolve()
  const day = todayISO()
  return write([...pins.value, { task_id: taskId, day, position: nextPos() }], () => put<Out>(`/me/today/${taskId}`, { day }))
}
export function unpin(taskId: number) {
  return write(pins.value.filter(p => p.task_id !== taskId), () => api<Out>(`/me/today/${taskId}`, { method: 'DELETE' }))
}
export function togglePin(taskId: number) {
  return isPinned(taskId) ? unpin(taskId) : pin(taskId)
}

// ---------- `T` on a hovered task row ----------
function typing(target: EventTarget | null) {
  const el = target as HTMLElement | null
  return !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))
}
/** Handled here when a task row is under the pointer; otherwise views may use `t` for their focused row. */
export function pinHoveredOnKey(e: KeyboardEvent) {
  if (e.key.toLowerCase() !== 't' || e.metaKey || e.ctrlKey || e.altKey || e.defaultPrevented || typing(e.target)) return false
  if (document.querySelector('[role=menu], [role=dialog]')) return false
  const id = hoveredPinTask()
  if (id == null) return false
  e.preventDefault()
  void togglePin(id)
  return true
}
if (typeof window !== 'undefined') window.addEventListener('keydown', pinHoveredOnKey, true)

// ---------- lifecycle & realtime ----------
watch(() => [data.value.group.id, me.value?.id] as const, ([groupId, memberId], old) => {
  if (old && (old[0] !== groupId || old[1] !== memberId)) pins.value = []
  if (groupId && memberId) void loadPins()
}, { immediate: true })
watch(connected, v => { if (v) void loadPins() })
onServerEvent(m => { if (m.type === 'today_changed') void loadPins() })
