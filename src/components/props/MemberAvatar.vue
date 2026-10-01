<script setup lang="ts">
import { computed } from 'vue'
import { Bot, UserRound } from '@lucide/vue'
import type { Member } from '@/lib/types'
import { initials } from '@/lib/meta'
import { onlineIds } from '@/stores/realtime'

/** `presence`: show a small green dot while the member is online (realtime presence); `'dim'` fades
 *  offline members instead (avatar stacks, where dots pile up). */
/** `showStatus`: availability dot from the member's profile status (away = amber ring, busy = red);
 *  wins over the presence dot. The tooltip always includes the status text. */
const props = withDefaults(defineProps<{ member?: Member | null; size?: number; presence?: boolean | 'dim'; showStatus?: boolean }>(), { size: 20, presence: false, showStatus: false })
const online = computed(() => props.presence && !!props.member && onlineIds.value.has(props.member.id))
const status = computed(() => (props.member?.status === 'away' || props.member?.status === 'busy' ? props.member.status : null))
const statusDot = computed(() => (props.showStatus ? status.value : null))
const title = computed(() => {
  const m = props.member
  if (!m) return 'Unassigned'
  const extra = [online.value && 'online', status.value && (status.value === 'away' ? 'Away' : 'Busy'), m.status_text].filter(Boolean).join(' · ')
  const name = m.agent ? `${m.name} (agent)` : m.name
  return extra ? `${name} · ${extra}` : name
})
</script>

<template>
  <span v-if="member" class="relative inline-grid shrink-0 place-items-center rounded-full font-semibold text-white select-none transition-[filter]"
    :class="{ 'grayscale brightness-[.55]': presence === 'dim' && !online }"
    :style="{ width: `${size}px`, height: `${size}px`, background: member.color, fontSize: `${Math.max(8, size * .42)}px` }" :title="title">
    <Bot v-if="member.agent" :size="Math.round(size * .62)" :stroke-width="2.25" />
    <template v-else>{{ initials(member.name) }}</template>
    <span v-if="statusDot" class="absolute -right-0.5 -bottom-0.5 rounded-full ring-2 ring-background"
      :class="statusDot === 'busy' ? 'bg-red-500' : 'border-2 border-amber-400 bg-background'"
      :style="{ width: `${Math.max(6, Math.round(size * .36))}px`, height: `${Math.max(6, Math.round(size * .36))}px` }" />
    <span v-else-if="online && presence !== 'dim'" class="absolute -right-0.5 -bottom-0.5 rounded-full bg-emerald-500 ring-2 ring-background"
      :style="{ width: `${Math.max(6, Math.round(size * .32))}px`, height: `${Math.max(6, Math.round(size * .32))}px` }" />
  </span>
  <span v-else class="inline-grid shrink-0 place-items-center rounded-full border border-dashed border-faint text-faint"
    :style="{ width: `${size}px`, height: `${size}px` }" title="Unassigned">
    <UserRound :size="size * .6" />
  </span>
</template>
