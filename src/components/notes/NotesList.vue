<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { Download, Ellipsis, Loader2, Lock, NotebookPen, Pin, Plus, Search, Trash2, Users, X } from '@lucide/vue'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import NotesViewPicker from '@/components/notes/NotesViewPicker.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import { timeAgo } from '@/lib/meta'
import { completeTrailingProject, completeTrailingTag, matchProjects, parseQuery, projectToken, snippetParts, tagChipStyle } from '@/lib/tags'
import type { NoteSummary, Project } from '@/lib/types'
import { cn } from '@/lib/utils'
import { data, isAdmin, me, project } from '@/stores/workspace'
import { deleteNote, exportAllNotes, exportingNotes } from '@/stores/notes'
import type { NotesScope } from '@/stores/notes'

export interface NoteRow { note: NoteSummary; snippet?: string }

/** The notes pane: view/tag picker, search (understands `#tag` and `@project` tokens), the note list. */
const props = defineProps<{
  rows: NoteRow[]; selectedId: number | null; loading: boolean; searching: boolean
  knownTags: string[]; matchedTags: Set<string>; canCreate: boolean
  notes: NoteSummary[]; trash: boolean; trashCount?: number
}>()
const query = defineModel<string>('query', { required: true })
const scope = defineModel<NotesScope>('scope', { required: true })
const emit = defineEmits<{ deleted: [id: number]; open: [id: number]; move: [delta: number]; enter: []; create: []; trash: []; leaveTrash: [] }>()

const input = ref<HTMLInputElement>()
defineExpose({ focusSearch: () => { input.value?.focus(); input.value?.select() } })

const parsed = computed(() => parseQuery(query.value))
// Autocomplete for the `#par` / `@par` being typed — a shortcut, the partial already filters on its own.
const suggestions = computed(() => {
  const partial = parsed.value.trailing
  if (partial === null) return []
  return props.knownTags.filter(t => t.startsWith(partial) && t !== partial).slice(0, 6)
})
const projectSuggestions = computed<{ token: string; project: Project }[]>(() => {
  const partial = parsed.value.trailingProject
  if (partial === null) return []
  return matchProjects(partial, data.value.projects).map(p => ({ token: projectToken(p), project: p })).filter(s => s.token !== partial).slice(0, 6)
})
function complete(tag: string) {
  query.value = completeTrailingTag(query.value, tag)
  nextTick(() => input.value?.focus())
}
function completeProject(token: string) {
  query.value = completeTrailingProject(query.value, token)
  nextTick(() => input.value?.focus())
}
function onKeydown(e: KeyboardEvent) {
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); emit('move', e.key === 'ArrowDown' ? 1 : -1) }
  else if (e.key === 'Enter') { e.preventDefault(); emit('enter') }
  else if (e.key === 'Tab' && suggestions.value.length && !e.shiftKey) { e.preventDefault(); complete(suggestions.value[0]) }
  else if (e.key === 'Tab' && projectSuggestions.value.length && !e.shiftKey) { e.preventDefault(); completeProject(projectSuggestions.value[0].token) }
  else if (e.key === 'Escape') { if (query.value) { e.stopPropagation(); query.value = '' } else input.value?.blur() }
}

const empty = computed(() => (query.value.trim() ? 'No notes match' : scope.value === 'mine' ? 'No notes of yours yet' : scope.value === 'pinned' ? 'No pinned notes' : scope.value === 'shared' ? 'No shared notes'
  : scope.value.startsWith('project:') ? 'No notes shared with this project' : 'No notes yet'))
// Same rule as the server (notes.rs can_manage): the author, or an Admin for non-private notes.
const canDelete = (n: NoteSummary) => n.author_id === me.value?.id || (isAdmin.value && n.visibility !== 'private')
// Trash is recoverable (undo toast + Trash view), so no confirmation.
async function remove(n: NoteSummary) { if (await deleteNote(n.id)) emit('deleted', n.id) }
const list = ref<HTMLElement>()
watch(() => props.selectedId, id => nextTick(() => list.value?.querySelector(`[data-note-id="${id}"]`)?.scrollIntoView({ block: 'nearest' })))
</script>

<template>
  <section class="flex h-full min-h-0 flex-col" aria-label="Notes">
    <!-- Search -->
    <div class="space-y-2 border-b p-2">
      <div class="flex items-center gap-1.5">
        <NotesViewPicker v-model:scope="scope" v-model:query="query" class="min-w-0 flex-1" :notes="notes" :trash="trash" :trash-count="trashCount"
          @trash="emit('trash')" @leave-trash="emit('leaveTrash')" />
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button class="grid size-9 shrink-0 place-items-center rounded-lg text-muted-foreground hover:bg-accent hover:text-foreground" aria-label="More actions" title="More actions"><Ellipsis class="size-4" /></button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" class="w-56">
            <DropdownMenuItem class="h-7 text-[13px]" :disabled="exportingNotes || !notes.length" @select="exportAllNotes">
              <Loader2 v-if="exportingNotes" class="size-3.5 animate-spin" /><Download v-else class="size-3.5" /> Export all as Markdown
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
        <button v-if="canCreate" class="grid size-9 shrink-0 place-items-center rounded-lg bg-primary text-primary-foreground hover:bg-primary/90" title="New note  C" aria-label="New note" @click="emit('create')">
          <Plus class="size-4" />
        </button>
      </div>
      <div class="flex items-center gap-1.5">
        <label class="relative min-w-0 flex-1">
          <Search class="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-faint" />
          <input ref="input" v-model="query" placeholder="Search, #tag or @project…" aria-label="Search notes" spellcheck="false"
            class="h-7 w-full rounded-md border bg-transparent pr-7 pl-7 text-xs outline-none placeholder:text-faint focus:border-ring" @keydown="onKeydown" />
          <Loader2 v-if="searching" class="absolute top-1/2 right-2 size-3.5 -translate-y-1/2 animate-spin text-faint" />
          <button v-else-if="query" class="absolute top-1/2 right-1.5 grid size-4 -translate-y-1/2 place-items-center rounded text-faint hover:text-foreground" aria-label="Clear search" @click="query = ''">
            <X class="size-3" />
          </button>
        </label>
      </div>
      <div v-if="suggestions.length" class="flex flex-wrap items-center gap-1">
        <button v-for="(tag, i) in suggestions" :key="tag" class="inline-flex h-5 items-center gap-1 rounded px-1.5 text-[11px] font-medium" :style="tagChipStyle(tag, i === 0)" @mousedown.prevent="complete(tag)">
          #{{ tag }}<span v-if="i === 0" class="kbd h-3.5 min-w-0 px-0.5 text-[9px]">Tab</span>
        </button>
      </div>
      <div v-if="projectSuggestions.length" class="flex flex-wrap items-center gap-1">
        <button v-for="(s, i) in projectSuggestions" :key="s.project.id" :title="s.project.name"
          :class="cn('inline-flex h-5 max-w-full items-center gap-1 rounded px-1.5 text-[11px] font-medium text-muted-foreground', i === 0 ? 'bg-accent text-foreground ring-1 ring-border' : 'bg-muted hover:text-foreground')"
          @mousedown.prevent="completeProject(s.token)">
          <ProjectIcon :project="s.project" :size="11" /><span class="truncate">@{{ s.token }}</span><span v-if="i === 0" class="kbd h-3.5 min-w-0 px-0.5 text-[9px]">Tab</span>
        </button>
      </div>
    </div>

    <!-- List -->
    <div ref="list" class="min-h-0 flex-1 overflow-y-auto p-1.5" aria-label="Note list">
      <div v-if="loading" class="space-y-1 p-1">
        <div v-for="i in 6" :key="i" class="h-14 animate-pulse rounded-md bg-muted/60" />
      </div>
      <div v-else-if="!rows.length" class="flex flex-col items-center gap-2 py-12 text-center text-xs text-faint">
        <NotebookPen class="size-5" />
        {{ empty }}
        <button v-if="canCreate && !query.trim()" class="mt-1 inline-flex h-7 items-center gap-1 rounded-md border px-2.5 text-xs font-medium text-foreground hover:bg-accent" @click="emit('create')">
          <Plus class="size-3.5" /> New note
        </button>
      </div>
      <!-- v-memo: every autosave replaces the list; only rows that look different render again. -->
      <div v-for="row in rows" v-else :key="row.note.id" v-memo="[row.note, row.snippet, row.note.id === selectedId, matchedTags, timeAgo(row.note.updated_at), project(row.note.project_id), isAdmin, me?.id]" class="group/row relative">
      <button :data-note-id="row.note.id" :aria-current="row.note.id === selectedId ? 'true' : undefined"
        :class="cn('flex w-full flex-col gap-0.5 rounded-md px-2.5 py-2 text-left transition-colors',
          row.note.id === selectedId ? 'bg-selected' : 'hover:bg-hover')"
        @click="emit('open', row.note.id)">
        <span class="flex w-full items-center gap-1.5">
          <Pin v-if="row.note.pinned" class="size-3 shrink-0 fill-current text-primary" />
          <span :class="cn('min-w-0 flex-1 truncate text-[13px] font-medium', !row.note.title && 'text-muted-foreground')">{{ row.note.title || 'Untitled' }}</span>
          <span class="shrink-0 text-[11px] tabular-nums text-faint">{{ timeAgo(row.note.updated_at) }}</span>
        </span>
        <span v-if="row.snippet" class="line-clamp-2 text-xs text-muted-foreground">
          <template v-for="(part, i) in snippetParts(row.snippet)" :key="i"><mark v-if="part.hit" class="rounded-[2px] bg-primary/25 text-foreground">{{ part.text }}</mark><template v-else>{{ part.text }}</template></template>
        </span>
        <span v-else-if="row.note.excerpt" class="line-clamp-2 text-xs text-muted-foreground">{{ row.note.excerpt }}</span>
        <span class="flex w-full min-w-0 items-center gap-1 pt-0.5">
          <span v-if="row.note.visibility === 'private'" class="shrink-0 text-faint" title="Private"><Lock class="size-3" /></span>
          <span v-else-if="row.note.visibility === 'workspace'" class="shrink-0 text-faint" title="Workspace"><Users class="size-3" /></span>
          <span v-else-if="project(row.note.project_id)" class="flex min-w-0 shrink items-center gap-1 text-[11px] text-faint" :title="project(row.note.project_id)!.name">
            <ProjectIcon :project="project(row.note.project_id)!" :size="12" /><span class="max-w-[6rem] truncate">{{ project(row.note.project_id)!.name }}</span>
          </span>
          <span v-for="tag in row.note.tags.slice(0, 4)" :key="tag" class="truncate rounded px-1 text-[11px] font-medium" :style="tagChipStyle(tag, matchedTags.has(tag))">#{{ tag }}</span>
          <span v-if="row.note.tags.length > 4" class="text-[11px] text-faint">+{{ row.note.tags.length - 4 }}</span>
        </span>
      </button>
      <button v-if="canDelete(row.note)" type="button" title="Move to trash" :aria-label="`Move ${row.note.title || 'Untitled'} to trash`"
        class="absolute right-1.5 bottom-1.5 grid size-6 place-items-center rounded-md text-faint opacity-0 transition-opacity group-hover/row:opacity-100 hover:bg-accent hover:text-destructive focus-visible:opacity-100"
        @click.stop="remove(row.note)">
        <Trash2 class="size-3.5" />
      </button>
      </div>
    </div>
  </section>
</template>
