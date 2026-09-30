<script setup lang="ts">
// Attachments section of the task panel. Upload via button, drag & drop anywhere over the task
// panel (full-panel overlay), or paste (Ctrl+V; inside text editors only images are taken).
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from 'vue'
import { ChevronLeft, ChevronRight, Download, Paperclip, Plus, Trash2, Upload, X } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { ApiError, del } from '@/lib/api'
import {
  DEFAULT_MAX_UPLOAD_BYTES, UploadAborted, attachmentUrl, attachmentsChanged, extensionOf, fileIcon, formatBytes,
  isPreviewable, namePastedFile, uploadAttachment,
} from '@/lib/attachments'
import type { Attachment, Task } from '@/lib/types'
import { timeAgo } from '@/lib/meta'
import { activityBus, canEditTask, me, member } from '@/stores/workspace'

const props = defineProps<{ task: Task }>()

const items = ref<Attachment[]>([])
const loaded = ref(false)
const maxBytes = ref(DEFAULT_MAX_UPLOAD_BYTES)

// ---------- loading ----------
let loadSeq = 0
async function load() {
  const taskId = props.task.id
  const seq = ++loadSeq
  try {
    const res = await fetch(`/api/tasks/${taskId}/attachments`, { credentials: 'include' })
    if (!res.ok) {
      const body = await res.json().catch(() => ({}))
      throw new ApiError(body.error || `Could not load attachments (${res.status})`, res.status)
    }
    const max = Number(res.headers.get('x-max-upload-bytes'))
    if (max > 0) maxBytes.value = max
    const list: Attachment[] = await res.json()
    if (seq !== loadSeq) return
    items.value = list
    loaded.value = true
  } catch (e) {
    if (seq === loadSeq) toast.error(e instanceof Error ? e.message : String(e))
  }
}
watch(() => props.task.id, () => { items.value = []; loaded.value = false; load() }, { immediate: true })
// Files pasted/dropped into the description or a comment are uploaded by the editor itself.
watch(attachmentsChanged, () => { load(); activityBus.value++ })

// Remote uploads/deletes (`attachments_changed`) trigger a snapshot refresh, which updates the
// task's attachment count; reload the list when it no longer matches what we show.
let reloadTimer: ReturnType<typeof setTimeout> | undefined
watch(() => props.task.attachments, count => {
  if (!loaded.value || count === undefined || count === items.value.length) return
  clearTimeout(reloadTimer)
  reloadTimer = setTimeout(() => { load(); activityBus.value++ }, 150)
})

// ---------- permissions ----------
const canDelete = (a: Attachment) => (a.member_id != null && a.member_id === me.value?.id) || canEditTask(props.task)

// ---------- uploads ----------
interface PendingUpload { key: number; taskId: number; name: string; size: number; progress: number; abort: () => void }
const uploads = ref<PendingUpload[]>([])
const visibleUploads = computed(() => uploads.value.filter(u => u.taskId === props.task.id))
let uploadKey = 0

function addFiles(files: File[]) {
  for (const file of files) {
    if (file.size > maxBytes.value) {
      toast.error(`"${file.name}" is too large`, { description: `Files can be up to ${formatBytes(maxBytes.value)}.` })
      continue
    }
    startUpload(file)
  }
}

function startUpload(file: File) {
  const taskId = props.task.id
  const up = reactive<PendingUpload>({ key: ++uploadKey, taskId, name: file.name, size: file.size, progress: 0, abort: () => {} })
  uploads.value = [...uploads.value, up]
  const { promise, abort } = uploadAttachment(taskId, file, p => { up.progress = p })
  up.abort = abort
  promise
    .then(created => {
      if (props.task.id === taskId) {
        const known = new Set(items.value.map(a => a.id))
        items.value = [...items.value, ...created.filter(a => !known.has(a.id))]
      }
      activityBus.value++
    })
    .catch(e => {
      if (e instanceof UploadAborted) return
      toast.error(`Couldn't upload "${file.name}"`, { description: e instanceof Error ? e.message : String(e) })
    })
    .finally(() => { uploads.value = uploads.value.filter(u => u.key !== up.key) })
}

const fileInput = ref<HTMLInputElement>()
function onPick(e: Event) {
  const input = e.target as HTMLInputElement
  addFiles(Array.from(input.files ?? []))
  input.value = ''
}

// ---------- drag & drop over the whole task panel, paste ----------
const root = ref<HTMLElement>()
const panel = shallowRef<HTMLElement | null>(null)
const dragging = ref(false)
let depth = 0
// Rich text editors with an uploader (description, comments) take their own drops/pastes and insert
// the file inline; the panel-wide handlers leave those alone.
const inEditor = (e: Event) => e.target instanceof Element && !!e.target.closest('[data-rich-upload]')
const hasFiles = (e: DragEvent) => !!e.dataTransfer && Array.from(e.dataTransfer.types).includes('Files') && !inEditor(e)

// Capture phase + stopPropagation so drops elsewhere in the panel become attachments (not editor content).
function onDragEnter(e: DragEvent) { if (!hasFiles(e)) return; e.preventDefault(); e.stopPropagation(); depth++; dragging.value = true }
function onDragOver(e: DragEvent) {
  if (!hasFiles(e)) return
  e.preventDefault(); e.stopPropagation()
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy'
  dragging.value = true
}
function onDragLeave(e: DragEvent) { if (!hasFiles(e)) return; e.stopPropagation(); depth = Math.max(0, depth - 1); if (!depth) dragging.value = false }
function onDrop(e: DragEvent) {
  if (!hasFiles(e)) return
  e.preventDefault(); e.stopPropagation()
  depth = 0; dragging.value = false
  addFiles(Array.from(e.dataTransfer?.files ?? []))
}
function resetDrag() { depth = 0; dragging.value = false }

function onPaste(e: ClipboardEvent) {
  const files = Array.from(e.clipboardData?.files ?? [])
  if (!files.length || inEditor(e)) return
  const target = e.target instanceof Element ? e.target : null
  const typing = !!target?.closest('input, textarea, select, [contenteditable]:not([contenteditable="false"])')
  const picked = typing ? files.filter(f => f.type.startsWith('image/')) : files
  if (!picked.length) return
  e.preventDefault(); e.stopPropagation()
  addFiles(picked.map(namePastedFile))
}

const listeners: [string, EventListener][] = [
  ['dragenter', onDragEnter as EventListener], ['dragover', onDragOver as EventListener],
  ['dragleave', onDragLeave as EventListener], ['drop', onDrop as EventListener], ['paste', onPaste as EventListener],
]
onMounted(() => {
  panel.value = root.value?.closest<HTMLElement>('[data-slot="sheet-content"]') ?? root.value?.parentElement ?? null
  for (const [type, fn] of listeners) panel.value?.addEventListener(type, fn, true)
  window.addEventListener('dragend', resetDrag)
  window.addEventListener('drop', resetDrag)
})
onBeforeUnmount(() => {
  for (const [type, fn] of listeners) panel.value?.removeEventListener(type, fn, true)
  window.removeEventListener('dragend', resetDrag)
  window.removeEventListener('drop', resetDrag)
  clearTimeout(reloadTimer)
  // Uploads keep running for their own task; nothing to cancel on panel switch.
})

// ---------- delete ----------
const pendingDelete = ref<Attachment | null>(null)
async function confirmDelete() {
  const target = pendingDelete.value
  pendingDelete.value = null
  if (!target) return
  const before = items.value
  items.value = items.value.filter(a => a.id !== target.id)
  if (lightboxId.value === target.id) lightboxId.value = null
  try {
    await del(`/attachments/${target.id}`)
    activityBus.value++
  } catch (e) {
    items.value = before
    toast.error(e instanceof Error ? e.message : String(e))
  }
}

// ---------- lightbox ----------
const images = computed(() => items.value.filter(isPreviewable))
const lightboxId = ref<number | null>(null)
const lightboxIndex = computed(() => images.value.findIndex(a => a.id === lightboxId.value))
const current = computed(() => images.value[lightboxIndex.value] ?? null)
const lightboxOpen = computed({ get: () => current.value != null, set: v => { if (!v) lightboxId.value = null } })
function step(delta: number) {
  const list = images.value
  if (!list.length) return
  lightboxId.value = list[(lightboxIndex.value + delta + list.length) % list.length].id
}
function onLightboxKey(e: KeyboardEvent) {
  if (e.key === 'ArrowLeft') { e.preventDefault(); step(-1) }
  else if (e.key === 'ArrowRight') { e.preventDefault(); step(1) }
}
</script>

<template>
  <section ref="root">
    <div class="mb-2 flex items-center justify-between">
      <p class="section-label">Attachments<span v-if="items.length" class="ml-1.5 tabular-nums">{{ items.length }}</span></p>
      <button type="button" class="flex items-center gap-1 rounded-md px-1.5 py-0.5 text-xs text-muted-foreground hover:bg-accent hover:text-foreground"
        title="Upload files (or drop / paste them anywhere in this panel)" @click="fileInput?.click()">
        <Plus class="size-3.5" /> Upload
      </button>
      <input ref="fileInput" type="file" multiple class="hidden" @change="onPick" />
    </div>

    <div v-if="items.length || visibleUploads.length" class="grid grid-cols-[repeat(auto-fill,minmax(148px,1fr))] gap-2">
      <div v-for="a in items" :key="a.id" class="group relative overflow-hidden rounded-md border bg-card transition-colors hover:border-ring/60">
        <button v-if="isPreviewable(a)" type="button" class="block h-20 w-full bg-muted" :title="`Preview ${a.filename}`" @click="lightboxId = a.id">
          <img :src="attachmentUrl(a)" :alt="a.filename" loading="lazy" draggable="false" class="size-full object-cover" />
        </button>
        <a v-else :href="attachmentUrl(a, true)" class="flex h-20 w-full flex-col items-center justify-center gap-1 bg-muted/60" :title="`Download ${a.filename}`">
          <component :is="fileIcon(a)" class="size-6 text-muted-foreground" />
          <span v-if="extensionOf(a.filename)" class="font-mono text-[10px] uppercase tracking-wide text-faint">{{ extensionOf(a.filename) }}</span>
        </a>
        <div class="px-2 py-1.5">
          <p class="truncate text-xs font-medium" :title="a.filename">{{ a.filename }}</p>
          <p class="mt-0.5 flex items-center gap-1 text-[11px] text-faint">
            <MemberAvatar v-if="member(a.member_id)" :member="member(a.member_id)" :size="14" />
            <span class="truncate">{{ formatBytes(a.size) }} · {{ timeAgo(a.created_at) }}</span>
          </p>
        </div>
        <div class="absolute right-1 top-1 flex gap-0.5 opacity-0 transition-opacity group-hover:opacity-100 focus-within:opacity-100">
          <a :href="attachmentUrl(a, true)" class="grid size-6 place-items-center rounded-md bg-popover text-muted-foreground shadow-pop hover:text-foreground" title="Download" aria-label="Download">
            <Download class="size-3.5" />
          </a>
          <button v-if="canDelete(a)" type="button" class="grid size-6 place-items-center rounded-md bg-popover text-muted-foreground shadow-pop hover:text-destructive"
            title="Delete" aria-label="Delete attachment" @click="pendingDelete = a">
            <Trash2 class="size-3.5" />
          </button>
        </div>
      </div>

      <div v-for="u in visibleUploads" :key="`u${u.key}`" class="relative flex flex-col overflow-hidden rounded-md border border-dashed bg-card">
        <div class="flex h-20 flex-col items-center justify-center gap-1.5 bg-muted/40 px-3">
          <Upload class="size-4 text-faint" />
          <span class="h-1 w-full overflow-hidden rounded-full bg-accent">
            <span class="block h-full rounded-full bg-primary transition-[width] duration-200" :style="{ width: `${Math.round(u.progress * 100)}%` }" />
          </span>
        </div>
        <div class="px-2 py-1.5">
          <p class="truncate text-xs font-medium" :title="u.name">{{ u.name }}</p>
          <p class="mt-0.5 text-[11px] tabular-nums text-faint">{{ u.progress >= 1 ? 'Processing…' : `${Math.round(u.progress * 100)}% of ${formatBytes(u.size)}` }}</p>
        </div>
        <button type="button" class="absolute right-1 top-1 grid size-6 place-items-center rounded-md bg-popover text-muted-foreground shadow-pop hover:text-foreground"
          title="Cancel upload" aria-label="Cancel upload" @click="u.abort()">
          <X class="size-3.5" />
        </button>
      </div>
    </div>

    <button v-else-if="loaded" type="button"
      class="flex h-10 w-full items-center justify-center gap-1.5 rounded-md border border-dashed text-xs text-faint transition-colors hover:border-ring/60 hover:text-muted-foreground"
      @click="fileInput?.click()">
      <Paperclip class="size-3.5" /> Drop, paste or <span class="text-foreground/80 underline-offset-2 hover:underline">browse</span> files
    </button>
    <div v-else class="h-10 animate-pulse rounded-md bg-muted/50" />

    <!-- Full-panel drop overlay -->
    <Teleport v-if="panel" :to="panel">
      <div v-if="dragging" class="pointer-events-none absolute inset-2 z-50 grid place-items-center rounded-lg border-2 border-dashed border-primary bg-background/85 backdrop-blur-[2px]">
        <div class="flex flex-col items-center gap-2 text-sm font-medium">
          <span class="grid size-10 place-items-center rounded-full bg-primary/15 text-primary"><Upload class="size-5" /></span>
          Drop files to attach
          <span class="text-xs font-normal text-muted-foreground">Up to {{ formatBytes(maxBytes) }} each</span>
        </div>
      </div>
    </Teleport>

    <!-- Lightbox -->
    <Dialog v-model:open="lightboxOpen">
      <DialogContent :show-close-button="false" overlay-class="bg-black/80"
        class="flex max-h-[92vh] w-auto min-w-[min(480px,94vw)] max-w-[min(1200px,94vw)] flex-col gap-0 overflow-hidden p-0 sm:max-w-[min(1200px,94vw)]" @keydown="onLightboxKey">
        <template v-if="current">
          <div class="flex h-11 shrink-0 items-center gap-2 border-b px-3">
            <DialogTitle class="min-w-0 truncate text-[13px] font-medium">{{ current.filename }}</DialogTitle>
            <DialogDescription class="shrink-0 text-xs tabular-nums text-faint">
              {{ formatBytes(current.size) }}<template v-if="images.length > 1"> · {{ lightboxIndex + 1 }} / {{ images.length }}</template>
            </DialogDescription>
            <div class="ml-auto flex items-center gap-0.5">
              <a :href="attachmentUrl(current, true)" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="Download" aria-label="Download"><Download class="size-4" /></a>
              <button v-if="canDelete(current)" type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-destructive" title="Delete" aria-label="Delete" @click="pendingDelete = current"><Trash2 class="size-4" /></button>
              <button type="button" class="grid size-7 place-items-center rounded-md text-faint hover:bg-accent hover:text-foreground" title="Close" aria-label="Close" @click="lightboxId = null"><X class="size-4" /></button>
            </div>
          </div>
          <div class="relative grid min-h-0 flex-1 place-items-center bg-canvas">
            <img :key="current.id" :src="attachmentUrl(current)" :alt="current.filename" class="max-h-[calc(92vh-2.75rem)] max-w-full object-contain" />
            <template v-if="images.length > 1">
              <button type="button" class="absolute left-2 top-1/2 grid size-8 -translate-y-1/2 place-items-center rounded-full bg-popover/90 text-muted-foreground shadow-pop hover:text-foreground" title="Previous (←)" aria-label="Previous image" @click="step(-1)"><ChevronLeft class="size-4" /></button>
              <button type="button" class="absolute right-2 top-1/2 grid size-8 -translate-y-1/2 place-items-center rounded-full bg-popover/90 text-muted-foreground shadow-pop hover:text-foreground" title="Next (→)" aria-label="Next image" @click="step(1)"><ChevronRight class="size-4" /></button>
            </template>
          </div>
        </template>
      </DialogContent>
    </Dialog>

    <!-- Delete confirmation -->
    <Dialog :open="pendingDelete != null" @update:open="v => { if (!v) pendingDelete = null }">
      <DialogContent class="max-w-sm">
        <DialogTitle>Delete attachment?</DialogTitle>
        <DialogDescription>"{{ pendingDelete?.filename }}" will be permanently deleted for everyone.</DialogDescription>
        <DialogFooter class="pt-1">
          <Button variant="ghost" size="sm" @click="pendingDelete = null">Cancel</Button>
          <Button variant="destructive" size="sm" @click="confirmDelete">Delete</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  </section>
</template>
