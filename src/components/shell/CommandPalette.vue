<script setup lang="ts">
import { computed, nextTick, ref, shallowRef, watch } from 'vue'
import {
  ArrowRight, Check, ChevronDown, CornerDownLeft, FileText, FolderKanban, FolderPlus, Hash, Home, Bell, Loader2, MessageSquare, Moon,
  NotebookPen, Plus, Search, Settings, SquarePen, Sun, Users, X,
} from '@lucide/vue'
import type { Component } from 'vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import ProjectIcon from '@/components/ProjectIcon.vue'
import ProjectDialog from '@/components/ProjectDialog.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { get } from '@/lib/api'
import { taskKey } from '@/lib/meta'
import { latestTasks } from '@/lib/recentTasks'
import {
  dropTrailingTag, extractTagChips, groupHits, hasMatch, hasSearchInput, runSearch, suggestTags, trailingTag,
  type SearchHit, type SearchResponse, type SearchScope, type Segment,
} from '@/lib/search'
import { tagChipStyle } from '@/lib/tags'
import { canEdit, commandOpen, dark, data, isEmployee, navigate, newTask, openProject, peekTaskId, project, taskById } from '@/stores/workspace'
import { toast } from 'vue-sonner'

/*
 * Global search + command menu (Ctrl/Cmd K, `/`). Server-side search (`/api/search`, debounced,
 * stale requests aborted) with highlighted segments, scope chips (All · Tasks · Notes ·
 * Comments), a project picker, `#tag` chips with autocomplete and an Exact (no typo tolerance)
 * toggle. Empty input shows recent tasks + actions. Keyboard: ↑/↓, Enter, Tab completes a tag,
 * Backspace on an empty input removes the last chip.
 */
const input = ref('')
const tags = ref<string[]>([])
const scope = ref<SearchScope>('all')
const projectId = ref<number | null>(null)
const exact = ref(readExact())
const MAX_LIMIT = 100 // server cap
const limit = ref(30)
const result = shallowRef<SearchResponse | null>(null)
const loading = ref(false)
const failed = ref(false)
const active = ref(0)
const knownTags = ref<string[]>([])
const inputEl = ref<HTMLInputElement>()
const listEl = ref<HTMLElement>()
const projectDialog = ref(false)

function readExact() { try { return localStorage.getItem('arnotes-search-exact') === '1' } catch { return false } }
watch(exact, v => { try { localStorage.setItem('arnotes-search-exact', v ? '1' : '0') } catch { /* private mode */ } })

watch(commandOpen, open => {
  if (!open) return
  input.value = ''; tags.value = []; scope.value = 'all'; projectId.value = null; result.value = null; active.value = 0; limit.value = 30
  // Notes are for the team: Clients get no note tags (the server refuses them anyway).
  if (!isEmployee.value) { knownTags.value = []; return }
  get<{ tag: string }[]>('/notes/tags').then(r => { knownTags.value = r.map(t => t.tag) }).catch(() => { knownTags.value = [] })
})

// ---------- input: #tag chips ----------
function onInput(e: Event) {
  const value = (e.target as HTMLInputElement).value
  const next = extractTagChips(value, tags.value)
  tags.value = next.chips
  input.value = next.text
  if (next.text !== value) (e.target as HTMLInputElement).value = next.text
}
const partialTag = computed(() => trailingTag(input.value))
const text = computed(() => (partialTag.value == null ? input.value : dropTrailingTag(input.value)).trim())
const tagSuggestions = computed(() => (partialTag.value == null ? [] : suggestTags(partialTag.value, knownTags.value, tags.value)))
function addTag(tag: string) {
  if (!tags.value.includes(tag)) tags.value = [...tags.value, tag]
  input.value = dropTrailingTag(input.value)
  inputEl.value?.focus()
}
function removeTag(tag: string) { tags.value = tags.value.filter(t => t !== tag); inputEl.value?.focus() }

// ---------- server search ----------
let timer: ReturnType<typeof setTimeout> | undefined
let controller: AbortController | undefined
watch([text, tags, scope, projectId, exact, limit], ([q, t], old) => {
  clearTimeout(timer)
  controller?.abort()
  if (old && (q !== old[0] || t !== old[1] || scope.value !== old[2])) limit.value = 30
  if (!hasSearchInput(q, t)) { result.value = null; loading.value = false; return }
  loading.value = true
  failed.value = false
  timer = setTimeout(async () => {
    const mine = (controller = new AbortController())
    try {
      const r = await runSearch({ q, tags: t, scope: scope.value, projectId: projectId.value, exact: exact.value, limit: limit.value }, mine.signal)
      if (mine === controller) { result.value = r; failed.value = false; loading.value = false }
    } catch (e) {
      if (mine === controller && !(e instanceof DOMException && e.name === 'AbortError')) { failed.value = true; loading.value = false }
    }
  }, 120)
})

// ---------- items (one flat list for keyboard navigation) ----------
interface Item { id: string; group: string; run: () => void; hit?: SearchHit; icon?: Component; label?: string; hint?: string; tag?: string; projectId?: number }
const run = (action: () => void) => () => { commandOpen.value = false; action() }

/** The notes store comes with the Notes page's chunk (Markdown export needs the editor's serializer). */
async function createNote(title: string) {
  try { await (await import('@/stores/notes')).newNote({ title: title || undefined }) } catch { toast.error('Could not create the note') }
}
const commands = computed<Item[]>(() => {
  const list: Item[] = []
  if (canEdit.value) list.push({ id: 'new-task', group: 'Actions', icon: SquarePen, label: 'Create task', hint: 'C', run: run(() => newTask()) })
  if (isEmployee.value) list.push({ id: 'new-note', group: 'Actions', icon: Plus, label: text.value ? `Create note “${text.value}”` : 'New note', run: run(() => { void createNote(text.value) }) })
  if (canEdit.value) list.push({ id: 'new-project', group: 'Actions', icon: FolderPlus, label: 'Create project', run: run(() => { projectDialog.value = true }) })
  list.push({ id: 'theme', group: 'Actions', icon: dark.value ? Sun : Moon, label: `Switch to ${dark.value ? 'light' : 'dark'} theme`, run: run(() => { dark.value = !dark.value }) })
  list.push(
    { id: 'go-home', group: 'Go to', icon: Home, label: 'Home', hint: 'G H', run: run(() => navigate({ name: 'home' })) },
    { id: 'go-inbox', group: 'Go to', icon: Bell, label: 'Inbox', hint: 'G I', run: run(() => navigate({ name: 'inbox' })) },
    { id: 'go-members', group: 'Go to', icon: Users, label: 'Members', run: run(() => navigate({ name: 'members' })) },
    { id: 'go-settings', group: 'Go to', icon: Settings, label: 'Settings', run: run(() => navigate({ name: 'settings' })) },
  )
  if (isEmployee.value) list.splice(list.findIndex(c => c.id === 'go-members'), 0, { id: 'go-notes', group: 'Go to', icon: NotebookPen, label: 'Notes', hint: 'G N', run: run(() => navigate({ name: 'notes' })) })
  return list
})

const recentTasks = computed<Item[]>(() => latestTasks(data.value.tasks, 5)
  .map(t => ({ id: `recent-${t.id}`, group: 'Recent', run: run(() => { peekTaskId.value = t.id }),
    hit: { type: 'task', id: t.id, task_id: t.id, project_id: t.project_id, key: taskKey(t, project(t.project_id)), title: t.title,
      title_segments: [{ text: t.title, match: false }], snippet_segments: [], updated_at: t.updated_at, typos: 0 } })))

function openHit(h: SearchHit) {
  if (h.type === 'task') peekTaskId.value = h.id
  else if (h.type === 'comment' && h.task_id != null) { peekTaskId.value = h.task_id; revealComment(h.id) }
  else if (h.type === 'note') navigate({ name: 'notes', noteId: h.id })
  else if (h.type === 'project') openProject(h.id)
}

const searching = computed(() => hasSearchInput(text.value, tags.value))
const items = computed<Item[]>(() => {
  if (!commandOpen.value) return []
  if (tagSuggestions.value.length) {
    return tagSuggestions.value.map(t => ({ id: `tag-${t}`, group: 'Tags', tag: t, run: () => addTag(t) }))
  }
  if (!searching.value) return [...recentTasks.value, ...commands.value]
  const out: Item[] = []
  for (const g of groupHits(result.value?.hits ?? [])) for (const h of g.hits) out.push({ id: `${h.type}-${h.id}`, group: g.label, hit: h, run: run(() => openHit(h)) })
  const more = (result.value?.total ?? 0) - (result.value?.hits.length ?? 0)
  if (more > 0 && limit.value < MAX_LIMIT) out.push({ id: 'more', group: 'More', icon: ArrowRight, label: `Show more (${more} left)`, run: () => { limit.value = Math.min(limit.value + 40, MAX_LIMIT) } })
  const q = text.value.toLowerCase()
  if (!tags.value.length) out.push(...commands.value.filter(c => c.id === 'new-note' || (q && c.label!.toLowerCase().includes(q))))
  return out
})
const groups = computed(() => {
  const list: { name: string; items: { item: Item; index: number }[] }[] = []
  items.value.forEach((item, index) => {
    const last = list[list.length - 1]
    if (last && last.name === item.group) last.items.push({ item, index })
    else list.push({ name: item.group, items: [{ item, index }] })
  })
  return list
})
// Back to the top when the list changed, not when a live update merely refreshed the same rows.
watch(() => items.value.map(i => i.id).join(), () => { active.value = 0 })
watch(active, i => nextTick(() => listEl.value?.querySelector(`[data-index="${i}"]`)?.scrollIntoView({ block: 'nearest' })))

function onKeydown(e: KeyboardEvent) {
  const n = items.value.length
  if (e.key === 'ArrowDown' || (e.ctrlKey && e.key === 'n')) { e.preventDefault(); if (n) active.value = (active.value + 1) % n }
  else if (e.key === 'ArrowUp' || (e.ctrlKey && e.key === 'p')) { e.preventDefault(); if (n) active.value = (active.value - 1 + n) % n }
  else if (e.key === 'Enter') { e.preventDefault(); items.value[active.value]?.run() }
  else if (e.key === 'Tab' && tagSuggestions.value.length) { e.preventDefault(); addTag(tagSuggestions.value[Math.min(active.value, tagSuggestions.value.length - 1)]) }
  else if (e.key === 'Backspace' && !input.value && (e.target as HTMLInputElement).selectionStart === 0 && tags.value.length) { e.preventDefault(); tags.value = tags.value.slice(0, -1) }
}

// ---------- filters ----------
const scopes = computed<{ value: SearchScope; label: string }[]>(() => [
  { value: 'all', label: 'All' }, { value: 'task', label: 'Tasks' }, ...(isEmployee.value ? [{ value: 'note' as SearchScope, label: 'Notes' }] : []), { value: 'comment', label: 'Comments' },
])
function countFor(s: SearchScope) {
  const c = result.value?.counts
  if (!c || !searching.value) return null
  return s === 'all' ? Object.values(c).reduce((a, b) => a + (b ?? 0), 0) : c[s] ?? 0
}
const selectedProject = computed(() => project(projectId.value))
function setScope(s: SearchScope) { scope.value = s; inputEl.value?.focus() }

// ---------- rendering helpers ----------
const taskOf = (h: SearchHit) => (h.task_id != null ? taskById.value.get(h.task_id) : undefined)
const showSnippet = (h: SearchHit) => h.snippet_segments.length > 0 && (hasMatch(h.snippet_segments) || h.type === 'comment')
const segs = (s: Segment[]) => s
const multiLine = (h: SearchHit) => showSnippet(h) || (h.type === 'note' && !!h.tags?.length)

/** After opening a comment's task: scroll the comment into view and flash it (best effort). */
function revealComment(id: number) {
  let tries = 0
  const tick = () => {
    const el = document.querySelector<HTMLElement>(`[data-comment-id="${id}"]`)
    if (el) {
      el.scrollIntoView({ block: 'center', behavior: 'smooth' })
      el.classList.add('search-flash')
      setTimeout(() => el.classList.remove('search-flash'), 1800)
    } else if (++tries < 30) setTimeout(tick, 100)
  }
  setTimeout(tick, 150)
}
</script>

<template>
  <Dialog v-model:open="commandOpen">
    <DialogContent class="top-[8%] max-w-[640px] translate-y-0 gap-0 overflow-hidden p-0 shadow-pop sm:top-[12%] sm:max-w-[640px]" :show-close-button="false">
      <DialogTitle class="sr-only">Search</DialogTitle>
      <DialogDescription class="sr-only">Search tasks, comments, notes and projects, or run an action.</DialogDescription>
      <!-- Input + tag chips -->
      <div class="flex min-h-12 flex-wrap items-center gap-1.5 border-b px-3 py-2" @click="inputEl?.focus()">
        <Loader2 v-if="loading" class="size-4 shrink-0 animate-spin text-faint" />
        <Search v-else class="size-4 shrink-0 text-faint" />
        <span v-for="t in tags" :key="t" class="inline-flex h-6 items-center gap-0.5 rounded px-1.5 text-xs font-medium" :style="tagChipStyle(t, true)">
          #{{ t }}
          <button type="button" class="grid size-4 place-items-center rounded opacity-70 hover:opacity-100" :aria-label="`Remove tag ${t}`" @click.stop="removeTag(t)"><X class="size-3" /></button>
        </span>
        <input ref="inputEl" :value="input" class="h-7 min-w-[8rem] flex-1 bg-transparent text-sm outline-none placeholder:text-faint"
          :placeholder="tags.length ? 'Search in tagged…' : 'Search tasks, comments, notes… (#tag to filter)'" aria-label="Search"
          spellcheck="false" autocomplete="off" autofocus @input="onInput" @keydown="onKeydown">
        <button type="button" :aria-pressed="exact" title="Exact: no typo tolerance"
          :class="['chip h-6 shrink-0 px-1.5 text-[11px]', exact ? 'border-primary/50 text-foreground' : 'chip-ghost text-faint']" @click.stop="exact = !exact">
          <Check v-if="exact" class="size-3" /> Exact
        </button>
      </div>
      <!-- Scope + project filter -->
      <div class="flex items-center gap-1 overflow-x-auto border-b px-2 py-1.5 [scrollbar-width:none]">
        <button v-for="s in scopes" :key="s.value" type="button"
          :class="['chip h-6 shrink-0 px-2 text-xs', scope === s.value ? 'border-primary/50 bg-accent text-foreground' : 'chip-ghost']" @click="setScope(s.value)">
          {{ s.label }}<span v-if="countFor(s.value) != null" class="ml-1 tabular-nums text-faint">{{ countFor(s.value) }}</span>
        </button>
        <span class="mx-1 h-4 w-px shrink-0 bg-border" />
        <DropdownMenu>
          <DropdownMenuTrigger as-child>
            <button type="button" :class="['chip h-6 shrink-0 px-2 text-xs', selectedProject ? 'border-primary/50 text-foreground' : 'chip-ghost']">
              <ProjectIcon v-if="selectedProject" :project="selectedProject" :size="13" />
              <FolderKanban v-else class="size-3.5" />
              <span class="max-w-[10rem] truncate">{{ selectedProject?.name ?? 'Project' }}</span>
              <X v-if="selectedProject" class="size-3 opacity-60 hover:opacity-100" @click.stop="projectId = null" />
              <ChevronDown v-else class="size-3 opacity-60" />
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start" class="max-h-72 w-56 overflow-y-auto">
            <DropdownMenuItem @select="projectId = null"><FolderKanban /> All projects <Check v-if="projectId == null" class="ml-auto" /></DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem v-for="p in data.projects" :key="p.id" @select="projectId = p.id">
              <ProjectIcon :project="p" :size="14" /> <span class="truncate">{{ p.name }}</span> <Check v-if="projectId === p.id" class="ml-auto" />
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <!-- Results -->
      <div ref="listEl" class="max-h-[min(60vh,440px)] overflow-y-auto p-1.5" role="listbox" aria-label="Results">
        <div v-if="searching && result && !result.hits.length && !loading" class="py-8 text-center text-sm text-muted-foreground">
          No results{{ exact ? ' — try turning off Exact' : '' }}
        </div>
        <div v-else-if="failed && searching" class="py-8 text-center text-sm text-muted-foreground">Search failed. Try again.</div>
        <div v-for="g in groups" :key="g.name" class="mb-1">
          <div class="section-label px-2 pt-2 pb-1">{{ g.name }}</div>
          <div v-for="{ item, index } in g.items" :key="item.id" :data-index="index" role="option" :aria-selected="index === active"
            :class="['flex cursor-pointer items-center gap-2 rounded-md px-2 text-sm', item.hit && multiLine(item.hit) ? 'min-h-9 py-1.5' : 'h-9', index === active ? 'bg-accent text-foreground' : 'text-foreground/90']"
            @mousemove="active = index" @click="item.run()">
            <!-- tag suggestion -->
            <template v-if="item.tag">
              <Hash class="size-4 text-faint" />
              <span class="rounded px-1.5 text-xs font-medium" :style="tagChipStyle(item.tag)">#{{ item.tag }}</span>
              <span class="ml-auto text-[11px] text-faint">Tab</span>
            </template>
            <!-- search hit -->
            <template v-else-if="item.hit">
              <span class="grid size-4 shrink-0 place-items-center" :class="multiLine(item.hit) ? 'mt-0.5 self-start' : ''">
                <StatusIcon v-if="item.hit.type === 'task' && taskOf(item.hit)" :status="taskOf(item.hit)!.status" :state-id="taskOf(item.hit)!.state_id" />
                <MessageSquare v-else-if="item.hit.type === 'comment'" class="size-4 text-faint" />
                <FileText v-else-if="item.hit.type === 'note'" class="size-4 text-faint" />
                <ProjectIcon v-else-if="item.hit.type === 'project' && project(item.hit.id)" :project="project(item.hit.id)!" :size="15" />
                <FolderKanban v-else class="size-4 text-faint" />
              </span>
              <span class="min-w-0 flex-1">
                <span class="flex items-center gap-2">
                  <span v-if="item.hit.key && item.hit.type !== 'project'" class="task-key shrink-0">{{ item.hit.key }}</span>
                  <span class="truncate">
                    <template v-for="(s, i) in segs(item.hit.title_segments)" :key="i"><mark v-if="s.match" class="search-mark">{{ s.text }}</mark><template v-else>{{ s.text }}</template></template>
                    <template v-if="!item.hit.title">Untitled</template>
                  </span>
                  <span v-if="item.hit.type === 'project'" class="task-key ml-auto shrink-0">{{ item.hit.key }}</span>
                </span>
                <span v-if="showSnippet(item.hit)" class="block truncate text-xs text-muted-foreground">
                  <span v-if="item.hit.author" class="text-foreground/70">{{ item.hit.author }}: </span>
                  <template v-for="(s, i) in segs(item.hit.snippet_segments)" :key="i"><mark v-if="s.match" class="search-mark">{{ s.text }}</mark><template v-else>{{ s.text }}</template></template>
                </span>
                <span v-if="item.hit.type === 'note' && item.hit.tags?.length" class="mt-0.5 flex flex-wrap gap-1">
                  <span v-for="t in item.hit.tags.slice(0, 4)" :key="t" class="rounded px-1 text-[10.5px] font-medium" :style="tagChipStyle(t, tags.some(x => t.startsWith(x)))">#{{ t }}</span>
                </span>
              </span>
              <CornerDownLeft v-if="index === active" class="size-3.5 shrink-0 opacity-40" />
            </template>
            <!-- command -->
            <template v-else>
              <component :is="item.icon" class="size-4 text-faint" />
              <span class="flex-1 truncate">{{ item.label }}</span>
              <span v-if="item.hint" class="text-[11px] tracking-widest text-faint">{{ item.hint }}</span>
            </template>
          </div>
        </div>
        <template v-if="!searching && !tagSuggestions.length">
          <div class="section-label px-2 pt-2 pb-1">Projects</div>
          <div v-for="p in data.projects" :key="p.id" class="flex h-9 cursor-pointer items-center gap-2 rounded-md px-2 text-sm hover:bg-accent" @click="run(() => openProject(p.id))()">
            <ProjectIcon :project="p" :size="16" /> <span class="truncate">{{ p.name }}</span> <span class="task-key ml-auto">{{ p.identifier }}</span>
          </div>
        </template>
      </div>
      <div class="hidden items-center gap-3 border-t px-3 py-1.5 text-[11px] text-faint sm:flex">
        <span>↑↓ navigate</span><span>↵ open</span><span># tag filter</span><span>"…" phrase</span><span>esc close</span>
        <span v-if="result && searching" class="ml-auto tabular-nums">{{ result.total }} {{ result.total === 1 ? 'result' : 'results' }} · {{ result.took_ms }} ms</span>
      </div>
    </DialogContent>
  </Dialog>
  <ProjectDialog v-model:open="projectDialog" />
</template>
