<script setup lang="ts">
import { computed } from 'vue'
import { AlertTriangle } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { pendingConfirm, settleConfirm } from '@/lib/confirm'

const open = computed({ get: () => pendingConfirm.value !== null, set: v => { if (!v) settleConfirm(false) } })
</script>

<template>
  <Dialog v-model:open="open">
    <!-- Outside interactions are ignored: menus that opened the dialog return focus to their trigger while
         closing, which would otherwise dismiss it instantly. Esc / buttons close it. -->
    <DialogContent class="max-w-[420px] gap-0 p-0 shadow-pop sm:max-w-[420px]" :show-close-button="false" @interact-outside.prevent @focus-outside.prevent>
      <div class="flex gap-3 p-5">
        <span v-if="pendingConfirm?.destructive" class="grid size-8 shrink-0 place-items-center rounded-full bg-destructive/15 text-destructive"><AlertTriangle class="size-4" /></span>
        <div class="min-w-0 space-y-1.5">
          <DialogTitle class="text-[15px] font-semibold leading-snug">{{ pendingConfirm?.title }}</DialogTitle>
          <DialogDescription class="text-[13px] text-muted-foreground" :class="!pendingConfirm?.description && 'sr-only'">
            {{ pendingConfirm?.description || 'Please confirm this action.' }}
          </DialogDescription>
        </div>
      </div>
      <div class="flex justify-end gap-2 border-t bg-muted/40 px-5 py-3">
        <Button variant="ghost" size="sm" @click="settleConfirm(false)">{{ pendingConfirm?.cancelLabel ?? 'Cancel' }}</Button>
        <Button size="sm" :variant="pendingConfirm?.destructive ? 'destructive' : 'default'" autofocus @click="settleConfirm(true)">
          {{ pendingConfirm?.confirmLabel ?? 'Confirm' }}
        </Button>
      </div>
    </DialogContent>
  </Dialog>
</template>
