<script setup lang="ts">
// Inline file chip (fileAttachment node): icon, name, size; a download link.
import { computed } from 'vue'
import { NodeViewWrapper, nodeViewProps } from '@tiptap/vue-3'
import { Download } from '@lucide/vue'
import { fileIcon } from '@/lib/attachments'
import { formatBytes } from '@/lib/editor/schema'
import { safeMediaSrc } from '@/lib/editor/urls'

const props = defineProps(nodeViewProps)
const href = computed(() => safeMediaSrc(props.node.attrs.src))
const name = computed(() => String(props.node.attrs.name || 'file'))
const icon = computed(() => fileIcon({ mime: String(props.node.attrs.mime || ''), filename: name.value }))
const size = computed(() => formatBytes(Number(props.node.attrs.size) || 0))
</script>

<template>
  <NodeViewWrapper as="span" class="file-chip" :class="{ 'is-selected': selected }" data-drag-handle :title="name">
    <component :is="icon" class="file-chip-icon" aria-hidden="true" />
    <span class="file-chip-name">{{ name }}</span>
    <span v-if="size" class="file-chip-size">{{ size }}</span>
    <a v-if="href" :href="href" :download="name" target="_blank" rel="noopener noreferrer" class="file-chip-download" contenteditable="false"
      :aria-label="`Download ${name}`" title="Download" @mousedown.stop><Download class="size-3" /></a>
  </NodeViewWrapper>
</template>
