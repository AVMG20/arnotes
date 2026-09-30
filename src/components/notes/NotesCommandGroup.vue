<script setup lang="ts">
import { computed, nextTick, onMounted, shallowRef, watch } from 'vue'
import { useFilter } from 'reka-ui'
import { FileText, Plus } from '@lucide/vue'
import { CommandGroup, CommandItem, useCommand } from '@/components/ui/command'
import { expandTagToken, matchesTagRequirements, matchesText, parseQuery, snippetParts } from '@/lib/tags'
import type { NoteSearchHit } from '@/lib/types'
import { navigate } from '@/stores/workspace'
import { compareNotes, ensureNotes, knownTags, newNote, noteById, notes, searchNotes } from '@/stores/notes'

/*
 * Notes inside the command palette (Ctrl K): local matches (title/excerpt/#tags, same rules as
 * the Notes search box) merged with server full-text hits, plus "New note". Results arrive
 * asynchronously, so each item carries the query as hidden text and the palette filter is
 * re-run once they have mounted (the shadcn Command only filters on input changes).
 */
const props = defineProps<{ query: string }>()
const emit = defineEmits<{ run: [action: () => void] }>()
const { filterState, allItems, allGroups } = useCommand()
const { contains } = useFilter({ sensitivity: 'base' })

onMounted(() => { void ensureNotes() })

const parsed = computed(() => parseQuery(props.query))
const hits = shallowRef<NoteSearchHit[]>([])
let timer: ReturnType<typeof setTimeout> | undefined
let seq = 0
watch(() => parsed.value.text.trim(), text => {
  clearTimeout(timer)
  const mine = ++seq
  if (text.length < 2) { hits.value = []; return }
  timer = setTimeout(async () => {
    try {
      const r = await searchNotes(text)
      if (mine === seq) hits.value = r
    } catch { if (mine === seq) hits.value = [] }
  }, 150)
}, { immediate: true })

const results = computed(() => {
  if (!props.query.trim()) return []
  const reqs = parsed.value.tags.map(t => expandTagToken(t, knownTags.value))
  const text = parsed.value.text.trim()
  const byHit = new Map(hits.value.map(h => [h.id, h]))
  const local = notes.value.filter(n => matchesTagRequirements(n.tags, reqs) &&
    (byHit.has(n.id) || matchesText(`${n.title} ${n.excerpt} ${n.tags.map(t => `#${t}`).join(' ')}`, text)))
  // Server hits for notes the list doesn't know yet (e.g. not loaded) still show.
  const extra = hits.value.filter(h => !noteById.value.has(h.id) && matchesTagRequirements(h.tags, reqs))
    .map(h => ({ id: h.id, title: h.title, snippet: h.snippet }))
  return [
    ...local.sort(compareNotes).map(n => ({ id: n.id, title: n.title, snippet: byHit.get(n.id)?.snippet ?? '' })),
    ...extra,
  ].slice(0, 8)
})
const createTitle = computed(() => parsed.value.text.trim())

function refilter() {
  const search = filterState.search
  if (!search) return
  let count = 0
  const groups = new Set<string>()
  for (const [id, value] of allItems.value) {
    const ok = contains(value, search)
    filterState.filtered.items.set(id, ok ? 1 : 0)
    if (ok) count++
  }
  for (const [groupId, items] of allGroups.value) for (const id of items) if ((filterState.filtered.items.get(id) ?? 0) > 0) { groups.add(groupId); break }
  filterState.filtered.groups = groups
  filterState.filtered.count = count
}
// Items are keyed by the query, so they re-register their text; then filter again.
watch([results, () => props.query], () => nextTick(refilter), { flush: 'post' })

function openNote(id: number) {
  emit('run', () => navigate({ name: 'notes', noteId: id }))
}
function create() {
  emit('run', () => { void newNote({ title: createTitle.value || undefined }) })
}
</script>

<template>
  <CommandGroup v-if="results.length" heading="Notes">
    <CommandItem v-for="n in results" :key="`${n.id}:${query}`" :value="`note-${n.id}`" class="h-auto min-h-9 py-1.5" @select="openNote(n.id)">
      <FileText class="self-start mt-0.5" />
      <span class="min-w-0 flex-1">
        <span class="block truncate">{{ n.title || 'Untitled' }}</span>
        <span v-if="n.snippet" class="block truncate text-xs text-muted-foreground">
          <template v-for="(part, i) in snippetParts(n.snippet)" :key="i"><mark v-if="part.hit" class="rounded-[2px] bg-primary/25 text-foreground">{{ part.text }}</mark><template v-else>{{ part.text }}</template></template>
        </span>
      </span>
      <span class="hidden">{{ query }}</span>
    </CommandItem>
  </CommandGroup>
  <CommandGroup heading="Notes actions" class="[&_[data-slot=command-group-heading]]:sr-only">
    <CommandItem :key="`new:${query}`" value="new note create" class="h-9" @select="create">
      <Plus /> {{ createTitle ? `Create note “${createTitle}”` : 'New note' }}
      <span class="hidden">{{ query }} new note create</span>
    </CommandItem>
  </CommandGroup>
</template>
