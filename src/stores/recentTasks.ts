import { computed, ref, watch } from 'vue'
import { parseRecent, pushRecent, RECENT_KEY } from '@/lib/recentTasks'
import type { Task } from '@/lib/types'
import { peekTaskId, taskById } from '@/stores/workspace'

/*
 * Recently opened tasks (Home "Jump back in"): updated whenever a task opens in the task panel
 * (`peekTaskId`) or inline in the Inbox (`rememberTask`). Browser-local, ids only; tasks I can no
 * longer see simply drop out of `recentTasks`.
 */
function read() { try { return parseRecent(localStorage.getItem(RECENT_KEY)) } catch { return [] } }
const recentIds = ref<number[]>(read())

export function rememberTask(id: number | null | undefined) {
  if (id == null || recentIds.value[0] === id) return
  recentIds.value = pushRecent(recentIds.value, id)
  try { localStorage.setItem(RECENT_KEY, JSON.stringify(recentIds.value)) } catch { /* private mode */ }
}
watch(peekTaskId, rememberTask, { immediate: true })

export const recentTasks = computed(() => recentIds.value.map(id => taskById.value.get(id)).filter((t): t is Task => !!t))
