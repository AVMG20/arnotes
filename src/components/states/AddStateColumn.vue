<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { Plus } from '@lucide/vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { categoryMeta, STATE_CATEGORIES } from '@/lib/meta'
import type { StateCategory } from '@/lib/types'
import { createState, statesFor } from '@/stores/states'

/** Ghost "+ Add column" at the end of a status board: name + category (defaults to the last column's). */
const props = withDefaults(defineProps<{ projectId: number; row?: boolean }>(), {})
const adding = ref(false)
const name = ref('')
const category = ref<StateCategory>('unstarted')
const input = ref<HTMLInputElement>()
const last = computed(() => statesFor(props.projectId).at(-1))
const options = STATE_CATEGORIES.map(c => ({ value: c.id, label: c.label }))

function start() {
  adding.value = true
  name.value = ''
  category.value = last.value?.category ?? 'unstarted'
  nextTick(() => input.value?.focus())
}
async function submit() {
  const n = name.value.trim()
  if (!n) { adding.value = false; return }
  // Appended at the end (where the user clicked), not grouped by category.
  const created = await createState(props.projectId, { name: n, color: categoryMeta(category.value).color, category: category.value, position: (last.value?.position ?? 0) + 1024 })
  if (created) { name.value = ''; nextTick(() => input.value?.focus()) }
}
function onBlur(e: FocusEvent) {
  // Keep the form while focus moves into the category picker.
  const next = e.relatedTarget as HTMLElement | null
  if (!next?.closest('[data-add-state]') && !name.value.trim()) adding.value = false
}
</script>

<template>
  <div data-add-state :class="row ? 'flex h-8 items-center gap-1.5 border-b px-2' : 'w-[260px] shrink-0'">
    <form v-if="adding" :class="row ? 'flex flex-1 items-center gap-1.5' : 'flex items-center gap-1.5 rounded-lg bg-muted/40 px-2 py-1.5'" @submit.prevent="submit">
      <OptionPicker v-model="category" :options="options" placeholder="Category…">
        <button type="button" class="grid size-6 shrink-0 place-items-center rounded hover:bg-accent" :title="`Category: ${categoryMeta(category).label}`">
          <StatusIcon :category="category" />
        </button>
        <template #icon="{ option }"><StatusIcon :category="option.value" /></template>
      </OptionPicker>
      <input ref="input" v-model="name" maxlength="50" placeholder="Column name, press Enter"
        class="h-6 min-w-0 flex-1 bg-transparent text-[12.5px] font-semibold outline-none placeholder:font-normal placeholder:text-faint"
        @keydown.esc="adding = false" @blur="onBlur" />
    </form>
    <button v-else type="button" :class="row ? 'flex h-full flex-1 items-center gap-1.5 text-[12.5px] text-faint hover:text-muted-foreground' : 'flex h-9 w-full items-center gap-1.5 rounded-lg border border-dashed px-2.5 text-[12.5px] text-faint hover:border-ring/40 hover:bg-muted/30 hover:text-muted-foreground'" @click="start">
      <Plus class="size-3.5" /> {{ row ? 'Add state' : 'Add column' }}
    </button>
  </div>
</template>
