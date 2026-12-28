<script setup lang="ts">
// Read-only rich text (comments, previews). Renders through the same schema as the editor (DOM built
// by the schema's renderHTML; never v-html). Legacy plain text is shown as text. Links open in a new
// tab, file chips download, #tags are highlighted (full preset), code blocks are syntax-highlighted.
// Note comment anchors render as plain spans unless `commentState` marks them open.
import { onMounted, ref, watch } from 'vue'
import { decorateAnchors, type CommentState } from '@/lib/editor/comments'
import { fitToSchema, parseStored, stripTags } from '@/lib/editor/content'
import { languagesLoaded, loadLanguages } from '@/lib/editor/highlight'
import { renderDoc } from '@/lib/editor/render'
import { schemaFor, type Preset } from '@/lib/editor/schema'
import { me } from '@/stores/workspace'

const props = withDefaults(defineProps<{ content: string; preset?: Preset; small?: boolean; empty?: string; commentState?: CommentState; activeComment?: string | null }>(), {
  preset: 'simple', small: false, empty: 'No description yet.', commentState: () => ({}), activeComment: null,
})

// The full schema is a superset: rendering with it shows everything a note or a task can contain.
const schema = schemaFor('full')
const host = ref<HTMLElement>()
const legacy = ref<string | null>(null)
const isEmpty = ref(!props.content)

function render() {
  const stored = parseStored(props.content)
  isEmpty.value = !stored
  legacy.value = stored && 'legacy' in stored ? stripTags(stored.legacy) : null
  if (!host.value) return
  if (!stored || 'legacy' in stored) { host.value.replaceChildren(); return }
  try {
    renderDoc(host.value, fitToSchema(stored.doc, schema), schema, { tags: props.preset === 'full', meId: me.value?.id })
    decorateAnchors(host.value, { state: props.commentState, active: props.activeComment })
  } catch {
    host.value.textContent = ''
  }
  if (!languagesLoaded() && host.value.querySelector('pre > code')) void loadLanguages().then(() => { if (languagesLoaded()) render() }) // not when loading failed: that would go round forever
}
onMounted(render)
watch(() => [props.content, props.preset, me.value?.id], render)
watch(() => [props.commentState, props.activeComment], () => { if (host.value) decorateAnchors(host.value, { state: props.commentState, active: props.activeComment }) })
</script>

<template>
  <div class="rich-editor rich-view" :class="{ 'rich-small': small }">
    <div v-if="isEmpty" class="ProseMirror"><p class="text-faint">{{ empty }}</p></div>
    <div v-else-if="legacy !== null" class="ProseMirror"><p class="whitespace-pre-wrap">{{ legacy }}</p></div>
    <div v-show="!isEmpty && legacy === null" ref="host" class="ProseMirror" />
  </div>
</template>
