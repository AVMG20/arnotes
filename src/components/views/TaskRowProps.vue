<script setup lang="ts">
import { computed } from 'vue'
import type { FieldValue, Task } from '@/lib/types'
import { isOverdue } from '@/lib/meta'
import { taskChecklist } from '@/lib/taskDescription'
import { blockedTaskIds } from '@/stores/states'
import { estimateScale } from '@/stores/cycles'
import { ListChecks } from '@lucide/vue'
import { isNarrow } from '@/lib/viewport'
import { canEdit, cyclesEnabledFor, fieldsFor, hiddenPropertiesFor, updateTask } from '@/stores/workspace'
import { fieldPropertyKey } from '@/lib/propertyOrder'
import LabelPicker from '@/components/props/LabelPicker.vue'
import PriorityPicker from '@/components/props/PriorityPicker.vue'
import DatePicker from '@/components/props/DatePicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import FieldValueEditor from '@/components/props/FieldValueEditor.vue'
import EstimatePicker from '@/components/props/EstimatePicker.vue'
import CyclePicker from '@/components/props/CyclePicker.vue'

/** The reusable property strip on the right of a list row / bottom of a board card. */
const props = withDefaults(defineProps<{ task: Task; dense?: boolean; hideCycle?: boolean }>(), {})

function hasValue(value: unknown) {
  return value !== undefined && value !== null && value !== '' && !(Array.isArray(value) && value.length === 0)
}
// Properties the project hides from rows/cards (Project settings → Properties) stay in the task panel only.
const hidden = computed(() => hiddenPropertiesFor(props.task.project_id))
const shows = (key: string) => !hidden.value.has(key)
const filledFields = computed(() => fieldsFor(props.task.project_id).filter(f => shows(fieldPropertyKey(f)) && hasValue(props.task.fields[String(f.id)])))
// Phone list rows only have room for the essentials (date + assignee); the rest is in the task panel.
const compactRow = computed(() => isNarrow.value && !props.dense)
const visibleFields = computed(() => (compactRow.value ? [] : props.dense ? filledFields.value.slice(0, 3) : filledFields.value))
const hiddenCount = computed(() => filledFields.value.length - visibleFields.value.length)

const checklist = computed(() => taskChecklist(props.task))
const blocked = computed(() => blockedTaskIds.value.has(props.task.id))
function setField(id: number, value: FieldValue) { updateTask(props.task.id, { fields: { [String(id)]: value } }) }
</script>

<template>
  <div :class="['props-quiet', dense ? 'flex flex-wrap items-center gap-0.5' : 'flex items-center gap-0.5 overflow-hidden']">
    <span v-if="blocked && !compactRow" class="inline-flex h-5 shrink-0 items-center rounded bg-destructive/15 px-1.5 text-[11px] font-medium text-destructive" title="Has open blockers">Blocked</span>
    <span v-if="checklist && !compactRow" class="inline-flex h-5 shrink-0 items-center gap-0.5 px-1 text-[11px] tabular-nums" :class="checklist.done === checklist.total ? 'text-emerald-500' : 'text-faint'" title="Checklist">
      <ListChecks class="size-3" />{{ checklist.done }}/{{ checklist.total }}
    </span>
    <LabelPicker v-if="task.label_ids.length && !compactRow && shows('labels')" :model-value="task.label_ids" compact :disabled="!canEdit"
      @update:model-value="v => updateTask(task.id, { label_ids: v })" />
    <FieldValueEditor v-for="f in visibleFields" :key="f.id" :field="f" :model-value="task.fields[String(f.id)]" :disabled="!canEdit"
      @update:model-value="v => setField(f.id, v)" />
    <span v-if="hiddenCount && !compactRow" class="px-0.5 text-[11px] text-faint">+{{ hiddenCount }}</span>
    <CyclePicker v-if="cyclesEnabledFor(task.project_id) && task.cycle_id != null && !hideCycle && !compactRow" :model-value="task.cycle_id" :project-id="task.project_id" compact :disabled="!canEdit" @update:model-value="v => updateTask(task.id, { cycle_id: v })" />
    <EstimatePicker v-if="task.estimate != null && !compactRow && estimateScale(task.project_id) !== 'off'" :model-value="task.estimate" :project-id="task.project_id" compact :disabled="!canEdit" @update:model-value="v => updateTask(task.id, { estimate: v })" />
    <PriorityPicker v-if="!compactRow && shows('priority')" :model-value="task.priority" compact :disabled="!canEdit" @update:model-value="v => updateTask(task.id, { priority: v })" />
    <DatePicker v-if="shows('due_date')" :model-value="task.due_date" compact :overdue="isOverdue(task)" :disabled="!canEdit" @update:model-value="v => updateTask(task.id, { due_date: v })" />
    <AssigneePicker v-if="shows('assignee')" :model-value="task.assignee_id" :project-id="task.project_id" compact :disabled="!canEdit" @update:model-value="v => updateTask(task.id, { assignee_id: v })" />
  </div>
</template>
