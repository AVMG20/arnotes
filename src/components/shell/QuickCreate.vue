<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { ChevronRight, CornerDownLeft } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import ProjectIcon from '@/components/ProjectIcon.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import StatusPicker from '@/components/props/StatusPicker.vue'
import PriorityPicker from '@/components/props/PriorityPicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import LabelPicker from '@/components/props/LabelPicker.vue'
import DatePicker from '@/components/props/DatePicker.vue'
import FieldValueEditor from '@/components/props/FieldValueEditor.vue'
import RichEditor from '@/components/editor/RichEditor.vue'
import type { FieldValue, Priority, Status } from '@/lib/types'
import { categoryOfStatus, taskKey } from '@/lib/meta'
import { stateById, stateForCategory } from '@/stores/states'
import { createDraft, createTask, data, editableProjects, fieldsFor, memberHasAccess, peekTaskId, people, project } from '@/stores/workspace'
import { toast } from 'vue-sonner'

/** Linear-style "new task" modal driven by `createDraft` (set via newTask()). */
const open = computed({ get: () => createDraft.value !== null, set: v => { if (!v) createDraft.value = null } })
const form = ref(blank())
const keepOpen = ref(false)
const busy = ref(false)
const titleEl = ref<HTMLTextAreaElement>()

function blank() {
  const d = createDraft.value ?? {}
  const projectId = d.project_id ?? editableProjects.value[0]?.id ?? 0
  return {
    project_id: projectId,
    state_id: d.state_id ?? stateForCategory(projectId, categoryOfStatus(d.status ?? 'todo'))?.id ?? null,
    parent_id: d.parent_id ?? null,
    title: '', description: '',
    status: (d.status ?? 'todo') as Status, priority: (d.priority ?? 'none') as Priority,
    assignee_id: d.assignee_id ?? null, label_ids: d.label_ids ?? [] as number[],
    start_date: d.start_date ?? null, due_date: d.due_date ?? null,
    fields: { ...(d.fields ?? {}) } as Record<string, FieldValue>,
  }
}
watch(open, v => { if (v) { form.value = blank(); nextTick(() => titleEl.value?.focus()) } })
// Switching project keeps the chosen state's category (states are per project).
watch(() => form.value.project_id, (pid, old) => {
  if (pid === old) return
  const cur = form.value.state_id != null ? stateById.value.get(form.value.state_id) : undefined
  if (cur?.project_id !== pid) form.value.state_id = stateForCategory(pid, cur?.category ?? categoryOfStatus(form.value.status))?.id ?? null
})

// Project ACL: only projects I may create tasks in (editor+).
const projectOptions = computed(() => editableProjects.value.map(p => ({ value: p.id, label: p.name, hint: p.identifier })))
const parent = computed(() => data.value.tasks.find(t => t.id === form.value.parent_id))
const fields = computed(() => fieldsFor(form.value.project_id))

async function submit() {
  if (!form.value.title.trim() || busy.value || !form.value.project_id) return
  busy.value = true
  const { description, state_id, ...rest } = form.value
  const task = await createTask({ ...rest, ...(state_id != null ? { state_id } : {}), title: rest.title.trim(), description })
  busy.value = false
  if (!task) return
  const key = taskKey(task, project(task.project_id))
  toast.success(`${key} created`, { action: { label: 'Open', onClick: () => { peekTaskId.value = task.id } } })
  if (keepOpen.value) { form.value = { ...form.value, title: '', description: '' }; nextTick(() => titleEl.value?.focus()) }
  else open.value = false
}
function autoGrow(e: Event) { const el = e.target as HTMLTextAreaElement; el.style.height = 'auto'; el.style.height = `${el.scrollHeight}px` }
const mentionables = computed(() => (form.value.project_id != null ? people.value.filter(m => memberHasAccess(m.id, form.value.project_id!)) : []))
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="top-[18%] max-w-[680px] translate-y-0 gap-0 p-0 shadow-pop sm:max-w-[680px]" :show-close-button="false" @keydown.ctrl.enter="submit" @keydown.meta.enter="submit">
      <DialogTitle class="sr-only">New task</DialogTitle>
      <DialogDescription class="sr-only">Create a task with title, description and properties.</DialogDescription>
      <div class="flex items-center gap-1.5 px-4 pt-3.5 text-xs text-muted-foreground">
        <OptionPicker v-model="form.project_id" :options="projectOptions" placeholder="Move to project…">
          <button type="button" class="chip">
            <ProjectIcon v-if="project(form.project_id)" :project="project(form.project_id)!" :size="14" />
            <span class="font-medium text-foreground">{{ project(form.project_id)?.identifier ?? 'Project' }}</span>
          </button>
        </OptionPicker>
        <ChevronRight class="size-3.5 text-faint" />
        <span v-if="parent" class="truncate">Sub-task of <span class="text-foreground">{{ parent.title }}</span></span>
        <span v-else>New task</span>
      </div>
      <form class="px-4" @submit.prevent="submit">
        <textarea ref="titleEl" v-model="form.title" rows="1" placeholder="Task title" maxlength="200"
          class="mt-3 w-full resize-none bg-transparent text-lg font-semibold tracking-tight outline-none placeholder:text-faint" @input="autoGrow" @keydown.enter.exact.prevent="submit" />
        <!-- Same rich editor as the task panel (TipTap JSON string; '' when empty). Uploads need a task, so they're off here. -->
        <RichEditor v-model="form.description" class="mt-1 mb-3 max-h-[40vh] overflow-y-auto [&_.ProseMirror]:min-h-16!" preset="simple" label="Description"
          placeholder="Add description, or type / for blocks…" :mentionables="mentionables" />
      </form>
      <div class="flex flex-wrap items-center gap-1.5 px-4 pb-3">
        <StatusPicker v-model="form.state_id" :project-id="form.project_id" :status="form.status" />
        <PriorityPicker v-model="form.priority" />
        <AssigneePicker v-model="form.assignee_id" :project-id="form.project_id" />
        <LabelPicker v-model="form.label_ids" />
        <DatePicker v-model="form.start_date" placeholder="Start date" />
        <DatePicker v-model="form.due_date" placeholder="Due date" />
        <FieldValueEditor v-for="f in fields" :key="f.id" :field="f" :model-value="form.fields[String(f.id)]" @update:model-value="form.fields[String(f.id)] = $event" />
      </div>
      <div class="flex items-center gap-3 border-t px-4 py-2.5">
        <label class="ml-auto flex items-center gap-2 text-xs text-muted-foreground"><Switch v-model="keepOpen" /> Create more</label>
        <Button size="sm" class="h-8 font-semibold" :disabled="!form.title.trim() || busy" @click="submit">
          Create task <span class="ml-1 inline-flex items-center gap-0.5 rounded bg-black/15 px-1 text-[10px]">Ctrl <CornerDownLeft class="size-3" /></span>
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
