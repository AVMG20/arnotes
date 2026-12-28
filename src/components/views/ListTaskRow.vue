<script setup lang="ts">
import { computed } from 'vue'
import { ChevronRight, GripVertical } from '@lucide/vue'
import { Checkbox } from '@/components/ui/checkbox'
import StatusPicker from '@/components/props/StatusPicker.vue'
import { isClosed, taskKey } from '@/lib/meta'
import type { Task } from '@/lib/types'
import { activeProject, canEdit, hiddenPropertiesFor, isFreshTask, updateTask } from '@/stores/workspace'
import { subtaskLabel } from './taskHelpers'
import TaskContextMenu from './TaskContextMenu.vue'
import TaskRowProps from './TaskRowProps.vue'

/**
 * One List row: a task, or (`sub`) an expanded sub-task under it. A component of its own, fed with plain
 * values, so a change of one task re-renders one row instead of every row on screen.
 */
const props = defineProps<{
  task: Task
  /** ListView `rowKey`: finds the row for scrolling. */
  rowKey: string
  sub?: boolean
  open?: boolean
  focused?: boolean
  selected?: boolean
  /** Something is selected: the checkboxes stay visible. */
  selecting?: boolean
  /** Has sub-tasks to disclose. */
  expandable?: boolean
  expanded?: boolean
  dropBefore?: boolean
  dragging?: boolean
  hideCycle?: boolean
}>()
const emit = defineEmits<{ open: []; select: [e: MouseEvent]; toggle: []; grab: [e: DragEvent]; release: []; over: [e: DragEvent]; dropped: [] }>()
const key = computed(() => taskKey(props.task, activeProject.value ?? undefined))
const closed = computed(() => isClosed(props.task.status))
const label = computed(() => (props.sub ? '' : subtaskLabel(props.task.id)))
</script>

<template>
  <TaskContextMenu :task="task">
    <div
      :data-drag-row="sub ? undefined : ''"
      :data-row="rowKey"
      class="group flex h-9 scroll-mt-8 cursor-pointer select-none items-center gap-2 border-t border-transparent pl-1 pr-2"
      :class="[
        !sub && 'first:border-t-0',
        open ? 'bg-selected' : (focused ? 'bg-hover' : 'hover:bg-hover'),
        dropBefore && '!border-t-2 !border-t-primary',
        dragging && 'dragging',
        isFreshTask(task.id) && 'row-fresh',
      ]"
      @dragover="emit('over', $event)"
      @drop.stop.prevent="emit('dropped')"
      @click="emit('open')"
    >
      <span class="flex shrink-0 items-center">
        <span v-if="!sub && canEdit" class="grid h-6 w-4 cursor-grab place-items-center rounded-sm text-faint opacity-0 hover:text-foreground active:cursor-grabbing group-hover:opacity-100" draggable="true" title="Drag to move" aria-hidden="true"
          @dragstart="emit('grab', $event)" @dragend="emit('release')" @click.stop>
          <GripVertical class="size-3.5" />
        </span>
        <span v-else class="w-4" />
        <button v-if="canEdit" type="button" class="grid size-5 place-items-center" :class="selecting ? 'opacity-100' : 'opacity-0 group-hover:opacity-100 focus-visible:opacity-100'" role="checkbox" :aria-checked="selected" :aria-label="`Select ${key}`" @click.stop="emit('select', $event)">
          <Checkbox :model-value="selected" class="pointer-events-none" tabindex="-1" aria-hidden="true" />
        </button>
        <span v-else class="w-5" />
      </span>
      <span class="task-key flex w-14 shrink-0 justify-end">{{ key }}</span>
      <!-- tree line under the parent's disclosure chevron; indents the sub-task by one step -->
      <span v-if="sub" class="relative h-full w-8 shrink-0" aria-hidden="true"><span class="absolute left-2 top-0 h-full w-px bg-border" /></span>
      <button v-else-if="expandable" type="button" class="grid size-4 shrink-0 place-items-center text-faint hover:text-foreground" title="Show sub-tasks" @click.stop="emit('toggle')">
        <ChevronRight class="size-3 transition-transform" :class="expanded && 'rotate-90'" />
      </button>
      <span v-else class="w-4 shrink-0" />
      <StatusPicker v-if="!hiddenPropertiesFor(task.project_id).has('status')" :model-value="task.state_id" :project-id="task.project_id" :status="task.status" :task-id="task.id" compact :disabled="!canEdit" @update:model-value="v => updateTask(task.id, { state_id: v })" />
      <span class="min-w-0 flex-1 truncate text-[13px]" :class="closed && 'text-muted-foreground line-through decoration-faint'">{{ task.title }}</span>
      <span v-if="label" class="shrink-0 text-[11px] tabular-nums text-faint">{{ label }}</span>
      <TaskRowProps :task="task" :hide-cycle="hideCycle" />
    </div>
  </TaskContextMenu>
</template>
