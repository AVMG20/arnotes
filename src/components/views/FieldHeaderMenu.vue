<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ChevronDown } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Input } from '@/components/ui/input'
import type { Field, FieldOption } from '@/lib/types'
import { canAdminProject, deleteField, updateField } from '@/stores/workspace'
import FieldKindIcon from './FieldKindIcon.vue'
import FieldOptionsEditor from './FieldOptionsEditor.vue'

const props = defineProps<{ field: Field }>()
// Properties are project settings: only project admins may edit them.
const canEdit = computed(() => canAdminProject(props.field.project_id))

const open = ref(false)
const name = ref(props.field.name)
const options = ref<FieldOption[]>([])
const editingOptions = ref(false)
const confirmDelete = ref(false)
const isSelect = props.field.kind === 'select' || props.field.kind === 'multi_select'

watch(open, v => {
  if (v) { name.value = props.field.name; options.value = props.field.options.map(o => ({ ...o })); editingOptions.value = false; confirmDelete.value = false }
})

function saveName() {
  const trimmed = name.value.trim()
  if (trimmed && trimmed !== props.field.name) updateField(props.field.id, { name: trimmed })
}
function saveOptions() {
  updateField(props.field.id, { name: name.value.trim() || props.field.name, options: options.value.filter(o => o.label.trim()) })
}
function handleDelete() {
  if (!confirmDelete.value) { confirmDelete.value = true; return }
  deleteField(props.field.id)
  open.value = false
}
</script>

<template>
  <Popover v-model:open="open">
    <PopoverTrigger as-child :disabled="!canEdit">
      <button type="button" class="flex h-full w-full items-center gap-1.5 px-3 text-left text-xs font-medium text-muted-foreground hover:bg-accent/50 disabled:hover:bg-transparent">
        <FieldKindIcon :kind="field.kind" />
        <span class="flex-1 truncate">{{ field.name }}</span>
        <ChevronDown v-if="canEdit" class="size-3 shrink-0 opacity-60" />
      </button>
    </PopoverTrigger>
    <PopoverContent align="start" class="w-64 p-2.5 shadow-pop">
      <div class="space-y-2.5">
        <div>
          <label class="section-label mb-1 block">Name</label>
          <Input v-model="name" class="h-7 text-xs" @keydown.enter="saveName" @blur="saveName" />
        </div>
        <template v-if="isSelect">
          <button type="button" class="menu-item h-7 text-xs text-muted-foreground" @click="editingOptions = !editingOptions">
            {{ editingOptions ? 'Hide options' : 'Edit options' }}
          </button>
          <div v-if="editingOptions" class="space-y-1.5">
            <FieldOptionsEditor v-model="options" />
            <button type="button" class="menu-item h-7 justify-center border-t pt-1 text-xs" @click="saveOptions">Save options</button>
          </div>
        </template>
        <button type="button" class="menu-item h-7 border-t pt-1 text-xs" :class="confirmDelete ? 'text-destructive' : 'text-muted-foreground'" @click="handleDelete">
          {{ confirmDelete ? 'Click again to delete' : 'Delete property' }}
        </button>
      </div>
    </PopoverContent>
  </Popover>
</template>
