<script setup lang="ts">
import { computed } from 'vue'
import { toast } from 'vue-sonner'
import { ArrowRightLeft, Copy, CornerDownRight, CornerLeftUp, ExternalLink, ListTree, Hash, LayoutTemplate, Link2, Pin, PinOff, Trash2 } from '@lucide/vue'
import {
  ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuShortcut,
  ContextMenuSub, ContextMenuSubContent, ContextMenuSubTrigger, ContextMenuTrigger,
} from '@/components/ui/context-menu'
import StatusIcon from '@/components/props/StatusIcon.vue'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import type { Task } from '@/lib/types'
import { PRIORITIES, taskKey } from '@/lib/meta'
import { statesFor } from '@/stores/states'
import { canEditTask, deleteTask, editableProjects, member, memberHasAccess, newTask, peekTaskId, people, project, taskUrl, updateTask } from '@/stores/workspace'
import { convertToTask, duplicateTask, requestMove, requestNest, requestSaveTemplate } from '@/stores/transfer'
import { isPinned, togglePin } from '@/stores/pinned'

const props = defineProps<{ task: Task }>()
// Tasks can come from any project (Home, Inbox): gate on the task's own project role.
const canEdit = computed(() => canEditTask(props.task))

const assignees = computed(() => [
  { id: null as number | null, name: 'No assignee' },
  ...people.value.filter(m => m.role !== 'Client' && memberHasAccess(m.id, props.task.project_id)).map(m => ({ id: m.id as number | null, name: m.name })),
])

// (No clipboard at all outside https / localhost: that must not fail silently either.)
async function copy(text: string, done: string) {
  try { await navigator.clipboard.writeText(text); toast(done) } catch { toast.error('Could not copy') }
}
const copyLink = () => copy(taskUrl(props.task), 'Link copied')
const copyId = () => copy(taskKey(props.task, project(props.task.project_id)), 'ID copied')
</script>

<template>
  <ContextMenu>
    <!-- Off while an optimistic create is saving (placeholder id): its actions need the server's id. -->
    <!-- data-pin-task: `T` pins the row under the pointer (stores/pinned.ts). -->
    <ContextMenuTrigger as-child :disabled="task.id < 0" :data-pin-task="task.id"><slot /></ContextMenuTrigger>
    <ContextMenuContent class="w-52">
      <ContextMenuItem @select="peekTaskId = task.id"><ExternalLink class="size-3.5" /> Open</ContextMenuItem>
      <ContextMenuItem @select="copyLink"><Link2 class="size-3.5" /> Copy link</ContextMenuItem>
      <ContextMenuItem @select="copyId"><Hash class="size-3.5" /> Copy ID</ContextMenuItem>
      <ContextMenuItem @select="togglePin(task.id)">
        <PinOff v-if="isPinned(task.id)" class="size-3.5" /><Pin v-else class="size-3.5" />
        {{ isPinned(task.id) ? 'Unpin' : 'Pin' }}<ContextMenuShortcut>T</ContextMenuShortcut>
      </ContextMenuItem>
      <ContextMenuSeparator />
      <ContextMenuSub>
        <ContextMenuSubTrigger :disabled="!canEdit"><StatusIcon :status="task.status" :state-id="task.state_id" /> Status</ContextMenuSubTrigger>
        <ContextMenuSubContent>
          <ContextMenuItem v-for="s in statesFor(task.project_id)" :key="s.id" @select="updateTask(task.id, { state_id: s.id })">
            <StatusIcon :state-id="s.id" /> {{ s.name }}
          </ContextMenuItem>
        </ContextMenuSubContent>
      </ContextMenuSub>
      <ContextMenuSub>
        <ContextMenuSubTrigger :disabled="!canEdit"><PriorityIcon :priority="task.priority" /> Priority</ContextMenuSubTrigger>
        <ContextMenuSubContent>
          <ContextMenuItem v-for="p in PRIORITIES" :key="p.id" @select="updateTask(task.id, { priority: p.id })">
            <PriorityIcon :priority="p.id" /> {{ p.label }}
          </ContextMenuItem>
        </ContextMenuSubContent>
      </ContextMenuSub>
      <ContextMenuSub>
        <ContextMenuSubTrigger :disabled="!canEdit"><MemberAvatar :member="member(task.assignee_id)" :size="14" /> Assignee</ContextMenuSubTrigger>
        <ContextMenuSubContent>
          <ContextMenuItem v-for="a in assignees" :key="a.id ?? 'none'" @select="updateTask(task.id, { assignee_id: a.id })">
            <MemberAvatar :member="a.id ? member(a.id) : null" :size="14" /> {{ a.name }}
          </ContextMenuItem>
        </ContextMenuSubContent>
      </ContextMenuSub>
      <ContextMenuSeparator />
      <ContextMenuItem :disabled="!canEdit" @select="newTask({ project_id: task.project_id, parent_id: task.id, status: 'todo' })">
        <CornerDownRight class="size-3.5" /> Add sub-task
      </ContextMenuItem>
      <template v-if="task.parent_id != null">
        <ContextMenuItem :disabled="!canEdit" @select="convertToTask(task.id)"><CornerLeftUp class="size-3.5" /> Convert to task</ContextMenuItem>
        <ContextMenuItem :disabled="!canEdit" @select="requestNest(task.id)"><ListTree class="size-3.5" /> Change parent task…</ContextMenuItem>
      </template>
      <ContextMenuItem v-else :disabled="!canEdit" @select="requestNest(task.id)"><ListTree class="size-3.5" /> Make sub-task of…</ContextMenuItem>
      <ContextMenuItem :disabled="!canEdit" @select="duplicateTask(task.id)"><Copy class="size-3.5" /> Duplicate</ContextMenuItem>
      <ContextMenuItem :disabled="!canEdit || editableProjects.length < 2" @select="requestMove([task.id])"><ArrowRightLeft class="size-3.5" /> Move to project…</ContextMenuItem>
      <ContextMenuItem :disabled="!canEdit" @select="requestSaveTemplate(task.id)"><LayoutTemplate class="size-3.5" /> Save as template…</ContextMenuItem>
      <ContextMenuSeparator />
      <ContextMenuItem variant="destructive" :disabled="!canEdit" @select="deleteTask(task.id)">
        <Trash2 class="size-3.5" /> Delete
      </ContextMenuItem>
    </ContextMenuContent>
  </ContextMenu>
</template>
