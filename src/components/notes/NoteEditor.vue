<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  ArrowLeft, Check, CircleAlert, Download, Ellipsis, Link2, Loader2, MessageSquare, NotebookPen, Pin, PinOff, RefreshCw, Trash2,
} from '@lucide/vue'
import { toast } from 'vue-sonner'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import RichEditor from '@/components/editor/RichEditor.vue'
import type { CommentDraft } from '@/components/editor/types'
import NoteCommentsPanel from '@/components/notes/NoteCommentsPanel.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import NoteVisibilityMenu from '@/components/notes/NoteVisibilityMenu.vue'
import { ApiError } from '@/lib/api'
import { confirmDialog } from '@/lib/confirm'
import { anchorOrder, orderComments, type CommentState } from '@/lib/editor/comments'
import { parseStored, singleLine } from '@/lib/editor/content'
import { isWide } from '@/lib/viewport'
import { timeAgo } from '@/lib/meta'
import type { Member, Note, NoteComment, NotePatch, NoteVisibility } from '@/lib/types'
import { cn } from '@/lib/utils'
import { connected, isAdmin, me, member, memberHasAccess, people } from '@/stores/workspace'
import { editingNote, noteEditingActivity, stopNoteEditing } from '@/stores/realtime'
import {
  deleteNote, exportNote, fail, fetchNote, focusTitleOf, noteById, noteSaves, projectTagHints, suggestTags as tagSuggestions, remoteNote, saveNote, setPinned,
  uploadNoteFile,
} from '@/stores/notes'
import { addComment, commentFocus, commentsByNote, deleteComment, loadComments, unloadComments } from '@/stores/noteComments'

/*
 * Right pane: one note. Title + RichEditor (full preset). Debounced autosave (600 ms idle; at once on
 * blur, note switch, unmount and when the page is hidden or closed) through `noteSaves`, which sends
 * one PATCH at a time and keeps what the server refused or never got: reopening the note shows it.
 * Remote changes reload the note only while I'm not editing it; otherwise a "Reload" hint appears and
 * the reload happens once I leave it without unsaved changes.
 */
const props = defineProps<{ noteId: number }>()
const emit = defineEmits<{ back: []; deleted: [id: number]; missing: [] }>()

const SAVE_DELAY = 600
/** Server limit (notes.rs MAX_TITLE); one line, like every title. */
const MAX_TITLE = 200
const note = shallowRef<Note | null>(null)
const loading = ref(true)
const title = ref('')
const content = ref('')
/** What the editor starts with. It isn't fed its own output back, so typing doesn't re-render this pane. */
const loadedContent = ref('')
/** What was loaded or handed to `noteSaves`: anything else is not on its way yet. */
let handed = { title: '', content: '' }
/** The server's text this pane is built on; a different one on the server is someone else's change. */
let base = { title: '', content: '' }
const editorKey = ref(0)
const status = ref<'saved' | 'saving' | 'unsaved' | 'error'>('saved')
const stale = ref(false)
const focused = ref(false)
let timer: ReturnType<typeof setTimeout> | undefined
/** Counts saves handed over and settled: an answer that crossed one may be older than what is shown. */
let saves = 0

/** Comment card selected in the rail / clicked in the note (see "inline comments" below). */
const activeCommentId = ref<number | null>(null)
const editorRef = ref<InstanceType<typeof RichEditor> | null>(null)
const titleEl = ref<HTMLTextAreaElement>()

const summary = computed(() => noteById.value.get(props.noteId))
const canEdit = computed(() => !!note.value?.can_edit)
const isAuthor = computed(() => note.value?.author_id != null && note.value.author_id === me.value?.id)
const canDelete = computed(() => !!note.value && (isAuthor.value || (isAdmin.value && note.value.visibility !== 'private')))
// Who it's shared with: the author only (server notes.rs can_share), an Admin just when the author is gone.
const canShare = computed(() => !!note.value && (isAuthor.value || (isAdmin.value && note.value.author_id == null)))
const isDirty = () => title.value !== handed.title || content.value !== handed.content
/** Reloading now would throw something away: my edits, an upload or a running rewrite. */
const busy = () => focused.value || isDirty() || noteSaves.unsaved(props.noteId) !== null || !!editorRef.value?.uploading || !!editorRef.value?.aiBusy
const author = computed(() => member(note.value?.author_id))
const pinned = computed(() => summary.value?.pinned ?? note.value?.pinned ?? false)
/** @-mention candidates: people who can see this note. */
const mentionables = computed(() => {
  const n = note.value
  if (!n) return []
  if (n.visibility === 'private') return []
  if (n.visibility === 'workspace') return people.value.filter(m => m.role !== 'Client')
  return people.value.filter(m => memberHasAccess(m.id, n.project_id))
})

// ---------- load ----------
function apply(n: Note) {
  // A save that failed (offline) is newer than what the server has.
  const mine = noteSaves.unsaved(n.id)
  note.value = n
  base = { title: n.title, content: n.content }
  handed = { title: mine?.title ?? n.title, content: mine?.content ?? n.content }
  title.value = handed.title
  content.value = loadedContent.value = handed.content
  stale.value = false
  editorKey.value++
  if (mine) noteSaves.retry(n.id)
  syncStatus()
  nextTick(autosize)
}
let loadSeq = 0
const unavailable = (e: unknown) => e instanceof ApiError && (e.status === 404 || e.status === 403)
async function load(id: number) {
  const seq = ++loadSeq
  loading.value = true
  try {
    // Back on a note whose last save is still under way: the answer must include it.
    await noteSaves.idle(id)
    const n = await fetchNote(id)
    if (seq !== loadSeq) return
    apply(n)
    if (focusTitleOf.value === id) { focusTitleOf.value = null; nextTick(() => titleEl.value?.focus()) }
  } catch (e) {
    if (seq !== loadSeq) return
    if (unavailable(e)) { toast.error('This note is not available'); emit('missing') }
    else fail(e)
  } finally { if (seq === loadSeq) loading.value = false }
}
/** The open note may have changed elsewhere: takes the server's version, or offers it while I'm busy. */
async function refresh() {
  const id = props.noteId
  if (note.value?.id !== id) return
  const seq = ++loadSeq
  try {
    await noteSaves.idle(id)
    const before = saves
    const n = await fetchNote(id)
    if (seq !== loadSeq || !note.value) return
    if (saves !== before) { void refresh(); return }
    if (n.title === base.title && n.content === base.content) { note.value = n; stale.value = false }
    else if (busy()) stale.value = true
    else apply(n)
  } catch (e) {
    if (seq === loadSeq && unavailable(e)) {
      note.value = null // nothing left to save to
      toast('This note was deleted or is no longer shared with you')
      emit('missing')
    }
  }
}
watch(() => props.noteId, (id, old) => {
  if (old != null) { stopNoteEditing(); flush(); unloadComments(old) }
  note.value = null
  focused.value = false // the old editor goes without a blur
  stale.value = false
  activeCommentId.value = null
  void load(id)
  void loadComments(id)
}, { immediate: true })
// Events were missed while the connection was down (or the note never loaded).
watch(connected, (v, old) => { if (v && old === false) void (note.value ? refresh() : load(props.noteId)) })

// ---------- autosave ----------
const cleanTitle = (value: string) => singleLine(value, MAX_TITLE).trim()
function syncStatus() {
  const id = props.noteId
  status.value = isDirty() ? 'unsaved' : noteSaves.failed(id) ? 'error' : noteSaves.unsaved(id) ? 'saving' : 'saved'
}
function schedule() {
  if (!canEdit.value) return
  clearTimeout(timer)
  timer = setTimeout(flush, SAVE_DELAY)
  syncStatus()
}
/** Hands local changes to `noteSaves` now (synchronously, so it is safe to call right before switching notes). */
function flush() {
  clearTimeout(timer)
  const n = note.value
  if (!n?.can_edit) return
  const patch: NotePatch = {}
  if (title.value !== handed.title) patch.title = cleanTitle(title.value)
  if (content.value !== handed.content) patch.content = content.value
  if (Object.keys(patch).length) {
    handed = { title: title.value, content: content.value }
    saves++
    noteSaves.save(n.id, patch)
  }
  syncStatus()
}
const offSettled = noteSaves.onSettled(o => {
  if (o.id !== props.noteId || note.value?.id !== o.id) return
  saves++
  if (o.ok) {
    // What I didn't send but came back different was changed by someone else.
    if (o.patch.title !== undefined) base.title = o.result.title
    if (o.patch.content !== undefined) base.content = o.result.content
    if (o.result.title !== base.title || o.result.content !== base.content) stale.value = true
    note.value = o.result
  }
  syncStatus()
  if (stale.value && !busy()) void refresh()
})
watch(title, () => { if (note.value && title.value !== handed.title) { schedule(); signalEditing() } })
function onContent(v: string) {
  content.value = v
  if (note.value && v !== handed.content) { schedule(); signalEditing() }
}
function onFocus() {
  focused.value = true
  signalEditing()
}
function onBlur() {
  focused.value = false
  // Title → body (or back) is not "stopped editing": only tell others once focus really left.
  setTimeout(() => { if (!focused.value) stopNoteEditing() })
  flush()
  if (stale.value && !busy()) void refresh()
}
const retry = () => { noteSaves.retry(props.noteId); syncStatus() }

// Before `saveOnUnload` (lib/editor/saveQueue.ts) looks at what is unsaved, hence capturing.
const onHidden = () => { if (document.hidden) flush() }
onMounted(() => {
  window.addEventListener('beforeunload', flush, true)
  window.addEventListener('pagehide', flush, true)
  document.addEventListener('visibilitychange', onHidden)
})
onBeforeUnmount(() => {
  window.removeEventListener('beforeunload', flush, true)
  window.removeEventListener('pagehide', flush, true)
  document.removeEventListener('visibilitychange', onHidden)
  stopNoteEditing(); flush(); offSettled(); unloadComments(props.noteId)
  loadSeq++ // answers still on their way are for nobody
})

// ---------- live presence: "X is editing" (websocket `note_editing`, shared notes only) ----------
function signalEditing() {
  const n = note.value
  if (n && n.can_edit && n.visibility !== 'private' && focused.value) noteEditingActivity(n.id)
}
const editors = computed(() => editingNote(props.noteId).map(id => member(id)).filter((m): m is Member => !!m))
const editorsText = computed(() => {
  const names = editors.value.map(m => m.name.split(' ')[0])
  return names.length ? `${names.join(' and ')} ${names.length > 1 ? 'are' : 'is'} editing` : ''
})

// ---------- realtime ----------
watch(remoteNote, ev => {
  const n = note.value
  if (!ev || ev.id !== props.noteId || !n) return
  if (ev.note) {
    if (ev.mine && noteSaves.unsaved(ev.id)) return // echo of my own save
    // `updated_at` has 1 s resolution: someone else's change in the same second as mine counts.
    if (ev.mine ? ev.note.updated_at <= n.updated_at : ev.note.updated_at < n.updated_at) return
    if (stale.value && busy()) return // known already
  }
  void refresh()
})
/** "Reload": clicking it took the focus away, so my text went out first. */
async function reloadRemote() {
  const id = props.noteId
  flush()
  await noteSaves.idle(id)
  if (id === props.noteId) void refresh()
}

// ---------- title ----------
function autosize() {
  const el = titleEl.value
  if (!el) return
  el.style.height = 'auto'
  el.style.height = `${el.scrollHeight}px`
}
function onTitleInput() {
  // A pasted line break: a title is one line.
  if (/[\r\n]/.test(title.value)) title.value = singleLine(title.value, MAX_TITLE)
  nextTick(autosize)
}
function onTitleKey(e: KeyboardEvent) {
  if (e.key === 'Enter' || (e.key === 'ArrowDown' && titleEl.value?.selectionStart === title.value.length)) {
    e.preventDefault()
    editorRef.value?.focus()
  }
}

// ---------- header actions ----------
async function changeVisibility(v: { visibility: NoteVisibility; project_id: number | null }) {
  const n = note.value
  if (!n) return
  try {
    flush()
    await noteSaves.idle(n.id)
    const res = await saveNote(n.id, v)
    if (note.value?.id === n.id) note.value = res
    toast.success(v.visibility === 'private' ? 'Note is now private' : v.visibility === 'workspace' ? 'Shared with the workspace' : 'Shared with the project')
  } catch (e) { fail(e) }
}
function togglePin() { if (note.value) void setPinned(note.value.id, !pinned.value) }
async function remove() {
  const n = note.value
  if (!n) return
  flush()
  await noteSaves.idle(n.id)
  if (await deleteNote(n.id)) emit('deleted', n.id)
}
function copyLink() {
  navigator.clipboard?.writeText(`${location.origin}/#/notes/${props.noteId}`).then(() => toast.success('Link copied'), () => toast.error("Couldn't copy the link"))
}
function exportMarkdown() {
  if (note.value) exportNote({ title: title.value, content: content.value }).catch(fail)
}
async function upload(file: File) {
  const r = await uploadNoteFile(props.noteId, file)
  return r ? { url: r.url, name: r.name, mime: r.mime, size: r.size } : null
}

// ---------- inline comments (stores/noteComments.ts, lib/editor/comments.ts) ----------
const comments = computed(() => commentsByNote.value[props.noteId] ?? [])
/** Anchor ids in document order (only parsed while the note has comments). */
const anchors = computed<string[]>(old => {
  const stored = comments.value.length ? parseStored(content.value) : null
  const ids = stored && 'doc' in stored ? anchorOrder(stored.doc) : []
  // The same array while typing moves no anchor: nothing below (threads, comment cards) recomputes.
  return old && ids.length === old.length && ids.every((id, i) => id === old[i]) ? old : ids
})
/** Threads: top-level comments in reading order; replies (one level) by their parent, oldest first. */
const orderedComments = computed(() => orderComments(comments.value.filter(c => c.parent_id == null), anchors.value))
const repliesOf = computed(() => {
  const out: Record<number, NoteComment[]> = {}
  for (const c of comments.value) if (c.parent_id != null) (out[c.parent_id] ??= []).push(c)
  return out
})
const openCount = computed(() => orderedComments.value.filter(c => !c.resolved_at).length)
const commentState = computed<CommentState>(() => {
  const state: CommentState = {}
  for (const c of comments.value) if (c.anchor) state[c.anchor] = c.resolved_at ? 'resolved' : 'open'
  return state
})
const activeAnchor = computed(() => comments.value.find(c => c.id === activeCommentId.value)?.anchor ?? null)
/** Rail beside the editor (xl) — collapsible, remembered; below xl the comments open in a sheet. */
const railOpen = ref(readRailPref())
const sheetOpen = ref(false)
function readRailPref() { try { return localStorage.getItem('arnotes-note-comments') !== 'closed' } catch { return true } }
watch(railOpen, v => { try { localStorage.setItem('arnotes-note-comments', v ? 'open' : 'closed') } catch { /* private mode */ } })
const showRail = computed(() => isWide.value && railOpen.value && comments.value.length > 0)
watch(isWide, wide => { if (wide) sheetOpen.value = false })
function revealComments() {
  if (isWide.value) railOpen.value = true
  else sheetOpen.value = true
}
function toggleComments() {
  if (isWide.value) railOpen.value = !showRail.value
  else sheetOpen.value = !sheetOpen.value
}

async function onComment(draft: CommentDraft) {
  const id = props.noteId
  const created = await addComment(id, draft)
  if (!created) return false
  if (id !== props.noteId) return true
  activeCommentId.value = created.id
  if (isWide.value) railOpen.value = true
  return true
}
/** Clicked highlighted text in the note → its card. */
function activateAnchor(anchor: string) {
  const c = comments.value.find(x => x.anchor === anchor)
  if (!c) return
  activeCommentId.value = c.id
  revealComments()
}
/** Clicked a card → scroll to (and select) its text in the note. */
function selectComment(c: NoteComment) {
  activeCommentId.value = c.id
  if (!c.anchor || !anchors.value.includes(c.anchor)) return
  if (sheetOpen.value) sheetOpen.value = false
  nextTick(() => editorRef.value?.revealCommentAnchor(c.anchor!))
}
/** Resolves false when it wasn't saved (the panel keeps the text). */
async function onReply(parent: NoteComment, body: string) {
  const created = await addComment(parent.note_id, { anchor: null, quote: '', body, parent_id: parent.id })
  if (created && parent.note_id === props.noteId) activeCommentId.value = parent.id
  return !!created
}
/** Comment to flash (a reply opened from the Inbox); cleared after the highlight. */
const flashId = ref<number | null>(null)
let flashTimer: ReturnType<typeof setTimeout> | undefined
// Inbox / toast → reveal the comment (its thread) once this note's comments are loaded.
watch([commentFocus, () => commentsByNote.value[props.noteId], () => note.value?.id], ([req, list, loaded]) => {
  if (!req || req.noteId !== props.noteId || !list || loaded !== props.noteId) return
  commentFocus.value = null
  const c = req.commentId == null ? undefined : list.find(x => x.id === req.commentId)
  if (!c) { if (list.length) revealComments(); if (req.commentId != null) toast('That comment was deleted'); return }
  const top = (c.parent_id != null && list.find(x => x.id === c.parent_id)) || c
  revealComments()
  selectComment(top)
  flashId.value = c.id
  clearTimeout(flashTimer)
  flashTimer = setTimeout(() => { flashId.value = null }, 2400)
}, { immediate: true })
async function removeComment(c: NoteComment) {
  const n = repliesOf.value[c.id]?.length ?? 0
  const ok = await confirmDialog({ title: 'Delete comment?', description: `The comment${n ? ` and its ${n} ${n === 1 ? 'reply' : 'replies'} are` : ' is'} removed for everyone. This can’t be undone.`, confirmLabel: 'Delete' })
  if (!ok || !(await deleteComment(c))) return
  if (activeCommentId.value === c.id) activeCommentId.value = null
  if (c.anchor && canEdit.value) editorRef.value?.removeCommentAnchor(c.anchor)
}
</script>

<template>
  <section class="flex h-full min-h-0 flex-col" aria-label="Note">
    <!-- Header -->
    <header class="flex h-11 shrink-0 items-center gap-1.5 border-b px-2 sm:px-3">
      <button class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground md:hidden" aria-label="Back to notes" @click="emit('back')">
        <ArrowLeft class="size-4" />
      </button>
      <span v-if="note && !canEdit" class="chip chip-ghost">Read only</span>
      <span v-else-if="note" class="flex items-center gap-1 text-[11px] text-faint" aria-live="polite">
        <template v-if="status === 'saving'"><Loader2 class="size-3 animate-spin" /> Saving…</template>
        <template v-else-if="status === 'unsaved'">Unsaved</template>
        <button v-else-if="status === 'error'" class="flex items-center gap-1 text-destructive hover:underline" @click="retry"><CircleAlert class="size-3" /> Couldn't save · Retry</button>
        <template v-else><Check class="size-3" /> Saved</template>
      </span>
      <button v-if="stale" class="chip border-primary/40 text-primary" title="Someone else changed this note" @click="reloadRemote">
        <RefreshCw class="size-3" /> Newer version · Reload
      </button>
      <div v-if="editors.length" class="flex min-w-0 items-center gap-1.5 rounded-md text-[11px] font-medium"
        :class="focused ? 'bg-accent px-2 py-0.5 text-foreground' : 'text-muted-foreground'" aria-live="polite">
        <span class="relative flex size-2 shrink-0">
          <span class="absolute inline-flex size-full animate-ping rounded-full opacity-60 motion-reduce:hidden" :style="{ background: editors[0].color }" />
          <span class="relative inline-flex size-2 rounded-full" :style="{ background: editors[0].color }" />
        </span>
        <MemberAvatar v-for="m in editors" :key="m.id" :member="m" :size="16" class="max-sm:hidden" />
        <span class="truncate">{{ editorsText }}…<template v-if="focused"> · the last save wins</template></span>
      </div>
      <div class="flex-1" />

      <template v-if="note">
        <button v-if="comments.length" :class="cn('chip', (showRail || sheetOpen) && 'bg-accent text-foreground')" :aria-pressed="showRail || sheetOpen"
          :title="`${openCount} open comment${openCount === 1 ? '' : 's'}`" :aria-label="`Comments, ${openCount} open`" @click="toggleComments">
          <MessageSquare class="size-3.5" /><span class="tabular-nums">{{ openCount }}</span>
        </button>
        <NoteVisibilityMenu :visibility="note.visibility" :project-id="note.project_id" :disabled="!canShare" @change="changeVisibility" />
        <button v-if="canEdit" :class="cn('grid size-7 place-items-center rounded-md hover:bg-accent', pinned ? 'text-primary' : 'text-muted-foreground hover:text-foreground')"
          :title="pinned ? 'Unpin' : 'Pin to top'" :aria-pressed="pinned" @click="togglePin">
          <Pin :class="cn('size-4', pinned && 'fill-current')" />
        </button>
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="More actions"><Ellipsis class="size-4" /></button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" class="w-48">
            <DropdownMenuItem class="h-7 text-[13px]" @select="copyLink"><Link2 class="size-3.5" /> Copy link</DropdownMenuItem>
            <DropdownMenuItem class="h-7 text-[13px]" @select="exportMarkdown"><Download class="size-3.5" /> Export as Markdown</DropdownMenuItem>
            <DropdownMenuItem v-if="canEdit" class="h-7 text-[13px]" @select="togglePin"><PinOff v-if="pinned" class="size-3.5" /><Pin v-else class="size-3.5" /> {{ pinned ? 'Unpin' : 'Pin to top' }}</DropdownMenuItem>
            <template v-if="canDelete">
              <DropdownMenuSeparator />
              <DropdownMenuItem class="h-7 text-[13px] text-destructive focus:text-destructive" @select="remove"><Trash2 class="size-3.5" /> Delete note</DropdownMenuItem>
            </template>
          </DropdownMenuContent>
        </DropdownMenu>
      </template>
    </header>

    <!-- Body (+ comments rail on xl) -->
    <div class="flex min-h-0 flex-1">
    <div class="min-h-0 min-w-0 flex-1 overflow-y-auto">
      <div v-if="loading" class="space-y-3 px-3 py-8 sm:px-14 xl:px-20">
        <div class="h-7 w-2/3 animate-pulse rounded bg-muted" />
        <div class="h-4 w-1/3 animate-pulse rounded bg-muted/70" />
        <div class="h-24 animate-pulse rounded bg-muted/50" />
      </div>
      <div v-else-if="note" class="px-3 pt-6 pb-24 sm:px-14 xl:px-20">
        <textarea ref="titleEl" v-model="title" rows="1" placeholder="Untitled" aria-label="Note title" :maxlength="MAX_TITLE" :readonly="!canEdit"
          class="block w-full resize-none overflow-hidden bg-transparent text-[22px] leading-tight font-semibold tracking-tight outline-none placeholder:text-faint"
          @input="onTitleInput" @keydown="onTitleKey" @focus="onFocus" @blur="onBlur" />
        <div class="mt-1.5 mb-4 flex flex-wrap items-center gap-x-1.5 text-[11px] text-faint">
          <span v-if="author">{{ author.name }}</span><span v-if="author">·</span>
          <span :title="note.updated_at">Edited {{ timeAgo(note.updated_at) }}</span>
        </div>
        <RichEditor :key="`${note.id}:${editorKey}`" ref="editorRef" :model-value="loadedContent" preset="full" label="Note content"
          placeholder="Write something… use #tags to organise, / for blocks" :editable="canEdit" :mentionables="mentionables"
          :tags="tagSuggestions" :tag-hints="projectTagHints" :upload="canEdit ? upload : undefined" ai
          :comment="onComment" :comment-state="commentState" :active-comment="activeAnchor"
          @update:model-value="onContent" @focus="onFocus" @blur="onBlur" @activate-comment="activateAnchor" />
      </div>
      <div v-else class="grid h-full place-items-center text-xs text-faint"><NotebookPen class="size-5" /></div>
    </div>
    <aside v-if="note && showRail" class="w-[300px] shrink-0 border-l bg-canvas">
      <NoteCommentsPanel :comments="orderedComments" :replies="repliesOf" :mentionables="mentionables" :flash-id="flashId" :anchors="anchors" :active-id="activeCommentId" :can-edit-note="canEdit"
        :note-author-id="note.author_id" :private-note="note.visibility === 'private'" closable
        @select="selectComment" :reply="onReply" @remove="removeComment" @close="railOpen = false" />
    </aside>
    </div>

    <Sheet v-if="note" v-model:open="sheetOpen">
      <SheetContent side="right" class="w-[340px] max-w-[90vw] gap-0 p-0" :show-close-button="false">
        <SheetTitle class="sr-only">Comments</SheetTitle>
        <SheetDescription class="sr-only">Comments on this note</SheetDescription>
        <NoteCommentsPanel :comments="orderedComments" :replies="repliesOf" :mentionables="mentionables" :flash-id="flashId" :anchors="anchors" :active-id="activeCommentId" :can-edit-note="canEdit"
          :note-author-id="note.author_id" :private-note="note.visibility === 'private'" closable
          @select="selectComment" :reply="onReply" @remove="removeComment" @close="sheetOpen = false" />
      </SheetContent>
    </Sheet>
  </section>
</template>
