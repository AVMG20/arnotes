<script setup lang="ts">
import { PROJECT_ICONS } from '@/lib/meta'
import { cn } from '@/lib/utils'
import ProjectIcon from './ProjectIcon.vue'

defineProps<{ color: string }>()
const model = defineModel<string>({ required: true })
</script>

<template>
  <div class="grid grid-cols-[repeat(auto-fill,minmax(32px,1fr))] gap-1">
    <button v-for="i in PROJECT_ICONS" :key="i" type="button" :title="i" @click="model = i"
      :class="cn('grid size-8 place-items-center rounded-md transition-colors hover:bg-accent', model === i && 'bg-accent ring-1 ring-border')">
      <ProjectIcon :project="{ icon: i, color }" :size="17" :muted="model !== i" />
    </button>
  </div>
</template>
