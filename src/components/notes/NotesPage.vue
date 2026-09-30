<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { ArrowLeft, NotebookPen, Plus } from '@lucide/vue'
import NotesTagsPanel from '@/components/notes/NotesTagsPanel.vue'
import NotesList, { type NoteRow } from '@/components/notes/NotesList.vue'
import NoteEditor from '@/components/notes/NoteEditor.vue'
import NotesTrash from '@/components/notes/NotesTrash.vue'
import { appendTagToContent, expandTagToken, matchesTagRequirements, matchesText, parseQuery } from '@/lib/tags'
import type { NoteSearchHit, NoteSummary, NoteVisibility } from '@/lib/types'
import { me, navigate, peekTaskId, route } from '@/stores/workspace'
import {
  compareNotes, ensureNotes, knownTags, loadAiConfig, newNote, notes, notesLoaded, notesLoading, notesProject, notesQuery, notesScope,
  searchNotes,
} from '@/stores/notes'

/*
 * Notes (knowledge base): tags panel · list · editor. Routes `#/notes`, `#/notes/{id}`,
 * `#/notes/trash`. The search box is the filter: `#tag` tokens (prefix-expanding, all must match)
 * + free text (client-side over title/excerpt/tags, merged with server FTS from 3 chars).
 * Narrow screens show one pane at a time (list ↔ editor, tags behind a button).
 * Keys: c new note · / search · ↑/↓ or j/k move through the list.
 */
const noteId = computed(() => (route.value.name === 'notes' ? route.value.noteId ?? null : null))
const inTrash = computed(() => route.value.name === 'notes' && !!route.value.trash)
const pinnedOnly = ref(false)
const showTags = ref(false)
const listRef = ref<InstanceType<typeof NotesList> | null>(null)

onMounted(() => {
  void ensureNotes()
  void loadAiConfig()
  window.addEventListener('keydown', onKey)
})
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

// ---------- filtering ----------
const parsed = computed(() => parseQuery(notesQuery.value))
const requirements = computed(() => parsed.value.tags.map(t => expandTagToken(t, knownTags.value)))
const matchedTags = computed(() => new Set(requirements.value.flat()))
function inScope(n: NoteSummary) {
  switch (notesScope.value) {
    case 'mine': return n.author_id === me.value?.id
    case 'workspace': return n.visibility === 'workspace'
    case 'project': return n.visibility === 'project' && (notesProject.value == null || n.project_id === notesProject.value)
    default: return true
  }
}
const scoped = computed(() => notes.value.filter(inScope))

// Server search (global engine: content beyond the excerpt, typo tolerant), merged with local matches.
const serverHits = shallowRef(new Map<number, NoteSearchHit>())
const searching = ref(false)
let searchTimer: ReturnType<typeof setTimeout> | undefined
let searchSeq = 0
watch(() => parsed.value.text.trim(), text => {
  clearTimeout(searchTimer)
  const seq = ++searchSeq
  if (text.length < 2) { serverHits.value = new Map(); searching.value = false; return }
  searching.value = true
  searchTimer = setTimeout(async () => {
    try {
      const hits = await searchNotes(text)
      if (seq === searchSeq) serverHits.value = new Map(hits.map(h => [h.id, h]))
    } catch { if (seq === searchSeq) serverHits.value = new Map() } // local matching still works
    finally { if (seq === searchSeq) searching.value = false }
  }, 150)
})

const rows = computed<NoteRow[]>(() => {
  const text = parsed.value.text.trim()
  const hits = text.length >= 2 ? serverHits.value : new Map<number, NoteSearchHit>()
  const out: NoteRow[] = []
  for (const note of scoped.value) {
    if (pinnedOnly.value && !note.pinned) continue
    if (!matchesTagRequirements(note.tags, requirements.value)) continue
    const hit = hits.get(note.id)
    if (!hit && !matchesText(`${note.title} ${note.excerpt} ${note.tags.map(t => `#${t}`).join(' ')}`, text)) continue
    out.push({ note, snippet: hit?.snippet || undefined })
  }
  // While searching, the server's ranking (relevance, typos) leads; local-only matches follow.
  const rank = new Map([...hits.keys()].map((id, i) => [id, i]))
  return out.sort((a, b) => ((rank.get(a.note.id) ?? Infinity) - (rank.get(b.note.id) ?? Infinity)) || compareNotes(a.note, b.note))
})

// ---------- navigation ----------
const desktop = window.matchMedia('(min-width: 768px)')
const isDesktop = ref(desktop.matches)
const onMedia = (e: MediaQueryListEvent) => { isDesktop.value = e.matches }
desktop.addEventListener('change', onMedia)
onBeforeUnmount(() => desktop.removeEventListener('change', onMedia))

function open(id: number) {
  showTags.value = false
  if (id !== noteId.value) navigate({ name: 'notes', noteId: id })
}
/** Desktop landing on `#/notes`: show the first note (history replaced, not pushed). */
watch([notesLoaded, () => rows.value[0]?.note.id, noteId, inTrash, isDesktop], () => {
  if (!notesLoaded.value || noteId.value != null || inTrash.value || !isDesktop.value || route.value.name !== 'notes') return
  const first = rows.value[0]?.note.id
  if (first == null) return
  route.value = { name: 'notes', noteId: first }
  history.replaceState(null, '', `#/notes/${first}${peekTaskId.value ? `?task=${peekTaskId.value}` : ''}`)
}, { immediate: true })

let lastIndex = 0
watch([noteId, rows], () => { const i = rows.value.findIndex(r => r.note.id === noteId.value); if (i !== -1) lastIndex = i })
function move(delta: number) {
  const list = rows.value
  if (!list.length) return
  const i = list.findIndex(r => r.note.id === noteId.value)
  const next = i === -1 ? (delta > 0 ? 0 : list.length - 1) : Math.min(list.length - 1, Math.max(0, i + delta))
  open(list[next].note.id)
}
function afterDelete() {
  const list = rows.value
  if (isDesktop.value && list.length) open(list[Math.min(lastIndex, list.length - 1)].note.id)
  else navigate({ name: 'notes', noteId: null })
}
function backToList() { navigate({ name: 'notes', noteId: null }) }

async function create() {
  // New notes inherit the current filter context: exact #tags, workspace / project scope.
  const tags = parsed.value.tags.filter(t => knownTags.value.includes(t))
  const content = tags.reduce((doc, tag) => appendTagToContent(doc, tag), '')
  const visibility: NoteVisibility = notesScope.value === 'workspace' ? 'workspace' : notesScope.value === 'project' && notesProject.value != null ? 'project' : 'private'
  notesQuery.value = tags.length ? `${tags.map(t => `#${t}`).join(' ')} ` : ''
  pinnedOnly.value = false
  showTags.value = false
  await newNote({ content: tags.length ? content : undefined, visibility, project_id: visibility === 'project' ? notesProject.value : null })
}

function showAll() { pinnedOnly.value = false; notesQuery.value = ''; showTags.value = false; if (inTrash.value) navigate({ name: 'notes', noteId: null }) }
function showPinned() { pinnedOnly.value = !pinnedOnly.value; showTags.value = false; if (inTrash.value) navigate({ name: 'notes', noteId: null }) }
function showTrash() { showTags.value = false; navigate({ name: 'notes', trash: true }) }

// ---------- keyboard ----------
function typing(target: EventTarget | null) {
  const el = target as HTMLElement | null
  return !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))
}
function onKey(e: KeyboardEvent) {
  if (e.metaKey || e.ctrlKey || e.altKey || typing(e.target)) return
  if (document.querySelector('[role=dialog], [role=menu], [role=listbox]')) return
  const key = e.key
  if (key === 'c' || key === 'C') { e.preventDefault(); void create() }
  else if (key === '/') { e.preventDefault(); showTags.value = false; if (noteId.value != null && !isDesktop.value) backToList(); setTimeout(() => listRef.value?.focusSearch()) }
  else if (key === 'ArrowDown' || key === 'j') { e.preventDefault(); move(1) }
  else if (key === 'ArrowUp' || key === 'k') { e.preventDefault(); move(-1) }
}

// One pane at a time below md; tags replace the list below lg.
const mobilePane = computed(() => (noteId.value != null || inTrash.value ? 'editor' : showTags.value ? 'tags' : 'list'))
</script>

<template>
  <div class="flex min-h-0 flex-1">
    <!-- Tags -->
    <div :class="['min-h-0 w-full shrink-0 flex-col border-r bg-sidebar/40 md:w-[300px] lg:flex lg:w-[220px]',
      mobilePane === 'tags' ? 'flex' : 'hidden', showTags ? 'md:flex' : 'md:hidden']">
      <div class="flex h-11 shrink-0 items-center gap-2 border-b px-2 lg:hidden">
        <button class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="Back to notes" @click="showTags = false">
          <ArrowLeft class="size-4" />
        </button>
        <span class="text-[13px] font-semibold">Tags</span>
      </div>
      <NotesTagsPanel v-model:query="notesQuery" class="min-h-0 flex-1" :notes="scoped" :trash="inTrash" :pinned-only="pinnedOnly"
        @all="showAll" @pinned="showPinned" @trash="showTrash" />
    </div>

    <!-- List -->
    <div :class="['min-h-0 w-full shrink-0 flex-col border-r md:w-[300px] lg:flex lg:w-[320px]',
      mobilePane === 'list' ? 'flex' : 'hidden', showTags ? 'md:hidden' : 'md:flex']">
      <NotesList ref="listRef" v-model:query="notesQuery" v-model:scope="notesScope" v-model:project-id="notesProject"
        :rows="rows" :selected-id="noteId" :loading="notesLoading && !notesLoaded" :searching="searching"
        :known-tags="knownTags" :matched-tags="matchedTags" :pinned-only="pinnedOnly" :can-create="true"
        @open="open" @move="move" @enter="rows[0] && noteId == null && open(rows[0].note.id)" @create="create"
        @tags="showTags = true" @clear-pinned="pinnedOnly = false" />
    </div>

    <!-- Editor / trash -->
    <div :class="['min-h-0 min-w-0 flex-1 flex-col md:flex', mobilePane === 'editor' ? 'flex' : 'hidden']">
      <NotesTrash v-if="inTrash" @back="backToList" @restored="open" />
      <NoteEditor v-else-if="noteId != null" :note-id="noteId" @back="backToList" @deleted="afterDelete" @missing="backToList" />
      <div v-else class="grid flex-1 place-items-center">
        <div class="flex flex-col items-center gap-2 text-center text-xs text-faint">
          <NotebookPen class="size-6" />
          <span>{{ notes.length ? 'Select a note' : 'Capture docs, meeting notes and ideas' }}</span>
          <button class="mt-1 inline-flex h-7 items-center gap-1.5 rounded-md border px-2.5 text-xs font-medium text-foreground hover:bg-accent" @click="create">
            <Plus class="size-3.5" /> New note <span class="kbd ml-1">C</span>
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
