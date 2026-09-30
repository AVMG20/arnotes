<script setup lang="ts">
import { computed, nextTick, ref, watch, type Component } from 'vue'
import { ChevronsUpDown, Hash, NotebookText, Pin, Search, Trash2, Users } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { parseQuery, tagColor } from '@/lib/tags'
import type { NoteSummary } from '@/lib/types'
import { cn } from '@/lib/utils'
import type { NotesScope } from '@/stores/notes'

/**
 * One dropdown for everything that used to be a sidebar: views (All / Shared / Pinned / Trash)
 * and every tag with its count. Picking a tag makes it the query's only `#tag` token, so the
 * search box stays the single source of truth for tag filters.
 */
const props = defineProps<{ notes: NoteSummary[]; trash: boolean; trashCount?: number }>()
const scope = defineModel<NotesScope>('scope', { required: true })
const query = defineModel<string>('query', { required: true })
const emit = defineEmits<{ trash: []; leaveTrash: [] }>()

interface Entry { key: string; label: string; icon: Component; color?: string; count?: number; select: () => void }

const parsed = computed(() => parseQuery(query.value))
const activeTag = computed(() => (parsed.value.tags.length === 1 ? parsed.value.tags[0] : null))
const tagCounts = computed(() => {
  const counts = new Map<string, number>()
  for (const n of props.notes) for (const t of n.tags) counts.set(t, (counts.get(t) ?? 0) + 1)
  return [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]))
})

function withTag(tag: string | null) {
  const text = parsed.value.text
  query.value = tag ? `#${tag} ${text}` : text
}
function pickView(next: NotesScope) {
  scope.value = next
  withTag(null)
  if (props.trash) emit('leaveTrash')
}
function pickTag(tag: string) {
  scope.value = 'all'
  withTag(activeTag.value === tag ? null : tag)
  if (props.trash) emit('leaveTrash')
}

const views = computed<Entry[]>(() => [
  { key: 'all', label: 'All notes', icon: NotebookText, count: props.notes.length, select: () => pickView('all') },
  { key: 'shared', label: 'Shared', icon: Users, count: props.notes.filter(n => n.visibility !== 'private').length, select: () => pickView('shared') },
  { key: 'pinned', label: 'Pinned', icon: Pin, count: props.notes.filter(n => n.pinned).length, select: () => pickView('pinned') },
  { key: 'trash', label: 'Trash', icon: Trash2, count: props.trashCount, select: () => emit('trash') },
])
const tags = computed<Entry[]>(() => tagCounts.value.map(([tag, count]) => ({
  key: `#${tag}`, label: `#${tag}`, icon: Hash, color: tagColor(tag), count, select: () => pickTag(tag),
})))

const current = computed(() => {
  if (props.trash) return views.value[3]
  if (activeTag.value) return tags.value.find(t => t.key === `#${activeTag.value}`) ?? { key: `#${activeTag.value}`, label: `#${activeTag.value}`, icon: Hash, color: tagColor(activeTag.value), count: 0, select: () => {} }
  return views.value.find(v => v.key === scope.value) ?? views.value[0]
})

// ---------- popover + filter + keyboard ----------
const open = ref(false)
const filter = ref('')
const index = ref(0)
const input = ref<HTMLInputElement>()
const needle = computed(() => filter.value.trim().toLowerCase().replace(/^#/, ''))
const shownViews = computed(() => views.value.filter(v => !needle.value || v.label.toLowerCase().includes(needle.value)))
const shownTags = computed(() => tags.value.filter(t => !needle.value || t.label.slice(1).includes(needle.value)))
const flat = computed(() => [...shownViews.value, ...shownTags.value])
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
      <button class="flex h-9 w-full items-center gap-2 rounded-lg border bg-muted/40 px-2 text-left transition-colors hover:bg-accent" aria-label="Choose view or tag">
        <span class="grid size-6 shrink-0 place-items-center rounded-md bg-background/60" :style="current.color ? { color: current.color } : undefined">
          <component :is="current.icon" class="size-3.5" />
        </span>
        <span class="min-w-0 flex-1 truncate text-[13px] font-medium">{{ current.label }}</span>
        <span v-if="current.count" class="text-[11px] tabular-nums text-faint">{{ current.count }}</span>
        <ChevronsUpDown class="size-3.5 shrink-0 text-faint" />
      </button>
    </PopoverTrigger>
    <PopoverContent align="start" class="w-(--reka-popover-trigger-width) min-w-64 p-0">
      <label class="flex h-9 items-center gap-2 border-b px-2.5">
        <Search class="size-3.5 text-faint" />
        <input ref="input" v-model="filter" placeholder="Search views or tags…" aria-label="Search views or tags" spellcheck="false"
          class="min-w-0 flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint" @keydown="onKeydown" />
      </label>
      <div class="max-h-80 overflow-y-auto p-1" role="listbox" aria-label="Views and tags">
        <template v-if="shownViews.length">
          <div class="section-label px-2 pt-1.5 pb-1">Views</div>
          <button v-for="v in shownViews" :key="v.key" role="option" :aria-selected="current.key === v.key" :data-notes-view-active="isActive(v) || undefined"
            :class="cn('menu-item w-full', isActive(v) && 'bg-accent text-foreground', current.key === v.key && 'font-medium')"
            @mouseenter="index = flat.indexOf(v)" @click="choose(v)">
            <component :is="v.icon" class="size-3.5 text-muted-foreground" />
            <span class="flex-1 truncate text-left">{{ v.label }}</span>
            <span v-if="v.count" class="text-[11px] tabular-nums text-faint">{{ v.count }}</span>
          </button>
        </template>
        <div v-if="shownViews.length && shownTags.length" class="my-1 border-t" />
        <template v-if="shownTags.length">
          <div class="section-label px-2 pt-1.5 pb-1">Tags</div>
          <button v-for="t in shownTags" :key="t.key" role="option" :aria-selected="current.key === t.key" :data-notes-view-active="isActive(t) || undefined"
            :class="cn('menu-item w-full', isActive(t) && 'bg-accent text-foreground', current.key === t.key && 'font-medium')"
            @mouseenter="index = flat.indexOf(t)" @click="choose(t)">
            <Hash class="size-3.5" :style="{ color: t.color }" />
            <span class="flex-1 truncate text-left">{{ t.label.slice(1) }}</span>
            <span class="text-[11px] tabular-nums text-faint">{{ t.count }}</span>
          </button>
        </template>
        <p v-if="!flat.length" class="px-2 py-3 text-center text-xs text-faint">Nothing matches</p>
        <p v-else-if="!tags.length && !needle" class="px-2 pt-1 pb-2 text-xs text-faint">Type <span class="font-mono">#tag</span> in a note to tag it.</p>
      </div>
    </PopoverContent>
  </Popover>
</template>
