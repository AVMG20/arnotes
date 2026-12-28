<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, onUnmounted, ref, watch } from 'vue'
import { CircleAlert } from '@lucide/vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import RichEditor from '@/components/editor/RichEditor.vue'
import TaskSubtasks from '@/components/task/TaskSubtasks.vue'
import TaskRelations from '@/components/task/TaskRelations.vue'
import TaskAttachments from '@/components/task/TaskAttachments.vue'
import TaskActivity from '@/components/task/TaskActivity.vue'
import TaskProperties from '@/components/task/TaskProperties.vue'
import { taskKeyOf, taskSaves } from '@/components/task/taskSaves'
import { taskUploader } from '@/lib/attachments'
import { singleLine } from '@/lib/editor/content'
import { isNarrow } from '@/lib/viewport'
import { useResizableWidth } from '@/lib/resizable'
import type { Member } from '@/lib/types'
import { descriptionLoaded } from '@/lib/taskDescription'
import { canEditTask, isPendingTask, loadTaskDescription, member, memberHasAccess, peekTaskId, people, realIdOf, taskById, tempIdOf, updateTask } from '@/stores/workspace'
import { draftFor, sendDraft } from '@/stores/realtime'

/*
 * The task itself: title, live-collab line, description, attachments, sub-tasks, relations,
 * activity (comments, private comments, history) + composer, and the properties column. Rendered by TaskPeek (inside its sheet) and
 * inline by the Inbox split view. Below ~720px of its own width the properties stack under the title.
 * The `top` slot renders above the title (Inbox: "New since you last looked").
 */
const props = defineProps<{ taskId: number }>()

const task = computed(() => taskById.value.get(props.taskId))
const canEdit = computed(() => canEditTask(task.value))
/** Optimistic create still saving: title, description, properties and sub-tasks work; the rest waits for the real id. */
const pending = computed(() => isPendingTask(task.value?.id))
/** The snapshot leaves descriptions out: fetched on open; the editor stays read-only until then. */
const descReady = computed(() => !!task.value && descriptionLoaded(task.value))
watch(() => (task.value && !descReady.value ? task.value.id : null), id => { if (id != null && id > 0) void loadTaskDescription(id) }, { immediate: true })
/** Same across the placeholder → server task swap, so the editor isn't remounted mid-typing. */
const stableKey = computed(() => (task.value ? tempIdOf(task.value.id) ?? task.value.id : 0))

// ---------- own width: properties column vs stacked ----------
const root = ref<HTMLElement>()
const hostWidth = ref(880)
let observer: ResizeObserver | undefined
onMounted(() => {
  if (!root.value || typeof ResizeObserver === 'undefined') return
  observer = new ResizeObserver(([entry]) => { hostWidth.value = entry.contentRect.width })
  observer.observe(root.value)
})
onBeforeUnmount(() => observer?.disconnect())
const stacked = computed(() => isNarrow.value || hostWidth.value < 720)
// Properties column width: 240px minimum, at most leaving ~360px for the description.
const propsCol = useResizableWidth({ key: 'arnotes-task-props-width', initial: 240, min: 240, max: () => Math.min(520, hostWidth.value - 360), edge: 'left' })
const propsStyle = computed(() => ({ width: `${propsCol.width.value}px` }))

// ---------- title: borderless auto-growing textarea, saves on blur/Enter, live draft to others ----------
/** Server limit (tasks.rs MAX_TITLE). */
const MAX_TITLE = 500
const titleEl = ref<HTMLTextAreaElement>()
const titleDraft = ref('')
const titleFocused = ref(false)
let titleDirty = false
function resizeTitle() { const el = titleEl.value; if (el) { el.style.height = 'auto'; el.style.height = `${el.scrollHeight}px` } }
function loadTitle() { titleDraft.value = task.value?.title ?? ''; titleDirty = false; nextTick(resizeTitle) }
const cleanTitle = () => singleLine(titleDraft.value, MAX_TITLE).trim()
function onTitleInput() {
  if (/[\r\n]/.test(titleDraft.value)) { titleDraft.value = singleLine(titleDraft.value, MAX_TITLE); nextTick(resizeTitle) } // a pasted line break
  else resizeTitle()
  titleDirty = titleFocused.value = true
  if (task.value && canEdit.value) sendDraft(task.value.id, 'title', titleDraft.value)
}
/** Saves the typed title; false when there is nothing to save. */
function saveTitle(id: number) {
  const value = cleanTitle()
  const current = taskById.value.get(realIdOf(id))
  const save = titleDirty && !!value && !!current && value !== current.title
  titleDirty = false
  if (save) void updateTask(id, { title: value })
  return save
}
function commitTitle() {
  titleFocused.value = false
  if (task.value && !saveTitle(task.value.id)) titleDraft.value = remoteTitle.value?.content ?? task.value.title
}
const remoteTitle = computed(() => (task.value ? draftFor(task.value.id, 'title') : null))
// Others' edits (live draft first, then the saved value) flow in while I'm not editing the title.
watch(() => [remoteTitle.value?.content, task.value?.title], () => {
  if (titleFocused.value || !task.value) return
  titleDraft.value = remoteTitle.value?.content ?? task.value.title
  nextTick(resizeTitle)
})
watch(stacked, () => nextTick(resizeTitle))

// ---------- description: TipTap, debounced save, live draft to others ----------
// While I edit, and until the server has it, the editor owns the content (descLocal); otherwise it mirrors
// the remote live draft or the saved value. Concurrent edits: last save wins. Saving: taskSaves.ts.
const descLocal = ref('')
const descFocused = ref(false)
/** descLocal holds text the server hasn't confirmed. */
const descDirty = ref(false)
const descFailed = ref(false)
/** descLocal hasn't been handed to `taskSaves` yet. */
let descTyped = false
let descTimer: ReturnType<typeof setTimeout> | undefined
const remoteDesc = computed(() => (task.value ? draftFor(task.value.id, 'description') : null))
const descShown = computed(() => (descFocused.value || descDirty.value ? descLocal.value : (remoteDesc.value?.content ?? task.value?.description ?? '')))
function onDescInput(value: string) {
  if (!task.value || !canEdit.value || !descReady.value) return
  descLocal.value = value
  descDirty.value = descTyped = true
  const id = task.value.id
  sendDraft(id, 'description', value)
  clearTimeout(descTimer)
  descTimer = setTimeout(() => saveDescription(id), 600)
}
function saveDescription(id: number) {
  clearTimeout(descTimer)
  if (!descTyped) return
  descTyped = false
  const key = taskKeyOf(id)
  const current = taskById.value.get(realIdOf(id)) // a placeholder's timer may fire after the swap
  if (current && (taskSaves.unsaved(key) || current.description !== descLocal.value)) taskSaves.save(key, { description: descLocal.value })
  else descDirty.value = false
}
/** Text of this task that never reached the server (saved while offline, …): shown again and sent again. */
function restoreDescription(id: number) {
  const kept = taskSaves.unsaved(taskKeyOf(id))?.description
  descDirty.value = kept !== undefined
  descLocal.value = kept ?? ''
  descTyped = false
  if (kept !== undefined) taskSaves.retry(taskKeyOf(id))
  descFailed.value = false
}
onUnmounted(taskSaves.onSettled(o => {
  if (!task.value || o.id !== taskKeyOf(task.value.id)) return
  descFailed.value = taskSaves.failed(o.id)
  if (!taskSaves.unsaved(o.id) && !descTyped) descDirty.value = false
}))
function onDescFocus() { descLocal.value = descShown.value; descFocused.value = true }
function onDescBlur() { descFocused.value = false; if (task.value) saveDescription(task.value.id) }

// ---------- collaboration: who else is editing ----------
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
const mentionables = computed(() => (task.value ? people.value.filter(m => memberHasAccess(m.id, task.value!.project_id)) : []))
/** Images/files pasted, dropped or attached in the description become task attachments shown inline. */
const upload = computed(() => (task.value && !pending.value ? taskUploader(task.value.id) : undefined))

// Reset all per-task local state whenever the shown task changes (with Back the fields go without a blur).
watch(() => task.value?.id, (id, old) => {
  if (id != null && old != null && tempIdOf(id) === old) return // placeholder became the server task: same task
  if (old != null) { saveDescription(old); saveTitle(old) }
  if (id === undefined) return
  descFocused.value = false; titleFocused.value = false
  restoreDescription(id)
  loadTitle()
}, { immediate: true })
onBeforeUnmount(() => { if (task.value) { saveDescription(task.value.id); saveTitle(task.value.id) } })

// The page is hidden or closed: hand over what was typed last, before `saveOnUnload` looks (hence capturing).
const flushDescription = () => { if (task.value) saveDescription(task.value.id) }
const onHidden = () => { if (document.hidden) flushDescription() }
function onPageHide() {
  flushDescription()
  const title = cleanTitle()
  if (task.value && titleDirty && title && title !== task.value.title) taskSaves.save(taskKeyOf(task.value.id), { title })
  titleDirty = false
}
onMounted(() => {
  window.addEventListener('beforeunload', flushDescription, true)
  window.addEventListener('pagehide', onPageHide, true)
  document.addEventListener('visibilitychange', onHidden)
})
onBeforeUnmount(() => {
  window.removeEventListener('beforeunload', flushDescription, true)
  window.removeEventListener('pagehide', onPageHide, true)
  document.removeEventListener('visibilitychange', onHidden)
})
</script>

<template>
  <div ref="root" class="flex min-h-0 flex-1">
    <template v-if="task">
    <div class="flex min-w-0 flex-1 flex-col overflow-y-auto p-4">
      <slot name="top" />
      <textarea ref="titleEl" v-model="titleDraft" rows="1" placeholder="Task title" :maxlength="MAX_TITLE" :disabled="!canEdit"
        class="w-full shrink-0 resize-none overflow-hidden bg-transparent text-[20px] font-semibold leading-snug outline-none placeholder:text-faint disabled:opacity-100"
        @input="onTitleInput" @focus="titleFocused = true" @keydown.enter.prevent="($event.target as HTMLTextAreaElement).blur()" @blur="commitTitle" />

      <!-- Live collaboration line: who else is editing this task right now -->
      <div class="flex h-5 items-center" aria-live="polite">
        <button v-if="descFailed" type="button" class="flex items-center gap-1 text-[11px] text-destructive hover:underline" @click="taskSaves.retry(taskKeyOf(task.id))">
          <CircleAlert class="size-3" /> Couldn't save the description · Retry
        </button>
        <div v-else-if="editing.length" class="flex min-w-0 items-center gap-1.5 rounded-md text-[11px] font-medium"
          :class="conflict ? 'bg-accent px-2 py-0.5 text-foreground' : 'text-muted-foreground'">
          <span class="relative flex size-2 shrink-0">
            <span class="absolute inline-flex size-full animate-ping rounded-full opacity-60 motion-reduce:hidden" :style="{ background: editing[0].color }" />
            <span class="relative inline-flex size-2 rounded-full" :style="{ background: editing[0].color }" />
          </span>
          <MemberAvatar v-for="m in editing" :key="m.id" :member="m" :size="16" />
          <span class="truncate">{{ editingText }}…<template v-if="conflict"> · the last save wins</template></span>
        </div>
      </div>

      <!-- Narrow: properties under the title instead of a side column -->
      <TaskProperties v-if="stacked" :task="task" class="-mx-4 mb-4 border-y" :style="{ width: 'auto', borderLeftWidth: '0', overflow: 'visible' }" />

      <RichEditor :key="stableKey" preset="simple" :model-value="descShown" :placeholder="descReady ? 'Add description, or type / for blocks…' : 'Loading description…'" label="Description"
        :editable="canEdit && descReady" :mentionables="mentionables" :upload="upload" ai
        @update:model-value="onDescInput" @focus="onDescFocus" @blur="onDescBlur" />

      <TaskAttachments v-if="!pending" :task="task" class="mt-5" />

      <div class="mt-5">
        <TaskSubtasks :task="task" @open="peekTaskId = $event" />
      </div>

      <div v-if="!pending" class="mt-5">
        <TaskRelations :task="task" @open="peekTaskId = $event" />
      </div>

      <div class="mt-6 flex flex-1 flex-col border-t pt-4">
        <p v-if="pending" class="text-xs text-faint">Saving…</p>
        <TaskActivity v-else :task-id="task.id" :mentionables="mentionables" />
      </div>
    </div>

    <!-- Properties column: drag its left edge to widen (never narrower than the default 240px) -->
    <div v-if="!stacked" class="relative flex shrink-0">
      <div role="separator" aria-orientation="vertical" aria-label="Resize properties" tabindex="0"
        :aria-valuenow="propsCol.width.value" :aria-valuemin="propsCol.min"
        class="group absolute inset-y-0 -left-1 z-10 w-2 cursor-col-resize touch-none outline-none" title="Drag to resize · double-click to reset"
        @pointerdown.prevent="propsCol.start" @dblclick="propsCol.reset" @keydown="propsCol.onKey">
        <div :class="['mx-auto h-full w-px transition-colors group-hover:bg-primary/60 group-focus-visible:bg-primary', propsCol.resizing.value && 'bg-primary']" />
      </div>
      <TaskProperties :task="task" :class="propsCol.resizing.value && 'select-none'" :style="propsStyle" />
    </div>
    </template>
  </div>
</template>
