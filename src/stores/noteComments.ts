import { ref, shallowRef, watch } from 'vue'
import { toast } from 'vue-sonner'
import { del, get, patch, post } from '@/lib/api'
import type { NoteComment } from '@/lib/types'
import { connected, data, me, navigate } from '@/stores/workspace'
import { onServerEvent } from '@/stores/realtime'

/*
 * Inline note comments (server/src/note_comments.rs). Comments are loaded per open note and kept
 * in `commentsByNote`; realtime `note_comment` events ({note_id, comment} / {note_id, id,
 * deleted}) patch whichever notes are loaded. The anchor marks live in the note content
 * (lib/editor/comments.ts); NoteEditor ties both together. Replies (`parent_id`, one level) live in
 * the same list. `commentFocus` asks the open NoteEditor to reveal a comment (Inbox → note).
 */
export const commentsByNote = shallowRef<Record<number, NoteComment[]>>({})

function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }
function setList(noteId: number, list: NoteComment[]) {
  commentsByNote.value = { ...commentsByNote.value, [noteId]: list }
}
function upsert(comment: NoteComment) {
  const list = commentsByNote.value[comment.note_id]
  if (!list) return // not loaded: the next load gets it
  const i = list.findIndex(c => c.id === comment.id)
  if (i === -1) setList(comment.note_id, [...list, comment])
  else if (comment.updated_at >= list[i].updated_at) setList(comment.note_id, list.map(c => (c.id === comment.id ? comment : c)))
}
function drop(noteId: number, id: number) {
  const list = commentsByNote.value[noteId]
  if (list?.some(c => c.id === id)) setList(noteId, list.filter(c => c.id !== id))
}

const loads = new Map<number, number>()
export async function loadComments(noteId: number) {
  const seq = (loads.get(noteId) ?? 0) + 1
  loads.set(noteId, seq)
  try {
    const list = await get<NoteComment[]>(`/notes/${noteId}/comments`)
    if (loads.get(noteId) === seq) setList(noteId, list)
  } catch { /* the note itself reports "not available" */ }
}
/** Forget a note's comments (editor closed). */
export function unloadComments(noteId: number) {
  if (!(noteId in commentsByNote.value)) return
  const next = { ...commentsByNote.value }
  delete next[noteId]
  commentsByNote.value = next
}

/** Inbox / toast → open the note and focus that comment (NoteEditor consumes `commentFocus`). */
export const commentFocus = ref<{ noteId: number; commentId: number | null } | null>(null)
export function openNoteComment(noteId: number, commentId: number | null) {
  commentFocus.value = { noteId, commentId }
  navigate({ name: 'notes', noteId })
}

export async function addComment(noteId: number, input: { anchor: string | null; quote: string; body: string; parent_id?: number }) {
  try {
    const comment = await post<NoteComment>(`/notes/${noteId}/comments`, input)
    upsert(comment)
    return comment
  } catch (e) { fail(e); return null }
}

async function patchComment(comment: NoteComment, changes: { body?: string; resolved?: boolean }, optimistic?: Partial<NoteComment>) {
  if (optimistic) upsert({ ...comment, ...optimistic, updated_at: comment.updated_at })
  try {
    const next = await patch<NoteComment>(`/note-comments/${comment.id}`, changes)
    upsert(next)
    return next
  } catch (e) {
    if (optimistic) setList(comment.note_id, (commentsByNote.value[comment.note_id] ?? []).map(c => (c.id === comment.id ? comment : c)))
    fail(e)
    return null
  }
}
export const editComment = (comment: NoteComment, body: string) => patchComment(comment, { body }, { body })
export const setResolved = (comment: NoteComment, resolved: boolean) => patchComment(comment, { resolved }, {
  resolved_at: resolved ? new Date().toISOString() : null, resolved_by: resolved ? me.value?.id ?? null : null,
})

export async function deleteComment(comment: NoteComment) {
  drop(comment.note_id, comment.id)
  try { await del(`/note-comments/${comment.id}`); return true } catch (e) {
    const list = commentsByNote.value[comment.note_id]
    if (list && !list.some(c => c.id === comment.id)) setList(comment.note_id, [...list, comment])
    fail(e)
    return false
  }
}

// ---------- realtime ----------
onServerEvent(m => {
  if (m.type !== 'note_comment') return
  const ev = m as unknown as { note_id?: number; id?: number; deleted?: boolean; comment?: NoteComment }
  if (ev.deleted && ev.note_id != null && ev.id != null) drop(ev.note_id, ev.id)
  else if (ev.comment) upsert(ev.comment)
})
// Reconnect → we may have missed events; workspace switch / sign-out → forget everything.
watch(connected, (v, old) => { if (v && old === false) for (const id of Object.keys(commentsByNote.value)) void loadComments(Number(id)) })
watch(() => data.value.group.id, () => { commentsByNote.value = {} })
watch(me, v => { if (!v) commentsByNote.value = {} })
