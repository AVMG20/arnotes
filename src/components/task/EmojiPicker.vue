<script setup lang="ts">
import { ref } from 'vue'
import { Popover, PopoverContent, PopoverTrigger } from '@/components/ui/popover'

/** Small emoji picker for comment reactions: 6 quick picks + ~30 common emoji. Trigger = default slot. */
defineProps<{ align?: 'start' | 'center' | 'end' }>()
const emit = defineEmits<{ pick: [emoji: string] }>()
const open = ref(false)

const QUICK = ['👍', '❤️', '🎉', '😄', '👀', '🚀']
const MORE = [
  '👎', '🙏', '👏', '🙌', '💪', '🤝', '🔥', '✨',
  '✅', '❌', '💯', '⭐', '😂', '😅', '😍', '🤔',
  '😮', '😢', '😡', '🤯', '💡', '⚠️', '🐛', '📌',
  '⏰', '☕', '🍕', '🎯', '🥳', '👌', '🤷', '💬',
]
function pick(e: string) { emit('pick', e); open.value = false }
</script>

<template>
  <Popover v-model:open="open">
    <PopoverTrigger as-child><slot /></PopoverTrigger>
    <PopoverContent :align="align ?? 'start'" class="w-auto p-1.5 shadow-pop" @open-auto-focus.prevent>
      <div class="flex gap-0.5 border-b pb-1.5">
        <button v-for="e in QUICK" :key="e" type="button" class="grid size-8 place-items-center rounded-md text-lg transition-transform hover:scale-110 hover:bg-accent" :title="`React with ${e}`" @click="pick(e)">{{ e }}</button>
      </div>
      <div class="grid grid-cols-8 gap-0.5 pt-1.5">
        <button v-for="e in MORE" :key="e" type="button" class="grid size-7 place-items-center rounded-md text-base hover:bg-accent" :title="`React with ${e}`" @click="pick(e)">{{ e }}</button>
      </div>
    </PopoverContent>
  </Popover>
</template>
