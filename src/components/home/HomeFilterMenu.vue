<script setup lang="ts">
import { computed, ref } from 'vue'
import { RotateCcw, Search, SlidersHorizontal, X } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Switch } from '@/components/ui/switch'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import type { Priority, ProjectState, Task } from '@/lib/types'
import { activeFilterCount, columnKey, columnOverride, emptyHomeFilters, shownByDefault, type HomeFilters } from '@/lib/homeFilters'
import { PRIORITIES, STATE_CATEGORIES, priorityMeta } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { label, project } from '@/stores/workspace'
import { statesFor } from '@/stores/states'

/**
 * Home "My work" filter chip + panel: dates (overdue, no due / start date, starting later), which
 * board columns show up (open ones by default, by column name across projects), priority, labels
 * (only / hide) and projects. Active filters show as removable pills; the chip sits at the right
 * end of the header.
 */
const props = defineProps<{
  modelValue: HomeFilters
  /** My open work with the default columns: options for labels / projects. */
  tasks: Task[]
  /** Everything assigned to me: the columns it sits in, with counts. */
  assigned: Task[]
}>()
const emit = defineEmits<{ 'update:modelValue': [value: HomeFilters] }>()

const open = ref(false)
const query = ref('')
const q = computed(() => query.value.trim().toLowerCase())
const has = (text: string) => !q.value || text.toLowerCase().includes(q.value)
const f = computed(() => props.modelValue)
const set = (patch: Partial<HomeFilters>) => emit('update:modelValue', { ...f.value, ...patch })
function toggle<T>(arr: T[], value: T): T[] { return arr.includes(value) ? arr.filter(v => v !== value) : [...arr, value] }
const count = computed(() => activeFilterCount(f.value))
const reset = () => emit('update:modelValue', emptyHomeFilters())

// ---------- dates ----------
type DateKey = 'hideOverdue' | 'hideNoDate' | 'hideNoStart' | 'hideNotStarted'
const DATE_ROWS: { key: DateKey; label: string; hint: string }[] = [
  { key: 'hideOverdue', label: 'Hide overdue', hint: 'Due before today' },
  { key: 'hideNoDate', label: 'Hide tasks without a due date', hint: '' },
  { key: 'hideNoStart', label: 'Hide tasks without a start date', hint: '' },
  { key: 'hideNotStarted', label: 'Hide tasks that start later', hint: 'Start date after today' },
]
const dateRows = computed(() => DATE_ROWS.filter(r => has(`${r.label} ${r.hint} date`)))

// ---------- columns (by name across the projects my tasks are in) ----------
interface ColumnRow { key: string; name: string; state: ProjectState; count: number; shown: boolean; custom: boolean }
const allColumnRows = computed<ColumnRow[]>(() => {
  const counts = new Map<number, number>()
  for (const t of props.assigned) if (t.state_id != null) counts.set(t.state_id, (counts.get(t.state_id) ?? 0) + 1)
  const rows = new Map<string, ColumnRow>()
  for (const pid of new Set(props.assigned.map(t => t.project_id))) {
    for (const s of statesFor(pid)) {
      const key = columnKey(s.name)
      const row = rows.get(key)
      if (row) { row.count += counts.get(s.id) ?? 0; continue }
      const override = columnOverride(f.value, key)
      rows.set(key, { key, name: s.name, state: s, count: counts.get(s.id) ?? 0, custom: override != null, shown: override ?? shownByDefault(s.category) })
    }
  }
  const order = (r: ColumnRow) => STATE_CATEGORIES.findIndex(c => c.id === r.state.category)
  return [...rows.values()].sort((a, b) => order(a) - order(b) || a.state.position - b.state.position || a.name.localeCompare(b.name))
})
const columnRows = computed(() => allColumnRows.value.filter(r => has(r.name)))
const customColumns = computed(() => Object.keys(f.value.columns).length)
function setColumn(r: ColumnRow, shown: boolean) {
  const columns = { ...f.value.columns }
  // Back to its default = no override (so a later default change still applies).
  if (shown === shownByDefault(r.state.category)) delete columns[r.key]; else columns[r.key] = shown
  set({ columns })
}

// ---------- labels / projects / priority: what my open tasks use, plus anything selected ----------
const labelRows = computed(() => {
  const ids = new Set([...props.tasks.flatMap(t => t.label_ids), ...f.value.includeLabels, ...f.value.excludeLabels])
  return [...ids].map(id => label(id)).filter(l => !!l && has(l.name)).map(l => l!).sort((a, b) => a.name.localeCompare(b.name))
})
const projectRows = computed(() => {
  const ids = new Set([...props.tasks.map(t => t.project_id), ...f.value.projects])
  return [...ids].map(id => project(id)).filter(p => !!p && has(p.name)).map(p => p!).sort((a, b) => a.name.localeCompare(b.name))
})
const priorityRows = computed(() => PRIORITIES.filter(p => has(`${p.label} priority`)))
function includeLabel(id: number) { set({ includeLabels: toggle(f.value.includeLabels, id), excludeLabels: f.value.excludeLabels.filter(x => x !== id) }) }
function excludeLabel(id: number) { set({ excludeLabels: toggle(f.value.excludeLabels, id), includeLabels: f.value.includeLabels.filter(x => x !== id) }) }
const togglePriority = (p: Priority) => set({ priorities: toggle(f.value.priorities, p) })
const nothingFound = computed(() => !dateRows.value.length && !columnRows.value.length && !priorityRows.value.length && !labelRows.value.length && !projectRows.value.length)

// ---------- pills next to the chip ----------
const pills = computed(() => {
  const arr: { key: string; text: string; clear: () => void }[] = []
  const x = f.value
  if (x.hideOverdue) arr.push({ key: 'overdue', text: 'Overdue hidden', clear: () => set({ hideOverdue: false }) })
  if (x.hideNoDate) arr.push({ key: 'nodate', text: 'No due date hidden', clear: () => set({ hideNoDate: false }) })
  if (x.hideNoStart) arr.push({ key: 'nostart', text: 'No start date hidden', clear: () => set({ hideNoStart: false }) })
  if (x.hideNotStarted) arr.push({ key: 'later', text: 'Starting later hidden', clear: () => set({ hideNotStarted: false }) })
  const cols = Object.entries(x.columns)
  if (cols.length) {
    const name = (k: string) => allColumnRows.value.find(r => r.key === k)?.name ?? k // not narrowed by the panel's search
    const text = cols.map(([k, on]) => `${on ? '+' : '−'}${name(k)}`).join(', ')
    arr.push({ key: 'cols', text: `Columns: ${text}`, clear: () => set({ columns: {} }) })
  }
  if (x.includeLabels.length) arr.push({ key: 'inc', text: `Label: ${x.includeLabels.map(id => label(id)?.name ?? '?').join(', ')}`, clear: () => set({ includeLabels: [] }) })
  for (const id of x.excludeLabels) arr.push({ key: `exc${id}`, text: `Hide ${label(id)?.name ?? 'label'}`, clear: () => set({ excludeLabels: x.excludeLabels.filter(v => v !== id) }) })
  if (x.projects.length) arr.push({ key: 'proj', text: `Project: ${x.projects.map(id => project(id)?.identifier ?? '?').join(', ')}`, clear: () => set({ projects: [] }) })
  if (x.priorities.length) arr.push({ key: 'prio', text: `Priority: ${x.priorities.map(p => priorityMeta(p).label).join(', ')}`, clear: () => set({ priorities: [] }) })
  return arr
})

const segment = 'h-6 rounded px-2 text-[11px] text-muted-foreground hover:bg-accent hover:text-foreground'
</script>

<template>
  <template v-for="p in pills" :key="p.key">
    <span class="inline-flex h-6 max-w-[14rem] shrink-0 items-center gap-1 rounded-md border bg-muted/50 pl-2 pr-0.5 text-[11px] text-muted-foreground" :title="p.text">
      <span class="truncate">{{ p.text }}</span>
      <button type="button" class="grid size-4 shrink-0 place-items-center rounded hover:bg-accent hover:text-foreground" :aria-label="`Remove ${p.text}`" @click="p.clear()"><X class="size-3" /></button>
    </span>
  </template>
  <button v-if="count" type="button" class="shrink-0 text-[11px] text-muted-foreground hover:text-foreground" @click="reset">Clear</button>
  <Popover v-model:open="open" @update:open="query = ''">
    <PopoverTrigger as-child>
      <button type="button" :class="cn('chip ml-auto h-6 px-1.5', count > 0 && 'border-primary/40 text-foreground')" title="Filter my work" aria-label="Filter my work">
        <SlidersHorizontal class="size-3.5" />
        <span v-if="count" class="grid size-4 place-items-center rounded-full bg-primary text-[10px] font-semibold text-primary-foreground">{{ count }}</span>
      </button>
    </PopoverTrigger>
    <PopoverContent align="end" class="w-[min(400px,calc(100vw-2rem))] p-0 shadow-pop">
      <div class="flex h-10 items-center gap-2 border-b px-3">
        <p class="text-[13px] font-semibold">Filter my work</p>
        <span class="flex-1" />
        <button v-if="count" type="button" class="inline-flex items-center gap-1 text-[11px] text-muted-foreground hover:text-foreground" @click="reset"><RotateCcw class="size-3" /> Reset all</button>
      </div>
      <div class="flex items-center gap-1.5 border-b px-3">
        <Search class="size-3.5 shrink-0 text-faint" />
        <input v-model="query" placeholder="Search filters, columns, labels, projects…" class="h-9 w-full bg-transparent text-[13px] outline-none placeholder:text-faint" />
      </div>

      <div class="max-h-[min(70vh,560px)] space-y-4 overflow-y-auto p-3">
        <!-- Dates -->
        <section v-if="dateRows.length">
          <p class="section-label pb-1">Dates</p>
          <label v-for="r in dateRows" :key="r.key" class="flex min-h-8 cursor-pointer items-center justify-between gap-3 rounded-md px-1.5 hover:bg-hover">
            <span class="min-w-0 text-[13px]">{{ r.label }} <span v-if="r.hint" class="text-[11px] text-faint">· {{ r.hint }}</span></span>
            <Switch :model-value="f[r.key]" :aria-label="r.label" @update:model-value="set({ [r.key]: !!$event })" />
          </label>
        </section>

        <!-- Columns -->
        <section v-if="columnRows.length">
          <div class="flex items-baseline justify-between gap-2 pb-1">
            <p class="section-label">Columns</p>
            <button v-if="customColumns" type="button" class="text-[11px] text-muted-foreground hover:text-foreground" @click="set({ columns: {} })">Back to defaults</button>
          </div>
          <p class="px-1.5 pb-1.5 text-[11px] text-faint">Tasks in these columns show up. Open columns are on by default; this works by column name, across projects.</p>
          <label v-for="r in columnRows" :key="r.key" class="flex min-h-8 cursor-pointer items-center justify-between gap-3 rounded-md px-1.5 hover:bg-hover">
            <span class="flex min-w-0 items-center gap-2 text-[13px]">
              <StatusIcon :category="r.state.category" :color="r.state.color" />
              <span class="truncate">{{ r.name }}</span>
              <span class="shrink-0 text-[11px] tabular-nums text-faint">{{ r.count }}</span>
              <span v-if="r.custom" class="shrink-0 rounded bg-accent px-1 text-[10px] text-muted-foreground" title="Changed from the default">custom</span>
            </span>
            <Switch :model-value="r.shown" :aria-label="`Show tasks in ${r.name}`" @update:model-value="setColumn(r, !!$event)" />
          </label>
        </section>

        <!-- Priority -->
        <section v-if="priorityRows.length">
          <p class="section-label pb-1.5">Priority</p>
          <div class="flex flex-wrap gap-1.5 px-1.5">
            <button v-for="p in priorityRows" :key="p.id" type="button" :aria-pressed="f.priorities.includes(p.id)"
              :class="cn('chip h-7 gap-1.5 px-2 text-xs', f.priorities.includes(p.id) && 'border-primary/50 bg-selected text-foreground')" @click="togglePriority(p.id)">
              <PriorityIcon :priority="p.id" /> {{ p.label }}
            </button>
          </div>
          <p v-if="f.priorities.length" class="px-1.5 pt-1 text-[11px] text-faint">Only these priorities show.</p>
        </section>

        <!-- Labels -->
        <section v-if="labelRows.length">
          <p class="section-label pb-1">Labels</p>
          <div v-for="l in labelRows" :key="l.id" class="flex min-h-8 items-center justify-between gap-2 rounded-md px-1.5 hover:bg-hover">
            <span class="flex min-w-0 items-center gap-2 text-[13px]"><span class="size-2 shrink-0 rounded-full" :style="{ background: l.color }" /><span class="truncate">{{ l.name }}</span></span>
            <span class="flex shrink-0 items-center gap-0.5 rounded-md border p-0.5" role="group" :aria-label="`${l.name} filter`">
              <button type="button" :class="cn(segment, f.includeLabels.includes(l.id) && 'bg-selected text-foreground')" :aria-pressed="f.includeLabels.includes(l.id)" @click="includeLabel(l.id)">Only</button>
              <button type="button" :class="cn(segment, f.excludeLabels.includes(l.id) && 'bg-selected text-foreground')" :aria-pressed="f.excludeLabels.includes(l.id)" @click="excludeLabel(l.id)">Hide</button>
            </span>
          </div>
        </section>

        <!-- Projects -->
        <section v-if="projectRows.length">
          <div class="flex items-baseline justify-between gap-2 pb-1">
            <p class="section-label">Projects</p>
            <span v-if="f.projects.length" class="text-[11px] text-faint">Only the checked ones show</span>
          </div>
          <label v-for="p in projectRows" :key="p.id" class="flex min-h-8 cursor-pointer items-center gap-2 rounded-md px-1.5 text-[13px] hover:bg-hover">
            <input type="checkbox" class="size-3.5 rounded accent-[var(--primary)]" :checked="f.projects.includes(p.id)" @change="set({ projects: toggle(f.projects, p.id) })" />
            <ProjectIcon :project="p" :size="14" /><span class="truncate">{{ p.name }}</span>
          </label>
        </section>

        <p v-if="nothingFound" class="py-4 text-center text-xs text-faint">Nothing matches “{{ query }}”</p>
      </div>
    </PopoverContent>
  </Popover>
</template>
