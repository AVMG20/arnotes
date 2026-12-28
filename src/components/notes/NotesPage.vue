<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, watch } from 'vue'
import { NotebookPen, Plus } from '@lucide/vue'
import NotesList, { type NoteRow } from '@/components/notes/NotesList.vue'
import NoteEditor from '@/components/notes/NoteEditor.vue'
import NotesTrash from '@/components/notes/NotesTrash.vue'
import { appendTagToContent, expandTagToken, matchProjects, matchesTagRequirements, matchesText, parseQuery } from '@/lib/tags'
import type { NoteSearchHit, NoteSummary, NoteVisibility } from '@/lib/types'
import { canEditProject, data, isEmployee, me, navigate, peekTaskId, project, route } from '@/stores/workspace'
import {
  compareNotes, ensureNotes, knownTags, newNote, notes, notesLoaded, notesLoading, notesQuery, notesScope,
  scopeProjectId, searchNotes, trash,
} from '@/stores/notes'

/*
 * Notes (knowledge base): list · editor. Views (All / Mine / Shared / Pinned / Trash), projects and tags live
 * in one dropdown above the list (NotesViewPicker). Routes `#/notes`, `#/notes/{id}`, `#/notes/trash`.
 * The search box is the filter: `#tag` tokens (prefix-expanding, all must match), `@project` tokens (prefix-expanding,
 * any may match: notes shared with that project; one matching no project is searched as text, so `@name`
 * mentions still work) + free text
 * (client-side over title/excerpt/tags, merged with server search). Notes are private by default
 * and can be shared with the workspace or with one project. Narrow screens show one pane at a time (list ↔ editor).
 * Keys: c new note · / search · ↑/↓ or j/k move through the list.
 */
const noteId = computed(() => (route.value.name === 'notes' ? route.value.noteId ?? null : null))
const inTrash = computed(() => route.value.name === 'notes' && !!route.value.trash)
const listRef = ref<InstanceType<typeof NotesList> | null>(null)

onMounted(() => {
  void ensureNotes()
  window.addEventListener('keydown', onKey)
})
onBeforeUnmount(() => window.removeEventListener('keydown', onKey))

// ---------- filtering ----------
const parsed = computed(() => parseQuery(notesQuery.value))
const requirements = computed(() => parsed.value.tags.map(t => expandTagToken(t, knownTags.value)))
const matchedTags = computed(() => new Set(requirements.value.flat()))
// `@project` tokens: the projects each stands for; a token that matches none is plain text.
const projectTokens = computed(() => parsed.value.projects.map(token => ({ token, ids: matchProjects(token, data.value.projects).map(p => p.id) })))
const projectFilter = computed(() => {
  const ids = projectTokens.value.flatMap(t => t.ids)
  return ids.length ? new Set(ids) : null
})
const searchText = computed(() => [parsed.value.text, ...projectTokens.value.filter(t => !t.ids.length).map(t => t.token)].join(' ').trim())
const scopeProject = computed(() => scopeProjectId(notesScope.value))
// A remembered project that is gone (deleted, archived, other workspace) falls back to Mine.
watch(scopeProject, id => { if (id != null && !project(id)) notesScope.value = 'mine' }, { immediate: true })
function inScope(n: NoteSummary) {
  if (notesScope.value === 'mine') return n.author_id === me.value?.id
  if (notesScope.value === 'shared') return n.visibility !== 'private'
  if (notesScope.value === 'pinned') return n.pinned
  if (scopeProject.value != null) return n.visibility === 'project' && n.project_id === scopeProject.value
  return true
}
const scoped = computed(() => notes.value.filter(inScope))

// Server search (global engine: content beyond the excerpt, typo tolerant), merged with local matches.
const serverHits = shallowRef(new Map<number, NoteSearchHit>())
const searching = ref(false)
let searchTimer: ReturnType<typeof setTimeout> | undefined
let searchSeq = 0
watch(searchText, text => {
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
  const text = searchText.value
  const projects = projectFilter.value
  const hits = text.length >= 2 ? serverHits.value : new Map<number, NoteSearchHit>()
  const out: NoteRow[] = []
  for (const note of scoped.value) {
    if (!matchesTagRequirements(note.tags, requirements.value)) continue
    if (projects && !(note.visibility === 'project' && note.project_id != null && projects.has(note.project_id))) continue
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
  if (id !== noteId.value) navigate({ name: 'notes', noteId: id })
}
/** Desktop landing on `#/notes`: show the first note (history replaced, not pushed). */
watch([notesLoaded, () => rows.value[0]?.note.id, noteId, inTrash, isDesktop], () => {
  if (!notesLoaded.value || noteId.value != null || inTrash.value || !isDesktop.value || route.value.name !== 'notes') return
  const first = rows.value[0]?.note.id
  if (first == null) return
  route.value = { name: 'notes', noteId: first }
  history.replaceState(history.state, '', `#/notes/${first}${peekTaskId.value ? `?task=${peekTaskId.value}` : ''}`)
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
  // New notes are private, except in the Shared view (workspace) and a project view or an `@project`
  // filter naming one project (that project, when I can edit it); exact #tags of the query are carried over.
  const tags = parsed.value.tags.filter(t => knownTags.value.includes(t))
  const content = tags.reduce((doc, tag) => appendTagToContent(doc, tag), '')
  const queryProject = projectFilter.value?.size === 1 ? [...projectFilter.value][0] : null
  const wanted = scopeProject.value ?? queryProject
  const projectId = wanted != null && canEditProject(wanted) ? wanted : null
  const visibility: NoteVisibility = projectId != null ? 'project' : notesScope.value === 'shared' && isEmployee.value ? 'workspace' : 'private'
  // The `@project` filter stays when the note lands in that project (so it stays in the list).
  const keep = [...tags.map(t => `#${t}`), ...(projectId != null && projectId === queryProject ? parsed.value.projects.map(p => `@${p}`) : [])]
  notesQuery.value = keep.length ? `${keep.join(' ')} ` : ''
  if (notesScope.value === 'pinned' || (scopeProject.value != null && projectId == null)) notesScope.value = 'mine'
  await newNote({ content: tags.length ? content : undefined, visibility, project_id: projectId })
}

function showTrash() { navigate({ name: 'notes', trash: true }) }
function leaveTrash() { if (inTrash.value) navigate({ name: 'notes', noteId: null }) }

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
  else if (key === '/') { e.preventDefault(); if (noteId.value != null && !isDesktop.value) backToList(); setTimeout(() => listRef.value?.focusSearch()) }
  else if (key === 'ArrowDown' || key === 'j') { e.preventDefault(); move(1) }
  else if (key === 'ArrowUp' || key === 'k') { e.preventDefault(); move(-1) }
}

// One pane at a time below md.
const mobilePane = computed(() => (noteId.value != null || inTrash.value ? 'editor' : 'list'))
</script>

<template>
  <div class="flex min-h-0 flex-1">
    <!-- List (views + tags live in its dropdown) -->
    <div :class="['min-h-0 w-full shrink-0 flex-col border-r md:flex md:w-[300px] lg:w-[340px]', mobilePane === 'list' ? 'flex' : 'hidden']">
      <NotesList ref="listRef" @deleted="id => id === noteId && afterDelete()" v-model:query="notesQuery" v-model:scope="notesScope"
        :rows="rows" :selected-id="noteId" :loading="notesLoading && !notesLoaded" :searching="searching"
        :known-tags="knownTags" :matched-tags="matchedTags" :can-create="true"
        :notes="notes" :trash="inTrash" :trash-count="trash.length || undefined"
        @open="open" @move="move" @enter="rows[0] && noteId == null && open(rows[0].note.id)" @create="create"
        @trash="showTrash" @leave-trash="leaveTrash" />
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
