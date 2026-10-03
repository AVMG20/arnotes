<script setup lang="ts">
import { computed, inject } from 'vue'
import NotificationRow from '@/components/inbox/NotificationRow.vue'
import NotificationEvents from '@/components/inbox/NotificationEvents.vue'
import InboxContextMenu from '@/components/inbox/InboxContextMenu.vue'
import type { InboxNotification } from '@/lib/types'
import type { TaskGroup } from '@/lib/inboxGroups'
import { reveal } from '@/lib/motion'
import { inboxListState } from './listState'

/** One Inbox list row (context menu + row + its expanded events); a single root element for InboxPage's TransitionGroup. */
const props = defineProps<{ group: TaskGroup<InboxNotification> }>()
defineEmits<{ open: []; toggleRead: []; toggleArchive: []; toggleEvents: []; snooze: [until: Date]; quickSnooze: []; pickDate: []; unsnooze: [] }>()
const state = inject(inboxListState)!
const selected = computed(() => state.selected.value === props.group.key)
const expanded = computed(() => state.expanded.value.has(props.group.key))
</script>

<template>
  <div>
    <InboxContextMenu :group="group" @open="$emit('open')" @toggle-read="$emit('toggleRead')" @toggle-archive="$emit('toggleArchive')"
      @snooze="until => $emit('snooze', until)" @pick-date="$emit('pickDate')" @unsnooze="$emit('unsnooze')">
      <NotificationRow :data-inbox-task="group.key" :group="group" :selected="selected" :expanded="expanded"
        @open="$emit('open')" @toggle-read="$emit('toggleRead')" @toggle-archive="$emit('toggleArchive')" @toggle-events="$emit('toggleEvents')"
        @snooze="$emit('quickSnooze')" />
    </InboxContextMenu>
    <Transition :css="false" @enter="reveal.onEnter" @leave="reveal.onLeave">
      <NotificationEvents v-if="expanded" :items="group.items" />
    </Transition>
  </div>
</template>
