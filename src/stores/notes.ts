import { computed, ref, shallowRef, watch } from 'vue'
import { toast } from 'vue-sonner'
import { ApiError, del, get, patch, post } from '@/lib/api'
import { createSaveQueue, saveOnUnload } from '@/lib/editor/saveQueue'
import { runSearch, segmentsToMarked } from '@/lib/search'
import { makeZip } from '@/lib/zip'
import { projectTag } from '@/lib/tags'
import type { Note, NotePatch, NoteSearchHit, NoteSummary, NoteUpload, NoteVisibility } from '@/lib/types'
import { connected, data, isEmployee, me, navigate, offerUndo, project, route } from '@/stores/workspace'
import { onServerEvent } from '@/stores/realtime'

/*
 * Notes (knowledge base) — backend: server/src/notes.rs, contract: docs/NOTES_SPEC.md §2.
 * The list holds `NoteSummary`s only; the open note's full content is loaded by NoteEditor.
 * Realtime `note` events patch the list and are re-published on `remoteNote` so the open editor
 * can decide whether to reload (it doesn't while I'm editing). Autosaves go through `noteSaves`.
 */
/** List view: all notes · mine (written by me, the default) · shared (visible to others) · pinned · shared with one project. Trash is its own route. */
export type NotesScope = 'all' | 'mine' | 'shared' | 'pinned' | `project:${number}`
/** The project of a `project:{id}` scope, else null. */
export const scopeProjectId = (scope: NotesScope) => (scope.startsWith('project:') ? Number(scope.slice(8)) : null)

export const notes = shallowRef<NoteSummary[]>([])
export const notesLoaded = ref(false)
export const notesLoading = ref(false)
/** Search box (kept across navigation): `#tag` tokens + free text. */
export const notesQuery = ref('')
// `-v2`: the old key can hold 'all' just because it was the default back then; start everyone on Mine once.
const SCOPE_KEY = 'arnotes-notes-scope-v2'
const storedScope = readPref(SCOPE_KEY, 'mine')
export const notesScope = ref<NotesScope>(/^(all|shared|pinned|project:\d+)$/.test(storedScope) ? storedScope as NotesScope : 'mine')
watch(notesScope, v => writePref(SCOPE_KEY, v))

export const trash = shallowRef<NoteSummary[]>([])
export const trashLoading = ref(false)
let trashLoaded = false
let trashSeq = 0

/**
 * Latest realtime change: `{id, note}` or `{id, deleted}` (+ whether I caused it, here or elsewhere). `deleted` also
 * precedes `note` when the audience changed, so it means "check"; notes deleted in this tab are left out.
 */
export const remoteNote = shallowRef<{ id: number; note?: NoteSummary; deleted?: boolean; mine: boolean } | null>(null)
/** Notes deleted in this tab: their own echo isn't news. */
const deletedHere = new Set<number>()

function readPref(key: string, fallback: string) { try { return localStorage.getItem(key) ?? fallback } catch { return fallback } }
function writePref(key: string, value: string) { try { localStorage.setItem(key, value) } catch { /* private mode */ } }
export function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

const summaryOf = (n: NoteSummary | Note): NoteSummary => {
  const { id, title, excerpt, tags, pinned, visibility, project_id, author_id, created_at, updated_at } = n
  return { id, title, excerpt, tags, pinned, visibility, project_id, author_id, created_at, updated_at }
}
export const noteById = computed(() => new Map(notes.value.map(n => [n.id, n])))
/** Every tag on a visible note (for `#` autocomplete and prefix expansion). */
export const knownTags = computed<string[]>(old => {
  const tags = [...new Set(notes.value.flatMap(n => n.tags))].sort()
  // The same array while only texts change (every autosave does): what filters by tag needn't run again.
  return old && old.length === tags.length && tags.every((t, i) => t === old[i]) ? old : tags
})
/** Project names as tags (`#website-refresh`), so a note can be filed under a project by typing `#`. */
export const projectTagHints = computed(() => {
  const hints: Record<string, string> = {}
  for (const p of data.value.projects) { const tag = projectTag(p.name); if (tag && !(tag in hints)) hints[tag] = 'project' }
  return hints
})
/** Editor `#` autocomplete: tags in use + project tags. */
export const suggestTags = computed(() => [...new Set([...knownTags.value, ...Object.keys(projectTagHints.value)])].sort())

/** Pinned first, then most recently updated. */
export const compareNotes = (a: NoteSummary, b: NoteSummary) =>
  Number(b.pinned) - Number(a.pinned) || b.updated_at.localeCompare(a.updated_at) || b.id - a.id

function upsert(summary: NoteSummary) {
  const list = notes.value
  const i = list.findIndex(n => n.id === summary.id)
  notes.value = i === -1 ? [summary, ...list] : list.map(n => (n.id === summary.id ? summary : n))
}
function drop(id: number) {
  if (notes.value.some(n => n.id === id)) notes.value = notes.value.filter(n => n.id !== id)
}

// ---------- loading ----------
let loadSeq = 0
let loadedGroup = 0
export async function loadNotes() {
  const seq = ++loadSeq
  notesLoading.value = !notesLoaded.value
  try {
    const list = await get<NoteSummary[]>('/notes')
    if (seq !== loadSeq) return
    // A save that finished while the list was on its way is newer than the list.
    const known = noteById.value
    notes.value = list.map(n => { const cur = known.get(n.id); return cur && cur.updated_at > n.updated_at ? cur : n })
    notesLoaded.value = true
    loadedGroup = data.value.group.id
  } catch (e) {
    if (seq === loadSeq) { notesLoaded.value = true; fail(e) }
  } finally { if (seq === loadSeq) notesLoading.value = false }
}
/** Loads once per workspace; later calls are no-ops (realtime keeps it fresh). */
export function ensureNotes() {
  if (!notesLoaded.value || loadedGroup !== data.value.group.id) return loadNotes()
}
/** Drops everything loaded, including lists still on their way. */
function reset() {
  loadSeq++; trashSeq++
  notes.value = []; trash.value = []; notesLoaded.value = false; notesLoading.value = false; trashLoaded = false
}
// Workspace switch → other notes, loaded when they are looked at (a Client may not even ask for them).
watch(() => data.value.group.id, (id, old) => {
  if (!old || id === old) return
  reset()
  notesQuery.value = ''
  if (id && isEmployee.value && route.value.name === 'notes') void loadNotes()
})
// Reconnect → we may have missed events, and saves that failed can go out now.
watch(connected, (v, old) => {
  if (!v || old !== false) return
  if (notesLoaded.value) void loadNotes()
  noteSaves.retry()
})

// ---------- CRUD ----------
export async function createNote(input: { title?: string; content?: string; visibility?: NoteVisibility; project_id?: number | null } = {}) {
  try {
    const note = await post<Note>('/notes', { visibility: 'private', ...input })
    upsert(summaryOf(note))
    return note
  } catch (e) { fail(e); return null }
}
/** Creates an empty note and opens it (title focused by the editor). */
export async function newNote(input: Parameters<typeof createNote>[0] = {}) {
  const note = await createNote(input)
  if (note) { focusTitleOf.value = note.id; navigate({ name: 'notes', noteId: note.id }) }
  return note
}
/** Set by `newNote`: the editor focuses the title of this note once when it opens. */
export const focusTitleOf = ref<number | null>(null)

export const fetchNote = (id: number) => get<Note>(`/notes/${id}`)

// ---------- export as Markdown (lib/noteExport.ts, loaded on use: it brings the Markdown parser) ----------
/** Downloads one note as `<title>.md` (what the editor holds now, unsaved edits included). */
export async function exportNote(n: { title: string; content: string }) {
  const { downloadFile, noteFileName, noteMarkdown } = await import('@/lib/noteExport')
  downloadFile(noteFileName(n.title), noteMarkdown(n, { origin: location.origin }), 'text/markdown;charset=utf-8')
}
export const exportingNotes = ref(false)
/**
 * Every note I can see as one `.zip` (one `.md` each). The list only has excerpts, so each note is
 * fetched (6 at a time); notes that fail to load are skipped and counted in the final toast.
 */
export async function exportAllNotes() {
  if (exportingNotes.value) return
  const list = [...notes.value].sort(compareNotes)
  if (!list.length) { toast.info('No notes to export'); return }
  exportingNotes.value = true
  const toastId = toast.loading(`Exporting ${list.length} note${list.length === 1 ? '' : 's'}…`)
  try {
    const { buildExportFiles, downloadFile, mapLimit } = await import('@/lib/noteExport')
    let done = 0
    const fetched = await mapLimit(list, 6, async n => {
      try { return await fetchNote(n.id) } catch { return null } finally { toast.loading(`Exporting notes… ${++done}/${list.length}`, { id: toastId }) }
    })
    const ok = fetched.filter((n): n is Note => n !== null)
    if (!ok.length) throw new Error('Could not load any note')
    const files = buildExportFiles(ok, { projectName: id => project(id)?.name, origin: location.origin })
    const stamp = new Date().toLocaleDateString('en-CA')
    downloadFile(`arnotes-notes-${stamp}.zip`, makeZip(files), 'application/zip')
    const skipped = list.length - ok.length
    toast.success(`Exported ${ok.length} note${ok.length === 1 ? '' : 's'}${skipped ? ` (${skipped} could not be loaded)` : ''}`, { id: toastId })
  } catch (e) {
    toast.error(e instanceof Error ? e.message : String(e), { id: toastId })
  } finally { exportingNotes.value = false }
}

/** PATCHes under way per note, to tell this tab's own echo from a change I made elsewhere (`updated_at` has 1 s resolution). */
const saving = new Map<number, number>()
/** PATCH; updates the list summary; throws on failure. Text edits go through `noteSaves`. */
export async function saveNote(id: number, changes: NotePatch) {
  saving.set(id, (saving.get(id) ?? 0) + 1)
  try {
    const note = await patch<Note>(`/notes/${id}`, changes)
    const current = noteById.value.get(id)
    if (!current || note.updated_at >= current.updated_at) upsert(summaryOf(note))
    return note
  } finally {
    const left = saving.get(id)! - 1
    if (left) saving.set(id, left); else saving.delete(id)
  }
}
/**
 * Title / content edits of the note editor: one request per note at a time, kept and sent again when a save
 * fails, also after the note was closed (lib/editor/saveQueue.ts).
 */
export const noteSaves = createSaveQueue<NotePatch, Note>({
  send: saveNote,
  retryable: e => !(e instanceof ApiError) || e.status >= 500 || [401, 408, 429].includes(e.status),
  retryDelays: [3_000, 10_000, 30_000],
})
noteSaves.onSettled(o => { if (!o.ok && o.first) fail(o.error) })
saveOnUnload(noteSaves, id => `/api/notes/${id}`)
// Unsaved text outlives an expired session, not a switch to someone else's account.
let savesOf: number | null = null
watch(() => me.value?.id ?? null, id => {
  if (id === null) { reset(); return }
  if (savesOf !== null && savesOf !== id) noteSaves.clear()
  savesOf = id
}, { immediate: true })

export async function setPinned(id: number, pinned: boolean) {
  const show = (value: boolean) => { const n = noteById.value.get(id); if (n) upsert({ ...n, pinned: value }) }
  show(pinned)
  try { return await saveNote(id, { pinned }) } catch (e) { show(!pinned); fail(e) }
}

/** Soft delete with an undo toast (6 s, also Ctrl/Cmd+Z). */
export async function deleteNote(id: number) {
  const before = noteById.value.get(id)
  drop(id)
  deletedHere.add(id)
  try {
    await del(`/notes/${id}`)
    const title = before?.title || 'Untitled'
    offerUndo(`Deleted "${title.length > 40 ? `${title.slice(0, 40)}…` : title}"`, () => restoreNote(id))
    if (trashLoaded) void loadTrash()
    return true
  } catch (e) {
    deletedHere.delete(id)
    if (before) upsert(before)
    fail(e)
    return false
  }
}
export async function restoreNote(id: number) {
  try {
    const note = await post<Note>(`/notes/${id}/restore`)
    deletedHere.delete(id)
    upsert(summaryOf(note))
    trash.value = trash.value.filter(n => n.id !== id)
    toast.success('Note restored')
    return note
  } catch (e) { fail(e); return null }
}
export async function loadTrash() {
  const seq = ++trashSeq
  trashLoading.value = !trashLoaded
  try {
    const list = await get<NoteSummary[]>('/notes/trash')
    if (seq === trashSeq) { trash.value = list; trashLoaded = true }
  } catch (e) { if (seq === trashSeq) fail(e) } finally { if (seq === trashSeq) trashLoading.value = false }
}
export async function purgeNote(id: number) {
  const before = trash.value
  trash.value = before.filter(n => n.id !== id)
  try { await del(`/notes/${id}/permanent`) } catch (e) { trash.value = before; fail(e) }
}

// ---------- search ----------
/**
 * Server search over notes through the global engine (`/api/search`: typo tolerant, prefix on the
 * last word, ranked), mapped to the `NoteSearchHit` shape (snippet marks: \u0001…\u0002). Hits
 * come back best first.
 */
export async function searchNotes(q: string): Promise<NoteSearchHit[]> {
  const r = await runSearch({ q, scope: 'note', limit: 100 })
  return r.hits.map(h => ({ id: h.id, title: h.title, snippet: segmentsToMarked(h.snippet_segments), tags: h.tags ?? [], updated_at: h.updated_at }))
}

// ---------- attachments ----------
/** Uploads an image/file into a note (multipart `file`); null + toast on failure. */
export async function uploadNoteFile(noteId: number, file: File): Promise<NoteUpload | null> {
  const form = new FormData()
  form.append('file', file, file.name)
  try {
    const response = await fetch(`/api/notes/${noteId}/attachments`, { method: 'POST', credentials: 'include', body: form })
    if (!response.ok) {
      const body = await response.json().catch(() => ({})) as { error?: string }
      throw new ApiError(body.error ?? (response.status === 413 ? 'File is too large' : `Upload failed (${response.status})`), response.status)
    }
    return await response.json() as NoteUpload
  } catch (e) { fail(e); return null }
}

// ---------- realtime ----------
let trashTimer: ReturnType<typeof setTimeout> | undefined
onServerEvent(m => {
  if (m.type === 'project_archived' || m.type === 'project_restored' || m.type === 'project_deleted') {
    // Project notes of an archived project are invisible (server: notes.rs NOT_ARCHIVED), a
    // deleted project's notes become their author's private notes: drop what we know is gone
    // right away (closing it if open), then refetch.
    if (m.type === 'project_archived' && m.project_id != null) {
      const gone = new Set(notes.value.filter(n => n.visibility === 'project' && n.project_id === m.project_id).map(n => n.id))
      if (gone.size) {
        notes.value = notes.value.filter(n => !gone.has(n.id))
        const r = route.value
        if (r.name === 'notes' && r.noteId != null && gone.has(r.noteId)) remoteNote.value = { id: r.noteId, deleted: true, mine: false }
      }
    }
    if (notesLoaded.value) void loadNotes()
    if (trashLoaded) { clearTimeout(trashTimer); trashTimer = setTimeout(loadTrash, 300) }
    return
  }
  if (m.type !== 'note') return
  const mine = m.actor_id != null && m.actor_id === me.value?.id
  if (m.deleted) {
    const id = m.id ?? m.note?.id
    if (id == null) return
    drop(id)
    if (!deletedHere.has(id)) remoteNote.value = { id, deleted: true, mine }
  } else if (m.note) {
    const current = noteById.value.get(m.note.id)
    // Nothing older than what we have. The echo of a save this tab is making must be strictly newer; my other
    // tabs' changes count, also a pin, which leaves `updated_at` alone.
    const echo = mine && saving.has(m.note.id)
    if (!current || (echo ? m.note.updated_at > current.updated_at : m.note.updated_at >= current.updated_at)) upsert(m.note)
    if (trash.value.some(n => n.id === m.note!.id)) trash.value = trash.value.filter(n => n.id !== m.note!.id)
    remoteNote.value = { id: m.note.id, note: m.note, mine }
  }
  if (trashLoaded) { clearTimeout(trashTimer); trashTimer = setTimeout(loadTrash, 300) }
})
