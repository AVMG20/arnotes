<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { Check } from '@lucide/vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { filters, member } from '@/stores/workspace'
import { filterOptions, isOptionActive, stripTokens, toggleOption, tokenAt, type FilterOption } from './filterTokens'

/**
 * The top bar's "Filter tasks…" box. Plain words search titles; typing `@person` or `#label`
 * opens an autocomplete that applies that filter (same state as the Filter menu) and drops the word.
 */
defineProps<{ inputClass?: string }>()

// The box keeps the raw text; `filters.search` only gets the plain words.
const text = ref(filters.search)
watch(text, v => { filters.search = stripTokens(v) })
watch(() => filters.search, v => { if (v !== stripTokens(text.value)) text.value = v }) // cleared elsewhere (saved views, Esc)

const input = ref<HTMLInputElement>()
const caret = ref(0)
const focused = ref(false)
const dismissed = ref(false)
const activeIdx = ref(0)

const token = computed(() => (focused.value && !dismissed.value ? tokenAt(text.value, caret.value) : null))
const options = computed(() => (token.value ? filterOptions(token.value.kind, token.value.query).slice(0, 8) : []))
const open = computed(() => token.value != null)

function syncCaret() { caret.value = input.value?.selectionStart ?? text.value.length }
function onInput() { syncCaret(); dismissed.value = false; activeIdx.value = 0 }

function pick(o: FilterOption) {
  const t = token.value
  toggleOption(o)
  if (!t) return
  const before = text.value.slice(0, t.start)
  text.value = before + text.value.slice(t.end).replace(/^ +/, '')
  nextTick(() => { input.value?.setSelectionRange(before.length, before.length); syncCaret() })
}

function onKeydown(e: KeyboardEvent) {
  if (!open.value) return
  const n = options.value.length
  if (e.key === 'ArrowDown' && n) { e.preventDefault(); activeIdx.value = (activeIdx.value + 1) % n }
  else if (e.key === 'ArrowUp' && n) { e.preventDefault(); activeIdx.value = (activeIdx.value - 1 + n) % n }
  else if ((e.key === 'Enter' || e.key === 'Tab') && n) { e.preventDefault(); pick(options.value[activeIdx.value]) }
  else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); dismissed.value = true }
}
</script>

<template>
  <div class="relative">
    <slot />
    <input ref="input" v-model="text" placeholder="Filter… @person #label" :class="inputClass"
      role="combobox" aria-autocomplete="list" :aria-expanded="open" :aria-controls="open ? 'filter-search-options' : undefined"
      :aria-activedescendant="open && options.length ? `filter-search-opt-${activeIdx}` : undefined"
      @input="onInput" @click="syncCaret" @keyup="syncCaret" @keydown="onKeydown"
      @focus="focused = true; syncCaret()" @blur="focused = false; dismissed = false" />
    <div v-if="open" id="filter-search-options" role="listbox"
      class="absolute top-full right-0 z-50 mt-1 w-56 rounded-md border bg-popover p-1 text-popover-foreground shadow-pop">
      <p class="section-label px-1.5 pt-1 pb-0.5">{{ token!.kind === 'assignee' ? 'Assignee' : 'Label' }}</p>
      <!-- mousedown.prevent keeps focus (and the caret) in the input -->
      <button v-for="(o, i) in options" :id="`filter-search-opt-${i}`" :key="`${o.name}-${o.id}`" type="button" role="option" tabindex="-1"
        :aria-selected="i === activeIdx" class="menu-item justify-between" :data-highlighted="i === activeIdx ? '' : undefined"
        @mousedown.prevent @mouseenter="activeIdx = i" @click="pick(o)">
        <span class="flex min-w-0 items-center gap-2">
          <MemberAvatar v-if="o.kind === 'assignee'" :member="o.id ? member(o.id) : null" :size="16" />
          <span v-else class="size-2.5 shrink-0 rounded-full" :style="{ background: o.color }" />
          <span class="truncate">{{ o.name }}</span>
        </span>
        <Check v-if="isOptionActive(o)" class="size-3.5 shrink-0 text-primary" />
      </button>
      <p v-if="!options.length" class="px-1.5 py-2 text-xs text-faint">No {{ token!.kind === 'assignee' ? 'people' : 'labels' }} match</p>
    </div>
  </div>
</template>
