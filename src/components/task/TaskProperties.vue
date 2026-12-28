<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import { ChevronRight, Plus } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Input } from '@/components/ui/input'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select'
import { Button } from '@/components/ui/button'
import StatusPicker from '@/components/props/StatusPicker.vue'
import PriorityPicker from '@/components/props/PriorityPicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import LabelPicker from '@/components/props/LabelPicker.vue'
import DatePicker from '@/components/props/DatePicker.vue'
import FieldValueEditor from '@/components/props/FieldValueEditor.vue'
import EstimatePicker from '@/components/props/EstimatePicker.vue'
import CyclePicker from '@/components/props/CyclePicker.vue'
import { estimateScale } from '@/stores/cycles'
import type { FieldKind, FieldValue, Task, TaskPatch } from '@/lib/types'
import { newId } from '@/lib/id'
import { FIELD_KINDS, PALETTE, dateLabel, isOverdue, timeAgo } from '@/lib/meta'
import { canAdminProject, canEditTask, createField, cyclesEnabledFor, member, navigate, propertiesFor, updateTask } from '@/stores/workspace'

const props = defineProps<{ task: Task }>()
// Project ACL: editor+ edits values; only project admins add properties.
const canEdit = computed(() => canEditTask(props.task))
// Saved per-project order (Project settings → Properties); features that are off are skipped by the v-ifs below.
const properties = computed(() => propertiesFor(props.task.project_id))
const canAddProperty = computed(() => canAdminProject(props.task.project_id))

const patch = (changes: TaskPatch) => updateTask(props.task.id, changes)
const setField = (fieldId: number, value: FieldValue) => updateTask(props.task.id, { fields: { [String(fieldId)]: value } })

const adding = ref(false)
const draft = reactive({ name: '', kind: 'text' as FieldKind })
const saving = ref(false)
async function addProperty() {
  if (!draft.name.trim() || saving.value) return
  saving.value = true
  const options = draft.kind === 'select' || draft.kind === 'multi_select'
    ? [{ id: newId(), label: 'Option 1', color: PALETTE[0] }, { id: newId(), label: 'Option 2', color: PALETTE[1] }]
    : undefined
  const created = await createField(props.task.project_id, { name: draft.name.trim(), kind: draft.kind, options })
  saving.value = false
  if (created) { adding.value = false; draft.name = ''; draft.kind = 'text' }
}

const creator = () => member(props.task.created_by)
</script>

<template>
  <aside class="flex w-60 shrink-0 flex-col gap-4 overflow-y-auto border-l p-3">
    <div>
      <p class="section-label mb-2">Properties</p>
      <div class="space-y-0.5">
        <template v-for="entry in properties" :key="entry.key">
        <div v-if="entry.key === 'status'" class="flex h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 text-xs text-muted-foreground">Status</span>
          <StatusPicker :model-value="task.state_id" :project-id="task.project_id" :status="task.status" :task-id="task.id" :disabled="!canEdit" @update:model-value="patch({ state_id: $event })" />
        </div>
        <div v-else-if="entry.key === 'priority'" class="flex h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 text-xs text-muted-foreground">Priority</span>
          <PriorityPicker :model-value="task.priority" :disabled="!canEdit" @update:model-value="patch({ priority: $event })" />
        </div>
        <div v-else-if="entry.key === 'assignee'" class="flex h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 text-xs text-muted-foreground">Assignee</span>
          <AssigneePicker :model-value="task.assignee_id" :project-id="task.project_id" :disabled="!canEdit" @update:model-value="patch({ assignee_id: $event })" />
        </div>
        <div v-else-if="entry.key === 'labels'" class="flex min-h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 text-xs text-muted-foreground">Labels</span>
          <LabelPicker :model-value="task.label_ids" :disabled="!canEdit" @update:model-value="patch({ label_ids: $event })" />
        </div>
        <div v-else-if="entry.key === 'start_date'" class="flex h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 text-xs text-muted-foreground">Start date</span>
          <DatePicker :model-value="task.start_date" placeholder="Start date" :disabled="!canEdit" @update:model-value="patch({ start_date: $event })" />
        </div>
        <div v-else-if="entry.key === 'due_date'" class="flex h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 text-xs text-muted-foreground">Due date</span>
          <DatePicker :model-value="task.due_date" placeholder="Due date" :overdue="isOverdue(task)" :disabled="!canEdit" @update:model-value="patch({ due_date: $event })" />
        </div>
        <div v-else-if="entry.key === 'estimate' && estimateScale(task.project_id) !== 'off'" class="flex h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 text-xs text-muted-foreground">Estimate</span>
          <EstimatePicker :model-value="task.estimate" :project-id="task.project_id" :disabled="!canEdit" @update:model-value="patch({ estimate: $event })" />
        </div>
        <div v-else-if="entry.key === 'cycle' && cyclesEnabledFor(task.project_id)" class="flex h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 text-xs text-muted-foreground">Cycle</span>
          <CyclePicker :model-value="task.cycle_id" :project-id="task.project_id" :disabled="!canEdit" @update:model-value="patch({ cycle_id: $event })" />
        </div>
        <div v-else-if="entry.kind === 'field'" class="flex min-h-8 items-center gap-2">
          <span class="w-[86px] shrink-0 truncate text-xs text-muted-foreground" :title="entry.field.name">{{ entry.field.name }}</span>
          <FieldValueEditor :field="entry.field" :model-value="task.fields[String(entry.field.id)]" :disabled="!canEdit" @update:model-value="setField(entry.field.id, $event)" />
        </div>
        </template>
      </div>

      <template v-if="canAddProperty">
        <Popover v-model:open="adding">
          <PopoverTrigger as-child>
            <button type="button" class="chip chip-ghost mt-1.5 w-full justify-start text-faint hover:text-foreground"><Plus class="size-3.5" /> Add property</button>
          </PopoverTrigger>
          <PopoverContent align="start" class="w-64 space-y-2 p-2.5 shadow-pop">
            <Input v-model="draft.name" placeholder="Property name" maxlength="40" @keydown.enter.prevent="addProperty" />
            <Select v-model="draft.kind">
              <SelectTrigger class="h-8 w-full text-xs"><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem v-for="k in FIELD_KINDS" :key="k.id" :value="k.id">{{ k.label }}</SelectItem>
              </SelectContent>
            </Select>
            <Button size="sm" class="w-full" :disabled="!draft.name.trim() || saving" @click="addProperty">Add property</Button>
          </PopoverContent>
        </Popover>
        <button type="button" class="mt-1 flex items-center gap-1 px-1 text-xs text-faint hover:text-foreground" @click="navigate({ name: 'project-settings', projectId: task.project_id })">
          Manage properties <ChevronRight class="size-3" />
        </button>
      </template>
    </div>

    <div class="mt-auto space-y-0.5 border-t pt-3 text-[11px] text-faint">
      <p><template v-if="creator()">Created by {{ creator()!.name }} · </template><template v-else>Created </template>{{ dateLabel(task.created_at) }}</p>
      <p>Updated {{ timeAgo(task.updated_at) }}</p>
    </div>
  </aside>
</template>
