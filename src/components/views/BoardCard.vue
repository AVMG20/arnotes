<script setup lang="ts">
import type { Task } from '@/lib/types'
import { isFreshTask } from '@/stores/workspace'
import BoardCardBody from './BoardCardBody.vue'
import TaskContextMenu from './TaskContextMenu.vue'

/**
 * A Board card (drag behaviour: boardDrag.ts). A component of its own, fed with plain values, so a
 * change of one task re-renders one card instead of every card on the board.
 */
defineProps<{ task: Task; open?: boolean; dragging?: boolean; settling?: boolean; armed?: boolean }>()
const emit = defineEmits<{ open: []; press: [e: PointerEvent]; touch: [e: TouchEvent] }>()
</script>

<template>
  <TaskContextMenu :task="task">
    <div
      class="mb-2 cursor-pointer select-none rounded-md border bg-card p-2.5 text-[13px] shadow-xs transition-shadow hover:border-foreground/15"
      :class="[open && '!border-primary/70 bg-selected', dragging && 'hidden', settling && 'opacity-0',
        armed && 'shadow-md ring-2 ring-primary/40', isFreshTask(task.id) && 'row-fresh']"
      :data-board-card="task.id"
      @pointerdown="emit('press', $event)"
      @touchmove="emit('touch', $event)"
      @dragstart.prevent
      @click="emit('open')"
    >
      <BoardCardBody :task="task" />
    </div>
  </TaskContextMenu>
</template>
