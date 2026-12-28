<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import { ChevronRight, ClipboardList, Plus, Triangle } from '@lucide/vue'
import { isTyping, overlayOpen } from '@/lib/keyboard'
import { reveal } from '@/lib/motion'
import { statesFor } from '@/stores/states'
import { cyclesFor, estimateScale } from '@/stores/cycles'
import { sumEstimates } from '@/lib/cycles'
import type { Task, TaskCreate } from '@/lib/types'
import StateMenu from '@/components/states/StateMenu.vue'
import StateName from '@/components/states/StateName.vue'
import AddStateColumn from '@/components/states/AddStateColumn.vue'
import { activeProject, allLabels, assigneePeople, canAdminProject, canEdit, createTask, filters, newTask, peekTaskId, projectHasTasks, subtasksOf, tempIdOf, viewGroupBy, viewTasks } from '@/stores/workspace'
import { RENDER_PAGE, useRenderLimit } from './renderLimit'
import { groupTasks, type TaskGroup } from './grouping'
import { useDragReorder } from './dragReorder'
import { handleSelectClick, isSelected, selectedIds, toggleOne, useSelectAllShortcut } from './selection'
import GroupIcon from './GroupIcon.vue'
import ListTaskRow from './ListTaskRow.vue'
import BulkActionBar from './BulkActionBar.vue'
import { togglePin } from '@/stores/pinned'

// `tasks`/`defaults`: render a subset (e.g. one cycle, CycleDetail.vue) instead of the project view.
const props = defineProps<{ tasks?: Task[]; defaults?: Partial<TaskCreate>; hideCycle?: boolean }>()
// Render at most 20 rows per group (+ "Show more"); filters/search still see every task.
const limit = useRenderLimit(() => [activeProject.value?.id, viewGroupBy.value, JSON.stringify(filters)])
const groups = computed(() => groupTasks(props.tasks ?? viewTasks.value, viewGroupBy.value, { members: assigneePeople.value, labels: allLabels.value, states: statesFor(activeProject.value?.id), cycles: cyclesFor(activeProject.value?.id) }))
const showPoints = computed(() => estimateScale(activeProject.value?.id) !== 'off')
// Workflow states are editable from the group headers (project admins).
const manageStates = computed(() => viewGroupBy.value === 'status' && canAdminProject(activeProject.value?.id))
const renamingId = ref<string | null>(null)
const projectEmpty = computed(() => !props.tasks && activeProject.value != null && !projectHasTasks.value)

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
const flatVisibleIds = computed(() => groups.value.filter(g => !collapsed(g.id)).flatMap(g => g.tasks.flatMap(t => (
  !filters.showSubtasks && isExpanded(t.id) ? [t.id, ...subtasksOf(t.id).map(s => s.id)] : [t.id]
))))
useSelectAllShortcut(() => flatVisibleIds.value)

// ---------- keyboard nav (j/k/arrows to move focus, Enter to peek, x to select) ----------
/** Focused row: its group + task (grouped by label, a task has a row in each of its labels' groups). */
const focusedKey = ref<string | null>(null)
const rowKey = (group: TaskGroup, task: Task) => `${group.id}:${task.id}`
/** The rows on screen, top to bottom (not those behind "Show more"). */
const rows = computed(() => groups.value.filter(g => !collapsed(g.id)).flatMap(g => limit.visible(g.id, g.tasks).flatMap(t => (
  !filters.showSubtasks && isExpanded(t.id) ? [t, ...subtasksOf(t.id)] : [t]
)).map(t => ({ key: rowKey(g, t), id: t.id }))))
function openRow(group: TaskGroup, task: Task) { peekTaskId.value = task.id; focusedKey.value = rowKey(group, task) }
const listEl = ref<HTMLElement>()
function onKeydown(e: KeyboardEvent) {
  if (e.metaKey || e.ctrlKey || e.altKey || !rows.value.length) return
  const active = document.activeElement
  if (isTyping(active) || overlayOpen()) return
  const at = rows.value.findIndex(r => r.key === focusedKey.value)
  const id = rows.value[at]?.id
  const down = e.key === 'ArrowDown' || e.key === 'j'
  if (down || e.key === 'ArrowUp' || e.key === 'k') {
    e.preventDefault()
    focusedKey.value = rows.value[at === -1 ? 0 : Math.min(rows.value.length - 1, Math.max(0, at + (down ? 1 : -1)))].key
    nextTick(() => listEl.value?.querySelector(`[data-row="${CSS.escape(focusedKey.value ?? '')}"]`)?.scrollIntoView({ block: 'nearest' }))
  } else if (id == null) return
  else if (e.key === 'Enter') {
    if (active?.matches('button:focus-visible, a:focus-visible, [tabindex]:focus-visible')) return // tabbed to a control: Enter presses that
    e.preventDefault()
    peekTaskId.value = id
  } else if (e.key.toLowerCase() === 'x' && canEdit.value) {
    e.preventDefault()
    toggleOne(id)
  } else if (e.key === 't' && !e.defaultPrevented && id > 0) {
    // A hovered row wins (stores/pinned.ts handles it first, capture phase); else the focused row.
    e.preventDefault()
    togglePin(id) // Home "Pinned"
  }
}
onMounted(() => window.addEventListener('keydown', onKeydown))
onUnmounted(() => window.removeEventListener('keydown', onKeydown))
</script>

<template>
  <div ref="listEl" class="relative h-full overflow-y-auto">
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
              <ListTaskRow :task="task" :row-key="rowKey(group, task)" :open="peekTaskId === task.id" :focused="focusedKey === rowKey(group, task)" :selected="isSelected(task.id)" :selecting="selectedIds.size > 0"
                :expandable="!filters.showSubtasks && subtasksOf(task.id).length > 0" :expanded="isExpanded(task.id)" :drop-before="isDropBefore(group, task)" :dragging="dragTask?.id === task.id" :hide-cycle="hideCycle"
                @open="openRow(group, task)" @select="handleSelectClick($event, task.id, flatVisibleIds)" @toggle="toggleExpand(task.id)"
                @grab="onDragStart($event, task)" @release="resetDrag" @over="onItemDragOver($event, group, task)" @dropped="onDrop(group)" />

              <Transition :css="false" @enter="reveal.onEnter" @leave="reveal.onLeave">
                <div v-if="!filters.showSubtasks && isExpanded(task.id)">
                  <ListTaskRow v-for="sub in subtasksOf(task.id)" :key="tempIdOf(sub.id) ?? sub.id" sub :task="sub" :row-key="rowKey(group, sub)" :open="peekTaskId === sub.id" :focused="focusedKey === rowKey(group, sub)"
                    :selected="isSelected(sub.id)" :selecting="selectedIds.size > 0" :hide-cycle="hideCycle"
                    @open="openRow(group, sub)" @select="handleSelectClick($event, sub.id, flatVisibleIds)" @over="onSubtaskDragOver($event, group, task)" @dropped="onDrop(group)" />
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
