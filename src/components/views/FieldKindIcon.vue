<script setup lang="ts">
import type { Component } from 'vue'
import { Calendar, Check, Hash, Link2, List, ListChecks, Timer, Type, User } from '@lucide/vue'
import type { FieldKind } from '@/lib/types'

const props = withDefaults(defineProps<{ kind: FieldKind; size?: number }>(), { size: 14 })
const map: Record<FieldKind, Component> = { text: Type, number: Hash, duration: Timer, select: List, multi_select: ListChecks, date: Calendar, checkbox: Check, url: Link2, person: User }
const icon = map[props.kind]
</script>

<template>
  <component :is="icon" class="shrink-0 text-faint" :size="size" />
</template>
