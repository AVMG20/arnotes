<script setup lang="ts">
import { computed } from 'vue'
import { AlarmClock, AlarmClockOff, Archive, ArchiveRestore, CalendarDays, Check, ExternalLink, MailOpen } from '@lucide/vue'
import {
  ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuShortcut,
  ContextMenuSub, ContextMenuSubContent, ContextMenuSubTrigger, ContextMenuTrigger,
} from '@/components/ui/context-menu'
import type { InboxNotification } from '@/lib/types'
import type { TaskGroup } from '@/lib/inboxGroups'
import { snoozeLabel, snoozeUntil, type SnoozePreset } from '@/lib/snooze'

/** Right-click on an Inbox row: open, snooze (presets / pick a date), read/unread, archive. Acts on the whole row (all its notifications). */
const props = defineProps<{ group: TaskGroup<InboxNotification> }>()
const emit = defineEmits<{ open: []; toggleRead: []; toggleArchive: []; snooze: [until: Date]; pickDate: []; unsnooze: [] }>()

const PRESETS: { id: SnoozePreset; label: string }[] = [{ id: 'later', label: 'Later today' }, { id: 'tomorrow', label: 'Tomorrow' }, { id: 'next_week', label: 'Next week' }]
const snoozed = computed(() => !!props.group.latest.snoozed_until)
const archived = computed(() => !!props.group.latest.archived_at)
</script>

<template>
  <ContextMenu>
    <ContextMenuTrigger as-child><slot /></ContextMenuTrigger>
    <ContextMenuContent class="w-56">
      <ContextMenuItem @select="emit('open')"><ExternalLink class="size-3.5" /> {{ group.taskId == null ? 'Open note' : 'Open task' }}<ContextMenuShortcut>↵</ContextMenuShortcut></ContextMenuItem>
      <ContextMenuSeparator />
      <ContextMenuSub>
        <ContextMenuSubTrigger><AlarmClock class="size-3.5" /> Snooze</ContextMenuSubTrigger>
        <ContextMenuSubContent class="w-56">
          <ContextMenuItem v-for="p in PRESETS" :key="p.id" @select="emit('snooze', snoozeUntil(p.id))">
            {{ p.label }}<span class="ml-auto text-[11px] tabular-nums text-faint">{{ snoozeLabel(snoozeUntil(p.id)) }}</span>
          </ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem @select="emit('pickDate')"><CalendarDays class="size-3.5" /> Pick a date…</ContextMenuItem>
        </ContextMenuSubContent>
      </ContextMenuSub>
      <ContextMenuItem v-if="snoozed" @select="emit('unsnooze')"><AlarmClockOff class="size-3.5" /> Unsnooze</ContextMenuItem>
      <ContextMenuItem @select="emit('toggleRead')">
        <Check v-if="group.unread" class="size-3.5" /><MailOpen v-else class="size-3.5" />
        {{ group.unread ? 'Mark read' : 'Mark unread' }}<ContextMenuShortcut>R</ContextMenuShortcut>
      </ContextMenuItem>
      <ContextMenuItem @select="emit('toggleArchive')">
        <ArchiveRestore v-if="archived" class="size-3.5" /><Archive v-else class="size-3.5" />
        {{ archived ? 'Unarchive' : 'Archive' }}<ContextMenuShortcut>E</ContextMenuShortcut>
      </ContextMenuItem>
    </ContextMenuContent>
  </ContextMenu>
</template>
