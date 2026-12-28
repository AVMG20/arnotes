<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { CalendarDays, ChevronRight, CornerDownLeft, Tag, X } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Switch } from '@/components/ui/switch'
import ProjectIcon from '@/components/ProjectIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import StatusPicker from '@/components/props/StatusPicker.vue'
import PriorityPicker from '@/components/props/PriorityPicker.vue'
import AssigneePicker from '@/components/props/AssigneePicker.vue'
import LabelPicker from '@/components/props/LabelPicker.vue'
import DatePicker from '@/components/props/DatePicker.vue'
import FieldValueEditor from '@/components/props/FieldValueEditor.vue'
import type { FieldValue, Priority, Status } from '@/lib/types'
import { taskUploader } from '@/lib/attachments'
import { lazy } from '@/lib/lazy'
import { categoryOfStatus, taskKey, todayISO } from '@/lib/meta'
import { parseTaskSyntax, stripTokens, type Token } from '@/lib/taskSyntax'
import { stateById, stateForCategory } from '@/stores/states'
import { createDraft, createTask, data, editableProjects, fieldsFor, labelById, me, member, memberHasAccess, peekTaskId, people, project, taskById, updateTask } from '@/stores/workspace'
import { toast } from 'vue-sonner'

// The editor is its own chunk (App.vue has it before the first `C` in practice); the title works without it.
const RichEditor = lazy(() => import('@/components/editor/RichEditor.vue'), { reload: false })

/** Linear-style "new task" modal driven by `createDraft` (set via newTask()). */
const open = computed({ get: () => createDraft.value !== null, set: v => { if (!v) createDraft.value = null } })
const form = ref(blank())
const keepOpen = ref(false)
const titleEl = ref<HTMLTextAreaElement>()
// Tab from the title goes straight to the description, skipping its formatting toolbar.
const descWrap = ref<HTMLElement>()
function focusDescription(e: KeyboardEvent) {
  const el = descWrap.value?.querySelector<HTMLElement>('.ProseMirror')
  if (el) { e.preventDefault(); el.focus() }
}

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
watch(open, v => { if (v) { form.value = blank(); ignored.value = new Set(); nextTick(() => titleEl.value?.focus()) } else discardStaged() })
/**
 * Switching project: the chosen state's category stays (states are per project), what the other project
 * doesn't have goes (its properties, a parent task, an assignee without access) — the server refuses those.
 */
function moveForm<T extends typeof form.value>(f: T, projectId: number): T {
  if (projectId === f.project_id) return f
  const cur = f.state_id != null ? stateById.value.get(f.state_id) : undefined
  return {
    ...f, project_id: projectId, state_id: stateForCategory(projectId, cur?.category ?? categoryOfStatus(f.status))?.id ?? null, fields: {}, parent_id: null,
    assignee_id: f.assignee_id != null && !memberHasAccess(f.assignee_id, projectId) ? null : f.assignee_id,
  }
}

// Project ACL: only projects I may create tasks in (editor+).
const projectOptions = computed(() => editableProjects.value.map(p => ({ value: p.id, label: p.name, hint: p.identifier })))
const parent = computed(() => (form.value.parent_id != null ? taskById.value.get(form.value.parent_id) : undefined))
const fields = computed(() => fieldsFor(form.value.project_id))

// ---------------------------------------------------------------- title syntax (lib/taskSyntax.ts)
/** Tokens the user dismissed (×): they stay plain title text. Keyed by kind + text. */
const ignored = ref(new Set<string>())
const tokenKey = (t: Token) => `${t.kind}:${t.text.toLowerCase()}`
function parseFor(projectId: number) {
  return parseTaskSyntax(form.value.title, {
    today: todayISO(), meId: me.value?.id,
    people: people.value.filter(m => memberHasAccess(m.id, projectId)),
    labels: data.value.labels, projects: editableProjects.value,
  }).filter(t => !ignored.value.has(tokenKey(t)))
}
/** Resolved tokens; a "+PROJECT" token re-resolves "@person" against that project's members. */
const tokens = computed(() => {
  const first = parseFor(form.value.project_id)
  const pid = first.find(t => t.kind === 'project')?.value as number | undefined
  return pid != null && pid !== form.value.project_id ? parseFor(pid) : first
})
const cleanTitle = computed(() => stripTokens(form.value.title, tokens.value))
function dismiss(t: Token) { ignored.value = new Set(ignored.value).add(tokenKey(t)) }

/** The form with the title tokens applied (they win over the pickers; labels add up). */
function resolved() {
  const project = tokens.value.find(t => t.kind === 'project')?.value as number | undefined
  const f = { ...(project != null ? moveForm(form.value, project) : form.value), title: cleanTitle.value }
  for (const t of tokens.value) {
    if (t.kind === 'due') f.due_date = t.value as string
    else if (t.kind === 'priority') f.priority = t.value as Priority
    else if (t.kind === 'assignee') f.assignee_id = t.value as number
    else if (t.kind === 'label' && !f.label_ids.includes(t.value as number)) f.label_ids = [...f.label_ids, t.value as number]
  }
  return f
}

// ---------------------------------------------------------------- files in the description
// Uploads need a task, so pasted/dropped files are staged under a `blob:` URL until it exists; then
// they're uploaded as its attachments and the description is patched to point at them.
let staged = new Map<string, File>()
async function stageFile(file: File) {
  const url = URL.createObjectURL(file)
  staged.set(url, file)
  return { url, name: file.name, mime: file.type, size: file.size }
}
function discardStaged() {
  for (const url of staged.keys()) URL.revokeObjectURL(url)
  staged = new Map()
}
async function attachStaged(taskId: number, description: string, files: Map<string, File>) {
  const upload = taskUploader(taskId)
  const urls = new Map<string, string>()
  await Promise.all([...files].map(async ([blob, file]) => {
    try {
      const result = await upload(file)
      if (result) urls.set(blob, result.url)
    } catch (e) {
      toast.error(`Couldn't upload "${file.name}"`, { description: e instanceof Error ? e.message : String(e) })
    }
  }))
  for (const blob of files.keys()) URL.revokeObjectURL(blob)
  const { replaceMediaSrcs } = await import('@/lib/editor/content')
  if (urls.size) void updateTask(taskId, { description: replaceMediaSrcs(description, src => urls.get(src) ?? (src.startsWith('blob:') ? null : src)) })
}

async function submit() {
  // (`open`: the closing dialog still takes keys while it fades out; a second Ctrl+Enter must not create a copy.)
  if (!open.value || !cleanTitle.value || !form.value.project_id) return
  const { description, state_id, ...rest } = resolved()
  const files = staged
  staged = new Map()
  // Created without the staged files (their blob: URLs mean nothing elsewhere); they follow once uploaded.
  const initial = files.size ? (await import('@/lib/editor/content')).replaceMediaSrcs(description, src => (src.startsWith('blob:') ? null : src)) : description
  // Optimistic (stores/workspace.ts): the task shows at once, so the modal doesn't wait for the server.
  void createTask({ ...rest, ...(state_id != null ? { state_id } : {}), title: rest.title, description: initial }).then(task => {
    if (task) toast.success(`${taskKey(task, project(task.project_id))} created`, { action: { label: 'Open', onClick: () => { peekTaskId.value = task.id } } })
    if (task && files.size) void attachStaged(task.id, description, files)
    else for (const blob of files.keys()) URL.revokeObjectURL(blob)
  })
  if (keepOpen.value) { form.value = { ...form.value, title: '', description: '' }; ignored.value = new Set(); nextTick(() => titleEl.value?.focus()) }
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
        <OptionPicker :model-value="form.project_id" :options="projectOptions" placeholder="Move to project…" @update:model-value="v => { form = moveForm(form, v as number) }">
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
        <textarea ref="titleEl" v-model="form.title" rows="1" placeholder="Task title — try “tomorrow p1 @me #label”" maxlength="200"
          class="mt-3 w-full resize-none bg-transparent text-lg font-semibold tracking-tight outline-none placeholder:text-faint" @input="autoGrow" @keydown.enter.exact.prevent="submit" @keydown.tab.exact="focusDescription" />
        <!-- Properties picked up from the title ("tomorrow p1 @olivia #bug +WEB"); × keeps the word as text. -->
        <div v-if="tokens.length" class="mt-1 flex flex-wrap items-center gap-1" aria-label="Detected from the title">
          <span v-for="t in tokens" :key="tokenKey(t)" class="inline-flex h-6 items-center gap-1 rounded-md bg-primary/10 pr-0.5 pl-1.5 text-xs text-foreground"
            :title="`From “${t.text}”`">
            <CalendarDays v-if="t.kind === 'due'" class="size-3 text-muted-foreground" />
            <PriorityIcon v-else-if="t.kind === 'priority'" :priority="t.value as Priority" :size="12" />
            <MemberAvatar v-else-if="t.kind === 'assignee' && member(t.value as number)" :member="member(t.value as number)!" :size="14" />
            <span v-else-if="t.kind === 'label'" class="size-2 rounded-full" :style="{ background: labelById.get(t.value as number)?.color }" />
            <ProjectIcon v-else-if="t.kind === 'project' && project(t.value as number)" :project="project(t.value as number)!" :size="12" />
            <Tag v-else class="size-3" />
            <span>{{ t.kind === 'due' ? `Due ${t.label}` : t.label }}</span>
            <button type="button" class="grid size-4 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground" :aria-label="`Keep “${t.text}” as text`" @click="dismiss(t)"><X class="size-3" /></button>
          </span>
        </div>
        <!-- Same rich editor as the task panel (TipTap JSON string; '' when empty). Files are staged until the task exists. -->
        <div ref="descWrap">
          <RichEditor v-model="form.description" class="mt-1 mb-3 max-h-[40vh] overflow-y-auto [&_.ProseMirror]:min-h-16!" preset="simple" label="Description"
            placeholder="Add description, or type / for blocks…" :mentionables="mentionables" :upload="stageFile" />
        </div>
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
        <Button size="sm" class="h-8 font-semibold" :disabled="!cleanTitle" @click="submit">
          Create task <span class="ml-1 inline-flex items-center gap-0.5 rounded bg-black/15 px-1 text-[10px]">Ctrl <CornerDownLeft class="size-3" /></span>
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
