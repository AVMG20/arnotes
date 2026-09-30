<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Loader2 } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import { createTask, editableProjects, openProject } from '@/stores/workspace'

/** Review AI-extracted tasks from a note: pick which to create and in which project. */
const props = defineProps<{ tasks: { title: string; description: string }[]; noteId: number; noteTitle: string; defaultProjectId: number | null }>()
const open = defineModel<boolean>('open', { default: false })

interface Row { checked: boolean; title: string; description: string }
const rows = ref<Row[]>([])
const projectId = ref<number | null>(null)
const creating = ref(false)
const projectOptions = computed(() => editableProjects.value.map(p => ({ value: p.id as number | null, label: `${p.identifier} — ${p.name}` })))
watch(open, v => {
  if (!v) return
  rows.value = props.tasks.map(t => ({ checked: true, title: t.title, description: t.description ?? '' }))
  const preferred = props.defaultProjectId
  projectId.value = editableProjects.value.some(p => p.id === preferred) ? preferred : editableProjects.value[0]?.id ?? null
}, { immediate: true })
const selected = computed(() => rows.value.filter(r => r.checked && r.title.trim()))

/** Task description as TipTap JSON: the AI text + a link back to the note. */
function descriptionDoc(text: string) {
  const paragraphs = text.split(/\n+/).map(s => s.trim()).filter(Boolean)
    .map(line => ({ type: 'paragraph', content: [{ type: 'text', text: line }] }))
  const href = `${location.origin}/#/notes/${props.noteId}`
  paragraphs.push({ type: 'paragraph', content: [
    { type: 'text', text: 'From note: ' },
    { type: 'text', text: props.noteTitle || 'Untitled', marks: [{ type: 'link', attrs: { href } }] } as { type: string; text: string },
  ] })
  return JSON.stringify({ type: 'doc', content: paragraphs })
}

async function create() {
  if (!projectId.value || !selected.value.length) return
  creating.value = true
  let made = 0
  for (const row of selected.value) {
    const task = await createTask({ project_id: projectId.value, title: row.title.trim().slice(0, 500), description: descriptionDoc(row.description) })
    if (task) made++
  }
  creating.value = false
  if (!made) return
  open.value = false
  const target = projectId.value
  toast.success(`Created ${made} task${made === 1 ? '' : 's'}`, { action: { label: 'Open project', onClick: () => openProject(target) } })
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="max-w-lg gap-3 sm:max-w-lg">
      <DialogTitle class="text-sm font-semibold">Create tasks from note</DialogTitle>
      <DialogDescription class="sr-only">Review the tasks suggested from this note, then create them in a project.</DialogDescription>
      <p v-if="!rows.length" class="py-6 text-center text-xs text-muted-foreground">No action items found in this note.</p>
      <div v-else class="max-h-[50vh] space-y-1 overflow-y-auto">
        <label v-for="(row, i) in rows" :key="i" class="flex items-start gap-2.5 rounded-md px-2 py-1.5 hover:bg-hover">
          <Checkbox v-model="row.checked" class="mt-1" :aria-label="`Create “${row.title}”`" />
          <span class="min-w-0 flex-1">
            <input v-model="row.title" class="w-full bg-transparent text-[13px] font-medium outline-none focus:underline" maxlength="500" aria-label="Task title" />
            <span v-if="row.description" class="line-clamp-2 block text-xs text-muted-foreground">{{ row.description }}</span>
          </span>
        </label>
      </div>
      <DialogFooter class="flex-row items-center gap-2 sm:justify-between">
        <div class="min-w-0 flex-1">
          <WorkspaceSelect v-if="projectOptions.length" v-model="projectId" :options="projectOptions" label="Project" />
          <p v-else class="text-xs text-muted-foreground">You can't create tasks in any project.</p>
        </div>
        <Button size="sm" variant="ghost" class="h-7 text-xs" @click="open = false">Cancel</Button>
        <Button size="sm" class="h-7 text-xs font-semibold" :disabled="creating || !projectId || !selected.length" @click="create">
          <Loader2 v-if="creating" class="size-3.5 animate-spin" />
          Create {{ selected.length || '' }} task{{ selected.length === 1 ? '' : 's' }}
        </Button>
      </DialogFooter>
    </DialogContent>
  </Dialog>
</template>
