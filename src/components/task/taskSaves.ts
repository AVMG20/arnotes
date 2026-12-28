import { watch } from 'vue'
import { createSaveQueue, saveOnUnload } from '@/lib/editor/saveQueue'
import type { Task } from '@/lib/types'
import { connected, isPendingTask, me, realIdOf, tempIdOf, updateTask } from '@/stores/workspace'

/*
 * Description edits of the task panel (and a title still being typed when the page closes). Goes through
 * `updateTask`, so lists follow at once; what couldn't be saved is kept here, shown when the task is
 * opened again, and sent again with the next edit or once the connection is back.
 */
export interface TaskText { title?: string; description?: string }

/** Key of a task: stays the same when an optimistic placeholder becomes the server task. */
export const taskKeyOf = (id: number) => tempIdOf(id) ?? id

export const taskSaves = createSaveQueue<TaskText, Task | null>({
  send: async (key, text) => {
    const id = realIdOf(key)
    if (id < 0 && !isPendingTask(id)) return null // the task itself was never created
    const task = await updateTask(id, text)
    if (!task) throw new Error('Not saved') // updateTask told the user why
    return task
  },
})
saveOnUnload(taskSaves, key => (realIdOf(key) > 0 ? `/api/tasks/${realIdOf(key)}` : null))
watch(connected, (v, old) => { if (v && old === false) taskSaves.retry() })
// Unsaved text outlives an expired session, not a switch to someone else's account.
let owner: number | null = null
watch(() => me.value?.id ?? null, id => {
  if (id === null) return
  if (owner !== null && owner !== id) taskSaves.clear()
  owner = id
}, { immediate: true })
