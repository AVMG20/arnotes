<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Plus } from '@lucide/vue'
import StatusPicker from '@/components/props/StatusPicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import TaskContextMenu from '@/components/views/TaskContextMenu.vue'
import type { Task } from '@/lib/types'
import { isClosed, taskKey } from '@/lib/meta'
import { canEditTask, createTask, isFreshTask, project, subtasksOf, tempIdOf, updateTask } from '@/stores/workspace'

const props = defineProps<{ task: Task }>()
const canEdit = computed(() => canEditTask(props.task)) // project ACL
const emit = defineEmits<{ open: [id: number] }>()

const subtasks = computed(() => subtasksOf(props.task.id))
const done = computed(() => subtasks.value.filter(t => isClosed(t.status)).length)

const draft = ref('')
function submit(parent: Task = props.task) {
  const title = draft.value.trim()
  if (!title) return
  draft.value = ''
  void createTask({ project_id: parent.project_id, parent_id: parent.id, title })
}
// Back to another task without a blur: the typed sub-task belongs to the one it was typed in.
watch(() => props.task, (task, old) => { if (task.id !== old.id && tempIdOf(task.id) !== old.id) submit(old) })
</script>

<template>
  <section v-if="subtasks.length || canEdit">
    <div class="mb-2 flex items-center justify-between">
      <p class="section-label">Sub-tasks</p>
      <div v-if="subtasks.length" class="flex items-center gap-2 text-[11px] text-faint">
        <span class="tabular-nums">{{ done }}/{{ subtasks.length }}</span>
        <span class="h-1 w-16 overflow-hidden rounded-full bg-accent">
          <span class="block h-full rounded-full bg-primary transition-all" :style="{ width: `${subtasks.length ? (done / subtasks.length) * 100 : 0}%` }" />
        </span>
      </div>
    </div>

    <div class="divide-y rounded-md border">
      <!-- Same right-click menu as board/list cards; its "Open" swaps the panel to the sub-task (Back returns here). -->
      <TaskContextMenu v-for="s in subtasks" :key="tempIdOf(s.id) ?? s.id" :task="s">
        <div class="group flex h-9 items-center gap-2 px-2 hover:bg-hover data-[state=open]:bg-hover" :class="isFreshTask(s.id) && 'row-fresh'">
          <StatusPicker :model-value="s.state_id" :project-id="s.project_id" :status="s.status" :task-id="s.id" compact :disabled="!canEdit" @update:model-value="updateTask(s.id, { state_id: $event })" />
          <span class="task-key">{{ taskKey(s, project(s.project_id)) }}</span>
          <button type="button" class="min-w-0 flex-1 truncate text-left text-[13px]" :class="isClosed(s.status) ? 'text-muted-foreground line-through' : ''" @click="emit('open', s.id)">
            {{ s.title }}
          </button>
          <AssigneePicker :model-value="s.assignee_id" :project-id="s.project_id" compact :disabled="!canEdit" @update:model-value="updateTask(s.id, { assignee_id: $event })" />
        </div>
      </TaskContextMenu>
      <div v-if="canEdit" class="flex h-9 items-center gap-2 px-2">
        <Plus class="size-3.5 shrink-0 text-faint" />
        <input v-model="draft" placeholder="Add sub-task" class="h-full flex-1 bg-transparent text-[13px] outline-none placeholder:text-faint" @keydown.enter.prevent="submit()" @blur="submit()" />
      </div>
      <p v-if="!subtasks.length && !canEdit" class="px-2 py-2.5 text-xs text-faint">No sub-tasks</p>
    </div>
  </section>
</template>
