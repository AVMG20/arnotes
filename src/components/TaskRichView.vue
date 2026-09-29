<script setup lang="ts">
import { computed, h, type VNodeChild } from 'vue'
import { me } from '@/stores/workspace'

/** Read-only renderer for TipTap JSON (descriptions, comments). Plain-text legacy values are shown as-is. */
type RichNode = { type?: string; text?: string; attrs?: Record<string, unknown>; marks?: RichNode[]; content?: RichNode[] }
const props = withDefaults(defineProps<{ content: string; small?: boolean; empty?: string }>(), { small: false, empty: 'No description yet.' })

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
      else if (mark.type === 'underline') result = h('u', result)
      else if (mark.type === 'code') result = h('code', result)
      else if (mark.type === 'link') {
        // Stored JSON is untrusted: only http(s)/mailto hrefs are rendered (never javascript:/data:).
        const href = String(mark.attrs?.href || '').trim()
        if (/^(https?:\/\/|mailto:)/i.test(href) && !/[\u0000-\u001f]/.test(href)) result = h('a', { href, target: '_blank', rel: 'noopener noreferrer nofollow' }, result)
      }
    }
    return result
  }
  switch (node.type) {
    case 'doc': return h('div', children(node))
    case 'mention': {
      const id = String(node.attrs?.id ?? '')
      return h('span', { class: id === String(me.value?.id) ? 'mention mention-me' : 'mention', 'data-id': id }, `@${String(node.attrs?.label ?? id)}`)
    }
    case 'heading': {
      const level = Math.min(3, Math.max(1, Number(node.attrs?.level) || 3))
      return h(`h${level}`, children(node))
    }
    case 'codeBlock': return h('pre', h('code', children(node)))
    case 'taskList': return h('ul', { 'data-type': 'taskList' }, children(node))
    case 'taskItem': {
      const checked = node.attrs?.checked === true
      return h('li', { 'data-type': 'taskItem', 'data-checked': String(checked) }, [
        h('label', h('input', { type: 'checkbox', checked, disabled: true })),
        h('div', children(node)),
      ])
    }
  }
  const tags: Record<string, string> = {
    paragraph: 'p', bulletList: 'ul', orderedList: 'ol', listItem: 'li',
    blockquote: 'blockquote', hardBreak: 'br', horizontalRule: 'hr',
  }
  const tag = tags[node.type || ''] || 'span'
  return h(tag, tag === 'br' || tag === 'hr' ? undefined : children(node))
}

const rendered = computed(() => {
  if (!props.content) return h('p', { class: 'text-faint' }, props.empty)
  try {
    const document = JSON.parse(props.content) as RichNode
    if (document?.type === 'doc') return renderNode(document)
  } catch { /* Older content can be plain text. */ }
  return h('p', { class: 'whitespace-pre-wrap' }, props.content.replace(/<[^>]*>/g, ' ').trim())
})
const RichContent = () => rendered.value
</script>

<template><div class="rich-editor" :class="{ 'rich-small': small }"><div class="ProseMirror"><RichContent /></div></div></template>
