<script setup lang="ts">
import { Clock } from '@lucide/vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import type { InboxNotification } from '@/lib/types'
import { eventQuote, eventVerb } from '@/lib/inboxGroups'
import { timeAgo, todayISO } from '@/lib/meta'
import { me, member } from '@/stores/workspace'

/** The individual events behind a grouped Inbox row (shown when its "+N" pill is clicked). */
defineProps<{ items: InboxNotification[] }>()
const today = todayISO()

/** Snippet split so "@Me" can be highlighted. */
function quoteParts(text: string) {
  const handle = me.value ? `@${me.value.name}` : ''
  if (!handle || !text.includes(handle)) return [{ text, me: false }]
  return text.split(handle).flatMap((part, i) => (i ? [{ text: handle, me: true }, { text: part, me: false }] : [{ text: part, me: false }]))
}
</script>

<template>
  <ul class="mb-1 ml-[34px] mr-2 max-w-3xl border-l pl-3">
    <li v-for="n in items" :key="n.id" class="flex gap-2 py-1">
      <span v-if="n.kind === 'due_soon' || !member(n.actor_id)" class="grid size-4 shrink-0 place-items-center rounded-full bg-muted text-muted-foreground"><Clock class="size-2.5" /></span>
      <MemberAvatar v-else :member="member(n.actor_id)" :size="16" class="shrink-0" />
      <div class="min-w-0 flex-1">
        <p class="flex items-baseline gap-1.5 text-xs leading-4">
          <span class="min-w-0 truncate">
            <template v-if="n.kind !== 'due_soon'"><span class="font-medium">{{ member(n.actor_id)?.name ?? 'Someone' }}</span>{{ ' ' }}</template>
            <span class="text-muted-foreground">{{ eventVerb(n, today) }}</span>
            <span v-if="!n.read_at" class="ml-1.5 inline-block size-1.5 rounded-full bg-primary align-middle" aria-label="Unread" />
          </span>
          <span class="ml-auto shrink-0 text-[11px] tabular-nums text-faint">{{ timeAgo(n.created_at) }}</span>
        </p>
        <p v-if="eventQuote(n)" class="mt-0.5 line-clamp-2 text-xs leading-[1.45] text-faint">
          <template v-for="(part, i) in quoteParts(eventQuote(n))" :key="i"><span v-if="part.me" class="rounded-sm bg-primary/15 px-0.5 font-medium text-primary">{{ part.text }}</span><template v-else>{{ part.text }}</template></template>
        </p>
        <p v-else-if="n.kind === 'status_changed' && n.snippet" class="mt-0.5 text-[11px] text-faint">{{ n.snippet }}</p>
      </div>
    </li>
  </ul>
</template>
