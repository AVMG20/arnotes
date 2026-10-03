<script setup lang="ts">
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'

const open = defineModel<boolean>('open', { default: false })
const groups: { title: string; items: [string[], string][] }[] = [
  { title: 'General', items: [[['Ctrl', 'K'], 'Command menu'], [['/'], 'Search'], [['C'], 'New task'], [['['], 'Toggle sidebar'], [['?'], 'Keyboard shortcuts']] },
  { title: 'Navigation', items: [[['G', 'H'], 'Go to Home'], [['G', 'I'], 'Go to Inbox'], [['G', 'N'], 'Go to Notes'], [['G', 'S'], 'Go to Settings']] },
  { title: 'Project views', items: [[['1'], 'List'], [['2'], 'Board'], [['3'], 'Table'], [['4'], 'Calendar'], [['5'], 'Timeline']] },
  { title: 'Lists', items: [[['J'], 'Next task'], [['K'], 'Previous task'], [['Enter'], 'Open task'], [['X'], 'Select task'], [['T'], 'Pin / unpin (hovered or focused task)'], [['Esc'], 'Close / clear selection']] },
  { title: 'Notes', items: [[['C'], 'New note'], [['/'], 'Search notes, #tag to filter'], [['↑', '↓'], 'Previous / next note'], [['Tab'], 'Complete #tag in search']] },
]
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="max-w-[640px] gap-0 p-0 shadow-pop sm:max-w-[640px]">
      <div class="border-b px-5 py-3.5">
        <DialogTitle class="text-sm font-semibold">Keyboard shortcuts</DialogTitle>
        <DialogDescription class="sr-only">All keyboard shortcuts available in Arnotes.</DialogDescription>
      </div>
      <div class="grid gap-x-8 gap-y-5 p-5 sm:grid-cols-2">
        <section v-for="g in groups" :key="g.title">
          <h3 class="section-label mb-2">{{ g.title }}</h3>
          <div v-for="[keys, label] in g.items" :key="label" class="flex h-7 items-center justify-between text-[13px]">
            <span class="text-muted-foreground">{{ label }}</span>
            <span class="flex gap-1"><span v-for="k in keys" :key="k" class="kbd">{{ k }}</span></span>
          </div>
        </section>
      </div>
    </DialogContent>
  </Dialog>
</template>
