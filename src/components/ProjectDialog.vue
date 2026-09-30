<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue'
import { Check, UserPlus } from '@lucide/vue'
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogTitle } from '@/components/ui/dialog'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Textarea } from '@/components/ui/textarea'
import ProjectIcon from '@/components/ProjectIcon.vue'
import IconPicker from '@/components/IconPicker.vue'
import HexColorInput from '@/components/HexColorInput.vue'
import OptionPicker from '@/components/props/OptionPicker.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import type { Project } from '@/lib/types'
import { PALETTE, PROJECT_ICONS } from '@/lib/meta'
import { createProject, data, me, member, updateProject } from '@/stores/workspace'

// Create when `project` is unset, edit in place otherwise. Used by the sidebar (create) and ProjectSettings (edit).
const props = defineProps<{ project?: Project | null }>()
const open = defineModel<boolean>('open', { default: false })

function deriveIdentifier(name: string) {
  const words = name.trim().split(/\s+/).filter(Boolean)
  let id = words.length > 1
    ? words.slice(0, 5).map(w => w[0]).join('')
    : (words[0] ?? '').replace(/[^a-zA-Z0-9]/g, '')
  id = id.toUpperCase().slice(0, 5)
  while (id.length < 2) id += 'X'
  return id
}

const form = reactive({ name: '', description: '', color: PALETTE[0], icon: PROJECT_ICONS[0] as string, identifier: '' })
const identifierTouched = ref(false)
// Project access: people invited on create (editors; Clients become viewers). Workspace Admins always have access.
const invite = ref<number[]>([])
const inviteOptions = computed(() => data.value.members
  .filter(m => m.id !== me.value?.id && m.role !== 'Admin')
  .map(m => ({ value: m.id, label: m.name, hint: m.role === 'Client' ? 'Client · viewer' : undefined })))
const saving = ref(false)

watch(open, value => {
  if (!value) return
  identifierTouched.value = !!props.project
  invite.value = []
  Object.assign(form, props.project
    ? { name: props.project.name, description: props.project.description, color: props.project.color, icon: props.project.icon, identifier: props.project.identifier }
    : { name: '', description: '', color: PALETTE[0], icon: PROJECT_ICONS[0], identifier: '' })
})
watch(() => form.name, name => { if (!identifierTouched.value) form.identifier = deriveIdentifier(name) })
function editIdentifier(value: string) { identifierTouched.value = true; form.identifier = value.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 5) }

const preview = computed(() => ({ icon: form.icon, color: form.color }))
const valid = computed(() => form.name.trim().length > 0 && form.identifier.trim().length >= 2)

async function submit() {
  if (!valid.value || saving.value) return
  saving.value = true
  const input = { name: form.name.trim(), description: form.description.trim(), color: form.color, icon: form.icon, identifier: form.identifier }
  const ok = props.project
    ? await updateProject(props.project.id, { ...input, lead_id: props.project.lead_id })
    : await createProject(input, invite.value)
  saving.value = false
  if (ok) open.value = false
}
</script>

<template>
  <Dialog v-model:open="open">
    <DialogContent class="max-w-sm">
      <DialogTitle class="flex items-center gap-2 text-[14px]">
        <ProjectIcon :project="preview" :size="20" />{{ project ? 'Edit project' : 'New project' }}
      </DialogTitle>
      <DialogDescription class="sr-only">{{ project ? 'Update this project.' : 'Create a new project in this workspace.' }}</DialogDescription>

      <form class="space-y-3.5" @submit.prevent="submit">
        <div class="flex gap-2">
          <div class="flex-1 space-y-1.5">
            <Label class="text-xs text-muted-foreground">Name</Label>
            <Input v-model="form.name" placeholder="Website redesign" maxlength="80" autofocus />
          </div>
          <div class="w-20 space-y-1.5">
            <Label class="text-xs text-muted-foreground">ID</Label>
            <Input :model-value="form.identifier" class="font-mono uppercase" maxlength="5" @update:model-value="editIdentifier(String($event))" />
          </div>
        </div>

        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Description</Label>
          <Textarea v-model="form.description" placeholder="What is this project for? (optional)" class="min-h-16 resize-none text-sm" maxlength="500" />
        </div>

        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Color</Label>
          <div class="flex flex-wrap gap-1.5">
            <button v-for="c in PALETTE" :key="c" type="button" class="grid size-6 place-items-center rounded-full ring-offset-2 ring-offset-background transition"
              :class="form.color === c ? 'ring-2 ring-foreground' : ''" :style="{ background: c }" @click="form.color = c">
              <Check v-if="form.color === c" class="size-3.5" color="#fff" :stroke-width="3" />
            </button>
          </div>
          <HexColorInput v-model="form.color" class="w-32" />
        </div>

        <div class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Icon</Label>
          <IconPicker v-model="form.icon" :color="form.color" />
        </div>

        <div v-if="!project" class="space-y-1.5">
          <Label class="text-xs text-muted-foreground">Invite people</Label>
          <OptionPicker :model-value="invite" :options="inviteOptions" multiple placeholder="Search people…" @change="invite = $event as number[]">
            <button type="button" class="chip w-full justify-start">
              <template v-if="invite.length">
                <MemberAvatar v-for="id in invite.slice(0, 6)" :key="id" :member="member(id)" :size="16" />
                <span class="text-foreground">{{ invite.length }} {{ invite.length === 1 ? 'person' : 'people' }}</span>
              </template>
              <template v-else><UserPlus class="size-3.5" /> Only you and workspace admins</template>
            </button>
            <template #icon="{ option }"><MemberAvatar :member="member(option.value as number)" :size="18" /></template>
          </OptionPicker>
          <p class="text-[11px] text-faint">Others won't see this project until they are given access.</p>
        </div>

        <DialogFooter class="pt-1">
          <Button type="button" variant="ghost" size="sm" @click="open = false">Cancel</Button>
          <Button type="submit" size="sm" :disabled="!valid || saving">{{ project ? 'Save changes' : 'Create project' }}</Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>
</template>
