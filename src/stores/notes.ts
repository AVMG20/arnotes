import { computed, ref, shallowRef, watch } from 'vue'
import { toast } from 'vue-sonner'
import { ApiError, del, get, patch, post } from '@/lib/api'
import { buildExportFiles, downloadFile, mapLimit, noteFileName, noteMarkdown } from '@/lib/noteExport'
import { runSearch, segmentsToMarked } from '@/lib/search'
import { makeZip } from '@/lib/zip'
import { projectTag } from '@/lib/tags'
import type { Note, NotePatch, NoteSearchHit, NoteSummary, NoteUpload, NoteVisibility } from '@/lib/types'
import { connected, data, me, navigate, offerUndo, project, route } from '@/stores/workspace'
import { onServerEvent } from '@/stores/realtime'

/*
 * Notes (knowledge base) — backend: server/src/notes.rs, contract: docs/NOTES_SPEC.md §2.
 * The list holds `NoteSummary`s only; the open note's full content is loaded by NoteEditor.
 * Realtime `note` events patch the list and are re-published on `remoteNote` so the open editor
 * can decide whether to reload (it doesn't while I'm editing).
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

/** Latest realtime change: `{id, note}` or `{id, deleted}` (+ whether I caused it). */
export const remoteNote = shallowRef<{ id: number; note?: NoteSummary; deleted?: boolean; mine: boolean; at: number } | null>(null)

function readPref(key: string, fallback: string) { try { return localStorage.getItem(key) ?? fallback } catch { return fallback } }
function writePref(key: string, value: string) { try { localStorage.setItem(key, value) } catch { /* private mode */ } }
export function fail(e: unknown) { toast.error(e instanceof Error ? e.message : String(e)) }

const summaryOf = (n: NoteSummary | Note): NoteSummary => {
  const { id, title, excerpt, tags, pinned, visibility, project_id, author_id, created_at, updated_at } = n
  return { id, title, excerpt, tags, pinned, visibility, project_id, author_id, created_at, updated_at }
}
export const noteById = computed(() => new Map(notes.value.map(n => [n.id, n])))
/** Every tag on a visible note (for `#` autocomplete and prefix expansion). */
export const knownTags = computed(() => [...new Set(notes.value.flatMap(n => n.tags))].sort())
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
    notes.value = list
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
// Workspace switch → other notes; reconnect → we may have missed events.
watch(() => data.value.group.id, (id, old) => {
  if (!old || id === old) return
  notes.value = []; trash.value = []; trashLoaded = false; notesLoaded.value = false
  notesQuery.value = ''
  if (id) void loadNotes()
})
watch(connected, (v, old) => { if (v && old === false && notesLoaded.value) void loadNotes() })
watch(me, v => { if (!v) { notes.value = []; trash.value = []; notesLoaded.value = false; trashLoaded = false } })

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

// ---------- export as Markdown ----------
/** Downloads one note as `<title>.md` (what the editor holds now, unsaved edits included). */
export function exportNote(n: { title: string; content: string }) {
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

/** PATCH; updates the list summary; throws on failure (the editor shows the save state). */
export async function saveNote(id: number, changes: NotePatch) {
  const note = await patch<Note>(`/notes/${id}`, changes)
  const current = noteById.value.get(id)
  if (!current || note.updated_at >= current.updated_at) upsert(summaryOf(note))
  return note
}
/** Same PATCH via `fetch(keepalive)` so it survives page unload. */
export function saveNoteOnUnload(id: number, changes: NotePatch) {
  try {
    void fetch(`/api/notes/${id}`, {
      method: 'PATCH', credentials: 'include', keepalive: true,
      headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(changes),
    })
  } catch { /* best effort */ }
}

export async function setPinned(id: number, pinned: boolean) {
  const before = noteById.value.get(id)
  if (before) upsert({ ...before, pinned })
  try { return await saveNote(id, { pinned }) } catch (e) { if (before) upsert(before); fail(e) }
}

/** Soft delete with an undo toast (6 s, also Ctrl/Cmd+Z). */
export async function deleteNote(id: number) {
  const before = noteById.value.get(id)
  drop(id)
  try {
    await del(`/notes/${id}`)
    const title = before?.title || 'Untitled'
    offerUndo(`Deleted "${title.length > 40 ? `${title.slice(0, 40)}…` : title}"`, () => restoreNote(id))
    if (trashLoaded) void loadTrash()
    return true
  } catch (e) {
    if (before) upsert(before)
    fail(e)
    return false
  }
}
export async function restoreNote(id: number) {
  try {
    const note = await post<Note>(`/notes/${id}/restore`)
    upsert(summaryOf(note))
    trash.value = trash.value.filter(n => n.id !== id)
    toast.success('Note restored')
    return note
  } catch (e) { fail(e); return null }
}
export async function loadTrash() {
  trashLoading.value = !trashLoaded
  try { trash.value = await get<NoteSummary[]>('/notes/trash'); trashLoaded = true } catch (e) { fail(e) } finally { trashLoading.value = false }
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
        if (r.name === 'notes' && r.noteId != null && gone.has(r.noteId)) remoteNote.value = { id: r.noteId, deleted: true, mine: false, at: Date.now() }
      }
    }
    if (notesLoaded.value) void loadNotes()
    if (trashLoaded) { clearTimeout(trashTimer); trashTimer = setTimeout(loadTrash, 300) }
    return
  }
  if (m.type !== 'note') return
  const mine = m.actor_id != null && m.actor_id === me.value?.id
  const at = Date.now()
  if (m.deleted) {
    const id = m.id ?? m.note?.id
    if (id == null) return
    drop(id)
    remoteNote.value = { id, deleted: true, mine, at }
  } else if (m.note) {
    const current = noteById.value.get(m.note.id)
    // Own echoes only when strictly newer (another tab); nothing older than what we have.
    if (!current || (mine ? m.note.updated_at > current.updated_at : m.note.updated_at >= current.updated_at)) upsert(m.note)
    if (trash.value.some(n => n.id === m.note!.id)) trash.value = trash.value.filter(n => n.id !== m.note!.id)
    remoteNote.value = { id: m.note.id, note: m.note, mine, at }
  }
  if (trashLoaded) { clearTimeout(trashTimer); trashTimer = setTimeout(loadTrash, 300) }
})
