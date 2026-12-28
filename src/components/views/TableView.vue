<script setup lang="ts">
import { isNarrow } from '@/lib/viewport'
import { computed, nextTick, onUnmounted, reactive, ref, watch } from 'vue'
import { ChevronDown, ChevronUp, Columns3, Table2 } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Checkbox } from '@/components/ui/checkbox'
import StatusPicker from '@/components/props/StatusPicker.vue'
import PriorityPicker from '@/components/props/PriorityPicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import LabelPicker from '@/components/props/LabelPicker.vue'
import DatePicker from '@/components/props/DatePicker.vue'
import FieldValueEditor from '@/components/props/FieldValueEditor.vue'
import EstimatePicker from '@/components/props/EstimatePicker.vue'
import CyclePicker from '@/components/props/CyclePicker.vue'
import { estimateScale } from '@/stores/cycles'
import { isClosed, isOverdue, taskKey } from '@/lib/meta'
import type { Field, FieldValue } from '@/lib/types'
import { activeProject, allMembers, canAdminProject, canEdit, createTask, cyclesEnabled, fieldsFor, filters, hiddenPropertiesFor, isFreshTask, newTask, peekTaskId, propertiesFor, tempIdOf, updateTask, viewTasks } from '@/stores/workspace'
import { RENDER_PAGE, useRenderLimit } from './renderLimit'
import AddFieldPopover from './AddFieldPopover.vue'
import FieldHeaderMenu from './FieldHeaderMenu.vue'
import BulkActionBar from './BulkActionBar.vue'
import { handleSelectClick, isSelected, selectAllVisible, selectedIds, useSelectAllShortcut } from './selection'
import {
  BUILTIN_COLUMNS, FIELD_DEFAULT_WIDTH, FIELD_MIN_WIDTH, TITLE_COLUMN,
  loadColumnPrefs, saveColumnPrefs, sortTasks, type SortState,
} from './tableColumns'

const fields = computed(() => (activeProject.value ? fieldsFor(activeProject.value.id) : []))

// ---------- column visibility + widths (persisted per project) ----------
const hidden = ref(new Set<string>())
const widths = reactive<Record<string, number>>({})
if (activeProject.value) {
  const prefs = loadColumnPrefs(activeProject.value.id)
  hidden.value = new Set(prefs.hidden)
  Object.assign(widths, prefs.widths)
}
function persistPrefs() {
  if (!activeProject.value) return
  saveColumnPrefs(activeProject.value.id, { hidden: [...hidden.value], widths: { ...widths } })
}
function toggleColumnVisible(key: string) {
  const next = new Set(hidden.value)
  next.has(key) ? next.delete(key) : next.add(key)
  hidden.value = next
  persistPrefs()
}
// Column order = the project's property order (Project settings → Properties); the title column stays first.
// Estimate column only while the project uses estimates (stores/cycles.ts). Properties the project
// hides (Project settings → Properties) never get a column; per-user hiding comes on top.
const propertyEntries = computed(() => propertiesFor(activeProject.value?.id).filter(e => (e.key !== 'cycle' || cyclesEnabled.value) && (e.key !== 'estimate' || estimateScale(activeProject.value?.id) !== 'off')))
const projectHidden = computed(() => hiddenPropertiesFor(activeProject.value?.id))
const visibleColumns = computed(() => propertyEntries.value.filter(e => !hidden.value.has(e.key) && !projectHidden.value.has(e.key)))

function minWidthOf(key: string) {
  return key === 'title' ? TITLE_COLUMN.minWidth : (BUILTIN_COLUMNS.find(c => c.key === key)?.minWidth ?? FIELD_MIN_WIDTH)
}
function widthOf(key: string) {
  // Phones: keep the title column narrow so the other columns show next to it.
  if (key === 'title' && isNarrow.value) return Math.min(widths.title ?? TITLE_COLUMN.defaultWidth, 168)
  if (widths[key] != null) return widths[key]
  if (key === 'title') return TITLE_COLUMN.defaultWidth
  return BUILTIN_COLUMNS.find(c => c.key === key)?.defaultWidth ?? FIELD_DEFAULT_WIDTH
}
// Explicit table width = sum of the columns: a fixed-layout table with `width: auto` shrinks to the
// viewport and scales every column down, so resizing (above all the title) would seem to do nothing.
const tableWidth = computed(() => (canEdit.value ? 44 : 0) + widthOf('title') + visibleColumns.value.reduce((sum, c) => sum + widthOf(c.key), 0) + 80)
let resizing: { key: string; startX: number; startWidth: number } | null = null
function startResize(e: MouseEvent, key: string) {
  e.preventDefault()
  resizing = { key, startX: e.clientX, startWidth: widthOf(key) }
  window.addEventListener('mousemove', onResizeMove)
  window.addEventListener('mouseup', onResizeUp)
}
function onResizeMove(e: MouseEvent) {
  if (!resizing) return
  widths[resizing.key] = Math.max(minWidthOf(resizing.key), resizing.startWidth + (e.clientX - resizing.startX))
}
function onResizeUp() {
  window.removeEventListener('mousemove', onResizeMove)
  window.removeEventListener('mouseup', onResizeUp)
  resizing = null
  persistPrefs()
}
onUnmounted(() => { window.removeEventListener('mousemove', onResizeMove); window.removeEventListener('mouseup', onResizeUp) })

// ---------- sort ----------
const sort = reactive<SortState>({ key: null, dir: 'asc' })
function toggleSort(key: string) {
  if (sort.key !== key) { sort.key = key; sort.dir = 'asc' }
  else if (sort.dir === 'asc') sort.dir = 'desc'
  else sort.key = null
}
// A column hidden while sorted by it (here or in Project settings) has no header left to clear the sort.
watch(visibleColumns, cols => { if (sort.key && sort.key !== 'title' && !cols.some(c => c.key === sort.key)) sort.key = null })
const sortedTasks = computed(() => sortTasks(viewTasks.value, sort, allMembers.value, fields.value))
// Render at most 20 rows (+ "Show more"); filters/search/sort still run over every task.
const limit = useRenderLimit(() => [activeProject.value?.id, JSON.stringify(filters), JSON.stringify(sort)])

// ---------- selection ----------
const visibleIds = computed(() => sortedTasks.value.map(t => t.id))
const allSelected = computed(() => visibleIds.value.length > 0 && visibleIds.value.every(id => isSelected(id)))
const someSelected = computed(() => visibleIds.value.some(id => isSelected(id)))
const headerCheckState = computed(() => (allSelected.value ? true : someSelected.value ? 'indeterminate' : false))
function toggleSelectAll() {
  allSelected.value ? (selectedIds.value = new Set()) : selectAllVisible(visibleIds.value)
}
useSelectAllShortcut(() => visibleIds.value)

function setField(taskId: number, fieldId: number, value: FieldValue) { updateTask(taskId, { fields: { [String(fieldId)]: value } }) }
function fieldSortLabel(f: Field) { return `Sort by ${f.name}` }

const adding = ref(false)
const addValue = ref('')
const addInputEl = ref<HTMLInputElement>()
function startAdd() {
  if (!canEdit.value) return
  adding.value = true
  nextTick(() => addInputEl.value?.focus())
}
function submitAdd() {
  const title = addValue.value.trim()
  if (!title || !activeProject.value) return
  createTask({ project_id: activeProject.value.id, title })
  addValue.value = ''
  nextTick(() => addInputEl.value?.focus())
}
</script>

<template>
  <div v-if="!viewTasks.length" class="flex h-full flex-col items-center justify-center gap-2 text-center">
    <Table2 class="size-6 text-faint" />
    <p class="text-[13px] text-muted-foreground">No tasks yet</p>
    <button v-if="canEdit" type="button" class="chip" @click="newTask()">Create task</button>
  </div>

  <div v-else class="relative flex h-full min-h-0 flex-col">
    <div class="h-full overflow-auto">
      <table class="border-collapse text-[13px]" :style="{ tableLayout: 'fixed', width: tableWidth + 'px' }">
        <colgroup>
          <col v-if="canEdit" style="width: 44px" />
          <col :style="{ width: widthOf('title') + 'px' }" />
          <col v-for="c in visibleColumns" :key="c.key" :style="{ width: widthOf(c.key) + 'px' }" />
          <col style="width: 40px" />
          <col style="width: 40px" />
        </colgroup>
        <thead>
          <tr class="h-9">
            <th v-if="canEdit" class="sticky top-0 z-30 border-b border-r bg-background p-0">
              <div class="flex h-full items-center justify-center">
                <Checkbox :model-value="headerCheckState" aria-label="Select all" @update:model-value="toggleSelectAll" />
              </div>
            </th>
            <th class="sticky top-0 z-30 border-b border-r bg-background p-0">
              <button type="button" class="flex h-full w-full items-center gap-1 px-3 text-left text-xs font-medium text-muted-foreground hover:text-foreground" @click="toggleSort('title')">
                <span class="flex-1 truncate">Task</span>
                <ChevronUp v-if="sort.key === 'title' && sort.dir === 'asc'" class="size-3 shrink-0" />
                <ChevronDown v-else-if="sort.key === 'title' && sort.dir === 'desc'" class="size-3 shrink-0" />
              </button>
              <div class="absolute inset-y-0 right-0 w-1.5 cursor-col-resize hover:bg-primary/40 active:bg-primary/60" @mousedown="startResize($event, 'title')" />
            </th>
            <th v-for="c in visibleColumns" :key="c.key" class="sticky top-0 z-20 border-b border-r bg-background p-0">
              <div v-if="c.kind === 'field'" class="flex h-full items-center">
                <div class="min-w-0 flex-1"><FieldHeaderMenu :field="c.field" /></div>
                <button type="button" class="grid h-full w-6 shrink-0 place-items-center text-faint hover:text-foreground" :title="fieldSortLabel(c.field)" @click.stop="toggleSort(c.key)">
                  <ChevronUp v-if="sort.key === c.key && sort.dir === 'asc'" class="size-3" />
                  <ChevronDown v-else-if="sort.key === c.key && sort.dir === 'desc'" class="size-3" />
                </button>
              </div>
              <button v-else type="button" class="flex h-full w-full items-center gap-1 px-3 text-left text-xs font-medium text-muted-foreground hover:text-foreground" @click="toggleSort(c.key)">
                <span class="flex-1 truncate">{{ c.label }}</span>
                <ChevronUp v-if="sort.key === c.key && sort.dir === 'asc'" class="size-3 shrink-0" />
                <ChevronDown v-else-if="sort.key === c.key && sort.dir === 'desc'" class="size-3 shrink-0" />
              </button>
              <div class="absolute inset-y-0 right-0 w-1.5 cursor-col-resize hover:bg-primary/40 active:bg-primary/60" @mousedown="startResize($event, c.key)" />
            </th>
            <th class="sticky top-0 z-20 border-b bg-background p-0">
              <AddFieldPopover v-if="activeProject && canAdminProject(activeProject.id)" :project-id="activeProject.id" />
            </th>
            <th class="sticky top-0 z-20 border-b bg-background p-0">
              <Popover>
                <PopoverTrigger as-child>
                  <button type="button" class="grid h-full w-full place-items-center text-faint hover:bg-accent hover:text-foreground" title="Columns">
                    <Columns3 class="size-4" />
                  </button>
                </PopoverTrigger>
                <PopoverContent align="end" class="w-56 p-1.5 shadow-pop">
                  <p class="section-label px-1.5 pb-1 pt-0.5">Show columns</p>
                  <template v-for="c in propertyEntries" :key="c.key">
                    <label v-if="!projectHidden.has(c.key)" class="menu-item cursor-pointer justify-between">
                      <span class="truncate">{{ c.label }}</span>
                      <Checkbox :model-value="!hidden.has(c.key)" @update:model-value="toggleColumnVisible(c.key)" />
                    </label>
                  </template>
                  <p v-if="propertyEntries.some(c => projectHidden.has(c.key))" class="px-1.5 pt-1.5 pb-0.5 text-[11px] text-faint">Properties hidden in Project settings → Properties aren't listed.</p>
                </PopoverContent>
              </Popover>
            </th>
          </tr>
        </thead>
        <tbody class="props-quiet">
          <tr v-for="t in limit.visible('table', sortedTasks)" :key="tempIdOf(t.id) ?? t.id" class="group h-9" :class="[peekTaskId === t.id ? 'bg-selected' : 'hover:bg-hover', isFreshTask(t.id) && 'row-fresh']">
            <td v-if="canEdit" class="border-b border-r p-0">
              <button type="button" class="flex h-full w-full items-center justify-center" @click.stop="handleSelectClick($event, t.id, visibleIds)">
                <Checkbox :model-value="isSelected(t.id)" class="pointer-events-none" :class="isSelected(t.id) ? '' : 'opacity-0 group-hover:opacity-100'" />
              </button>
            </td>
            <td
              class="cursor-pointer overflow-hidden border-b border-r px-3"
              @click="peekTaskId = t.id"
            >
              <div class="flex items-center gap-2 overflow-hidden">
                <span class="task-key shrink-0">{{ taskKey(t, activeProject ?? undefined) }}</span>
                <span class="truncate" :class="isClosed(t.status) && 'text-muted-foreground line-through decoration-faint'">{{ t.title }}</span>
              </div>
            </td>
            <td v-for="c in visibleColumns" :key="c.key" class="border-b border-r p-0">
              <FieldValueEditor v-if="c.kind === 'field'" :field="c.field" :model-value="t.fields[String(c.field.id)]" variant="cell" :disabled="!canEdit" @update:model-value="v => setField(t.id, c.field.id, v)" />
              <div v-else class="flex h-9 items-center gap-1 overflow-hidden px-2">
                <StatusPicker v-if="c.key === 'status'" :model-value="t.state_id" :project-id="t.project_id" :status="t.status" :task-id="t.id" compact :disabled="!canEdit" @update:model-value="v => updateTask(t.id, { state_id: v })" />
                <PriorityPicker v-else-if="c.key === 'priority'" :model-value="t.priority" compact :disabled="!canEdit" @update:model-value="v => updateTask(t.id, { priority: v })" />
                <AssigneePicker v-else-if="c.key === 'assignee'" :model-value="t.assignee_id" :project-id="t.project_id" compact :disabled="!canEdit" @update:model-value="v => updateTask(t.id, { assignee_id: v })" />
                <LabelPicker v-else-if="c.key === 'labels'" :model-value="t.label_ids" compact :disabled="!canEdit" @update:model-value="v => updateTask(t.id, { label_ids: v })" />
                <DatePicker v-else-if="c.key === 'start_date'" :model-value="t.start_date" placeholder="Start date" compact :disabled="!canEdit" @update:model-value="v => updateTask(t.id, { start_date: v })" />
                <DatePicker v-else-if="c.key === 'due_date'" :model-value="t.due_date" placeholder="Due date" compact :overdue="isOverdue(t)" :disabled="!canEdit" @update:model-value="v => updateTask(t.id, { due_date: v })" />
                <EstimatePicker v-else-if="c.key === 'estimate'" :model-value="t.estimate" :project-id="t.project_id" compact :disabled="!canEdit" @update:model-value="v => updateTask(t.id, { estimate: v })" />
                <CyclePicker v-else-if="c.key === 'cycle'" :model-value="t.cycle_id" :project-id="t.project_id" compact :disabled="!canEdit" @update:model-value="v => updateTask(t.id, { cycle_id: v })" />
              </div>
            </td>
            <td class="border-b" />
            <td class="border-b" />
          </tr>
          <tr v-if="limit.hidden('table', sortedTasks.length)" class="h-9">
            <td :colspan="visibleColumns.length + (canEdit ? 4 : 3)" class="border-b p-0">
              <button type="button" class="sticky left-0 flex h-9 items-center gap-1 px-3 text-xs text-muted-foreground hover:text-foreground" @click="limit.more('table')">
                Show {{ Math.min(RENDER_PAGE, limit.hidden('table', sortedTasks.length)) }} more <span class="text-faint">· {{ limit.hidden('table', sortedTasks.length) }} hidden</span>
              </button>
            </td>
          </tr>
          <tr class="h-9">
            <td v-if="canEdit" class="border-r" />
            <td class="border-r px-3">
              <form v-if="adding" @submit.prevent="submitAdd">
                <input ref="addInputEl" v-model="addValue" class="h-9 w-full bg-transparent text-[13px] outline-none placeholder:text-faint" placeholder="Task title, press Enter" @keydown.esc="adding = false" />
              </form>
              <button v-else-if="canEdit" type="button" class="flex h-9 w-full items-center gap-1.5 text-left text-[13px] text-faint hover:text-muted-foreground" @click="startAdd">
                + New task
              </button>
            </td>
            <td :colspan="visibleColumns.length + 2" />
          </tr>
        </tbody>
      </table>
    </div>
    <BulkActionBar />
  </div>
</template>
