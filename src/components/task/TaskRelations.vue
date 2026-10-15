<script setup lang="ts">
import { computed, ref } from 'vue'
import { CornerDownRight, CornerLeftUp, ExternalLink, Plus, Unlink, X } from '@lucide/vue'
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuLabel, ContextMenuSeparator, ContextMenuTrigger } from '@/components/ui/context-menu'
import OptionPicker from '@/components/props/OptionPicker.vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { isClosed, taskKey } from '@/lib/meta'
import { nestBlocker } from '@/lib/reparent'
import type { RelationKind, Task } from '@/lib/types'
import { addRelation, relationGroups, removeRelation, type RelatedTask } from '@/stores/states'
import { makeSubtask } from '@/stores/transfer'
import { canEditTask, data, project, taskById } from '@/stores/workspace'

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
  .filter(t => t.id !== props.task.id && t.id > 0 && !linkedIds.value.has(t.id)) // no placeholders (optimistic creates)
  .map(t => ({ value: t.id, label: `${taskKey(t, project(t.project_id))} ${t.title}` })))
function start() { adding.value = true; pickerOpen.value = true }
async function pick(relatedId: number) {
  adding.value = false
  await addRelation(props.task.id, relatedId, kind.value)
}
const key = (r: RelatedTask) => taskKey(r.task, project(r.task.project_id))
// Right-click: turn the relation into a parent/sub-task link, either way round (stores/transfer.ts `makeSubtask`).
const canNest = (childId: number, parentId: number) => !nestBlocker(taskById.value, childId, parentId)
</script>

<template>
  <section v-if="groups.length || canEdit">
    <div class="flex items-center justify-between" :class="(groups.length > 0 || adding) && 'mb-2'">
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
          <ContextMenu v-for="r in g.items" :key="r.relation.id">
            <ContextMenuTrigger as-child>
              <div class="group flex h-9 items-center gap-2 px-2 hover:bg-hover data-[state=open]:bg-hover">
                <StatusIcon :status="r.task.status" :state-id="r.task.state_id" />
                <span class="task-key">{{ key(r) }}</span>
                <button type="button" class="min-w-0 flex-1 truncate text-left text-[13px]" :class="isClosed(r.task.status) && 'text-muted-foreground line-through'" @click="emit('open', r.task.id)">{{ r.task.title }}</button>
                <button v-if="canEdit" type="button" class="grid size-6 place-items-center rounded text-faint opacity-0 hover:bg-accent hover:text-foreground group-hover:opacity-100" title="Remove relation" @click="removeRelation(r.relation.id)"><X class="size-3.5" /></button>
              </div>
            </ContextMenuTrigger>
            <ContextMenuContent class="w-72">
              <ContextMenuItem @select="emit('open', r.task.id)"><ExternalLink class="size-3.5" /> Open {{ key(r) }}</ContextMenuItem>
              <template v-if="canEdit">
                <ContextMenuSeparator />
                <ContextMenuLabel v-if="r.task.project_id !== task.project_id" class="text-[11px] font-normal leading-snug text-faint">
                  Sub-tasks must be in the same project as their parent
                </ContextMenuLabel>
                <template v-else>
                  <ContextMenuItem v-if="canNest(r.task.id, task.id) && canEditTask(r.task)" @select="makeSubtask(r.task.id, task.id)">
                    <CornerDownRight class="size-3.5" /> <span class="truncate">Make <span class="font-mono">{{ key(r) }}</span> a sub-task of this task</span>
                  </ContextMenuItem>
                  <ContextMenuItem v-if="canNest(task.id, r.task.id)" @select="makeSubtask(task.id, r.task.id)">
                    <CornerLeftUp class="size-3.5" /> <span class="truncate">Make this task a sub-task of <span class="font-mono">{{ key(r) }}</span></span>
                  </ContextMenuItem>
                </template>
                <ContextMenuSeparator />
                <ContextMenuItem variant="destructive" @select="removeRelation(r.relation.id)"><Unlink class="size-3.5" /> Remove relation</ContextMenuItem>
              </template>
            </ContextMenuContent>
          </ContextMenu>
        </div>
      </div>
    </div>
  </section>
</template>
