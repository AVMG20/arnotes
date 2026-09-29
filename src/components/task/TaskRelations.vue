<script setup lang="ts">
import { computed, ref } from 'vue'
import { Plus, X } from '@lucide/vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { isClosed, taskKey } from '@/lib/meta'
import type { RelationKind, Task } from '@/lib/types'
import { addRelation, relationGroups, removeRelation, type RelatedTask } from '@/stores/states'
import { canEditTask, data, project } from '@/stores/workspace'

/** "Relations" section of the task panel: blocked by / blocking / related / duplicates. */
const props = defineProps<{ task: Task }>()
const emit = defineEmits<{ open: [id: number] }>()
const canEdit = computed(() => canEditTask(props.task))

const groups = computed(() => {
  const g = relationGroups(props.task.id)
  return [
    { key: 'blockedBy', label: 'Blocked by', items: g.blockedBy },
    { key: 'blocking', label: 'Blocking', items: g.blocking },
    { key: 'related', label: 'Related', items: g.related },
    { key: 'duplicateOf', label: 'Duplicate of', items: g.duplicateOf },
    { key: 'duplicates', label: 'Duplicates', items: g.duplicates },
  ].filter(x => x.items.length)
})
const linkedIds = computed(() => new Set(groups.value.flatMap(g => g.items.map(i => i.task.id))))

type AddKind = RelationKind | 'blocked_by'
const KINDS: { value: AddKind; label: string }[] = [
  { value: 'blocked_by', label: 'Blocked by' }, { value: 'blocks', label: 'Blocking' },
  { value: 'relates_to', label: 'Related to' }, { value: 'duplicate_of', label: 'Duplicate of' },
]
const adding = ref(false)
const kind = ref<AddKind>('blocked_by')
const pickerOpen = ref(false)
// Any task I can see (all accessible projects), searchable by key and title.
const candidates = computed(() => data.value.tasks
  .filter(t => t.id !== props.task.id && !linkedIds.value.has(t.id))
  .map(t => ({ value: t.id, label: `${taskKey(t, project(t.project_id))} ${t.title}` })))
function start() { adding.value = true; pickerOpen.value = true }
async function pick(relatedId: number) {
  adding.value = false
  await addRelation(props.task.id, relatedId, kind.value)
}
const key = (r: RelatedTask) => taskKey(r.task, project(r.task.project_id))
</script>

<template>
  <section v-if="groups.length || canEdit">
    <div class="mb-2 flex items-center justify-between">
      <p class="section-label">Relations</p>
      <button v-if="canEdit && !adding" type="button" class="flex items-center gap-1 text-[11px] text-faint hover:text-foreground" @click="start"><Plus class="size-3" /> Add</button>
    </div>
    <div v-if="adding" class="mb-2 flex items-center gap-1.5">
      <OptionPicker v-model="kind" :options="KINDS" placeholder="Relation…">
        <button type="button" class="chip">{{ KINDS.find(k => k.value === kind)?.label }}</button>
      </OptionPicker>
      <OptionPicker v-model:open="pickerOpen" :model-value="null" :options="candidates" placeholder="Search tasks by key or title…" width="w-80" @change="v => typeof v === 'number' && pick(v)">
        <button type="button" class="chip text-muted-foreground">Pick a task…</button>
      </OptionPicker>
      <button type="button" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" title="Cancel" @click="adding = false"><X class="size-3.5" /></button>
    </div>
    <div v-if="groups.length" class="space-y-2">
      <div v-for="g in groups" :key="g.key">
        <p class="mb-1 text-[11px] font-medium" :class="g.key === 'blockedBy' && g.items.some(i => !isClosed(i.task.status)) ? 'text-destructive' : 'text-faint'">{{ g.label }}</p>
        <div class="divide-y rounded-md border">
          <div v-for="r in g.items" :key="r.relation.id" class="group flex h-9 items-center gap-2 px-2 hover:bg-hover">
            <StatusIcon :status="r.task.status" :state-id="r.task.state_id" />
            <span class="task-key">{{ key(r) }}</span>
            <button type="button" class="min-w-0 flex-1 truncate text-left text-[13px]" :class="isClosed(r.task.status) && 'text-muted-foreground line-through'" @click="emit('open', r.task.id)">{{ r.task.title }}</button>
            <button v-if="canEdit" type="button" class="grid size-6 place-items-center rounded text-faint opacity-0 hover:bg-accent hover:text-foreground group-hover:opacity-100" title="Remove relation" @click="removeRelation(r.relation.id)"><X class="size-3.5" /></button>
          </div>
        </div>
      </div>
    </div>
    <p v-else-if="!adding" class="rounded-md border px-2 py-2.5 text-xs text-faint">No relations</p>
  </section>
</template>
