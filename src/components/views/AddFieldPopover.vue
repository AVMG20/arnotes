<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Plus } from '@lucide/vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import { Input } from '@/components/ui/input'
import { Button } from '@/components/ui/button'
import type { FieldKind, FieldOption } from '@/lib/types'
import { FIELD_KINDS } from '@/lib/meta'
import { createField } from '@/stores/workspace'
import FieldKindIcon from './FieldKindIcon.vue'
import FieldOptionsEditor from './FieldOptionsEditor.vue'

const props = defineProps<{ projectId: number }>()

const open = ref(false)
const name = ref('')
const kind = ref<FieldKind>('text')
const options = ref<FieldOption[]>([])
const busy = ref(false)

watch(open, v => { if (v) { name.value = ''; kind.value = 'text'; options.value = [] } })
const needsOptions = computed(() => kind.value === 'select' || kind.value === 'multi_select')
const canCreate = computed(() => !!name.value.trim() && (!needsOptions.value || options.value.some(o => o.label.trim())))

async function create() {
  if (!canCreate.value || busy.value) return
  busy.value = true
  const field = await createField(props.projectId, {
    name: name.value.trim(),
    kind: kind.value,
    options: needsOptions.value ? options.value.filter(o => o.label.trim()) : undefined,
  })
  busy.value = false
  if (field) open.value = false
}
</script>

<template>
  <Popover v-model:open="open">
    <PopoverTrigger as-child>
      <button type="button" class="grid h-full w-full place-items-center text-faint hover:bg-accent hover:text-foreground" title="Add property">
        <Plus class="size-4" />
      </button>
    </PopoverTrigger>
    <PopoverContent align="start" class="w-72 p-3 shadow-pop">
      <div class="space-y-3">
        <div>
          <label class="section-label mb-1 block">Name</label>
          <Input v-model="name" placeholder="Property name" class="h-8 text-[13px]" @keydown.enter="create" />
        </div>
        <div>
          <label class="section-label mb-1 block">Type</label>
          <div class="grid grid-cols-2 gap-1">
            <button v-for="k in FIELD_KINDS" :key="k.id" type="button"
              :class="['menu-item h-7 justify-start gap-1.5 text-xs', kind === k.id ? 'bg-accent text-foreground' : 'text-muted-foreground']"
              @click="kind = k.id">
              <FieldKindIcon :kind="k.id" :size="13" />{{ k.label }}
            </button>
          </div>
        </div>
        <div v-if="needsOptions">
          <label class="section-label mb-1 block">Options</label>
          <FieldOptionsEditor v-model="options" />
        </div>
        <Button size="sm" class="w-full" :disabled="!canCreate || busy" @click="create">Create property</Button>
      </div>
    </PopoverContent>
  </Popover>
</template>
