<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import { FoldHorizontal, KanbanSquare, MoreHorizontal, Paperclip, Plus, Triangle } from '@lucide/vue'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { isClosed, isClosedCategory, taskKey } from '@/lib/meta'
import type { GroupBy } from '@/lib/types'
import { activeProject, assigneePeople, canAdminProject, canEdit, createTask, data, filters, hiddenPropertiesFor, viewGroupBy, isFreshTask, newTask, peekTaskId, tempIdOf, viewTasks } from '@/stores/workspace'
import { RENDER_PAGE, useRenderLimit } from './renderLimit'
import { placeState, statesFor } from '@/stores/states'
import { cyclesFor, estimateScale } from '@/stores/cycles'
import { sumEstimates } from '@/lib/cycles'
import StateMenu from '@/components/states/StateMenu.vue'
import StateName from '@/components/states/StateName.vue'
import AddStateColumn from '@/components/states/AddStateColumn.vue'
import { groupTasks, type TaskGroup } from './grouping'
import { useKeyReorder } from './dragReorder'
import { useBoardDrag } from './boardDrag'
import { subtaskLabel } from './taskHelpers'
import GroupIcon from './GroupIcon.vue'
import TaskRowProps from './TaskRowProps.vue'
import TaskContextMenu from './TaskContextMenu.vue'

const effectiveGroupBy = computed<GroupBy>(() => (viewGroupBy.value === 'none' ? 'status' : viewGroupBy.value))
const states = computed(() => statesFor(activeProject.value?.id))
const groups = computed(() => groupTasks(viewTasks.value, effectiveGroupBy.value, { members: assigneePeople.value, labels: data.value.labels, states: states.value, cycles: cyclesFor(activeProject.value?.id) }))
// Render at most 20 cards per column (+ "Show more"); filters/search still see every task.
const limit = useRenderLimit(() => [activeProject.value?.id, effectiveGroupBy.value, JSON.stringify(filters)])
const showPoints = computed(() => estimateScale(activeProject.value?.id) !== 'off')
// Workflow states are editable right on the board (project admins): header menu + "Add column".
const manageStates = computed(() => effectiveGroupBy.value === 'status' && canAdminProject(activeProject.value?.id))
const renamingId = ref<string | null>(null)
const projectEmpty = computed(() => activeProject.value != null && !data.value.tasks.some(t => t.project_id === activeProject.value!.id))

// Done/Cancelled start collapsed and remember whatever the user does with them (status columns only —
// other group-by modes reset each visit since their column set varies per project).
// Workflow-state columns: stored per state id ('state-12': true/false); unset → closed categories collapsed.
const STATUS_COLLAPSE_KEY = 'arnotes-board-collapsed-states'
function readCollapsedStates(): Record<string, boolean> {
  try { return JSON.parse(localStorage.getItem(STATUS_COLLAPSE_KEY) ?? '{}') ?? {} } catch { return {} }
}
const stateCollapse = ref<Record<string, boolean>>(readCollapsedStates())
const collapsedGroups = ref(new Set<string>())
function collapsed(id: string) {
  const group = groups.value.find(g => g.id === id)
  if (group?.state) return stateCollapse.value[id] ?? isClosedCategory(group.state.category)
  return collapsedGroups.value.has(id)
}
function toggleCollapse(id: string) {
  if (groups.value.find(g => g.id === id)?.state) {
    stateCollapse.value = { ...stateCollapse.value, [id]: !collapsed(id) }
    try { localStorage.setItem(STATUS_COLLAPSE_KEY, JSON.stringify(stateCollapse.value)) } catch { /* private mode */ }
    return
  }
  const next = new Set(collapsedGroups.value)
  next.has(id) ? next.delete(id) : next.add(id)
  collapsedGroups.value = next
}

const addingGroupId = ref<string | null>(null)
const addingValue = ref('')
// Inside the column v-for, so Vue fills the ref with an array (one input at a time is rendered).
const addInputEl = ref<HTMLInputElement[]>([])
const focusAddInput = () => nextTick(() => addInputEl.value[0]?.focus())
function startAdd(group: TaskGroup) {
  if (!canEdit.value) return
  if (collapsed(group.id)) toggleCollapse(group.id)
  addingGroupId.value = group.id
  addingValue.value = ''
  focusAddInput()
}
function submitAdd(group: TaskGroup) {
  const title = addingValue.value.trim()
  if (!title || !activeProject.value) return
  createTask({ project_id: activeProject.value.id, title, ...group.addDefaults })
  addingValue.value = ''
  focusAddInput()
}

const boardEl = ref<HTMLElement | null>(null)
const cards = useBoardDrag(boardEl, () => groups.value)

// Workflow-state columns are reordered by dragging their header (project admins). Card drags are a separate
// gesture (useDragReorder): the column handlers run in the capture phase and only while a column is dragged.
const columnKeys = () => groups.value.filter(g => g.state).map(g => g.id)
const stateIdOf = (groupId: string) => groups.value.find(g => g.id === groupId)?.state?.id
const columns = useKeyReorder(columnKeys, (order, moved) => {
  const id = stateIdOf(moved)
  if (id != null) placeState(id, order.map(stateIdOf).filter((x): x is number => x != null))
}, () => manageStates.value, 'x')
const columnDraggable = (group: TaskGroup) => manageStates.value && !!group.state && renamingId.value !== group.id
function onColumnDragOver(e: DragEvent, group: TaskGroup) {
  if (columns.dragKey.value == null || !group.state) return
  e.stopPropagation()
  columns.onDragOver(e, group.id)
}
function onColumnDrop(e: DragEvent) {
  if (columns.dragKey.value == null) return
  e.preventDefault()
  e.stopPropagation()
  columns.onDrop()
}
// No indicator right next to the dragged column (dropping there changes nothing).
function columnDropSide(groupId: string): 'before' | 'after' | null {
  const dragged = columns.dragKey.value
  if (dragged == null) return null
  const keys = columnKeys()
  const next = keys[keys.indexOf(dragged) + 1] ?? null
  if (columns.dropAbove(groupId) && groupId !== next) return 'before'
  if (columns.dropBelow(groupId) && groupId !== dragged) return 'after'
  return null
}
</script>

<template>
  <div v-if="projectEmpty" class="flex h-full flex-col items-center justify-center gap-2 text-center">
    <KanbanSquare class="size-6 text-faint" />
    <p class="text-[13px] text-muted-foreground">No tasks yet</p>
    <button v-if="canEdit" type="button" class="chip" @click="newTask()">Create task</button>
  </div>

  <div v-else ref="boardEl" class="flex h-full snap-x snap-mandatory gap-3 overflow-x-auto scroll-px-3 p-3 sm:snap-none" :class="cards.dragId.value != null && '!snap-none'">
    <div v-for="group in groups" :key="group.id" class="relative flex h-full shrink-0 snap-start flex-col" :data-board-column="group.id"
      :class="[collapsed(group.id) ? 'w-10' : 'w-[82vw] sm:w-[300px]', columns.dragKey.value === group.id && 'dragging']"
      @dragover.capture="onColumnDragOver($event, group)" @drop.capture="onColumnDrop">
      <div v-if="columnDropSide(group.id)" class="pointer-events-none absolute inset-y-0 z-10 w-0.5 rounded-full bg-primary" :class="columnDropSide(group.id) === 'before' ? '-left-[7px]' : '-right-[7px]'" />
      <button v-if="collapsed(group.id)" type="button" class="flex h-full w-10 flex-col items-center gap-2 rounded-lg bg-muted/40 py-3 text-xs font-medium transition-colors hover:bg-muted/60"
        :class="cards.isDropColumn(group) && 'bg-primary/10 ring-2 ring-inset ring-primary/50'"
        :title="`Expand ${group.label}`" :draggable="columnDraggable(group)"
        @dragstart="columns.onDragStart($event, group.id)" @dragend="columns.end" @click="toggleCollapse(group.id)">
        <GroupIcon :group="group" />
        <span class="flex-1 [writing-mode:vertical-rl]">{{ group.label }}</span>
        <span class="text-faint">{{ group.tasks.length }}</span>
      </button>

      <template v-else>
        <div class="mb-2 flex shrink-0 items-center gap-1.5 rounded-t-lg bg-muted/40 px-2.5 py-2" :class="columnDraggable(group) && 'cursor-grab active:cursor-grabbing'"
          :draggable="columnDraggable(group)" @dragstart="columns.onDragStart($event, group.id)" @dragend="columns.end">
          <GroupIcon :group="group" />
          <StateName v-if="group.state" :state="group.state" :editing="renamingId === group.id" @update:editing="v => renamingId = v ? group.id : null" />
          <span v-else class="text-[12.5px] font-semibold">{{ group.label }}</span>
          <span class="text-[11px] tabular-nums text-faint">{{ group.tasks.length }}</span>
          <span v-if="showPoints && sumEstimates(group.tasks)" class="inline-flex items-center gap-0.5 text-[11px] tabular-nums text-faint" title="Total estimate"><Triangle class="size-2.5" />{{ sumEstimates(group.tasks) }}</span>
          <span class="ml-auto flex items-center">
            <StateMenu v-if="manageStates && group.state" :state="group.state" collapsible @rename="renamingId = group.id" @collapse="toggleCollapse(group.id)" />
            <DropdownMenu v-else>
              <DropdownMenuTrigger as-child>
                <button type="button" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" title="Column options"><MoreHorizontal class="size-3.5" /></button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start" class="w-48" @close-auto-focus.prevent>
                <DropdownMenuItem class="h-7 text-[13px]" @select="toggleCollapse(group.id)"><FoldHorizontal class="size-3.5" /> Collapse column</DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
            <button v-if="canEdit" type="button" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" @click.stop="startAdd(group)">
              <Plus class="size-3.5" />
            </button>
          </span>
        </div>

        <div data-board-list class="relative min-h-0 flex-1 overflow-y-auto rounded-b-lg px-2 pb-2 transition-colors" :class="cards.isDropColumn(group) ? 'bg-muted/40' : 'bg-muted/20'">
          <template v-for="task in limit.visible(group.id, group.tasks)" :key="tempIdOf(task.id) ?? task.id">
            <div v-if="cards.placeholderBefore(group, task)" class="board-placeholder" :style="{ height: `${cards.placeholderHeight.value}px` }" />
            <TaskContextMenu :task="task">
              <div
                class="mb-2 cursor-pointer select-none rounded-md border bg-card p-2.5 text-[13px] shadow-xs transition-shadow hover:border-foreground/15"
                :class="[peekTaskId === task.id && '!border-primary/70 bg-selected', cards.dragId.value === task.id && 'hidden', cards.settlingId.value === task.id && 'opacity-0',
                  cards.armedId.value === task.id && 'shadow-md ring-2 ring-primary/40', isFreshTask(task.id) && 'row-fresh']"
                :data-board-card="task.id"
                @pointerdown="cards.onPointerDown($event, task)"
                @touchmove="cards.onTouchMove"
                @dragstart.prevent
                @click="peekTaskId = task.id"
              >
                <div class="mb-1.5 flex items-center justify-between gap-2">
                  <span class="task-key">{{ taskKey(task, activeProject ?? undefined) }}</span>
                  <StatusIcon v-if="!hiddenPropertiesFor(task.project_id).has('status')" :status="task.status" :state-id="task.state_id" :task-id="task.id" />
                </div>
                <p class="mb-2 line-clamp-2 font-medium" :class="isClosed(task.status) && 'text-muted-foreground line-through decoration-faint'">{{ task.title }}</p>
                <p v-if="subtaskLabel(task.id) || task.attachments" class="mb-1.5 flex items-center gap-2 text-[11px] tabular-nums text-faint">
                  <span v-if="subtaskLabel(task.id)">{{ subtaskLabel(task.id) }}</span>
                  <span v-if="task.attachments" class="inline-flex items-center gap-0.5"><Paperclip class="size-3" />{{ task.attachments }}</span>
                </p>
                <TaskRowProps :task="task" dense />
              </div>
            </TaskContextMenu>
          </template>
          <button v-if="limit.hidden(group.id, group.tasks.length)" type="button" class="mb-2 flex h-8 w-full items-center justify-center gap-1 rounded-md border border-dashed text-xs text-muted-foreground hover:bg-accent hover:text-foreground" @click="limit.more(group.id)">
            Show {{ Math.min(RENDER_PAGE, limit.hidden(group.id, group.tasks.length)) }} more <span class="text-faint">· {{ limit.hidden(group.id, group.tasks.length) }} hidden</span>
          </button>
          <div v-if="cards.placeholderAtEnd(group)" class="board-placeholder" :style="{ height: `${cards.placeholderHeight.value}px` }" />

          <div v-if="canEdit" class="mt-1">
            <form v-if="addingGroupId === group.id" @submit.prevent="submitAdd(group)">
              <input ref="addInputEl" v-model="addingValue" class="h-8 w-full rounded-md border bg-transparent px-2 text-[13px] outline-none focus:border-ring placeholder:text-faint" placeholder="Task title, press Enter" @keydown.esc="addingGroupId = null" />
            </form>
            <button v-else type="button" class="flex h-8 w-full items-center gap-1.5 rounded-md px-2 text-left text-[13px] text-faint hover:bg-accent hover:text-muted-foreground" @click="startAdd(group)">
              <Plus class="size-3.5" /> Add task
            </button>
          </div>
          <p v-else-if="!group.tasks.length" class="py-4 text-center text-xs text-faint">No tasks</p>
        </div>
      </template>
    </div>
    <AddStateColumn v-if="manageStates && activeProject" :project-id="activeProject.id" />
  </div>
</template>
