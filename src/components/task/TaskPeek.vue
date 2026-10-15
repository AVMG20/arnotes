<script setup lang="ts">
import { computed, ref } from 'vue'
import { ArrowRightLeft, Check, ChevronLeft, ChevronRight, Copy, CornerLeftUp, ListTree, LayoutTemplate, Link2, ListChecks, MoreHorizontal, Pin, PinOff, Trash2, X } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { Button } from '@/components/ui/button'
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import ProjectIcon from '@/components/ProjectIcon.vue'
import TaskDetail from '@/components/task/TaskDetail.vue'
import TaskWatchers from '@/components/task/TaskWatchers.vue'
import { isClosed, taskKey } from '@/lib/meta'
import { taskChecklist } from '@/lib/taskDescription'
import { blockedTaskIds, markTaskDone } from '@/stores/states'
import { isNarrow } from '@/lib/viewport'
import type { Member } from '@/lib/types'
import {
  canEditTask, deleteTask, doneButtonEnabled, editableProjects, isPendingTask, member, openTaskInProject, peekTaskId, project, stepTask, taskById, taskUrl, viewTasks,
} from '@/stores/workspace'
import { convertToTask, duplicateTask, requestMove, requestNest, requestSaveTemplate } from '@/stores/transfer'
import { viewersOf } from '@/stores/realtime'
import { isPinned, togglePin } from '@/stores/pinned'

/** The task panel: a resizable sheet with the header (breadcrumb, watchers, prev/next, menu) around TaskDetail (the task body, also used inline by the Inbox). */
const task = computed(() => (peekTaskId.value != null ? taskById.value.get(peekTaskId.value) : undefined))
// Project ACL: the peek can show tasks of any project, so gate on the task's own project role.
const canEdit = computed(() => canEditTask(task.value))
/** Optimistic create still saving: actions that need the server's id wait. */
const pending = computed(() => isPendingTask(task.value?.id))
const parentTask = computed(() => (task.value?.parent_id != null ? taskById.value.get(task.value.parent_id) : undefined))
const taskProject = computed(() => project(task.value?.project_id))

const open = computed({ get: () => peekTaskId.value != null, set: v => { if (!v) peekTaskId.value = null } })

// ---------- resizable panel width (desktop; drag the left edge, double-click resets) ----------
const DEFAULT_WIDTH = 880
const MIN_WIDTH = 560
const clampWidth = (w: number) => Math.round(Math.max(MIN_WIDTH, Math.min(w, window.innerWidth - 64)))
function readWidth() { try { return Number(localStorage.getItem('arnotes-task-panel-width')) || DEFAULT_WIDTH } catch { return DEFAULT_WIDTH } }
const panelWidth = ref(readWidth())
const resizing = ref(false)
function saveWidth() { try { localStorage.setItem('arnotes-task-panel-width', String(panelWidth.value)) } catch { /* ignore */ } }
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
const panelStyle = computed(() => (isNarrow.value ? undefined : { width: `${clampWidth(panelWidth.value)}px` }))

// ---------- prev / next cycling through the currently filtered list ----------
const siblingIndex = computed(() => (task.value ? viewTasks.value.findIndex(t => t.id === task.value!.id) : -1))
const hasSiblings = computed(() => siblingIndex.value !== -1)
function step(delta: number) {
  const list = viewTasks.value
  const next = list[siblingIndex.value + delta]
  if (next) stepTask(next.id)
}

/** A click on a toast (Undo, Open) is not a click outside: the panel stays open. */
function keepOpenForToasts(e: Event) {
  if ((e.target as HTMLElement | null)?.closest?.('[data-sonner-toaster]')) e.preventDefault()
}

function copyLink() {
  if (!task.value) return
  const url = taskUrl(task.value)
  navigator.clipboard.writeText(url).then(() => toast.success('Link copied')).catch(() => toast.error('Could not copy link'))
}
function copyKey(key: string) {
  navigator.clipboard.writeText(key).then(() => toast.success(`${key} copied`)).catch(() => toast.error('Could not copy the ID'))
}

const deleteConfirm = ref(false)
async function confirmDelete() {
  if (!task.value) return
  await deleteTask(task.value.id)
  deleteConfirm.value = false
}

// ---------- collaboration: who else is here ----------
const viewers = computed(() => (task.value ? viewersOf(task.value.id).map(id => member(id)).filter((m): m is Member => !!m) : []))
</script>

<template>
  <Sheet v-model:open="open">
    <SheetContent :show-close-button="false" @open-auto-focus.prevent @interact-outside="keepOpenForToasts" overlay-class="bg-black/25" class="w-full gap-0 p-0 sm:max-w-none" :class="resizing && 'select-none'" :style="panelStyle">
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
          <!-- Opens the task's project with this panel kept open (from Home, Inbox, another project…). -->
          <button v-if="taskProject" type="button" class="flex min-w-0 items-center gap-1.5 rounded-md px-1.5 py-1 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
            :title="`Open ${taskProject.name}`" @click="openTaskInProject(task)">
            <ProjectIcon v-if="taskProject" :project="taskProject" :size="15" />
            <span class="font-mono">{{ taskProject.identifier }}</span>
          </button>
          <template v-if="parentTask">
            <span class="text-faint">/</span>
            <button type="button" class="task-key rounded px-1 py-1 hover:bg-accent hover:text-foreground" @click="peekTaskId = parentTask.id">{{ taskKey(parentTask, taskProject) }}</button>
          </template>
          <span class="text-faint">/</span>
          <button type="button" class="task-key rounded px-1 py-1 text-foreground hover:bg-accent" title="Copy ID" @click="copyKey(taskKey(task, taskProject))">{{ taskKey(task, taskProject) }}</button>
          <span v-if="blockedTaskIds.has(task.id)" class="ml-1 inline-flex h-5 items-center rounded bg-destructive/15 px-1.5 text-[11px] font-medium text-destructive">Blocked</span>
          <span v-if="taskChecklist(task)" class="ml-1 inline-flex items-center gap-0.5 text-[11px] tabular-nums text-faint" title="Checklist">
            <ListChecks class="size-3" />{{ taskChecklist(task)!.done }}/{{ taskChecklist(task)!.total }}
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
            <button v-if="doneButtonEnabled && canEdit && !isClosed(task.status)" type="button" title="Mark as done"
              class="mr-0.5 flex h-7 items-center gap-1 rounded-md px-2 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground"
              @click="markTaskDone(task)"><Check class="size-3.5" /><span class="hidden sm:inline">Done</span></button>
            <TaskWatchers v-if="!pending" :task="task" class="mr-0.5" />
            <button v-if="!pending" type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="Copy link" @click="copyLink"><Link2 class="size-4" /></button>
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
                <DropdownMenuItem v-if="!pending" @select="togglePin(task.id)">
                  <PinOff v-if="isPinned(task.id)" class="size-3.5" /><Pin v-else class="size-3.5" /> {{ isPinned(task.id) ? 'Unpin from Home' : 'Pin to Home' }}
                </DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit && !pending" @select="duplicateTask(task.id)"><Copy class="size-3.5" /> Duplicate</DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit && !pending && task.parent_id != null" @select="convertToTask(task.id)"><CornerLeftUp class="size-3.5" /> Convert to task</DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit && !pending" @select="requestNest(task.id)"><ListTree class="size-3.5" /> {{ task.parent_id != null ? 'Change parent task…' : 'Make sub-task of…' }}</DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit && !pending && editableProjects.length > 1" @select="requestMove([task.id])"><ArrowRightLeft class="size-3.5" /> Move to project…</DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit && !pending" @select="requestSaveTemplate(task.id)"><LayoutTemplate class="size-3.5" /> Save as template…</DropdownMenuItem>
                <DropdownMenuItem v-if="canEdit" class="text-destructive focus:text-destructive" @select="deleteConfirm = true"><Trash2 class="size-3.5" /> Delete task</DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
            <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="Close" @click="open = false"><X class="size-4" /></button>
          </div>
        </div>

        <TaskDetail :task-id="task.id" />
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
