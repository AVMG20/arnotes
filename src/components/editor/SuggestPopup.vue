<script setup lang="ts">
// The list under `@`, `/` and `#` while typing. Keyboard handling lives in the suggestion plugin
// (RichEditor); this only renders and reports clicks/hover.
import { nextTick, ref, watch } from 'vue'
import { Hash, Plus } from '@lucide/vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import { me } from '@/stores/workspace'
import type { SuggestPopupState } from './types'

const props = defineProps<{ popup: SuggestPopupState }>()
const emit = defineEmits<{ choose: [index: number]; hover: [index: number] }>()

const list = ref<HTMLElement>()
watch(() => props.popup.index, index => nextTick(() => {
  list.value?.querySelector<HTMLElement>(`[data-index="${index}"]`)?.scrollIntoView({ block: 'nearest' })
}))
const empty = { mention: 'No matching people', slash: 'No matching blocks', tag: 'Type to create a tag' }
const title = { mention: 'People', slash: 'Blocks', tag: 'Tags' }
</script>

<template>
  <div ref="list" class="absolute z-50 max-h-72 w-64 overflow-y-auto rounded-lg border bg-popover p-1 text-[13px] text-popover-foreground shadow-pop"
    :style="popup.style" role="listbox" :aria-label="title[popup.kind]" data-rich-popup @mousedown.prevent>
    <div v-if="!popup.items.length" class="px-2 py-1.5 text-xs text-faint">{{ empty[popup.kind] }}</div>
    <template v-for="(item, i) in popup.items" :key="item.id">
      <div v-if="item.group && item.group !== popup.items[i - 1]?.group" class="px-2 pt-1.5 pb-1 text-[11px] font-medium text-faint">{{ item.group }}</div>
      <button type="button" role="option" :data-index="i" :aria-selected="i === popup.index"
        class="flex h-8 w-full items-center gap-2 rounded-md px-2 text-left" :class="i === popup.index ? 'bg-accent text-foreground' : ''"
        @mouseenter="emit('hover', i)" @click="emit('choose', i)">
        <MemberAvatar v-if="item.member" :member="item.member" :size="18" />
        <component :is="item.icon" v-else-if="item.icon" class="size-4 shrink-0 text-muted-foreground" />
        <Plus v-else-if="popup.kind === 'tag' && item.id.startsWith('new:')" class="size-3.5 shrink-0 text-muted-foreground" />
        <Hash v-else-if="popup.kind === 'tag'" class="size-3.5 shrink-0 text-muted-foreground" />
        <span class="min-w-0 flex-1 truncate">{{ item.label }}</span>
        <span v-if="item.member && item.member.id === me?.id" class="text-[11px] text-faint">you</span>
        <span v-else-if="item.hint" class="font-mono text-[11px] text-faint">{{ item.hint }}</span>
      </button>
    </template>
  </div>
</template>
