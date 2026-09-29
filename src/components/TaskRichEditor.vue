<script setup lang="ts">
import { watch } from 'vue'
import { EditorContent, useEditor } from '@tiptap/vue-3'
import Document from '@tiptap/extension-document'
import Paragraph from '@tiptap/extension-paragraph'
import Text from '@tiptap/extension-text'
import Bold from '@tiptap/extension-bold'
import Italic from '@tiptap/extension-italic'
import HardBreak from '@tiptap/extension-hard-break'
import { BulletList, ListItem, ListKeymap, OrderedList } from '@tiptap/extension-list'
import { UndoRedo } from '@tiptap/extensions'
import Placeholder from '@tiptap/extension-placeholder'
import Link from '@tiptap/extension-link'
import { Bold as BoldIcon, Italic as ItalicIcon, Link2, List as ListIcon, ListOrdered } from 'lucide-vue-next'

const props = defineProps<{ modelValue: string; placeholder: string; label: string }>()
const emit = defineEmits<{ 'update:modelValue': [value: string] }>()

function editorContent(value: string) {
  if (!value) return ''
  try {
    const parsed = JSON.parse(value)
    return parsed?.type === 'doc' ? parsed : value
  } catch { return value }
}

// This component only mounts inside an employee task drawer, so ProseMirror state
// and its DOM observers are released as soon as the drawer closes.
const editor = useEditor({
  extensions: [
    Document, Paragraph, Text, Bold, Italic, HardBreak,
    BulletList, OrderedList, ListItem, ListKeymap, UndoRedo,
    Link.configure({ openOnClick: false }),
    Placeholder.configure({ placeholder: props.placeholder }),
  ],
  content: editorContent(props.modelValue),
  onUpdate: ({ editor }) => emit('update:modelValue', editor.isEmpty ? '' : JSON.stringify(editor.getJSON())),
})

watch(() => props.modelValue, value => {
  if (!editor.value) return
  const current = editor.value.isEmpty ? '' : JSON.stringify(editor.value.getJSON())
  if (current !== value) editor.value.commands.setContent(editorContent(value), { emitUpdate: false })
})

function setLink() {
  if (!editor.value) return
  const existing = editor.value.getAttributes('link').href as string | undefined
  const url = window.prompt('Link URL', existing || 'https://')
  if (url === null) return
  if (!url.trim()) editor.value.chain().focus().unsetLink().run()
  else if (/^https?:\/\//i.test(url.trim())) editor.value.chain().focus().extendMarkRange('link').setLink({ href: url.trim() }).run()
}
</script>

<template>
  <div class="rich-toolbar" role="toolbar" :aria-label="label">
    <button type="button" :class="{ 'is-active': editor?.isActive('bold') }" @click="editor?.chain().focus().toggleBold().run()" title="Bold"><BoldIcon :size="15" /></button>
    <button type="button" :class="{ 'is-active': editor?.isActive('italic') }" @click="editor?.chain().focus().toggleItalic().run()" title="Italic"><ItalicIcon :size="15" /></button>
    <button type="button" :class="{ 'is-active': editor?.isActive('bulletList') }" @click="editor?.chain().focus().toggleBulletList().run()" title="Bullet list"><ListIcon :size="15" /></button>
    <button type="button" :class="{ 'is-active': editor?.isActive('orderedList') }" @click="editor?.chain().focus().toggleOrderedList().run()" title="Numbered list"><ListOrdered :size="15" /></button>
    <button type="button" :class="{ 'is-active': editor?.isActive('link') }" @click="setLink" title="Add link"><Link2 :size="15" /></button>
  </div>
  <EditorContent :editor="editor" class="rich-editor" />
</template>
