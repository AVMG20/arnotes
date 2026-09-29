<script setup lang="ts">
import { nextTick, ref, watch } from 'vue'
import type { ProjectState } from '@/lib/types'
import { updateState } from '@/stores/states'

/** A state's name that turns into an inline input while `editing` (Enter/blur saves, Esc cancels). */
const props = defineProps<{ state: ProjectState; label?: string }>()
const editing = defineModel<boolean>('editing', { default: false })
const draft = ref('')
const input = ref<HTMLInputElement>()
watch(editing, v => {
  if (!v) return
  draft.value = props.state.name
  nextTick(() => { input.value?.focus(); input.value?.select() })
}, { immediate: true })
function commit() {
  if (!editing.value) return
  editing.value = false
  const name = draft.value.trim()
  if (name && name !== props.state.name) updateState(props.state.id, { name })
}
</script>

<template>
  <input v-if="editing" ref="input" v-model="draft" maxlength="50"
    class="h-6 w-32 min-w-0 rounded border bg-background px-1.5 text-[12.5px] font-semibold outline-none focus:border-ring"
    @click.stop @keydown.enter.prevent="commit" @keydown.esc.prevent="editing = false" @blur="commit" />
  <span v-else class="truncate text-[12.5px] font-semibold">{{ label ?? state.name }}</span>
</template>
