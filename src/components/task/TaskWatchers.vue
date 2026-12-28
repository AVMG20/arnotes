<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue'
import { Bell, BellOff, UserPlus, X } from '@lucide/vue'
import { toast } from 'vue-sonner'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import { del, get, put } from '@/lib/api'
import type { Member, Task } from '@/lib/types'
import { canEditTask, me, member, memberHasAccess, people } from '@/stores/workspace'
import { onServerEvent } from '@/stores/realtime'

/**
 * Task watchers (server: watchers.rs): bell toggle for me + popover listing everyone watching.
 * Watchers get `commented` / `status_changed` inbox notifications. Creator, assignee, commenters
 * and mentioned people are subscribed automatically; unsubscribing sticks until a new involvement.
 */
const props = defineProps<{ task: Task }>()

const ids = ref<number[]>([])
const loaded = ref(false)
const watching = computed(() => me.value != null && ids.value.includes(me.value.id))
const watchers = computed(() => ids.value.map(id => member(id)).filter((m): m is Member => !!m))
const canManageOthers = computed(() => canEditTask(props.task))
const addOptions = computed(() => people.value
  .filter(m => !ids.value.includes(m.id) && memberHasAccess(m.id, props.task.project_id))
  .map(m => ({ value: m.id, label: m.name })))

let seq = 0
async function load() {
  const s = ++seq
  loaded.value = false
  try {
    const r = await get<{ member_ids: number[] }>(`/tasks/${props.task.id}/watchers`)
    if (s === seq) { ids.value = r.member_ids; loaded.value = true }
  } catch { /* panel still works without the list */ }
}
watch(() => props.task.id, load, { immediate: true })
const off = onServerEvent(m => { if (m.type === 'watchers_changed' && m.task_id === props.task.id && m.member_ids) ids.value = m.member_ids })
onUnmounted(off)

async function set(memberId: number, on: boolean) {
  const taskId = props.task.id
  const before = ids.value
  ids.value = on ? [...before, memberId] : before.filter(id => id !== memberId)
  try {
    const r = on ? await put<{ member_ids: number[] }>(`/tasks/${taskId}/watchers/${memberId}`) : await del(`/tasks/${taskId}/watchers/${memberId}`)
    if (r && taskId === props.task.id) ids.value = r.member_ids // the panel may show another task by now
  } catch (e) { if (taskId === props.task.id) ids.value = before; toast.error(e instanceof Error ? e.message : String(e)) }
}
function toggleMe() {
  if (me.value) set(me.value.id, !watching.value)
}
</script>

<template>
  <div class="flex items-center">
    <button type="button" class="grid size-7 place-items-center rounded-md hover:bg-accent hover:text-foreground"
      :class="watching ? 'text-foreground' : 'text-faint'" :disabled="!loaded"
      :title="watching ? 'Watching — you get notified about comments and status changes (click to unsubscribe)' : 'Not watching (click to get notified)'"
      :aria-pressed="watching" @click="toggleMe">
      <Bell v-if="watching" class="size-4 fill-current" />
      <BellOff v-else class="size-4" />
    </button>
    <Popover>
      <PopoverTrigger as-child>
        <button type="button" class="flex h-7 items-center rounded-md px-1 hover:bg-accent" :title="`${watchers.length} watching`">
          <span v-if="watchers.length" class="flex -space-x-1.5">
            <MemberAvatar v-for="m in watchers.slice(0, 3)" :key="m.id" :member="m" :size="18" class="ring-2 ring-background" />
          </span>
          <span class="ml-1 text-[11px] tabular-nums text-muted-foreground">{{ watchers.length }}</span>
        </button>
      </PopoverTrigger>
      <PopoverContent align="end" class="w-64 p-1.5 shadow-pop">
        <p class="section-label px-1.5 pt-1 pb-1">Watching</p>
        <div v-for="m in watchers" :key="m.id" class="group menu-item hover:bg-accent">
          <MemberAvatar :member="m" :size="18" />
          <span class="min-w-0 flex-1 truncate">{{ m.name }}<span v-if="m.id === me?.id" class="text-faint"> (you)</span></span>
          <button v-if="m.id === me?.id || canManageOthers" type="button" class="grid size-5 place-items-center rounded text-faint opacity-0 hover:text-foreground group-hover:opacity-100"
            :title="m.id === me?.id ? 'Unsubscribe' : `Remove ${m.name}`" @click="set(m.id, false)"><X class="size-3" /></button>
        </div>
        <p v-if="!watchers.length" class="px-2 py-3 text-center text-xs text-faint">Nobody is watching</p>
        <div class="mt-1 border-t pt-1">
          <button v-if="!watching" type="button" class="menu-item text-xs text-muted-foreground" @click="toggleMe"><Bell class="size-3.5" /> Watch this task</button>
          <OptionPicker v-if="canManageOthers && addOptions.length" :options="addOptions" :model-value="null" placeholder="Add watcher…" align="end"
            @update:model-value="v => v != null && set(v as number, true)">
            <button type="button" class="menu-item text-xs text-muted-foreground"><UserPlus class="size-3.5" /> Add watcher…</button>
          </OptionPicker>
        </div>
      </PopoverContent>
    </Popover>
  </div>
</template>
