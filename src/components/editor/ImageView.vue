<script setup lang="ts">
// Image node view: selected images get side handles to drag the width, a width field and a reset.
import { computed, onBeforeUnmount, ref, watch } from 'vue'
import { NodeViewWrapper, nodeViewProps } from '@tiptap/vue-3'
import { RotateCcw } from '@lucide/vue'
import { safeMediaSrc } from '@/lib/editor/urls'

const props = defineProps(nodeViewProps)
const MIN_WIDTH = 48

const img = ref<HTMLImageElement>()
const dragWidth = ref<number | null>(null)
const widthInput = ref('')
const failed = ref(false)

const src = computed(() => safeMediaSrc(props.node.attrs.src, { transient: true }) ?? '')
watch(src, () => { failed.value = false })
const editable = computed(() => props.editor.isEditable)
const active = computed(() => editable.value && props.selected)
const storedWidth = computed(() => {
  const n = Number(props.node.attrs.width)
  return Number.isFinite(n) && n > 0 ? n : null
})
const width = computed(() => dragWidth.value ?? storedWidth.value)

/** What the field was filled with: leaving it untouched must not turn the natural size into a fixed one. */
let shownWidth = ''
function syncWidthInput() {
  if (!active.value) return
  const rendered = Math.round(img.value?.getBoundingClientRect().width ?? 0)
  widthInput.value = shownWidth = String(width.value ?? (rendered || ''))
}
watch([active, width], syncWidthInput, { immediate: true })

function maxWidth() {
  return img.value?.closest<HTMLElement>('.image-node')?.getBoundingClientRect().width || 2000
}
const clamp = (n: number) => Math.round(Math.min(Math.max(n, MIN_WIDTH), maxWidth()))
const setWidth = (value: number | null) => props.updateAttributes({ width: value })

function applyWidthInput() {
  if (String(widthInput.value) === shownWidth) return
  const n = Number.parseInt(widthInput.value, 10)
  if (!Number.isFinite(n)) { widthInput.value = String(width.value ?? ''); return }
  setWidth(clamp(n))
}

function startResize(event: PointerEvent, side: 'left' | 'right') {
  if (!editable.value) return
  event.preventDefault()
  event.stopPropagation()
  const startX = event.clientX
  const startWidth = img.value?.getBoundingClientRect().width ?? MIN_WIDTH
  const onMove = (e: PointerEvent) => {
    const delta = e.clientX - startX
    dragWidth.value = clamp(side === 'right' ? startWidth + delta : startWidth - delta)
  }
  stopResize = () => {
    window.removeEventListener('pointermove', onMove)
    window.removeEventListener('pointerup', onUp)
    window.removeEventListener('pointercancel', stopResize)
    dragWidth.value = null
  }
  const onUp = () => {
    if (dragWidth.value !== null) setWidth(dragWidth.value)
    stopResize()
  }
  window.addEventListener('pointermove', onMove)
  window.addEventListener('pointerup', onUp)
  window.addEventListener('pointercancel', stopResize)
}
/** Ends a drag without applying it (cancelled, or the image went away under it). */
let stopResize = () => {}
onBeforeUnmount(() => stopResize())

function nudge(event: KeyboardEvent, side: 'left' | 'right') {
  const step = event.shiftKey ? 50 : 10
  const current = img.value?.getBoundingClientRect().width ?? MIN_WIDTH
  const grow = (event.key === 'ArrowRight') === (side === 'right')
  if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
  event.preventDefault()
  setWidth(clamp(current + (grow ? step : -step)))
}
</script>

<template>
  <NodeViewWrapper class="image-node" :data-drag-handle="editable ? '' : undefined">
    <div class="image-node__frame" :class="{ 'is-active': active }">
      <img v-if="src && !failed" ref="img" :src="src" :alt="node.attrs.alt ?? ''" :title="node.attrs.title ?? undefined"
        :style="width ? { width: `${width}px` } : undefined" draggable="false" loading="lazy" @load="syncWidthInput" @error="failed = true" />
      <div v-else class="image-node__missing">Image unavailable{{ node.attrs.alt ? ` · ${node.attrs.alt}` : '' }}</div>

      <template v-if="active && src && !failed">
        <button type="button" class="image-node__handle image-node__handle--left" aria-label="Resize image (left edge)"
          @pointerdown="startResize($event, 'left')" @keydown="nudge($event, 'left')" />
        <button type="button" class="image-node__handle image-node__handle--right" aria-label="Resize image (right edge)"
          @pointerdown="startResize($event, 'right')" @keydown="nudge($event, 'right')" />
        <div class="image-node__toolbar" contenteditable="false" @pointerdown.stop @mousedown.stop>
          <input v-model="widthInput" type="number" inputmode="numeric" :min="MIN_WIDTH" aria-label="Image width in pixels"
            class="w-14 bg-transparent px-1 text-right text-xs tabular-nums outline-none" @keydown.enter.prevent="applyWidthInput" @blur="applyWidthInput" />
          <span class="text-[11px] text-faint">px</span>
          <span class="mx-1 h-4 w-px bg-border" />
          <button type="button" class="grid size-6 place-items-center rounded text-muted-foreground hover:bg-accent hover:text-foreground"
            title="Original size" aria-label="Reset image size" @click="setWidth(null)"><RotateCcw class="size-3.5" /></button>
        </div>
      </template>
    </div>
  </NodeViewWrapper>
</template>
