<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { IterationCw, Search, SlidersHorizontal, X } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import StatusIcon from '@/components/props/StatusIcon.vue'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { PRIORITIES, priorityMeta, STATUSES, statusMeta } from '@/lib/meta'
import { activeProjectId, assigneePeople, cyclesEnabled, data, filters, label, member } from '@/stores/workspace'
import { stateById, statesFor } from '@/stores/states'
import { cycleById, cyclesFor } from '@/stores/cycles'
import { filterOptions, TRIGGERS } from './filterTokens'

const open = ref(false)
const query = ref('')

const activeCount = computed(() => filters.statuses.length + (filters.states?.length ?? 0) + (filters.cycles?.length ?? 0) + filters.priorities.length + filters.assignees.length + filters.labels.length)

// "@ol" / "#bug" narrow the list to people / labels (same matching as the search box autocomplete).
const scope = computed(() => TRIGGERS[query.value.trimStart()[0]] ?? null)
const q = computed(() => (scope.value ? query.value.trimStart().slice(1) : query.value).trim().toLowerCase())
// Inside a project: filter by its workflow states; elsewhere by legacy status (= state category).
const stateRows = computed(() => (scope.value ? [] : statesFor(activeProjectId.value).filter(s => s.name.toLowerCase().includes(q.value))))
const statusRows = computed(() => (scope.value || activeProjectId.value != null ? [] : STATUSES.filter(s => s.label.toLowerCase().includes(q.value))))
const toggleState = (id: number) => { filters.states = toggle(filters.states ?? [], id) }
// Cycles of the active project (+ "No cycle"); hidden while the project has none.
const cycleRows = computed(() => {
  const list = cyclesEnabled.value && !scope.value ? cyclesFor(activeProjectId.value) : []
  if (!list.length) return []
  return [{ id: null as number | null, name: 'No cycle' }, ...list.map(c => ({ id: c.id as number | null, name: c.name }))].filter(r => r.name.toLowerCase().includes(q.value))
})
const toggleCycle = (id: number | null) => { filters.cycles = toggle(filters.cycles ?? [], id) }
const priorityRows = computed(() => (scope.value ? [] : PRIORITIES.filter(p => p.label.toLowerCase().includes(q.value))))
const assigneeRows = computed(() => {
  if (scope.value === 'assignee') return filterOptions('assignee', q.value).filter(o => o.name !== 'Me')
  if (scope.value) return []
  const rows: { id: number | null; name: string }[] = [{ id: null, name: 'No assignee' }, ...assigneePeople.value.filter(m => m.role !== 'Client')]
  return rows.filter(r => r.name.toLowerCase().includes(q.value))
})
const labelRows = computed(() => {
  if (scope.value === 'label') return filterOptions('label', q.value).map(o => data.value.labels.find(l => l.id === o.id)!)
  return scope.value ? [] : data.value.labels.filter(l => l.name.toLowerCase().includes(q.value))
})

// ---------- keyboard: ↑/↓ move through the rows, Enter toggles ----------
const listEl = ref<HTMLElement>()
const activeIdx = ref(-1)
const rowEls = () => [...(listEl.value?.querySelectorAll<HTMLElement>('[data-filter-row]') ?? [])]
watch(query, () => nextTick(() => { activeIdx.value = query.value.trim() && rowEls().length ? 0 : -1 }))
function onSearchKeydown(e: KeyboardEvent) {
  const rows = rowEls()
  if (!rows.length) return
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    activeIdx.value = e.key === 'ArrowDown' ? (activeIdx.value + 1) % rows.length : (activeIdx.value - 1 + rows.length) % rows.length
    rows[activeIdx.value]?.scrollIntoView({ block: 'nearest' })
  } else if (e.key === 'Enter' && activeIdx.value >= 0) {
    e.preventDefault()
    rows[activeIdx.value]?.click()
    // A picked @/# match clears the query so the next token can be typed right away.
    if (scope.value) query.value = ''
  }
}
// Row index across sections, in render order.
const offset = computed(() => {
  const order = [statusRows, stateRows, cycleRows, priorityRows, assigneeRows, labelRows].map(r => r.value.length)
  const at = (n: number) => order.slice(0, n).reduce((a, b) => a + b, 0)
  return { status: at(0), state: at(1), cycle: at(2), priority: at(3), assignee: at(4), label: at(5) }
})
const rowAttrs = (i: number) => ({ 'data-filter-row': '', 'data-highlighted': i === activeIdx.value ? '' : undefined })

function toggle<T>(arr: T[], value: T): T[] { return arr.includes(value) ? arr.filter(v => v !== value) : [...arr, value] }
function clearAll() { filters.statuses = []; filters.states = []; filters.cycles = []; filters.priorities = []; filters.assignees = []; filters.labels = [] }

const pills = computed(() => {
  const arr: { key: string; text: string; clear: () => void }[] = []
  if (filters.statuses.length) arr.push({ key: 'status', text: `Status: ${filters.statuses.map(s => statusMeta(s).label).join(', ')}`, clear: () => (filters.statuses = []) })
  if (filters.states?.length) arr.push({ key: 'state', text: `Status: ${filters.states.map(id => stateById.value.get(id)?.name ?? '?').join(', ')}`, clear: () => (filters.states = []) })
  if (filters.cycles?.length) arr.push({ key: 'cycle', text: `Cycle: ${filters.cycles.map(id => (id == null ? 'No cycle' : (cycleById.value.get(id)?.name ?? '?'))).join(', ')}`, clear: () => (filters.cycles = []) })
  if (filters.priorities.length) arr.push({ key: 'priority', text: `Priority: ${filters.priorities.map(p => priorityMeta(p).label).join(', ')}`, clear: () => (filters.priorities = []) })
  if (filters.assignees.length) arr.push({ key: 'assignee', text: `Assignee: ${filters.assignees.map(id => (id == null ? 'No assignee' : (member(id)?.name ?? '?'))).join(', ')}`, clear: () => (filters.assignees = []) })
  if (filters.labels.length) arr.push({ key: 'label', text: `Label: ${filters.labels.map(id => label(id)?.name ?? '?').join(', ')}`, clear: () => (filters.labels = []) })
  return arr
})
</script>

<template>
  <div class="flex flex-wrap items-center gap-1.5">
    <Popover v-model:open="open" @update:open="query = ''">
      <PopoverTrigger as-child>
        <button type="button" class="chip" :class="activeCount > 0 ? 'border-primary/40 text-foreground' : ''">
          <SlidersHorizontal class="size-3.5" /> Filter
          <span v-if="activeCount" class="ml-0.5 grid size-4 place-items-center rounded-full bg-primary text-[10px] font-semibold text-primary-foreground">{{ activeCount }}</span>
        </button>
      </PopoverTrigger>
      <PopoverContent align="start" class="w-72 p-0 shadow-pop">
        <div class="flex items-center gap-1.5 border-b px-2.5">
          <Search class="size-3.5 shrink-0 text-faint" />
          <input v-model="query" placeholder="Filter by…  @person  #label" class="h-9 w-full bg-transparent text-[13px] outline-none placeholder:text-faint" @keydown="onSearchKeydown" />
        </div>
        <div ref="listEl" class="max-h-80 overflow-y-auto p-1.5" @mousemove="activeIdx = -1">
          <template v-if="statusRows.length">
            <p class="section-label px-1.5 pt-1.5 pb-0.5">Status</p>
            <button v-for="(s, i) in statusRows" v-bind="rowAttrs(offset.status + i)" :key="s.id" type="button" class="menu-item justify-between" @click="filters.statuses = toggle(filters.statuses, s.id)">
              <span class="flex items-center gap-2"><StatusIcon :status="s.id" /> {{ s.label }}</span>
              <span v-if="filters.statuses.includes(s.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="stateRows.length">
            <p class="section-label px-1.5 pt-1.5 pb-0.5">Status</p>
            <button v-for="(s, i) in stateRows" v-bind="rowAttrs(offset.state + i)" :key="s.id" type="button" class="menu-item justify-between" @click="toggleState(s.id)">
              <span class="flex items-center gap-2"><StatusIcon :state-id="s.id" /> {{ s.name }}</span>
              <span v-if="filters.states?.includes(s.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="cycleRows.length">
            <p class="section-label px-1.5 pt-2 pb-0.5">Cycle</p>
            <button v-for="(c, i) in cycleRows" v-bind="rowAttrs(offset.cycle + i)" :key="c.id ?? 'none'" type="button" class="menu-item justify-between" @click="toggleCycle(c.id)">
              <span class="flex items-center gap-2"><IterationCw class="size-3.5 text-faint" /> {{ c.name }}</span>
              <span v-if="filters.cycles?.includes(c.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="priorityRows.length">
            <p class="section-label px-1.5 pt-2 pb-0.5">Priority</p>
            <button v-for="(p, i) in priorityRows" v-bind="rowAttrs(offset.priority + i)" :key="p.id" type="button" class="menu-item justify-between" @click="filters.priorities = toggle(filters.priorities, p.id)">
              <span class="flex items-center gap-2"><PriorityIcon :priority="p.id" /> {{ p.label }}</span>
              <span v-if="filters.priorities.includes(p.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="assigneeRows.length">
            <p class="section-label px-1.5 pt-2 pb-0.5">Assignee</p>
            <button v-for="(a, i) in assigneeRows" v-bind="rowAttrs(offset.assignee + i)" :key="a.id ?? 'none'" type="button" class="menu-item justify-between" @click="filters.assignees = toggle(filters.assignees, a.id)">
              <span class="flex items-center gap-2"><MemberAvatar :member="a.id ? member(a.id) : null" :size="16" /> {{ a.name }}</span>
              <span v-if="filters.assignees.includes(a.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="labelRows.length">
            <p class="section-label px-1.5 pt-2 pb-0.5">Labels</p>
            <button v-for="(l, i) in labelRows" v-bind="rowAttrs(offset.label + i)" :key="l.id" type="button" class="menu-item justify-between" @click="filters.labels = toggle(filters.labels, l.id)">
              <span class="flex items-center gap-2"><span class="size-2.5 rounded-full" :style="{ background: l.color }" /> {{ l.name }}</span>
              <span v-if="filters.labels.includes(l.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <p v-if="!statusRows.length && !stateRows.length && !cycleRows.length && !priorityRows.length && !assigneeRows.length && !labelRows.length" class="py-6 text-center text-xs text-faint">Nothing found</p>
        </div>
        <button v-if="activeCount" type="button" class="menu-item h-9 justify-center rounded-none border-t text-xs text-muted-foreground" @click="clearAll">Clear all</button>
      </PopoverContent>
    </Popover>

    <!-- Active-filter pills only on wide screens: on laptops they push the toolbar out of view (the Filter count badge still shows). -->
    <button v-for="p in pills" :key="p.key" type="button" class="chip chip-ghost hidden gap-1 text-foreground 2xl:inline-flex" @click="p.clear">
      <span class="truncate">{{ p.text }}</span>
      <X class="size-3 shrink-0 text-faint" />
    </button>
  </div>
</template>
