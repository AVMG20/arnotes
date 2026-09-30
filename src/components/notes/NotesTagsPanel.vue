<script setup lang="ts">
import { computed, ref } from 'vue'
import { ChevronRight, Hash, NotebookText, Pin, Trash2 } from '@lucide/vue'
import { buildTagTree, flattenTagTree, parseQuery, tagColor, toggleTagInQuery } from '@/lib/tags'
import type { NoteSummary } from '@/lib/types'
import { cn } from '@/lib/utils'

/**
 * Left pane: views (All / Pinned / Trash) + every tag with its note count, nested by `/`.
 * Clicking a tag toggles its `#token` in the search query — the query is the single source of
 * truth for tag filters, so the search box, this panel and the list always agree.
 */
const props = defineProps<{ notes: NoteSummary[]; trash: boolean; pinnedOnly: boolean }>()
const query = defineModel<string>('query', { required: true })
const emit = defineEmits<{ all: []; pinned: []; trash: [] }>()

const tree = computed(() => buildTagTree(props.notes.map(n => n.tags)))
const collapsed = ref(new Set<string>(readCollapsed()))
function readCollapsed(): string[] { try { return JSON.parse(localStorage.getItem('folio-notes-collapsed') ?? '[]') } catch { return [] } }
function toggleCollapse(tag: string) {
  const next = new Set(collapsed.value)
  if (next.has(tag)) next.delete(tag); else next.add(tag)
  collapsed.value = next
  try { localStorage.setItem('folio-notes-collapsed', JSON.stringify([...next])) } catch { /* private mode */ }
}
const rows = computed(() => flattenTagTree(tree.value, collapsed.value))
const active = computed(() => new Set(parseQuery(query.value).tags))
const pinnedCount = computed(() => props.notes.filter(n => n.pinned).length)
const noFilter = computed(() => !props.trash && !props.pinnedOnly && !query.value.trim())

const item = 'flex h-7 w-full items-center gap-2 rounded-md px-2 text-[13px] text-muted-foreground transition-colors hover:bg-accent hover:text-foreground'
const itemActive = 'bg-accent text-foreground font-medium'
</script>

<template>
  <aside class="flex h-full min-h-0 flex-col" aria-label="Note tags">
    <div class="space-y-px p-2">
      <button :class="cn(item, noFilter && itemActive)" @click="emit('all')">
        <NotebookText class="size-3.5" /> All notes <span class="ml-auto text-[11px] tabular-nums text-faint">{{ notes.length }}</span>
      </button>
      <button :class="cn(item, pinnedOnly && !trash && itemActive)" @click="emit('pinned')">
        <Pin class="size-3.5" /> Pinned <span class="ml-auto text-[11px] tabular-nums text-faint">{{ pinnedCount || '' }}</span>
      </button>
      <button :class="cn(item, trash && itemActive)" @click="emit('trash')"><Trash2 class="size-3.5" /> Trash</button>
    </div>

    <div class="flex h-7 items-center px-4"><span class="section-label">Tags</span></div>
    <div class="min-h-0 flex-1 overflow-y-auto px-2 pb-3">
      <p v-if="!rows.length" class="px-2 py-1 text-xs text-faint">Type <span class="font-mono">#tag</span> in a note to tag it.</p>
      <div v-for="node in rows" :key="node.tag" class="group relative">
        <button :class="cn(item, 'pr-8', active.has(node.tag) && itemActive)" :style="{ paddingLeft: `${8 + node.depth * 14}px` }"
          :title="`#${node.tag}`" :aria-pressed="active.has(node.tag)" @click="query = toggleTagInQuery(query, node.tag)">
          <Hash class="size-3.5 shrink-0" :style="{ color: tagColor(node.tag) }" />
          <span class="truncate">{{ node.name }}</span>
          <span class="ml-auto text-[11px] tabular-nums text-faint">{{ node.total }}</span>
        </button>
        <button v-if="node.children.length" class="absolute top-0.5 right-1 grid size-6 place-items-center rounded text-faint hover:bg-background hover:text-foreground"
          :aria-label="collapsed.has(node.tag) ? `Expand #${node.tag}` : `Collapse #${node.tag}`" @click="toggleCollapse(node.tag)">
          <ChevronRight :class="cn('size-3.5 transition-transform', !collapsed.has(node.tag) && 'rotate-90')" />
        </button>
      </div>
    </div>
  </aside>
</template>
