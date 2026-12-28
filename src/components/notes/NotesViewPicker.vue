<script setup lang="ts">
import { computed, nextTick, ref, watch, type Component } from 'vue'
import { ChevronsUpDown, FolderKanban, Hash, NotebookText, Pin, Search, Trash2, User, Users } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import ProjectIcon from '@/components/ProjectIcon.vue'
import { parseQuery, tagColor } from '@/lib/tags'
import type { NoteSummary, Project } from '@/lib/types'
import { cn } from '@/lib/utils'
import type { NotesScope } from '@/stores/notes'
import { data, me } from '@/stores/workspace'

/**
 * One dropdown for everything that used to be a sidebar: views (All / Mine / Shared / Pinned / Trash),
 * projects (notes shared with that project) and every tag with its count. Picking a tag makes it
 * the query's only `#tag` token, so the search box stays the single source of truth for tag filters.
 */
const props = defineProps<{ notes: NoteSummary[]; trash: boolean; trashCount?: number }>()
const scope = defineModel<NotesScope>('scope', { required: true })
const query = defineModel<string>('query', { required: true })
const emit = defineEmits<{ trash: []; leaveTrash: [] }>()

/** `label` shows on the trigger, `name` in the list (and is what the search matches). */
interface Entry { key: string; label: string; name: string; icon: Component; project?: Project; color?: string; count?: number; select: () => void }

const parsed = computed(() => parseQuery(query.value))
const activeTag = computed(() => (parsed.value.tags.length === 1 ? parsed.value.tags[0] : null))
const tagCounts = computed(() => {
  const counts = new Map<string, number>()
  for (const n of props.notes) for (const t of n.tags) counts.set(t, (counts.get(t) ?? 0) + 1)
  return [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
})

/** Free text stays; `@project` tokens too, unless a view (incl. a project view) replaces the filters. */
function withTag(tag: string | null, keepProjects = true) {
  const filters = [tag && `#${tag}`, ...(keepProjects ? parsed.value.projects.map(p => `@${p}`) : [])].filter(Boolean)
  const text = parsed.value.text
  query.value = filters.length ? `${filters.join(' ')} ${text}` : text
}
function pickView(next: NotesScope) {
  scope.value = next
  withTag(null, false)
  if (props.trash) emit('leaveTrash')
}
function pickTag(tag: string) {
  scope.value = 'all'
  withTag(activeTag.value === tag ? null : tag)
  if (props.trash) emit('leaveTrash')
}

const view = (key: NotesScope | 'trash', label: string, icon: Component, count: number | undefined, select: () => void): Entry =>
  ({ key, label, name: label, icon, count, select })
const views = computed<Entry[]>(() => [
  view('all', 'All notes', NotebookText, props.notes.length, () => pickView('all')),
  view('mine', 'Mine', User, props.notes.filter(n => n.author_id === me.value?.id).length, () => pickView('mine')),
  view('shared', 'Shared', Users, props.notes.filter(n => n.visibility !== 'private').length, () => pickView('shared')),
  view('pinned', 'Pinned', Pin, props.notes.filter(n => n.pinned).length, () => pickView('pinned')),
  view('trash', 'Trash', Trash2, props.trashCount, () => emit('trash')),
])
// Every project I can see, the ones with notes first (by count), then in sidebar order.
const projects = computed<Entry[]>(() => {
  const counts = new Map<number, number>()
  for (const n of props.notes) if (n.visibility === 'project' && n.project_id != null) counts.set(n.project_id, (counts.get(n.project_id) ?? 0) + 1)
  return data.value.projects
    .map((p, i) => ({ p, i, count: counts.get(p.id) ?? 0 }))
    .sort((a, b) => b.count - a.count || a.i - b.i)
    .map(({ p, count }) => ({ key: `project:${p.id}`, label: p.name, name: p.name, icon: FolderKanban, project: p, count, select: () => pickView(`project:${p.id}`) }))
})
const tagEntry = (tag: string, count: number): Entry => ({ key: `#${tag}`, label: `#${tag}`, name: tag, icon: Hash, color: tagColor(tag), count, select: () => pickTag(tag) })
const tags = computed<Entry[]>(() => tagCounts.value.map(([tag, count]) => tagEntry(tag, count)))

const current = computed(() => {
  if (props.trash) return views.value.find(v => v.key === 'trash')!
  if (activeTag.value) return tags.value.find(t => t.key === `#${activeTag.value}`) ?? tagEntry(activeTag.value, 0)
  return [...views.value, ...projects.value].find(v => v.key === scope.value) ?? views.value[0]
})

// ---------- popover + filter + keyboard ----------
const open = ref(false)
const filter = ref('')
const index = ref(0)
const input = ref<HTMLInputElement>()
const needle = computed(() => filter.value.trim().toLowerCase().replace(/^#/, ''))
const matches = (e: Entry) => !needle.value || e.name.toLowerCase().includes(needle.value)
const sections = computed(() => [
  { label: 'Views', entries: views.value.filter(matches) },
  { label: 'Projects', entries: projects.value.filter(matches) },
  { label: 'Tags', entries: tags.value.filter(matches) },
].filter(s => s.entries.length))
const flat = computed(() => sections.value.flatMap(s => s.entries))
watch(open, v => { if (v) { filter.value = ''; index.value = Math.max(0, flat.value.findIndex(e => e.key === current.value.key)); nextTick(() => input.value?.focus()) } })
watch(filter, () => { index.value = 0 })

function choose(entry: Entry | undefined) {
  if (!entry) return
  entry.select()
  open.value = false
}
function onKeydown(e: KeyboardEvent) {
  const n = flat.value.length
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    if (n) index.value = (index.value + (e.key === 'ArrowDown' ? 1 : -1) + n) % n
    nextTick(() => document.querySelector('[data-notes-view-active]')?.scrollIntoView({ block: 'nearest' }))
  } else if (e.key === 'Enter') { e.preventDefault(); choose(flat.value[index.value]) }
}
const isActive = (entry: Entry) => flat.value[index.value]?.key === entry.key
</script>

<template>
  <Popover v-model:open="open">
    <PopoverTrigger as-child>
      <button class="flex h-9 w-full items-center gap-2 rounded-lg border bg-muted/40 px-2 text-left transition-colors hover:bg-accent" aria-label="Choose view, project or tag">
        <span class="grid size-6 shrink-0 place-items-center rounded-md bg-background/60" :style="current.color ? { color: current.color } : undefined">
          <ProjectIcon v-if="current.project" :project="current.project" :size="14" />
          <component :is="current.icon" v-else class="size-3.5" />
        </span>
        <span class="min-w-0 flex-1 truncate text-[13px] font-medium">{{ current.label }}</span>
        <span v-if="current.count" class="text-[11px] tabular-nums text-faint">{{ current.count }}</span>
        <ChevronsUpDown class="size-3.5 shrink-0 text-faint" />
      </button>
    </PopoverTrigger>
    <PopoverContent align="start" class="w-(--reka-popover-trigger-width) min-w-64 p-0">
      <label class="flex h-9 items-center gap-2 border-b px-2.5">
        <Search class="size-3.5 text-faint" />
        <input ref="input" v-model="filter" placeholder="Search views, projects or tags…" aria-label="Search views, projects or tags" spellcheck="false"
          class="min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint" @keydown="onKeydown" />
      </label>
      <div class="max-h-80 overflow-y-auto p-1" role="listbox" aria-label="Views, projects and tags">
        <template v-for="(section, si) in sections" :key="section.label">
          <div v-if="si" class="my-1 border-t" />
          <div class="section-label px-2 pt-1.5 pb-1">{{ section.label }}</div>
          <button v-for="e in section.entries" :key="e.key" role="option" :aria-selected="current.key === e.key" :data-notes-view-active="isActive(e) || undefined"
            :class="cn('menu-item w-full', isActive(e) && 'bg-accent text-foreground', current.key === e.key && 'font-medium')"
            @mouseenter="index = flat.indexOf(e)" @click="choose(e)">
            <ProjectIcon v-if="e.project" :project="e.project" :size="14" />
            <component :is="e.icon" v-else :class="cn('size-3.5', !e.color && 'text-muted-foreground')" :style="e.color ? { color: e.color } : undefined" />
            <span class="flex-1 truncate text-left">{{ e.name }}</span>
            <span v-if="e.count" class="text-[11px] tabular-nums text-faint">{{ e.count }}</span>
          </button>
        </template>
        <p v-if="!flat.length" class="px-2 py-3 text-center text-xs text-faint">Nothing matches</p>
        <p v-else-if="!tags.length && !needle" class="px-2 pt-1 pb-2 text-xs text-faint">Type <span class="font-mono">#tag</span> in a note to tag it.</p>
      </div>
    </PopoverContent>
  </Popover>
</template>
