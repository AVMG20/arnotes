<script setup lang="ts">
import { computed, ref } from 'vue'
import { Search, SlidersHorizontal, X } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import type { Priority, Task } from '@/lib/types'
import { activeFilterCount, emptyHomeFilters, type HomeFilters } from '@/lib/homeFilters'
import { PRIORITIES, priorityMeta } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { label, project } from '@/stores/workspace'

/**
 * Home "My work" filter chip + popover (same look as the project FilterMenu): hide overdue / undated,
 * labels (only / hide), projects, priorities. Active filters show as removable pills; the chip sits at the right end of the header.
 */
const props = defineProps<{ modelValue: HomeFilters; tasks: Task[] }>()
const emit = defineEmits<{ 'update:modelValue': [value: HomeFilters] }>()

const open = ref(false)
const query = ref('')
const q = computed(() => query.value.trim().toLowerCase())
const f = computed(() => props.modelValue)
const set = (patch: Partial<HomeFilters>) => emit('update:modelValue', { ...f.value, ...patch })
function toggle<T>(arr: T[], value: T): T[] { return arr.includes(value) ? arr.filter(v => v !== value) : [...arr, value] }
const count = computed(() => activeFilterCount(f.value))

// Options: what my open tasks use, plus anything already selected.
const labelRows = computed(() => {
  const ids = new Set([...props.tasks.flatMap(t => t.label_ids), ...f.value.includeLabels, ...f.value.excludeLabels])
  return [...ids].map(id => label(id)).filter(l => !!l && l.name.toLowerCase().includes(q.value)).map(l => l!)
    .sort((a, b) => a.name.localeCompare(b.name))
})
const projectRows = computed(() => {
  const ids = new Set([...props.tasks.map(t => t.project_id), ...f.value.projects])
  return [...ids].map(id => project(id)).filter(p => !!p && p.name.toLowerCase().includes(q.value)).map(p => p!)
    .sort((a, b) => a.name.localeCompare(b.name))
})
const priorityRows = computed(() => PRIORITIES.filter(p => p.label.toLowerCase().includes(q.value)))
const showToggles = computed(() => !q.value || 'hide overdue no due date'.includes(q.value))

function includeLabel(id: number) { set({ includeLabels: toggle(f.value.includeLabels, id), excludeLabels: f.value.excludeLabels.filter(x => x !== id) }) }
function excludeLabel(id: number) { set({ excludeLabels: toggle(f.value.excludeLabels, id), includeLabels: f.value.includeLabels.filter(x => x !== id) }) }

const pills = computed(() => {
  const arr: { key: string; text: string; clear: () => void }[] = []
  const x = f.value
  if (x.hideOverdue) arr.push({ key: 'overdue', text: 'Overdue hidden', clear: () => set({ hideOverdue: false }) })
  if (x.hideNoDate) arr.push({ key: 'nodate', text: 'No due date hidden', clear: () => set({ hideNoDate: false }) })
  if (x.includeLabels.length) arr.push({ key: 'inc', text: `Label: ${x.includeLabels.map(id => label(id)?.name ?? '?').join(', ')}`, clear: () => set({ includeLabels: [] }) })
  for (const id of x.excludeLabels) arr.push({ key: `exc${id}`, text: `Hide ${label(id)?.name ?? 'label'}`, clear: () => set({ excludeLabels: x.excludeLabels.filter(v => v !== id) }) })
  if (x.projects.length) arr.push({ key: 'proj', text: `Project: ${x.projects.map(id => project(id)?.identifier ?? '?').join(', ')}`, clear: () => set({ projects: [] }) })
  if (x.priorities.length) arr.push({ key: 'prio', text: `Priority: ${x.priorities.map(p => priorityMeta(p).label).join(', ')}`, clear: () => set({ priorities: [] }) })
  return arr
})
const togglePriority = (p: Priority) => set({ priorities: toggle(f.value.priorities, p) })
</script>

<template>
  <template v-for="p in pills" :key="p.key">
    <span class="inline-flex h-6 max-w-[14rem] shrink-0 items-center gap-1 rounded-md border bg-muted/50 pl-2 pr-0.5 text-[11px] text-muted-foreground">
      <span class="truncate">{{ p.text }}</span>
      <button type="button" class="grid size-4 shrink-0 place-items-center rounded hover:bg-accent hover:text-foreground" :aria-label="`Remove ${p.text}`" @click="p.clear()"><X class="size-3" /></button>
    </span>
  </template>
  <button v-if="count" type="button" class="shrink-0 text-[11px] text-muted-foreground hover:text-foreground" @click="emit('update:modelValue', emptyHomeFilters())">Clear</button>
  <Popover v-model:open="open" @update:open="query = ''">
    <PopoverTrigger as-child>
      <button type="button" :class="cn('chip ml-auto h-6 px-1.5', count > 0 && 'border-primary/40 text-foreground')" title="Filter my work">
        <SlidersHorizontal class="size-3.5" />
        <span v-if="count" class="grid size-4 place-items-center rounded-full bg-primary text-[10px] font-semibold text-primary-foreground">{{ count }}</span>
      </button>
    </PopoverTrigger>
    <PopoverContent align="end" class="w-72 p-0 shadow-pop">
      <div class="flex items-center gap-1.5 border-b px-2.5">
        <Search class="size-3.5 shrink-0 text-faint" />
        <input v-model="query" placeholder="Filter by…" class="h-9 w-full bg-transparent text-[13px] outline-none placeholder:text-faint" />
      </div>
      <div class="max-h-80 overflow-y-auto p-1.5">
        <template v-if="showToggles">
          <button type="button" class="menu-item justify-between" @click="set({ hideOverdue: !f.hideOverdue })">
            Hide overdue <span v-if="f.hideOverdue" class="size-1.5 rounded-full bg-primary" />
          </button>
          <button type="button" class="menu-item justify-between" @click="set({ hideNoDate: !f.hideNoDate })">
            Hide tasks without a due date <span v-if="f.hideNoDate" class="size-1.5 rounded-full bg-primary" />
          </button>
        </template>
        <template v-if="labelRows.length">
          <p class="section-label px-1.5 pt-1.5 pb-0.5">Labels</p>
          <div v-for="l in labelRows" :key="l.id" class="menu-item justify-between pr-1">
            <span class="flex min-w-0 items-center gap-2"><span class="size-2 shrink-0 rounded-full" :style="{ background: l.color }" /><span class="truncate">{{ l.name }}</span></span>
            <span class="flex shrink-0 items-center gap-0.5">
              <button type="button" :class="cn('h-5 rounded px-1.5 text-[11px] text-muted-foreground hover:bg-accent hover:text-foreground', f.includeLabels.includes(l.id) && 'bg-selected text-foreground')"
                :aria-pressed="f.includeLabels.includes(l.id)" @click="includeLabel(l.id)">Only</button>
              <button type="button" :class="cn('h-5 rounded px-1.5 text-[11px] text-muted-foreground hover:bg-accent hover:text-foreground', f.excludeLabels.includes(l.id) && 'bg-selected text-foreground')"
                :aria-pressed="f.excludeLabels.includes(l.id)" @click="excludeLabel(l.id)">Hide</button>
            </span>
          </div>
        </template>
        <template v-if="projectRows.length">
          <p class="section-label px-1.5 pt-1.5 pb-0.5">Projects</p>
          <button v-for="p in projectRows" :key="p.id" type="button" class="menu-item justify-between" @click="set({ projects: toggle(f.projects, p.id) })">
            <span class="flex min-w-0 items-center gap-2"><ProjectIcon :project="p" :size="14" /><span class="truncate">{{ p.name }}</span></span>
            <span v-if="f.projects.includes(p.id)" class="size-1.5 rounded-full bg-primary" />
          </button>
        </template>
        <template v-if="priorityRows.length">
          <p class="section-label px-1.5 pt-1.5 pb-0.5">Priority</p>
          <button v-for="p in priorityRows" :key="p.id" type="button" class="menu-item justify-between" @click="togglePriority(p.id)">
            <span class="flex items-center gap-2"><PriorityIcon :priority="p.id" /> {{ p.label }}</span>
            <span v-if="f.priorities.includes(p.id)" class="size-1.5 rounded-full bg-primary" />
          </button>
        </template>
      </div>
      <div v-if="count" class="border-t p-1.5">
        <button type="button" class="menu-item text-muted-foreground" @click="emit('update:modelValue', emptyHomeFilters())">Clear filters</button>
      </div>
    </PopoverContent>
  </Popover>
</template>
