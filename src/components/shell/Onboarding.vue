<script setup lang="ts">
import { ref } from 'vue'
import { ArrowRight, LogOut } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { createGroup, me, signOut } from '@/stores/workspace'
import Logo from './Logo.vue'

const name = ref('')
const busy = ref(false)
async function submit() {
  if (!name.value.trim() || busy.value) return
  busy.value = true
  await createGroup(name.value.trim())
  busy.value = false
}
</script>

<template>
  <div class="grid min-h-full place-items-center bg-sidebar px-4">
    <form class="w-full max-w-[380px]" @submit.prevent="submit">
      <Logo :size="28" />
      <h1 class="mt-6 text-2xl font-semibold tracking-tight">Create a workspace</h1>
      <p class="mt-1 text-muted-foreground">Hi {{ me?.name.split(' ')[0] }} — name the place where your team's projects live. Got an invite? Open its link instead.</p>
      <Input v-model="name" class="mt-6 h-10" placeholder="Acme Inc." autofocus maxlength="100" />
      <Button type="submit" class="mt-3 h-10 w-full font-semibold" :disabled="busy || !name.trim()">Create workspace <ArrowRight /></Button>
      <button type="button" class="mt-6 inline-flex items-center gap-1.5 text-xs text-muted-foreground hover:text-foreground" @click="signOut"><LogOut class="size-3.5" /> Sign out</button>
    </form>
  </div>
</template>
