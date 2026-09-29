<script setup lang="ts">
import { computed, h, type VNodeChild } from 'vue'

type RichNode = { type?: string; text?: string; attrs?: Record<string, unknown>; marks?: RichNode[]; content?: RichNode[] }
const props = defineProps<{ content: string }>()

function children(node: RichNode): VNodeChild[] {
  return (node.content || []).map(renderNode)
}
function renderNode(node: RichNode): VNodeChild {
  if (node.type === 'text') {
    let result: VNodeChild = node.text || ''
    for (const mark of node.marks || []) {
      if (mark.type === 'bold') result = h('strong', result)
      else if (mark.type === 'italic') result = h('em', result)
      else if (mark.type === 'strike') result = h('s', result)
      else if (mark.type === 'code') result = h('code', result)
      else if (mark.type === 'link') {
        const href = String(mark.attrs?.href || '')
        if (/^https?:\/\//i.test(href)) result = h('a', { href, target: '_blank', rel: 'noopener noreferrer' }, result)
      }
    }
    return result
  }
  const tags: Record<string, string> = {
    paragraph: 'p', heading: 'h3', bulletList: 'ul', orderedList: 'ol', listItem: 'li',
    blockquote: 'blockquote', codeBlock: 'pre', hardBreak: 'br', horizontalRule: 'hr',
  }
  if (node.type === 'doc') return h('div', children(node))
  const tag = tags[node.type || ''] || 'span'
  return h(tag, tag === 'br' || tag === 'hr' ? undefined : children(node))
}

const rendered = computed(() => {
  if (!props.content) return h('p', 'No description yet.')
  try {
    const document = JSON.parse(props.content) as RichNode
    if (document.type === 'doc') return renderNode(document)
  } catch { /* Older descriptions can be plain text. */ }
  return h('p', props.content.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim())
})
const RichContent = () => rendered.value
</script>

<template><div class="rich-editor"><div class="ProseMirror"><RichContent /></div></div></template>
