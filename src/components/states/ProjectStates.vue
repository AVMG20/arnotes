<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { ArrowDown, ArrowUp, Check, Plus, Trash2 } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import OptionPicker from '@/components/props/OptionPicker.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { categoryMeta, PALETTE, STATE_CATEGORIES } from '@/lib/meta'
import type { ProjectState, StateCategory } from '@/lib/types'
import { createState, statesFor, taskCountInState, updateState } from '@/stores/states'
import StateDeleteDialog from './StateDeleteDialog.vue'

/** Project settings → States: workflow states grouped by category (rename, colour, category, reorder, add, delete). */
const props = defineProps<{ projectId: number; disabled?: boolean }>()
const all = computed(() => statesFor(props.projectId))
const sections = computed(() => STATE_CATEGORIES.map(c => ({ ...c, states: all.value.filter(s => s.category === c.id) })))
const categoryOptions = STATE_CATEGORIES.map(c => ({ value: c.id, label: c.label }))
const deleting = ref<ProjectState | null>(null)

function rename(s: ProjectState, value: string) {
  const name = value.trim()
  if (name && name !== s.name) updateState(s.id, { name })
}
/** Swap with the neighbour of the same category (positions are floats between neighbours). */
function reorder(s: ProjectState, dir: -1 | 1) {
  const list = all.value
  const same = list.filter(x => x.category === s.category)
  const neighbour = same[same.indexOf(s) + dir]
  if (!neighbour) return
  const ni = list.indexOf(neighbour)
  const beyond = list[ni + dir]
  const position = beyond ? (neighbour.position + beyond.position) / 2 : neighbour.position + dir * 1024
  updateState(s.id, { position })
}

const addingIn = ref<StateCategory | null>(null)
const addName = ref('')
const addInput = ref<HTMLInputElement[]>()
function startAdd(category: StateCategory) {
  addingIn.value = category
  addName.value = ''
  nextTick(() => addInput.value?.[0]?.focus())
}
async function submitAdd() {
  const name = addName.value.trim()
  const category = addingIn.value
  if (!name || !category) { addingIn.value = null; return }
  // Server places it after the last state of the same category.
  if (await createState(props.projectId, { name, category, color: categoryMeta(category).color })) addName.value = ''
}
</script>

<template>
  <div class="space-y-4">
    <section v-for="c in sections" :key="c.id">
      <div class="mb-1 flex h-7 items-center gap-2 px-1">
        <StatusIcon :category="c.id" :color="c.color" :size="12" />
        <span class="section-label">{{ c.label }}</span>
        <button v-if="!disabled" type="button" class="ml-auto grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" :title="`Add ${c.label.toLowerCase()} state`" @click="startAdd(c.id)">
          <Plus class="size-3.5" />
        </button>
      </div>
      <div class="divide-y rounded-lg border">
        <div v-for="(s, i) in c.states" :key="s.id" class="group flex h-10 items-center gap-2 px-2">
          <Popover>
            <PopoverTrigger as-child :disabled="disabled">
              <button type="button" class="grid size-7 place-items-center rounded hover:bg-accent disabled:hover:bg-transparent" title="Color"><StatusIcon :state-id="s.id" /></button>
            </PopoverTrigger>
            <PopoverContent align="start" class="w-auto p-1.5 shadow-pop">
              <div class="grid grid-cols-6 gap-1">
                <button v-for="col in (PALETTE.includes(s.color) ? PALETTE : [s.color, ...PALETTE])" :key="col" type="button" class="grid size-6 place-items-center rounded-md hover:bg-accent" @click="updateState(s.id, { color: col })">
                  <span class="grid size-4 place-items-center rounded-full" :style="{ background: col }"><Check v-if="col === s.color" class="size-3 text-white" /></span>
                </button>
              </div>
            </PopoverContent>
          </Popover>
          <input :value="s.name" :disabled="disabled" maxlength="50" class="h-7 min-w-0 flex-1 rounded bg-transparent px-1 text-[13px] outline-none focus:bg-accent"
            @keydown.enter.prevent="($event.target as HTMLInputElement).blur()" @blur="rename(s, ($event.target as HTMLInputElement).value)" />
          <span class="w-16 shrink-0 text-right text-[11px] tabular-nums text-faint">{{ taskCountInState(s.id) }} task{{ taskCountInState(s.id) === 1 ? '' : 's' }}</span>
          <template v-if="!disabled">
            <OptionPicker :model-value="s.category" :options="categoryOptions" placeholder="Category…" align="end" @change="v => v !== s.category && updateState(s.id, { category: v as StateCategory })">
              <button type="button" class="chip chip-ghost h-6 text-[11px]">{{ categoryMeta(s.category).label }}</button>
              <template #icon="{ option }"><StatusIcon :category="option.value" :color="s.color" /></template>
            </OptionPicker>
            <button type="button" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground disabled:opacity-30" :disabled="i === 0" title="Move up" @click="reorder(s, -1)"><ArrowUp class="size-3.5" /></button>
            <button type="button" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground disabled:opacity-30" :disabled="i === c.states.length - 1" title="Move down" @click="reorder(s, 1)"><ArrowDown class="size-3.5" /></button>
            <button type="button" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-destructive" title="Delete state" @click="deleting = s"><Trash2 class="size-3.5" /></button>
          </template>
        </div>
        <form v-if="addingIn === c.id" class="flex h-10 items-center gap-2 px-2" @submit.prevent="submitAdd">
          <span class="grid size-7 place-items-center"><StatusIcon :category="c.id" :color="c.color" /></span>
          <input ref="addInput" v-model="addName" maxlength="50" placeholder="State name, press Enter" class="h-7 min-w-0 flex-1 bg-transparent px-1 text-[13px] outline-none placeholder:text-faint"
            @keydown.esc="addingIn = null" @blur="!addName.trim() && (addingIn = null)" />
        </form>
        <p v-if="!c.states.length && addingIn !== c.id" class="flex h-9 items-center px-3 text-xs text-faint">No {{ c.label.toLowerCase() }} states</p>
      </div>
    </section>
    <StateDeleteDialog v-model:state="deleting" />
  </div>
</template>
