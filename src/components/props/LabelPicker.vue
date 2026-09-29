<script setup lang="ts">
import { computed } from 'vue'
import { Plus, Tag } from '@lucide/vue'
import { PALETTE } from '@/lib/meta'
import { canEdit, createLabel, data, label } from '@/stores/workspace'
import OptionPicker from './OptionPicker.vue'

const props = withDefaults(defineProps<{ modelValue: number[]; disabled?: boolean; compact?: boolean }>(), {})
const emit = defineEmits<{ 'update:modelValue': [value: number[]] }>()
const options = computed(() => data.value.labels.map(l => ({ value: l.id, label: l.name, color: l.color })))
const selected = computed(() => props.modelValue.map(id => label(id)).filter(l => !!l))

async function create(name: string, close: () => void) {
  const created = await createLabel(name.trim(), PALETTE[data.value.labels.length % PALETTE.length])
  if (created) emit('update:modelValue', [...props.modelValue, created.id])
  close()
}
</script>

<template>
  <OptionPicker :model-value="modelValue" :options="options" multiple placeholder="Add labels…" :disabled="disabled" @change="emit('update:modelValue', $event as number[])">
    <button type="button" :class="['chip', selected.length ? '' : compact ? 'chip-ghost px-1.5' : '']" :disabled="disabled">
      <template v-if="selected.length">
        <span v-for="l in selected.slice(0, compact ? 2 : 6)" :key="l!.id" class="inline-flex items-center gap-1 text-foreground">
          <span class="size-2 rounded-full" :style="{ background: l!.color }" />{{ l!.name }}
        </span>
        <span v-if="compact && selected.length > 2" class="text-faint">+{{ selected.length - 2 }}</span>
      </template>
      <template v-else><Tag class="size-3.5" /><span v-if="!compact">Labels</span></template>
    </button>
    <template #footer="{ query, close }">
      <button v-if="canEdit && query.trim() && !data.labels.some(l => l.name.toLowerCase() === query.trim().toLowerCase())"
        type="button" class="menu-item m-1 w-auto border-t text-muted-foreground" @click="create(query, close)">
        <Plus class="size-3.5" /> Create label “{{ query.trim() }}”
      </button>
    </template>
  </OptionPicker>
</template>
