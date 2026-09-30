<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { LayoutTemplate, ListTree, Pencil, Plus, Trash2, X } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import PriorityPicker from '@/components/props/PriorityPicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import LabelPicker from '@/components/props/LabelPicker.vue'
import FieldValueEditor from '@/components/props/FieldValueEditor.vue'
import { confirmDialog } from '@/lib/confirm'
import { STATUSES } from '@/lib/meta'
import type { FieldValue, Status } from '@/lib/types'
import { docToText, textToDoc } from '@/lib/docText'
import { blankPayload, createTemplate, deleteTemplate, loadTemplates, templatesFor, updateTemplate } from '@/stores/transfer'
import type { TaskTemplate, TemplatePayload } from '@/stores/transfer'
import { canAdminProject, fieldsFor, me, member } from '@/stores/workspace'

/** Project settings → Templates: reusable starting points for new tasks (editors+; edit/delete: creator or project admin). */
const props = defineProps<{ projectId: number }>()
const list = computed(() => templatesFor(props.projectId))
watch(() => props.projectId, id => loadTemplates(id), { immediate: true })
const canChange = (t: TaskTemplate) => canAdminProject(props.projectId) || t.created_by === me.value?.id

// ---------- editor dialog ----------
const editing = ref<TaskTemplate | 'new' | null>(null)
const open = computed({ get: () => editing.value !== null, set: v => { if (!v) editing.value = null } })
const form = reactive({ name: '', payload: blankPayload(), descText: '', descDirty: false })
const busy = ref(false)
const fields = computed(() => fieldsFor(props.projectId))

function startEdit(t: TaskTemplate | 'new') {
  const payload: TemplatePayload = t === 'new' ? blankPayload() : { ...blankPayload(), ...JSON.parse(JSON.stringify(t.payload)) }
  form.name = t === 'new' ? '' : t.name
  form.payload = payload
  form.descText = docToText(payload.description)
  form.descDirty = false
  editing.value = t
}
function setField(fieldId: number, value: FieldValue) {
  const next = { ...form.payload.fields }
  if (value === null || value === '' || (Array.isArray(value) && !value.length)) delete next[String(fieldId)]
  else next[String(fieldId)] = value
  form.payload.fields = next
}
function setDue(value: string | number) {
  const n = Number(value)
  form.payload.due_in_days = value === '' || !Number.isFinite(n) ? null : Math.max(0, Math.min(3650, Math.round(n)))
}
function addSubtask() { form.payload.subtasks.push({ title: '', description: '', priority: 'none', status: 'todo' }) }

const valid = computed(() => form.name.trim().length > 0)
async function save() {
  if (!valid.value || busy.value) return
  busy.value = true
  const payload: TemplatePayload = {
    ...form.payload,
    title: form.payload.title.trim(),
    description: form.descDirty ? textToDoc(form.descText) : form.payload.description,
    subtasks: form.payload.subtasks.filter(s => s.title.trim()).map(s => ({ ...s, title: s.title.trim() })),
  }
  const t = editing.value
  const saved = t === 'new' || t === null ? await createTemplate(props.projectId, form.name.trim(), payload) : await updateTemplate(t, { name: form.name.trim(), payload })
  busy.value = false
  if (saved) editing.value = null
}
function remove(t: TaskTemplate) {
  void confirmDialog({ title: `Delete template "${t.name}"?`, description: 'Tasks created from it are not affected.', confirmLabel: 'Delete template' }).then(ok => { if (ok) void deleteTemplate(t) })
}
</script>

<template>
  <div class="space-y-4">
    <p class="text-xs text-muted-foreground">
      Templates pre-fill new tasks. Create one here, or open any task and choose <b class="font-medium text-foreground">Save as template…</b> from its menu.
      Use them from the arrow next to <b class="font-medium text-foreground">+ Task</b>.
    </p>

    <div class="divide-y rounded-lg border">
      <div v-for="t in list" :key="t.id" class="group flex min-h-11 items-center gap-2.5 px-3 py-2">
        <LayoutTemplate class="size-3.5 shrink-0 text-faint" />
        <div class="min-w-0 flex-1">
          <div class="truncate text-[13px] font-medium">{{ t.name }}</div>
          <div class="truncate text-[11px] text-faint">
            {{ t.payload.title || 'Untitled task' }}<template v-if="t.payload.subtasks?.length"> · {{ t.payload.subtasks.length }} sub-task{{ t.payload.subtasks.length === 1 ? '' : 's' }}</template><template v-if="member(t.created_by)"> · by {{ member(t.created_by)!.name }}</template>
          </div>
        </div>
        <template v-if="canChange(t)">
          <button type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" title="Edit template" @click="startEdit(t)"><Pencil class="size-3.5" /></button>
          <button type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-destructive" title="Delete template" @click="remove(t)"><Trash2 class="size-3.5" /></button>
        </template>
      </div>
      <p v-if="!list.length" class="px-3 py-6 text-center text-xs text-faint">No templates yet</p>
    </div>
    <Button size="sm" variant="outline" class="gap-1.5" @click="startEdit('new')"><Plus class="size-3.5" /> New template</Button>
  </div>

  <Dialog v-model:open="open">
    <DialogContent class="max-h-[88vh] max-w-xl gap-3 overflow-y-auto sm:max-w-xl">
      <DialogTitle>{{ editing === 'new' ? 'New template' : 'Edit template' }}</DialogTitle>
      <DialogDescription>What a task created from this template starts with.</DialogDescription>
      <form class="space-y-3" @submit.prevent="save">
        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Template name</Label>
          <Input v-model="form.name" maxlength="80" placeholder="e.g. Bug report, Release checklist" autofocus />
        </div>
        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Task title <span class="text-faint">(optional — defaults to the template name)</span></Label>
          <Input v-model="form.payload.title" maxlength="500" />
        </div>
        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Description</Label>
          <Textarea :model-value="form.descText" class="min-h-24 resize-y text-[13px]" placeholder="Steps, acceptance criteria…" @update:model-value="form.descText = String($event); form.descDirty = true" />
        </div>
        <div class="flex flex-wrap items-center gap-1.5">
          <PriorityPicker v-model="form.payload.priority" />
          <WorkspaceSelect v-model="form.payload.status" label="Status" :options="STATUSES.map(s => ({ value: s.id as Status, label: s.label }))" />
          <AssigneePicker v-model="form.payload.assignee_id" :project-id="projectId" />
          <LabelPicker v-model="form.payload.label_ids" />
          <label class="flex items-center gap-1.5 text-xs text-muted-foreground">
            Due in
            <Input :model-value="form.payload.due_in_days ?? ''" type="number" min="0" max="3650" class="!h-7 w-16 px-2 text-xs" placeholder="—" @update:model-value="setDue" />
            days
          </label>
          <FieldValueEditor v-for="f in fields" :key="f.id" :field="f" :model-value="form.payload.fields[String(f.id)]" @update:model-value="setField(f.id, $event)" />
        </div>
        <div class="space-y-1.5">
          <Label class="flex items-center gap-1.5 text-xs text-muted-foreground"><ListTree class="size-3.5" /> Sub-tasks</Label>
          <div v-for="(s, i) in form.payload.subtasks" :key="i" class="flex items-center gap-1.5">
            <Input v-model="s.title" maxlength="500" class="h-8 text-[13px]" placeholder="Sub-task title" />
            <button type="button" class="grid size-7 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-destructive" title="Remove" @click="form.payload.subtasks.splice(i, 1)"><X class="size-3.5" /></button>
          </div>
          <button v-if="form.payload.subtasks.length < 50" type="button" class="menu-item h-7 w-auto text-xs text-muted-foreground" @click="addSubtask"><Plus class="size-3.5" /> Add sub-task</button>
        </div>
      </form>
      <DialogFooter>
        <Button variant="ghost" size="sm" @click="open = false">Cancel</Button>
        <Button size="sm" :disabled="!valid || busy" @click="save">{{ editing === 'new' ? 'Create template' : 'Save changes' }}</Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
