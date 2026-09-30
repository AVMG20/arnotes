<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import {
  ArrowLeft, Check, CircleAlert, Ellipsis, Link2, ListTodo, Loader2, MessageSquare, NotebookPen, Pin, PinOff, RefreshCw, Sparkles, Tags, Text, Trash2, X,
} from '@lucide/vue'
import { toast } from 'vue-sonner'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuLabel, DropdownMenuSeparator, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import RichEditor from '@/components/editor/RichEditor.vue'
import type { CommentDraft } from '@/components/editor/types'
import NoteCommentsPanel from '@/components/notes/NoteCommentsPanel.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import NoteVisibilityMenu from '@/components/notes/NoteVisibilityMenu.vue'
import ExtractTasksDialog from '@/components/notes/ExtractTasksDialog.vue'
import { ApiError } from '@/lib/api'
import { confirmDialog } from '@/lib/confirm'
import { anchorOrder, orderComments, type CommentState } from '@/lib/editor/comments'
import { parseStored } from '@/lib/editor/content'
import { isWide } from '@/lib/viewport'
import { plainText, timeAgo } from '@/lib/meta'
import { appendTagToContent, tagChipStyle } from '@/lib/tags'
import type { Member, Note, NoteComment, NotePatch, NoteVisibility } from '@/lib/types'
import { cn } from '@/lib/utils'
import { data, isAdmin, me, member, memberHasAccess } from '@/stores/workspace'
import { editingNote, noteEditingActivity, stopNoteEditing } from '@/stores/realtime'
import {
  aiAvailable, aiJson, deleteNote, fail, fetchNote, focusTitleOf, noteById, projectTagHints, suggestTags as tagSuggestions, remoteNote, saveNote, saveNoteOnUnload,
  setPinned, uploadNoteFile,
} from '@/stores/notes'
import { addComment, commentsByNote, deleteComment, loadComments, unloadComments } from '@/stores/noteComments'

/*
 * Right pane: one note. Title + RichEditor (full preset). Debounced autosave (PATCH after 600 ms
 * idle; flushed on blur, note switch, unmount and page unload). Remote changes (realtime `note`
 * events) reload the note only while I'm not editing it; otherwise a "Reload" hint appears and
 * the reload happens on blur if I left no unsaved changes.
 */
const props = defineProps<{ noteId: number }>()
const emit = defineEmits<{ back: []; deleted: [id: number]; missing: [] }>()

const SAVE_DELAY = 600
const note = shallowRef<Note | null>(null)
const loading = ref(true)
const title = ref('')
const content = ref('')
/** What the server has (last successful / in-flight save): dirty = local ≠ saved. */
const saved = { title: '', content: '' }
const editorKey = ref(0)
const status = ref<'saved' | 'saving' | 'unsaved' | 'error'>('saved')
const stale = ref(false)
const focused = ref(false)
let pending = 0
let timer: ReturnType<typeof setTimeout> | undefined
let chain: Promise<unknown> = Promise.resolve()

/** Comment card selected in the rail / clicked in the note (see "inline comments" below). */
const activeCommentId = ref<number | null>(null)
const suggested = ref<string[]>([]) // AI tag suggestions for the open note
const suggesting = ref(false)
const editorRef = ref<InstanceType<typeof RichEditor> | null>(null)
const titleEl = ref<HTMLTextAreaElement>()

const summary = computed(() => noteById.value.get(props.noteId))
const canEdit = computed(() => !!note.value?.can_edit)
const isAuthor = computed(() => note.value?.author_id != null && note.value.author_id === me.value?.id)
const canDelete = computed(() => !!note.value && (isAuthor.value || (isAdmin.value && note.value.visibility !== 'private')))
const canShare = computed(() => !!note.value && canEdit.value && (isAuthor.value || isAdmin.value))
const isDirty = () => title.value !== saved.title || content.value !== saved.content
const busy = () => focused.value || pending > 0 || timer !== undefined || isDirty()
const author = computed(() => member(note.value?.author_id))
const pinned = computed(() => summary.value?.pinned ?? note.value?.pinned ?? false)
/** @-mention candidates: people who can see this note. */
const mentionables = computed(() => {
  const n = note.value
  if (!n) return []
  if (n.visibility === 'private') return []
  if (n.visibility === 'workspace') return data.value.members.filter(m => m.role !== 'Client')
  return data.value.members.filter(m => memberHasAccess(m.id, n.project_id))
})

// ---------- load ----------
function apply(n: Note) {
  note.value = n
  title.value = n.title
  content.value = n.content
  saved.title = n.title
  saved.content = n.content
  stale.value = false
  status.value = 'saved'
  editorKey.value++
  nextTick(autosize)
}
let loadSeq = 0
async function load(id: number) {
  const seq = ++loadSeq
  loading.value = !note.value || note.value.id !== id
  try {
    const n = await fetchNote(id)
    if (seq !== loadSeq || id !== props.noteId) return
    apply(n)
    if (focusTitleOf.value === id) { focusTitleOf.value = null; nextTick(() => titleEl.value?.focus()) }
  } catch (e) {
    if (seq !== loadSeq) return
    if (e instanceof ApiError && (e.status === 404 || e.status === 403)) { toast.error('This note is not available'); emit('missing') }
    else fail(e)
  } finally { if (seq === loadSeq) loading.value = false }
}
watch(() => props.noteId, (id, old) => {
  if (old != null) { stopNoteEditing(); flush(); unloadComments(old) }
  suggested.value = []
  note.value = null
  activeCommentId.value = null
  void load(id)
  void loadComments(id)
}, { immediate: true })

// ---------- autosave ----------
function schedule() {
  if (!canEdit.value) return
  status.value = 'unsaved'
  clearTimeout(timer)
  timer = setTimeout(() => { timer = undefined; flush() }, SAVE_DELAY)
}
function changes(): NotePatch | null {
  const patch: NotePatch = {}
  if (title.value !== saved.title) patch.title = title.value
  if (content.value !== saved.content) patch.content = content.value
  return Object.keys(patch).length ? patch : null
}
/** Sends local changes now (captured synchronously, so it is safe to call right before switching notes). */
function flush() {
  clearTimeout(timer); timer = undefined
  const n = note.value
  const patch = changes()
  if (!n || !n.can_edit || !patch) return chain
  const id = n.id
  const before = { ...saved }
  Object.assign(saved, patch)
  pending++
  status.value = 'saving'
  chain = chain.then(() => saveNote(id, patch)).then(res => {
    if (note.value?.id === id) note.value = res
  }).catch(e => {
    if (note.value?.id === id) { Object.assign(saved, before); status.value = 'error' }
    fail(e)
  }).finally(() => {
    pending--
    if (note.value?.id !== id || pending) return
    if (status.value !== 'error') status.value = isDirty() ? 'unsaved' : 'saved'
    // A remote change arrived meanwhile and I'm idle now: take it.
    if (stale.value && !busy()) void load(id)
  })
  return chain
}
watch(title, v => { if (note.value && v !== saved.title) { schedule(); signalEditing() } })
function onContent(v: string) {
  content.value = v
  if (note.value && v !== saved.content) { schedule(); signalEditing() }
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
  if (stale.value && !busy()) void load(props.noteId)
}
function retry() { status.value = 'unsaved'; flush() }

function beforeUnload() {
  const n = note.value, patch = changes()
  if (n?.can_edit && patch) saveNoteOnUnload(n.id, patch)
}
onMounted(() => window.addEventListener('beforeunload', beforeUnload))
onBeforeUnmount(() => { window.removeEventListener('beforeunload', beforeUnload); stopNoteEditing(); flush(); unloadComments(props.noteId) })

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
  if (!ev || ev.id !== props.noteId || !note.value) return
  if (ev.deleted) {
    if (!ev.mine) { toast('This note was deleted or is no longer shared with you'); emit('missing') }
    return
  }
  const incoming = ev.note!
  if (incoming.updated_at <= note.value.updated_at) return
  if (ev.mine && pending) return // echo of my own save
  if (busy()) stale.value = true
  else void load(props.noteId)
})
function reloadRemote() { void load(props.noteId) }

// ---------- title ----------
function autosize() {
  const el = titleEl.value
  if (!el) return
  el.style.height = 'auto'
  el.style.height = `${el.scrollHeight}px`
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
    await flush()
    const res = await saveNote(n.id, v)
    if (note.value?.id === n.id) note.value = res
    toast.success(v.visibility === 'private' ? 'Note is now private' : v.visibility === 'workspace' ? 'Shared with the workspace' : 'Shared with the project')
  } catch (e) { fail(e) }
}
function togglePin() { if (note.value) void setPinned(note.value.id, !pinned.value) }
async function remove() {
  const n = note.value
  if (!n) return
  await flush()
  if (await deleteNote(n.id)) emit('deleted', n.id)
}
function copyLink() {
  navigator.clipboard?.writeText(`${location.origin}/#/notes/${props.noteId}`).then(() => toast.success('Link copied'), () => toast.error("Couldn't copy the link"))
}
async function upload(file: File) {
  const r = await uploadNoteFile(props.noteId, file)
  return r ? { url: r.url, name: r.name, mime: r.mime, size: r.size } : null
}

// ---------- AI ----------
const aiContext = () => `${title.value}\n\n${plainText(content.value)}`.slice(0, 24000)
async function suggestTags() {
  suggesting.value = true
  try {
    const r = await aiJson<{ tags: string[] }>('suggest-tags', aiContext())
    const have = new Set(note.value?.tags ?? [])
    suggested.value = (r.tags ?? []).map(t => t.toLowerCase().replace(/^#/, '').replace(/\s+/g, '-')).filter(t => t && !have.has(t)).slice(0, 8)
    if (!suggested.value.length) toast('No new tags to suggest')
  } catch (e) { fail(e) } finally { suggesting.value = false }
}
function addTag(tag: string) {
  content.value = appendTagToContent(content.value, tag)
  editorKey.value++ // remount so the editor shows the appended tag
  suggested.value = suggested.value.filter(t => t !== tag)
  schedule()
}
const extracted = ref<{ title: string; description: string }[]>([])
const extractOpen = ref(false)
const extracting = ref(false)
async function extractTasks() {
  extracting.value = true
  try {
    const r = await aiJson<{ tasks: { title: string; description: string }[] }>('extract-tasks', aiContext())
    extracted.value = (r.tasks ?? []).filter(t => t.title?.trim())
    if (!extracted.value.length) { toast('No action items found in this note'); return }
    extractOpen.value = true
  } catch (e) { fail(e) } finally { extracting.value = false }
}
/** Streams a summary into the editor's AI preview at the top of the note (Insert / Discard there). */
function summarize() {
  if (!editorRef.value?.runAi({ action: 'summarize' }, { at: 'start' })) toast('Write something first, or wait for the current AI result')
}
const hasBody = computed(() => !!plainText(content.value).trim())

// ---------- inline comments (stores/noteComments.ts, lib/editor/comments.ts) ----------
const comments = computed(() => commentsByNote.value[props.noteId] ?? [])
/** Anchor ids in document order (only parsed while the note has comments). */
const anchors = computed(() => {
  if (!comments.value.length) return []
  const stored = parseStored(content.value)
  return stored && 'doc' in stored ? anchorOrder(stored.doc) : []
})
const orderedComments = computed(() => orderComments(comments.value, anchors.value))
const openCount = computed(() => comments.value.filter(c => !c.resolved_at).length)
const commentState = computed<CommentState>(() => {
  const state: CommentState = {}
  for (const c of comments.value) if (c.anchor) state[c.anchor] = c.resolved_at ? 'resolved' : 'open'
  return state
})
const activeAnchor = computed(() => comments.value.find(c => c.id === activeCommentId.value)?.anchor ?? null)
/** Rail beside the editor (xl) — collapsible, remembered; below xl the comments open in a sheet. */
const railOpen = ref(readRailPref())
const sheetOpen = ref(false)
function readRailPref() { try { return localStorage.getItem('folio-note-comments') !== 'closed' } catch { return true } }
watch(railOpen, v => { try { localStorage.setItem('folio-note-comments', v ? 'open' : 'closed') } catch { /* private mode */ } })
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
  const created = await addComment(props.noteId, draft)
  if (!created) return false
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
async function removeComment(c: NoteComment) {
  const ok = await confirmDialog({ title: 'Delete comment?', description: 'The comment is removed for everyone. This can’t be undone.', confirmLabel: 'Delete' })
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
        <DropdownMenu v-if="aiAvailable">
          <DropdownMenuTrigger as-child>
            <button class="chip" :disabled="suggesting || extracting" title="AI">
              <Loader2 v-if="suggesting || extracting" class="size-3.5 animate-spin" /><Sparkles v-else class="size-3.5 text-primary" />
              <span class="max-sm:hidden">AI</span>
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" class="w-56">
            <DropdownMenuLabel class="text-xs font-normal text-muted-foreground">AI for this note</DropdownMenuLabel>
            <DropdownMenuItem class="h-7 text-[13px]" :disabled="!canEdit" @select="suggestTags"><Tags class="size-3.5" /> Suggest tags</DropdownMenuItem>
            <DropdownMenuItem class="h-7 text-[13px]" @select="extractTasks"><ListTodo class="size-3.5" /> Create tasks from note</DropdownMenuItem>
            <DropdownMenuItem v-if="canEdit" class="h-7 text-[13px]" :disabled="!hasBody" @select="summarize"><Text class="size-3.5" /> Summarize</DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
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
        <textarea ref="titleEl" v-model="title" rows="1" placeholder="Untitled" aria-label="Note title" maxlength="300" :readonly="!canEdit"
          class="block w-full resize-none overflow-hidden bg-transparent text-[22px] leading-tight font-semibold tracking-tight outline-none placeholder:text-faint"
          @input="autosize" @keydown="onTitleKey" @focus="onFocus" @blur="onBlur" />
        <div class="mt-1.5 mb-4 flex flex-wrap items-center gap-x-1.5 text-[11px] text-faint">
          <span v-if="author">{{ author.name }}</span><span v-if="author">·</span>
          <span :title="note.updated_at">Edited {{ timeAgo(note.updated_at) }}</span>
        </div>
        <div v-if="suggested.length" class="mb-4 flex flex-wrap items-center gap-1.5 rounded-lg border border-dashed px-2.5 py-2">
          <Sparkles class="size-3.5 text-primary" />
          <span class="text-xs text-muted-foreground">Suggested tags</span>
          <button v-for="tag in suggested" :key="tag" class="inline-flex h-5 items-center rounded px-1.5 text-[11px] font-medium hover:brightness-110" :style="tagChipStyle(tag)" :title="`Add #${tag}`" @click="addTag(tag)">+ #{{ tag }}</button>
          <button class="ml-auto grid size-5 place-items-center rounded text-faint hover:text-foreground" aria-label="Dismiss suggestions" @click="suggested = []"><X class="size-3" /></button>
        </div>
        <RichEditor :key="`${note.id}:${editorKey}`" ref="editorRef" :model-value="content" preset="full" label="Note content"
          placeholder="Write something… use #tags to organise, / for blocks" :editable="canEdit" :mentionables="mentionables"
          :tags="tagSuggestions" :tag-hints="projectTagHints" :upload="canEdit ? upload : undefined" :ai="aiAvailable && canEdit"
          :comment="onComment" :comment-state="commentState" :active-comment="activeAnchor"
          @update:model-value="onContent" @focus="onFocus" @blur="onBlur" @activate-comment="activateAnchor" />
      </div>
      <div v-else class="grid h-full place-items-center text-xs text-faint"><NotebookPen class="size-5" /></div>
    </div>
    <aside v-if="note && showRail" class="w-[300px] shrink-0 border-l bg-canvas">
      <NoteCommentsPanel :comments="orderedComments" :anchors="anchors" :active-id="activeCommentId" :can-edit-note="canEdit"
        :note-author-id="note.author_id" :private-note="note.visibility === 'private'" closable
        @select="selectComment" @remove="removeComment" @close="railOpen = false" />
    </aside>
    </div>

    <Sheet v-if="note" v-model:open="sheetOpen">
      <SheetContent side="right" class="w-[340px] max-w-[90vw] gap-0 p-0" :show-close-button="false">
        <SheetTitle class="sr-only">Comments</SheetTitle>
        <SheetDescription class="sr-only">Comments on this note</SheetDescription>
        <NoteCommentsPanel :comments="orderedComments" :anchors="anchors" :active-id="activeCommentId" :can-edit-note="canEdit"
          :note-author-id="note.author_id" :private-note="note.visibility === 'private'" closable
          @select="selectComment" @remove="removeComment" @close="sheetOpen = false" />
      </SheetContent>
    </Sheet>

    <ExtractTasksDialog v-if="note" v-model:open="extractOpen" :tasks="extracted" :note-id="note.id" :note-title="title" :default-project-id="note.project_id" />
  </section>
</template>
