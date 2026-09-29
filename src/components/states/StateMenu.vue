<script setup lang="ts">
import { computed, ref } from 'vue'
import { ArrowLeft, ArrowRight, Check, MoreHorizontal, Palette, Pencil, Shapes, Trash2 } from '@lucide/vue'
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuSub, DropdownMenuSubContent,
  DropdownMenuSubTrigger, DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import StatusIcon from '@/components/props/StatusIcon.vue'
import { PALETTE, STATE_CATEGORIES } from '@/lib/meta'
import type { ProjectState } from '@/lib/types'
import { moveState, statesFor, updateState } from '@/stores/states'
import StateDeleteDialog from './StateDeleteDialog.vue'

/**
 * "…" menu on a Board column / List group header for a workflow state (project admins only):
 * rename (inline, via the `rename` event), colour, category, move left/right, delete.
 */
const props = withDefaults(defineProps<{ state: ProjectState; vertical?: boolean }>(), {})
const emit = defineEmits<{ rename: [] }>()
const list = computed(() => statesFor(props.state.project_id))
const index = computed(() => list.value.findIndex(s => s.id === props.state.id))
const colors = computed(() => (PALETTE.includes(props.state.color) ? PALETTE : [props.state.color, ...PALETTE]))
const deleting = ref<ProjectState | null>(null)
// Deferred a frame so the closing menu (focus return / outside click) doesn't cancel what opens next.
const later = (fn: () => void) => setTimeout(fn, 60)
const startRename = () => later(() => emit('rename'))
const startDelete = () => later(() => { deleting.value = props.state })
</script>

<template>
  <DropdownMenu>
    <DropdownMenuTrigger as-child @click.stop>
      <button type="button" class="grid size-6 place-items-center rounded text-faint hover:bg-accent hover:text-foreground" title="State options">
        <MoreHorizontal class="size-3.5" />
      </button>
    </DropdownMenuTrigger>
    <DropdownMenuContent align="start" class="w-48" @click.stop @close-auto-focus.prevent>
      <DropdownMenuItem class="h-7 text-[13px]" @select="startRename"><Pencil class="size-3.5" /> Rename</DropdownMenuItem>
      <DropdownMenuSub>
        <DropdownMenuSubTrigger class="h-7 gap-2 text-[13px]"><Palette class="size-3.5 text-muted-foreground" /> Color</DropdownMenuSubTrigger>
        <DropdownMenuSubContent class="w-auto p-1.5">
          <div class="grid grid-cols-6 gap-1">
            <button v-for="c in colors" :key="c" type="button" class="grid size-6 place-items-center rounded-md hover:bg-accent" :title="c" @click="updateState(state.id, { color: c })">
              <span class="grid size-4 place-items-center rounded-full" :style="{ background: c }">
                <Check v-if="c === state.color" class="size-3 text-white" />
              </span>
            </button>
          </div>
        </DropdownMenuSubContent>
      </DropdownMenuSub>
      <DropdownMenuSub>
        <DropdownMenuSubTrigger class="h-7 gap-2 text-[13px]"><Shapes class="size-3.5 text-muted-foreground" /> Category</DropdownMenuSubTrigger>
        <DropdownMenuSubContent class="w-44">
          <DropdownMenuItem v-for="c in STATE_CATEGORIES" :key="c.id" class="h-7 text-[13px]" @select="c.id !== state.category && updateState(state.id, { category: c.id })">
            <StatusIcon :category="c.id" :color="state.color" /> <span class="flex-1">{{ c.label }}</span>
            <Check v-if="c.id === state.category" class="size-3.5" />
          </DropdownMenuItem>
        </DropdownMenuSubContent>
      </DropdownMenuSub>
      <DropdownMenuSeparator />
      <DropdownMenuItem class="h-7 text-[13px]" :disabled="index <= 0" @select="moveState(state.id, -1)">
        <ArrowLeft class="size-3.5" :class="vertical && 'rotate-90'" /> {{ vertical ? 'Move up' : 'Move left' }}
      </DropdownMenuItem>
      <DropdownMenuItem class="h-7 text-[13px]" :disabled="index === -1 || index >= list.length - 1" @select="moveState(state.id, 1)">
        <ArrowRight class="size-3.5" :class="vertical && 'rotate-90'" /> {{ vertical ? 'Move down' : 'Move right' }}
      </DropdownMenuItem>
      <DropdownMenuSeparator />
      <DropdownMenuItem variant="destructive" class="h-7 text-[13px]" @select="startDelete"><Trash2 class="size-3.5" /> Delete…</DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>
  <StateDeleteDialog v-model:state="deleting" />
</template>
