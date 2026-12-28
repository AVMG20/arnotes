import { watch } from 'vue'
import { put } from '@/lib/api'
import { createSaveQueue, saveOnUnload } from '@/lib/editor/saveQueue'
import { connected, data, me } from '@/stores/workspace'

/** Autosave of the Home scratchpad, keyed by workspace id: text that couldn't be saved outlives leaving Home. */
export const scratchpadSaves = createSaveQueue<{ content: string }, unknown>({
  send: (groupId, body) => {
    // The server writes to the session's active workspace: text of another one waits until I'm back there.
    if (groupId !== data.value.group.id) return Promise.reject(new Error('Another workspace is open'))
    return put('/me/scratchpad', body)
  },
  retryDelays: [3000, 10_000, 30_000],
})
saveOnUnload(scratchpadSaves, groupId => (groupId === data.value.group.id ? '/api/me/scratchpad' : null), 'PUT')
watch(connected, (v, old) => { if (v && old === false) scratchpadSaves.retry() })
// Unsaved text outlives an expired session, not a switch to someone else's account.
let owner: number | null = null
watch(() => me.value?.id ?? null, id => {
  if (id === null) return
  if (owner !== null && owner !== id) scratchpadSaves.clear()
  owner = id
}, { immediate: true })
