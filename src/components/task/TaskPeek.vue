<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from 'vue'
import { ArrowRightLeft, ChevronLeft, ChevronRight, Copy, LayoutTemplate, Link2, Lock, MoreHorizontal, Sparkles, Trash2, X } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Button } from '@/components/ui/button'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import RichEditor from '@/components/editor/RichEditor.vue'
import TaskSubtasks from '@/components/task/TaskSubtasks.vue'
import TaskRelations from '@/components/task/TaskRelations.vue'
import { ListChecks } from '@lucide/vue'
import { checklistProgress, plainText } from '@/lib/meta'
import { aiConfig, type AiRequest } from '@/lib/editor/ai'
import { blockedTaskIds } from '@/stores/states'
import TaskAttachments from '@/components/task/TaskAttachments.vue'
import TaskActivity from '@/components/task/TaskActivity.vue'
import TaskWatchers from '@/components/task/TaskWatchers.vue'
import TaskProperties from '@/components/task/TaskProperties.vue'
import { get, put } from '@/lib/api'
import { taskUploader } from '@/lib/attachments'
import { taskKey } from '@/lib/meta'
import { isNarrow } from '@/lib/viewport'
import { useResizableWidth } from '@/lib/resizable'
import type { Member } from '@/lib/types'
import {
  canEditTask, data, deleteTask, editableProjects, isEmployee, label, member, memberHasAccess, peekTaskId, project, subtasksOf, taskById, taskUrl, updateTask,
  viewTasks,
} from '@/stores/workspace'
import { duplicateTask, requestMove, requestSaveTemplate } from '@/stores/transfer'
import { draftFor, sendDraft, viewersOf } from '@/stores/realtime'

const task = computed(() => (peekTaskId.value != null ? taskById.value.get(peekTaskId.value) : undefined))
// Project ACL: the peek can show tasks of any project, so gate on the task's own project role.
const canEdit = computed(() => canEditTask(task.value))
const parentTask = computed(() => (task.value?.parent_id != null ? taskById.value.get(task.value.parent_id) : undefined))
const taskProject = computed(() => project(task.value?.project_id))

const open = computed({ get: () => peekTaskId.value != null, set: v => { if (!v) peekTaskId.value = null } })

// ---------- resizable panel width (desktop; drag the left edge, double-click resets) ----------
const DEFAULT_WIDTH = 880
const MIN_WIDTH = 560
const clampWidth = (w: number) => Math.round(Math.max(MIN_WIDTH, Math.min(w, window.innerWidth - 64)))
function readWidth() { try { return Number(localStorage.getItem('folio-task-panel-width')) || DEFAULT_WIDTH } catch { return DEFAULT_WIDTH } }
const panelWidth = ref(readWidth())
const resizing = ref(false)
function saveWidth() { try { localStorage.setItem('folio-task-panel-width', String(panelWidth.value)) } catch { /* ignore */ } }
function startResize(e: PointerEvent) {
  const handle = e.currentTarget as HTMLElement
  handle.setPointerCapture(e.pointerId)
  resizing.value = true
  const move = (ev: PointerEvent) => { panelWidth.value = clampWidth(window.innerWidth - ev.clientX) }
  const end = () => {
    resizing.value = false
    handle.removeEventListener('pointermove', move)
    handle.removeEventListener('pointerup', end)
    handle.removeEventListener('pointercancel', end)
    saveWidth()
  }
  handle.addEventListener('pointermove', move)
  handle.addEventListener('pointerup', end)
  handle.addEventListener('pointercancel', end)
}
function resizeByKey(e: KeyboardEvent) {
  const step = e.shiftKey ? 80 : 20
  if (e.key === 'ArrowLeft') panelWidth.value = clampWidth(panelWidth.value + step)
  else if (e.key === 'ArrowRight') panelWidth.value = clampWidth(panelWidth.value - step)
  else return
  e.preventDefault(); saveWidth()
}
function resetWidth() { panelWidth.value = clampWidth(DEFAULT_WIDTH); saveWidth() }
// Properties column width (inside the panel): 240px minimum, at most leaving ~360px for the description.
const propsCol = useResizableWidth({ key: 'folio-task-props-width', initial: 240, min: 240, max: () => Math.min(520, panelWidth.value - 360), edge: 'left' })
const panelStyle = computed(() => (isNarrow.value ? undefined : { width: `${clampWidth(panelWidth.value)}px` }))

// ---------- prev / next cycling through the currently filtered list ----------
const siblingIndex = computed(() => (task.value ? viewTasks.value.findIndex(t => t.id === task.value!.id) : -1))
const hasSiblings = computed(() => siblingIndex.value !== -1)
function step(delta: number) {
  const list = viewTasks.value
  const next = list[siblingIndex.value + delta]
  if (next) peekTaskId.value = next.id
}

function copyLink() {
  if (!task.value) return
  const url = taskUrl(task.value)
  navigator.clipboard.writeText(url).then(() => toast.success('Link copied')).catch(() => toast.error('Could not copy link'))
}

const deleteConfirm = ref(false)
async function confirmDelete() {
  if (!task.value) return
  await deleteTask(task.value.id)
  deleteConfirm.value = false
}

// ---------- title: borderless auto-growing textarea, saves on blur/Enter, live draft to others ----------
const titleEl = ref<HTMLTextAreaElement>()
const titleDraft = ref('')
const titleFocused = ref(false)
let titleDirty = false
function resizeTitle() { const el = titleEl.value; if (el) { el.style.height = 'auto'; el.style.height = `${el.scrollHeight}px` } }
function loadTitle() { titleDraft.value = task.value?.title ?? ''; titleDirty = false; nextTick(resizeTitle) }
function onTitleInput() {
  resizeTitle()
  titleDirty = true
  if (task.value && canEdit.value) sendDraft(task.value.id, 'title', titleDraft.value)
}
function commitTitle() {
  titleFocused.value = false
  if (!task.value) return
  const value = titleDraft.value.trim()
  if (titleDirty && value && value !== task.value.title) updateTask(task.value.id, { title: value })
  else titleDraft.value = remoteTitle.value?.content ?? task.value.title
  titleDirty = false
}
const remoteTitle = computed(() => (task.value ? draftFor(task.value.id, 'title') : null))
// Others' edits (live draft first, then the saved value) flow in while I'm not editing the title.
watch(() => [remoteTitle.value?.content, task.value?.title], () => {
  if (titleFocused.value || !task.value) return
  titleDraft.value = remoteTitle.value?.content ?? task.value.title
  nextTick(resizeTitle)
})

// ---------- description: TipTap, debounced save, live draft to others ----------
// While I edit, the editor owns the content (descLocal); otherwise it mirrors the remote live draft
// or the saved value. Concurrent edits: last save wins.
const descLocal = ref('')
const descFocused = ref(false)
const descDirty = ref(false)
let descTimer: ReturnType<typeof setTimeout> | undefined
const remoteDesc = computed(() => (task.value ? draftFor(task.value.id, 'description') : null))
const descShown = computed(() => (descFocused.value || descDirty.value ? descLocal.value : (remoteDesc.value?.content ?? task.value?.description ?? '')))
function onDescInput(value: string) {
  if (!task.value || !canEdit.value) return
  descLocal.value = value
  descDirty.value = true
  const id = task.value.id
  sendDraft(id, 'description', value)
  clearTimeout(descTimer)
  descTimer = setTimeout(() => saveDescription(id), 600)
}
function saveDescription(id: number) {
  clearTimeout(descTimer)
  if (!descDirty.value) return
  descDirty.value = false
  const current = taskById.value.get(id)
  if (current && current.description !== descLocal.value) updateTask(id, { description: descLocal.value })
}
function onDescFocus() { descLocal.value = descShown.value; descFocused.value = true }
function onDescBlur() { descFocused.value = false; if (task.value) saveDescription(task.value.id) }

// ---------- AI for the description (employees only; clients never see it) ----------
const descEditor = ref<InstanceType<typeof RichEditor> | null>(null)
const descEmpty = computed(() => {
  const v = descShown.value
  return !v || (!plainText(v) && !/"type":"(image|fileAttachment|mention|horizontalRule|table)"/.test(v))
})
const canDraft = computed(() => canEdit.value && isEmployee.value && !!aiConfig.value?.enabled && !!task.value?.title.trim())
/** "Draft description from title": the title is the material, the task's surroundings are context. */
function draftRequest(): AiRequest | null {
  const t = task.value
  if (!t?.title.trim()) return null
  const lines = [`Project: ${taskProject.value?.name ?? ''}`]
  if (parentTask.value) lines.push(`Parent task: ${parentTask.value.title}`)
  const labels = t.label_ids.map(id => label(id)?.name).filter(Boolean)
  if (labels.length) lines.push(`Labels: ${labels.join(', ')}`)
  if (t.due_date) lines.push(`Due: ${t.due_date}`)
  const subs = subtasksOf(t.id).map(s => `- ${s.title}`)
  if (subs.length) lines.push(`Subtasks already planned:\n${subs.slice(0, 20).join('\n')}`)
  return { action: 'draft-description', text: t.title.trim(), context: lines.join('\n') }
}
const aiDraft = { label: 'Draft from title', request: draftRequest }
function draftDescription() {
  const request = draftRequest()
  if (request) descEditor.value?.runAi(request, { at: 'start' })
}

// ---------- collaboration: who else is here / editing ----------
const viewers = computed(() => (task.value ? viewersOf(task.value.id).map(id => member(id)).filter((m): m is Member => !!m) : []))
const editing = computed(() => {
  const ids = new Set([remoteTitle.value?.member_id, remoteDesc.value?.member_id].filter((id): id is number => id != null))
  return [...ids].map(id => member(id)).filter((m): m is Member => !!m)
})
const editingText = computed(() => {
  const names = editing.value.map(m => m.name.split(' ')[0])
  return names.length ? `${names.join(' and ')} ${names.length > 1 ? 'are' : 'is'} editing` : ''
})
/** I am editing the same field someone else is editing right now. */
const conflict = computed(() => (descFocused.value && !!remoteDesc.value) || (titleFocused.value && !!remoteTitle.value))
/** People with access to this task's project (for @mentions). */
const mentionables = computed(() => (task.value ? data.value.members.filter(m => memberHasAccess(m.id, task.value!.project_id)) : []))
/** Images/files pasted, dropped or attached in the description become task attachments shown inline. */
const upload = computed(() => (task.value ? taskUploader(task.value.id) : undefined))

// ---------- private notes (employees only), collapsed, lazy-loaded ----------
const notesOpen = ref(false)
const notesLoaded = ref(false)
const notesDraft = ref('')
let notesTimer: ReturnType<typeof setTimeout> | undefined
async function toggleNotes() {
  notesOpen.value = !notesOpen.value
  if (notesOpen.value && !notesLoaded.value && task.value) {
    try {
      const result = await get<{ content: string }>(`/tasks/${task.value.id}/private-description`)
      notesDraft.value = result.content ?? ''
      notesLoaded.value = true
    } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) }
  }
}
watch(notesDraft, value => {
  if (!notesLoaded.value || !task.value) return
  clearTimeout(notesTimer)
  const id = task.value.id
  notesTimer = setTimeout(() => { put(`/tasks/${id}/private-description`, { content: value }).catch(e => toast.error(e instanceof Error ? e.message : String(e))) }, 600)
})

// Reset all per-task local state whenever the peeked task changes.
watch(() => task.value?.id, (id, old) => {
  if (old != null && old !== id) saveDescription(old)
  if (id === undefined) return
  descFocused.value = false; descDirty.value = false; titleFocused.value = false
  loadTitle()
  notesOpen.value = false; notesLoaded.value = false; notesDraft.value = ''
}, { immediate: true })

onUnmounted(() => { if (task.value) saveDescription(task.value.id); clearTimeout(notesTimer) })
</script>

<template>
  <Sheet v-model:open="open">
    <SheetContent :show-close-button="false" @open-auto-focus.prevent overlay-class="bg-black/25" class="w-full gap-0 p-0 sm:max-w-none" :class="resizing && 'select-none'" :style="panelStyle">
      <div v-if="!isNarrow" role="separator" aria-orientation="vertical" aria-label="Resize task panel" tabindex="0"
        :aria-valuenow="panelWidth" :aria-valuemin="MIN_WIDTH"
        class="group absolute inset-y-0 left-0 z-10 w-2 cursor-col-resize touch-none outline-none" title="Drag to resize · double-click to reset"
        @pointerdown.prevent="startResize" @dblclick="resetWidth" @keydown="resizeByKey">
        <div :class="['mx-auto h-full w-px transition-colors group-hover:bg-primary/60 group-focus-visible:bg-primary', resizing && 'bg-primary']" />
      </div>
      <SheetTitle class="sr-only">{{ task?.title || 'Task' }}</SheetTitle>
      <SheetDescription class="sr-only">Task details</SheetDescription>

      <template v-if="task">
        <!-- Header -->
        <div class="flex h-11 shrink-0 items-center gap-1 border-b px-2.5">
          <button v-if="taskProject" type="button" class="flex min-w-0 items-center gap-1.5 rounded-md px-1.5 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground">
            <ProjectIcon v-if="taskProject" :project="taskProject" :size="15" />
            <span class="font-mono">{{ taskProject.identifier }}</span>
          </button>
          <template v-if="parentTask">
            <span class="text-faint">/</span>
            <button type="button" class="task-key rounded px-1 py-1 hover:bg-accent hover:text-foreground" @click="peekTaskId = parentTask.id">{{ taskKey(parentTask, taskProject) }}</button>
          </template>
          <span class="text-faint">/</span>
          <span class="task-key text-foreground">{{ taskKey(task, taskProject) }}</span>
          <span v-if="blockedTaskIds.has(task.id)" class="ml-1 inline-flex h-5 items-center rounded bg-destructive/15 px-1.5 text-[11px] font-medium text-destructive">Blocked</span>
          <span v-if="checklistProgress(task.description)" class="ml-1 inline-flex items-center gap-0.5 text-[11px] tabular-nums text-faint" title="Checklist">
            <ListChecks class="size-3" />{{ checklistProgress(task.description)!.done }}/{{ checklistProgress(task.description)!.total }}
          </span>

          <div class="ml-auto flex items-center gap-0.5">
            <Tooltip v-if="viewers.length">
              <TooltipTrigger as-child>
                <div class="mr-1.5 flex items-center -space-x-1.5" :aria-label="`Viewing now: ${viewers.map(v => v.name).join(', ')}`">
                  <MemberAvatar v-for="v in viewers.slice(0, 3)" :key="v.id" :member="v" :size="20" class="ring-2 ring-background" />
                  <span v-if="viewers.length > 3" class="grid size-5 place-items-center rounded-full bg-accent text-[10px] font-medium ring-2 ring-background">+{{ viewers.length - 3 }}</span>
                </div>
              </TooltipTrigger>
              <TooltipContent side="bottom"><span class="font-medium">Viewing now</span> · {{ viewers.map(v => v.name).join(', ') }}</TooltipContent>
            </Tooltip>
            <TaskWatchers :task="task" class="mr-0.5" />
            <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="Copy link" @click="copyLink"><Link2 class="size-4" /></button>
            <div v-if="hasSiblings" class="flex items-center">
              <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-30"
                title="Previous task" :disabled="siblingIndex <= 0" @click="step(-1)"><ChevronLeft class="size-4" /></button>
              <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground disabled:pointer-events-none disabled:opacity-30"
                title="Next task" :disabled="siblingIndex >= viewTasks.length - 1" @click="step(1)"><ChevronRight class="size-4" /></button>
            </div>
            <DropdownMenu>
              <DropdownMenuTrigger as-child>
                <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="More"><MoreHorizontal class="size-4" /></button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem v-if="canEdit" @select="duplicateTask(task.id)"><Copy class="size-3.5" /> Duplicate</DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit && editableProjects.length > 1" @select="requestMove([task.id])"><ArrowRightLeft class="size-3.5" /> Move to project…</DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit" @select="requestSaveTemplate(task.id)"><LayoutTemplate class="size-3.5" /> Save as template…</DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit" class="text-destructive focus:text-destructive" @select="deleteConfirm = true"><Trash2 class="size-3.5" /> Delete task</DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
            <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="Close" @click="open = false"><X class="size-4" /></button>
          </div>
        </div>

        <!-- Body -->
        <div class="flex min-h-0 flex-1">
          <div class="min-w-0 flex-1 overflow-y-auto p-4">
            <textarea ref="titleEl" v-model="titleDraft" rows="1" placeholder="Task title" :disabled="!canEdit"
              class="w-full resize-none overflow-hidden bg-transparent text-[20px] font-semibold leading-snug outline-none placeholder:text-faint disabled:opacity-100"
              @input="onTitleInput" @focus="titleFocused = true" @keydown.enter.prevent="($event.target as HTMLTextAreaElement).blur()" @blur="commitTitle" />

            <!-- Live collaboration line: who else is editing this task right now -->
            <div class="flex h-6 items-center" aria-live="polite">
              <div v-if="editing.length" class="flex min-w-0 items-center gap-1.5 rounded-md text-[11px] font-medium"
                :class="conflict ? 'bg-accent px-2 py-0.5 text-foreground' : 'text-muted-foreground'">
                <span class="relative flex size-2 shrink-0">
                  <span class="absolute inline-flex size-full animate-ping rounded-full opacity-60 motion-reduce:hidden" :style="{ background: editing[0].color }" />
                  <span class="relative inline-flex size-2 rounded-full" :style="{ background: editing[0].color }" />
                </span>
                <MemberAvatar v-for="m in editing" :key="m.id" :member="m" :size="16" />
                <span class="truncate">{{ editingText }}…<template v-if="conflict"> · the last save wins</template></span>
              </div>
            </div>

            <RichEditor :key="task.id" ref="descEditor" preset="simple" :model-value="descShown" placeholder="Add description, or type / for blocks…" label="Description"
              :editable="canEdit" :mentionables="mentionables" :upload="upload" ai :ai-draft="aiDraft"
              @update:model-value="onDescInput" @focus="onDescFocus" @blur="onDescBlur" />
            <button v-if="canDraft && descEmpty && !descFocused && !descEditor?.aiBusy" type="button"
              class="mt-1 inline-flex h-6 items-center gap-1.5 rounded-md px-1.5 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
              title="Write a first description from the task title (you review it before it's added)" @click="draftDescription">
              <Sparkles class="size-3.5 text-primary" /> Draft description with AI
            </button>

            <TaskAttachments :task="task" class="mt-5" />

            <div class="mt-5">
              <TaskSubtasks :task="task" @open="peekTaskId = $event" />
            </div>

            <div class="mt-5">
              <TaskRelations :task="task" @open="peekTaskId = $event" />
            </div>

            <div v-if="canEdit" class="mt-5">
              <button type="button" class="flex items-center gap-1.5 text-xs font-medium text-muted-foreground hover:text-foreground" @click="toggleNotes">
                <Lock class="size-3" /> Private notes <span class="text-faint">{{ notesOpen ? '' : '(employees only)' }}</span>
              </button>
              <textarea v-if="notesOpen" v-model="notesDraft" placeholder="Only visible to Admins and Members…" rows="4"
                class="mt-2 w-full resize-none rounded-md border bg-transparent p-2.5 text-[13px] outline-none placeholder:text-faint focus:border-ring" />
            </div>

            <div class="mt-6 border-t pt-4">
              <TaskActivity :task-id="task.id" :mentionables="mentionables" />
            </div>
          </div>

          <!-- Properties column: drag its left edge to widen (never narrower than the default 240px) -->
          <div class="relative flex shrink-0">
            <div v-if="!isNarrow" role="separator" aria-orientation="vertical" aria-label="Resize properties" tabindex="0"
              :aria-valuenow="propsCol.width.value" :aria-valuemin="propsCol.min"
              class="group absolute inset-y-0 -left-1 z-10 w-2 cursor-col-resize touch-none outline-none" title="Drag to resize · double-click to reset"
              @pointerdown.prevent="propsCol.start" @dblclick="propsCol.reset" @keydown="propsCol.onKey">
              <div :class="['mx-auto h-full w-px transition-colors group-hover:bg-primary/60 group-focus-visible:bg-primary', propsCol.resizing.value && 'bg-primary']" />
            </div>
            <TaskProperties :task="task" :class="propsCol.resizing.value && 'select-none'" :style="isNarrow ? undefined : { width: `${propsCol.width.value}px` }" />
          </div>
        </div>
      </template>
    </SheetContent>
  </Sheet>

  <Dialog v-model:open="deleteConfirm">
    <DialogContent class="max-w-sm">
      <DialogTitle>Delete task?</DialogTitle>
      <DialogDescription>{{ task ? `"${task.title}"` : 'This task' }} and its sub-tasks move to the trash. Undo right after, or restore it later from Project settings → Trash.</DialogDescription>
      <DialogFooter class="pt-1">
        <Button variant="ghost" size="sm" @click="deleteConfirm = false">Cancel</Button>
        <Button variant="destructive" size="sm" @click="confirmDelete">Delete</Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
