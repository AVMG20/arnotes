<script setup lang="ts">
import { computed, ref } from 'vue'
import { IterationCw, Search, SlidersHorizontal, X } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import StatusIcon from '@/components/props/StatusIcon.vue'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { PRIORITIES, priorityMeta, STATUSES, statusMeta } from '@/lib/meta'
import { activeProjectId, assigneePeople, cyclesEnabled, data, filters, label, member } from '@/stores/workspace'
import { stateById, statesFor } from '@/stores/states'
import { cycleById, cyclesFor } from '@/stores/cycles'

const open = ref(false)
const query = ref('')

const activeCount = computed(() => filters.statuses.length + (filters.states?.length ?? 0) + (filters.cycles?.length ?? 0) + filters.priorities.length + filters.assignees.length + filters.labels.length)

const q = computed(() => query.value.trim().toLowerCase())
// Inside a project: filter by its workflow states; elsewhere by legacy status (= state category).
const stateRows = computed(() => statesFor(activeProjectId.value).filter(s => s.name.toLowerCase().includes(q.value)))
const statusRows = computed(() => (activeProjectId.value != null ? [] : STATUSES.filter(s => s.label.toLowerCase().includes(q.value))))
const toggleState = (id: number) => { filters.states = toggle(filters.states ?? [], id) }
// Cycles of the active project (+ "No cycle"); hidden while the project has none.
const cycleRows = computed(() => {
  const list = cyclesEnabled.value ? cyclesFor(activeProjectId.value) : []
  if (!list.length) return []
  return [{ id: null as number | null, name: 'No cycle' }, ...list.map(c => ({ id: c.id as number | null, name: c.name }))].filter(r => r.name.toLowerCase().includes(q.value))
})
const toggleCycle = (id: number | null) => { filters.cycles = toggle(filters.cycles ?? [], id) }
const priorityRows = computed(() => PRIORITIES.filter(p => p.label.toLowerCase().includes(q.value)))
const assigneeRows = computed(() => {
  const rows: { id: number | null; name: string }[] = [{ id: null, name: 'No assignee' }, ...assigneePeople.value.filter(m => m.role !== 'Client')]
  return rows.filter(r => r.name.toLowerCase().includes(q.value))
})
const labelRows = computed(() => data.value.labels.filter(l => l.name.toLowerCase().includes(q.value)))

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
          <input v-model="query" placeholder="Filter by..." class="h-9 w-full bg-transparent text-[13px] outline-none placeholder:text-faint" />
        </div>
        <div class="max-h-80 overflow-y-auto p-1.5">
          <template v-if="statusRows.length">
            <p class="section-label px-1.5 pt-1.5 pb-0.5">Status</p>
            <button v-for="s in statusRows" :key="s.id" type="button" class="menu-item justify-between" @click="filters.statuses = toggle(filters.statuses, s.id)">
              <span class="flex items-center gap-2"><StatusIcon :status="s.id" /> {{ s.label }}</span>
              <span v-if="filters.statuses.includes(s.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="stateRows.length">
            <p class="section-label px-1.5 pt-1.5 pb-0.5">Status</p>
            <button v-for="s in stateRows" :key="s.id" type="button" class="menu-item justify-between" @click="toggleState(s.id)">
              <span class="flex items-center gap-2"><StatusIcon :state-id="s.id" /> {{ s.name }}</span>
              <span v-if="filters.states?.includes(s.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="cycleRows.length">
            <p class="section-label px-1.5 pt-2 pb-0.5">Cycle</p>
            <button v-for="c in cycleRows" :key="c.id ?? 'none'" type="button" class="menu-item justify-between" @click="toggleCycle(c.id)">
              <span class="flex items-center gap-2"><IterationCw class="size-3.5 text-faint" /> {{ c.name }}</span>
              <span v-if="filters.cycles?.includes(c.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="priorityRows.length">
            <p class="section-label px-1.5 pt-2 pb-0.5">Priority</p>
            <button v-for="p in priorityRows" :key="p.id" type="button" class="menu-item justify-between" @click="filters.priorities = toggle(filters.priorities, p.id)">
              <span class="flex items-center gap-2"><PriorityIcon :priority="p.id" /> {{ p.label }}</span>
              <span v-if="filters.priorities.includes(p.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="assigneeRows.length">
            <p class="section-label px-1.5 pt-2 pb-0.5">Assignee</p>
            <button v-for="a in assigneeRows" :key="a.id ?? 'none'" type="button" class="menu-item justify-between" @click="filters.assignees = toggle(filters.assignees, a.id)">
              <span class="flex items-center gap-2"><MemberAvatar :member="a.id ? member(a.id) : null" :size="16" /> {{ a.name }}</span>
              <span v-if="filters.assignees.includes(a.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <template v-if="labelRows.length">
            <p class="section-label px-1.5 pt-2 pb-0.5">Labels</p>
            <button v-for="l in labelRows" :key="l.id" type="button" class="menu-item justify-between" @click="filters.labels = toggle(filters.labels, l.id)">
              <span class="flex items-center gap-2"><span class="size-2.5 rounded-full" :style="{ background: l.color }" /> {{ l.name }}</span>
              <span v-if="filters.labels.includes(l.id)" class="size-1.5 rounded-full bg-primary" />
            </button>
          </template>
          <p v-if="!statusRows.length && !stateRows.length && !cycleRows.length && !priorityRows.length && !assigneeRows.length && !labelRows.length" class="py-6 text-center text-xs text-faint">Nothing found</p>
        </div>
        <button v-if="activeCount" type="button" class="menu-item h-9 justify-center rounded-none border-t text-xs text-muted-foreground" @click="clearAll">Clear all</button>
      </PopoverContent>
    </Popover>

    <button v-for="p in pills" :key="p.key" type="button" class="chip chip-ghost gap-1 text-foreground" @click="p.clear">
      <span class="truncate">{{ p.text }}</span>
      <X class="size-3 shrink-0 text-faint" />
    </button>
  </div>
</template>
