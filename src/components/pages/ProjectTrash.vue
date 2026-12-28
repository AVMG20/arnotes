<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import { RotateCcw, Trash2 } from '@lucide/vue'
import { toast } from 'vue-sonner'
import StatusIcon from '@/components/props/StatusIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { del, get } from '@/lib/api'
import { confirmDialog } from '@/lib/confirm'
import { taskKey, timeAgo } from '@/lib/meta'
import type { TrashItem } from '@/lib/types'
import { canAdminProject, member, project, restoreTasks } from '@/stores/workspace'
import { onServerEvent } from '@/stores/realtime'

/** Project settings → Trash: soft-deleted tasks (server trash.rs), restore (editor+) / delete forever (project admin). */
const props = defineProps<{ projectId: number }>()
const items = ref<TrashItem[]>([])
const loading = ref(true)
const canPurge = computed(() => canAdminProject(props.projectId))
const proj = computed(() => project(props.projectId))

let seq = 0
async function load() {
  const s = ++seq
  try { const r = await get<TrashItem[]>(`/projects/${props.projectId}/trash`); if (s === seq) items.value = r }
  catch (e) { toast.error(e instanceof Error ? e.message : String(e)) }
  finally { if (s === seq) loading.value = false }
}
watch(() => props.projectId, () => { loading.value = true; load() }, { immediate: true })
let timer: ReturnType<typeof setTimeout> | undefined
const off = onServerEvent(m => { if (m.type === 'trash_changed' && m.project_id === props.projectId) { clearTimeout(timer); timer = setTimeout(load, 150) } })
onUnmounted(() => { off(); clearTimeout(timer) })

async function restore(item: TrashItem) {
  items.value = items.value.filter(i => i !== item)
  await restoreTasks([item.task.id])
  void load() // back in the list when that failed
}
async function purge(item: TrashItem) {
  const ok = await confirmDialog({
    title: 'Delete forever?',
    description: `"${item.task.title}"${item.subtasks ? ` and ${item.subtasks} sub-task${item.subtasks === 1 ? '' : 's'}` : ''} will be deleted permanently, with comments and attachments. This can't be undone.`,
    confirmLabel: 'Delete forever',
  })
  if (!ok) return
  items.value = items.value.filter(i => i !== item)
  try { await del(`/tasks/${item.task.id}/permanent`) } catch (e) { toast.error(e instanceof Error ? e.message : String(e)); load() }
}
</script>

<template>
  <div>
    <p class="mb-3 text-xs text-muted-foreground">Deleted tasks stay here for 30 days, then they are removed for good.</p>
    <div class="overflow-hidden rounded-lg border">
      <div v-if="loading" class="py-6 text-center text-xs text-faint">Loading…</div>
      <div v-else-if="!items.length" class="flex items-center justify-center gap-2 py-8 text-xs text-faint"><Trash2 class="size-3.5" /> Trash is empty</div>
      <div v-for="item in items" v-else :key="item.task.id" class="group flex h-9 items-center gap-2.5 border-b px-3 text-[13px] last:border-b-0 hover:bg-hover">
        <StatusIcon :status="item.task.status" />
        <span class="task-key">{{ taskKey(item.task, proj) }}</span>
        <span class="min-w-0 flex-1 truncate">{{ item.task.title }}</span>
        <span v-if="item.subtasks" class="shrink-0 text-[11px] text-faint">+{{ item.subtasks }} sub-task{{ item.subtasks === 1 ? '' : 's' }}</span>
        <span class="flex shrink-0 items-center gap-1 text-[11px] text-faint" :title="item.deleted_at">
          <MemberAvatar :member="member(item.deleted_by)" :size="16" /> {{ timeAgo(item.deleted_at) }}
        </span>
        <button type="button" class="chip h-6 shrink-0" @click="restore(item)"><RotateCcw class="size-3" /> Restore</button>
        <button v-if="canPurge" type="button" class="grid size-6 shrink-0 place-items-center rounded text-faint hover:bg-accent hover:text-destructive" title="Delete forever" @click="purge(item)">
          <Trash2 class="size-3.5" />
        </button>
      </div>
    </div>
  </div>
</template>
