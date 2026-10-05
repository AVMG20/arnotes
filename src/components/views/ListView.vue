<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import { ChevronRight, ClipboardList, GripVertical, Plus, Triangle } from '@lucide/vue'
import { Checkbox } from '@/components/ui/checkbox'
import StatusPicker from '@/components/props/StatusPicker.vue'
import { isClosed, taskKey } from '@/lib/meta'
import { reveal } from '@/lib/motion'
import { statesFor } from '@/stores/states'
import { cyclesFor, estimateScale } from '@/stores/cycles'
import { sumEstimates } from '@/lib/cycles'
import type { Task, TaskCreate } from '@/lib/types'
import StateMenu from '@/components/states/StateMenu.vue'
import StateName from '@/components/states/StateName.vue'
import AddStateColumn from '@/components/states/AddStateColumn.vue'
import { activeProject, assigneePeople, canAdminProject, canEdit, createTask, data, filters, hiddenPropertiesFor, isFreshTask, newTask, peekTaskId, subtasksOf, tempIdOf, viewGroupBy, updateTask, viewTasks } from '@/stores/workspace'
import { RENDER_PAGE, useRenderLimit } from './renderLimit'
import { groupTasks, type TaskGroup } from './grouping'
import { useDragReorder } from './dragReorder'
import { subtaskLabel } from './taskHelpers'
import { handleSelectClick, isSelected, selectedIds, toggleOne, useSelectAllShortcut } from './selection'
import GroupIcon from './GroupIcon.vue'
import TaskRowProps from './TaskRowProps.vue'
import TaskContextMenu from './TaskContextMenu.vue'
import BulkActionBar from './BulkActionBar.vue'
import { togglePin } from '@/stores/pinned'

// `tasks`/`defaults`: render a subset (e.g. one cycle, CycleDetail.vue) instead of the project view.
const props = defineProps<{ tasks?: Task[]; defaults?: Partial<TaskCreate>; hideCycle?: boolean }>()
// Render at most 20 rows per group (+ "Show more"); filters/search still see every task.
const limit = useRenderLimit(() => [activeProject.value?.id, viewGroupBy.value, JSON.stringify(filters)])
const groups = computed(() => groupTasks(props.tasks ?? viewTasks.value, viewGroupBy.value, { members: assigneePeople.value, labels: data.value.labels, states: statesFor(activeProject.value?.id), cycles: cyclesFor(activeProject.value?.id) }))
const showPoints = computed(() => estimateScale(activeProject.value?.id) !== 'off')
// Workflow states are editable from the group headers (project admins).
const manageStates = computed(() => viewGroupBy.value === 'status' && canAdminProject(activeProject.value?.id))
const renamingId = ref<string | null>(null)
const projectEmpty = computed(() => !props.tasks && activeProject.value != null && !data.value.tasks.some(t => t.project_id === activeProject.value!.id))

// ---------- collapse ----------
const collapsedGroups = ref(new Set<string>())
function collapsed(id: string) { return collapsedGroups.value.has(id) }
function toggleCollapse(id: string) {
  const next = new Set(collapsedGroups.value)
  next.has(id) ? next.delete(id) : next.add(id)
  collapsedGroups.value = next
}

// ---------- subtask disclosure (only relevant while "show sub-tasks" filter is off) ----------
const expandedIds = ref(new Set<number>())
function isExpanded(id: number) { return expandedIds.value.has(id) }
function toggleExpand(id: number) {
  const next = new Set(expandedIds.value)
  next.has(id) ? next.delete(id) : next.add(id)
  expandedIds.value = next
}

// ---------- inline add ----------
const addingGroupId = ref<string | null>(null)
const addingValue = ref('')
// Inside the group v-for, so Vue fills the ref with an array (only one add row is open at a time).
const addInputEl = ref<HTMLInputElement[]>([])
function startAdd(group: TaskGroup) {
  if (!canEdit.value) return
  if (collapsed(group.id)) toggleCollapse(group.id)
  addingGroupId.value = group.id
  addingValue.value = ''
  nextTick(() => addInputEl.value[0]?.focus())
}
function submitAdd(group: TaskGroup) {
  const title = addingValue.value.trim()
  if (!title || !activeProject.value) return
  createTask({ project_id: activeProject.value.id, title, ...props.defaults, ...group.addDefaults })
  addingValue.value = ''
  nextTick(() => addInputEl.value[0]?.focus())
}

// ---------- drag reorder ----------
const { onDragStart, onItemDragOver, onGroupDragOver, onDrop, resetDrag, isDropBefore, isDropEnd, dragTask, dropHint } = useDragReorder()
// Over an expanded sub-task: drop right after its parent (sub-tasks aren't reorderable here).
function onSubtaskDragOver(e: DragEvent, group: TaskGroup, parent: Task) {
  if (!dragTask.value) return
  e.preventDefault()
  e.stopPropagation()
  dropHint.value = { groupId: group.id, beforeId: group.tasks[group.tasks.indexOf(parent) + 1]?.id ?? null }
}
const dragging = computed(() => dragTask.value !== null)

// ---------- selection (checkboxes, shift/ctrl-click, bulk bar) ----------
const flatVisible = computed(() => groups.value.filter(g => !collapsed(g.id)).flatMap(g => g.tasks.flatMap(t => (
  !filters.showSubtasks && isExpanded(t.id) ? [t, ...subtasksOf(t.id)] : [t]
))))
const flatVisibleIds = computed(() => flatVisible.value.map(t => t.id))
// Checkboxes show on hover; once anything is selected they stay visible on every row.
const checkboxClass = () => (selectedIds.value.size ? 'opacity-100' : 'opacity-0 group-hover:opacity-100 focus-visible:opacity-100')
useSelectAllShortcut(() => flatVisibleIds.value)

// ---------- keyboard nav (j/k/arrows to move focus, Enter to peek, x to select) ----------
const focusedId = ref<number | null>(null)
function onKeydown(e: KeyboardEvent) {
  const active = document.activeElement as HTMLElement | null
  if (active && (['INPUT', 'TEXTAREA', 'SELECT'].includes(active.tagName) || active.isContentEditable)) return
  if (document.querySelector('[role=dialog]')) return
  const flat = flatVisible.value
  if (!flat.length) return
  if (e.key === 'ArrowDown' || e.key === 'j') {
    e.preventDefault()
    const idx = flat.findIndex(t => t.id === focusedId.value)
    focusedId.value = flat[Math.min(flat.length - 1, idx + 1)].id
  } else if (e.key === 'ArrowUp' || e.key === 'k') {
    e.preventDefault()
    const idx = flat.findIndex(t => t.id === focusedId.value)
    focusedId.value = flat[Math.max(0, idx === -1 ? 0 : idx - 1)].id
  } else if (e.key === 'Enter' && focusedId.value != null) {
    e.preventDefault()
    peekTaskId.value = focusedId.value
  } else if (e.key.toLowerCase() === 'x' && focusedId.value != null && canEdit.value) {
    e.preventDefault()
    toggleOne(focusedId.value)
  } else if (e.key === 't' && !e.metaKey && !e.ctrlKey && !e.altKey && !e.defaultPrevented && focusedId.value != null && focusedId.value > 0) {
    // A hovered row wins (stores/pinned.ts handles it first, capture phase); else the focused row.
    e.preventDefault()
    togglePin(focusedId.value) // Home "Pinned"
  }
}
onMounted(() => window.addEventListener('keydown', onKeydown))
onUnmounted(() => window.removeEventListener('keydown', onKeydown))
</script>

<template>
  <div class="relative h-full overflow-y-auto">
    <div v-if="projectEmpty" class="flex h-full flex-col items-center justify-center gap-2 text-center">
      <ClipboardList class="size-6 text-faint" />
      <p class="text-[13px] text-muted-foreground">No tasks yet</p>
      <button v-if="canEdit" type="button" class="chip" @click="newTask()">Create task</button>
    </div>

    <template v-else>
      <div v-for="group in groups" :key="group.id">
        <div class="sticky top-0 z-10 flex h-8 items-center gap-1.5 border-b bg-background px-2 cursor-pointer select-none" @click="toggleCollapse(group.id)">
          <ChevronRight class="size-3.5 shrink-0 text-faint transition-transform" :class="!collapsed(group.id) && 'rotate-90'" />
          <GroupIcon :group="group" />
          <StateName v-if="group.state" :state="group.state" :editing="renamingId === group.id" @update:editing="v => renamingId = v ? group.id : null" />
          <span v-else class="text-[12.5px] font-semibold">{{ group.label }}</span>
          <span class="text-[11px] tabular-nums text-faint">{{ group.tasks.length }}</span>
          <span v-if="showPoints && sumEstimates(group.tasks)" class="inline-flex items-center gap-0.5 text-[11px] tabular-nums text-faint" title="Total estimate"><Triangle class="size-2.5" />{{ sumEstimates(group.tasks) }}</span>
          <span class="ml-auto flex items-center">
            <StateMenu v-if="manageStates && group.state" :state="group.state" vertical @rename="renamingId = group.id" />
            <button v-if="canEdit" type="button" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" @click.stop="startAdd(group)">
              <Plus class="size-3.5" />
            </button>
          </span>
        </div>

        <Transition :css="false" @enter="reveal.onEnter" @leave="reveal.onLeave">
          <div v-show="!collapsed(group.id)" @dragover="onGroupDragOver($event, group)" @drop.prevent="onDrop(group)">
            <template v-for="task in limit.visible(group.id, group.tasks)" :key="tempIdOf(task.id) ?? task.id">
              <TaskContextMenu :task="task">
                <div
                  data-drag-row
                  class="group flex h-9 cursor-pointer select-none items-center gap-2 border-t border-transparent pl-1 pr-2 first:border-t-0"
                  :class="[
                    peekTaskId === task.id ? 'bg-selected' : (focusedId === task.id ? 'bg-hover' : 'hover:bg-hover'),
                    isDropBefore(group, task) && '!border-t-2 !border-t-primary',
                    dragTask?.id === task.id && 'dragging',
                    isFreshTask(task.id) && 'row-fresh',
                  ]"
                  @dragover="onItemDragOver($event, group, task)"
                  @drop.stop.prevent="onDrop(group)"
                  @click="peekTaskId = task.id; focusedId = task.id"
                >
                  <span class="flex shrink-0 items-center">
                    <span v-if="canEdit" class="grid h-6 w-4 cursor-grab place-items-center rounded-sm text-faint opacity-0 hover:text-foreground active:cursor-grabbing group-hover:opacity-100" draggable="true" title="Drag to move" aria-hidden="true"
                      @dragstart="onDragStart($event, task)" @dragend="resetDrag" @click.stop>
                      <GripVertical class="size-3.5" />
                    </span>
                    <span v-else class="w-4" />
                    <button v-if="canEdit" type="button" class="grid size-5 place-items-center" :class="checkboxClass()" role="checkbox" :aria-checked="isSelected(task.id)" :aria-label="`Select ${taskKey(task, activeProject ?? undefined)}`" @click.stop="handleSelectClick($event, task.id, flatVisibleIds)">
                      <Checkbox :model-value="isSelected(task.id)" class="pointer-events-none" tabindex="-1" aria-hidden="true" />
                    </button>
                    <span v-else class="w-5" />
                  </span>
                  <span class="task-key flex w-14 shrink-0 justify-end">{{ taskKey(task, activeProject ?? undefined) }}</span>
                  <button v-if="!filters.showSubtasks && subtasksOf(task.id).length" type="button" class="grid size-4 shrink-0 place-items-center text-faint hover:text-foreground" title="Show sub-tasks" @click.stop="toggleExpand(task.id)">
                    <ChevronRight class="size-3 transition-transform" :class="isExpanded(task.id) && 'rotate-90'" />
                  </button>
                  <span v-else class="w-4 shrink-0" />
                  <StatusPicker v-if="!hiddenPropertiesFor(task.project_id).has('status')" :model-value="task.state_id" :project-id="task.project_id" :status="task.status" :task-id="task.id" compact :disabled="!canEdit" @update:model-value="v => updateTask(task.id, { state_id: v })" />
                  <span class="min-w-0 flex-1 truncate text-[13px]" :class="isClosed(task.status) && 'text-muted-foreground line-through decoration-faint'">{{ task.title }}</span>
                  <span v-if="subtaskLabel(task.id)" class="shrink-0 text-[11px] tabular-nums text-faint">{{ subtaskLabel(task.id) }}</span>
                  <TaskRowProps :task="task" :hide-cycle="hideCycle" />
                </div>
              </TaskContextMenu>

              <Transition :css="false" @enter="reveal.onEnter" @leave="reveal.onLeave">
                <div v-if="!filters.showSubtasks && isExpanded(task.id)">
                  <TaskContextMenu v-for="sub in subtasksOf(task.id)" :key="tempIdOf(sub.id) ?? sub.id" :task="sub">
                    <div
                      class="group flex h-9 cursor-pointer select-none items-center gap-2 border-t border-transparent pl-1 pr-2"
                      :class="[peekTaskId === sub.id ? 'bg-selected' : (focusedId === sub.id ? 'bg-hover' : 'hover:bg-hover'), isFreshTask(sub.id) && 'row-fresh']"
                      @dragover="onSubtaskDragOver($event, group, task)"
                      @drop.stop.prevent="onDrop(group)"
                      @click="peekTaskId = sub.id; focusedId = sub.id"
                    >
                      <span class="flex shrink-0 items-center">
                        <span class="w-4" />
                        <button v-if="canEdit" type="button" class="grid size-5 place-items-center" :class="checkboxClass()" role="checkbox" :aria-checked="isSelected(sub.id)" :aria-label="`Select ${taskKey(sub, activeProject ?? undefined)}`" @click.stop="handleSelectClick($event, sub.id, flatVisibleIds)">
                          <Checkbox :model-value="isSelected(sub.id)" class="pointer-events-none" tabindex="-1" aria-hidden="true" />
                        </button>
                        <span v-else class="w-5" />
                      </span>
                      <span class="task-key flex w-14 shrink-0 justify-end">{{ taskKey(sub, activeProject ?? undefined) }}</span>
                      <!-- tree line under the parent's disclosure chevron; indents the sub-task by one step -->
                      <span class="relative h-full w-8 shrink-0" aria-hidden="true"><span class="absolute left-2 top-0 h-full w-px bg-border" /></span>
                      <StatusPicker v-if="!hiddenPropertiesFor(sub.project_id).has('status')" :model-value="sub.state_id" :project-id="sub.project_id" :status="sub.status" :task-id="sub.id" compact :disabled="!canEdit" @update:model-value="v => updateTask(sub.id, { state_id: v })" />
                      <span class="min-w-0 flex-1 truncate text-[13px]" :class="isClosed(sub.status) && 'text-muted-foreground line-through decoration-faint'">{{ sub.title }}</span>
                      <TaskRowProps :task="sub" :hide-cycle="hideCycle" />
                    </div>
                  </TaskContextMenu>
                </div>
              </Transition>
            </template>

            <button v-if="limit.hidden(group.id, group.tasks.length)" type="button" class="flex h-8 w-full items-center gap-1 border-t px-2 pl-[128px] text-left text-xs text-muted-foreground hover:bg-hover hover:text-foreground" @click="limit.more(group.id)">
              Show {{ Math.min(RENDER_PAGE, limit.hidden(group.id, group.tasks.length)) }} more <span class="text-faint">· {{ limit.hidden(group.id, group.tasks.length) }} hidden</span>
            </button>
            <div v-if="canEdit && (group.tasks.length || addingGroupId === group.id || dragging)" class="border-t px-2" :class="isDropEnd(group) && '!border-t-2 !border-t-primary'">
              <form v-if="addingGroupId === group.id" @submit.prevent="submitAdd(group)">
                <input ref="addInputEl" v-model="addingValue" class="h-9 w-full bg-transparent text-[13px] outline-none placeholder:text-faint" placeholder="Task title, press Enter" @keydown.esc="addingGroupId = null" />
              </form>
              <button v-else type="button" class="flex h-9 w-full items-center gap-1.5 text-left text-[13px] text-faint hover:text-muted-foreground" @click="startAdd(group)">
                <Plus class="size-3.5" /> Add task
              </button>
            </div>
          </div>
        </Transition>
      </div>
      <AddStateColumn v-if="manageStates && activeProject" :project-id="activeProject.id" row />
    </template>

    <BulkActionBar />
  </div>
</template>
