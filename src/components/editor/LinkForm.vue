<script setup lang="ts">
// URL field for links (bubble + toolbar). With `withText` (nothing selected) it also asks for the text.
import { nextTick, onMounted, ref } from 'vue'
import { Check, Link2, Unlink } from '@lucide/vue'
import { normalizeLinkInput } from '@/lib/editor/urls'

const props = withDefaults(defineProps<{ href?: string; withText?: boolean; removable?: boolean }>(), { href: '', withText: false, removable: false })
const emit = defineEmits<{ apply: [href: string, text: string]; remove: []; cancel: [] }>()

const url = ref(props.href)
const text = ref('')
const invalid = ref(false)
const urlInput = ref<HTMLInputElement>()
const textInput = ref<HTMLInputElement>()

onMounted(() => nextTick(() => {
  const target = props.withText ? textInput.value : urlInput.value
  target?.focus()
  target?.select()
}))

function submit() {
  const href = normalizeLinkInput(url.value)
  if (href === null) { invalid.value = true; urlInput.value?.focus(); return }
  if (!href) { emit('remove'); return }
  emit('apply', href, text.value.trim())
}
</script>

<template>
  <form class="flex items-center gap-1" data-rich-popup @submit.prevent="submit" @keydown.esc.stop.prevent="emit('cancel')">
    <Link2 class="ml-1.5 size-3.5 shrink-0 text-faint" />
    <input v-if="withText" ref="textInput" v-model="text" placeholder="Text" aria-label="Link text"
      class="h-7 w-28 bg-transparent px-1 text-xs outline-none placeholder:text-faint" />
    <span v-if="withText" class="h-4 w-px bg-border" />
    <input ref="urlInput" v-model="url" type="text" inputmode="url" placeholder="Paste or type a link…" aria-label="Link URL"
      class="h-7 w-56 max-w-[55vw] bg-transparent px-1 text-xs outline-none placeholder:text-faint" :class="invalid && 'text-destructive'"
      :aria-invalid="invalid" @input="invalid = false" />
    <button type="submit" class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" title="Apply link" aria-label="Apply link">
      <Check class="size-3.5" />
    </button>
    <button v-if="removable" type="button" class="grid size-7 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground" title="Remove link"
      aria-label="Remove link" @click="emit('remove')"><Unlink class="size-3.5" /></button>
  </form>
</template>
