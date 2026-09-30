<script setup lang="ts">
// Code block node view (full preset): language picker + copy button above syntax-highlighted source.
import { computed, ref } from 'vue'
import { NodeViewContent, NodeViewWrapper, nodeViewProps } from '@tiptap/vue-3'
import { Check, Copy } from '@lucide/vue'
import { CODE_LANGUAGES } from '@/lib/editor/highlight'

const props = defineProps(nodeViewProps)
const language = computed(() => String(props.node.attrs.language ?? ''))
const options = computed(() => (CODE_LANGUAGES.some(l => l.value === language.value) ? CODE_LANGUAGES : [...CODE_LANGUAGES, { label: language.value, value: language.value }]))
const copied = ref(false)

function setLanguage(event: Event) {
  const value = (event.target as HTMLSelectElement).value
  props.updateAttributes({ language: value || null })
}
async function copy() {
  try {
    await navigator.clipboard.writeText(props.node.textContent)
    copied.value = true
    setTimeout(() => { copied.value = false }, 1200)
  } catch { /* clipboard blocked */ }
}
</script>

<template>
  <NodeViewWrapper class="code-node">
    <div class="code-node__bar" contenteditable="false">
      <select v-if="editor.isEditable" :value="language" class="code-node__lang" aria-label="Code language" @change="setLanguage" @mousedown.stop>
        <option v-for="l in options" :key="l.value" :value="l.value">{{ l.label }}</option>
      </select>
      <span v-else class="code-node__lang">{{ options.find(l => l.value === language)?.label || 'Code' }}</span>
      <button type="button" class="code-node__copy" :title="copied ? 'Copied' : 'Copy code'" :aria-label="copied ? 'Copied' : 'Copy code'" @mousedown.prevent @click="copy">
        <Check v-if="copied" class="size-3.5" /><Copy v-else class="size-3.5" />
      </button>
    </div>
    <pre spellcheck="false"><NodeViewContent as="code" :class="language ? `language-${language}` : undefined" /></pre>
  </NodeViewWrapper>
</template>
