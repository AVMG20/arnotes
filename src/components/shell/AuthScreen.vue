<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { ArrowRight, Loader2 } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { get } from '@/lib/api'
import { register, signIn } from '@/stores/workspace'
import Logo from './Logo.vue'

defineProps<{ inviteGroup?: string | null }>()
const mode = ref<'login' | 'register'>('login')
const name = ref('')
const email = ref('')
const password = ref('')
const busy = ref(false)
const error = ref('')
// Sign-up is offered when the instance allows it, or when the visitor holds an invite.
const signupEnabled = ref(true)
// Demo instance (ARNOTES_DEMO=1): wiped + reseeded on every deploy, so the fixed demo accounts are
// safe to surface directly.
const demoEnabled = ref(false)
onMounted(async () => {
  try {
    const config = await get<{ signup_enabled: boolean; demo: boolean }>('/auth/config')
    signupEnabled.value = config.signup_enabled
    demoEnabled.value = config.demo
  } catch { /* keep defaults */ }
})

async function submit() {
  busy.value = true; error.value = ''
  try {
    if (mode.value === 'login') await signIn(email.value.trim(), password.value)
    else await register(name.value.trim(), email.value.trim(), password.value)
  } catch (e) { error.value = (e as Error).message }
  finally { busy.value = false }
}
function demoFill(as: 'member' | 'client') {
  mode.value = 'login'
  email.value = as === 'member' ? 'olivia@arnotes.team' : 'client@arnotes.team'
  password.value = 'arnotes-demo'
  void submit()
}
</script>

<template>
  <div class="relative grid min-h-full place-items-center overflow-hidden bg-sidebar px-4 py-10">
    <!-- Bold backdrop: a hard-edged accent slab + faint grid, no pastel gradients. -->
    <div class="pointer-events-none absolute inset-0 opacity-[.07] [background-image:linear-gradient(var(--foreground)_1px,transparent_1px),linear-gradient(90deg,var(--foreground)_1px,transparent_1px)] [background-size:48px_48px]" />
    <!-- Cheap radial-gradient accent instead of a blurred blob — CSS blur filters stall rendering. -->
    <div class="pointer-events-none absolute -top-40 -right-40 size-[520px] rounded-[80px] opacity-20 [background:radial-gradient(closest-side,var(--primary),transparent)]" />

    <form class="relative w-full max-w-[360px]" @submit.prevent="submit">
      <div class="mb-8 flex items-center gap-2.5">
        <Logo :size="28" />
        <span class="text-lg font-bold tracking-tight">arnotes</span>
      </div>
      <h1 class="text-2xl font-semibold tracking-tight">{{ mode === 'login' ? 'Sign in' : 'Create your account' }}</h1>
      <p v-if="inviteGroup" class="mt-1 text-muted-foreground">to join <strong class="text-foreground">{{ inviteGroup }}</strong></p>

      <div class="mt-6 space-y-3">
        <div v-if="mode === 'register'" class="space-y-1.5">
          <Label for="name">Name</Label>
          <Input id="name" v-model="name" autocomplete="name" required />
        </div>
        <div class="space-y-1.5">
          <Label for="email">Email</Label>
          <Input id="email" v-model="email" type="email" autocomplete="username" required />
        </div>
        <div class="space-y-1.5">
          <Label for="password">Password</Label>
          <Input id="password" v-model="password" type="password" :autocomplete="mode === 'login' ? 'current-password' : 'new-password'" required minlength="8" />
        </div>
        <p v-if="error" class="rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive" role="alert">{{ error }}</p>
        <Button type="submit" class="h-10 w-full font-semibold" :disabled="busy">
          <Loader2 v-if="busy" class="animate-spin" />
          {{ mode === 'login' ? 'Continue' : 'Create account' }} <ArrowRight v-if="!busy" />
        </Button>
      </div>

      <p v-if="signupEnabled || inviteGroup || mode === 'register'" class="mt-4 text-center text-xs text-muted-foreground">
        {{ mode === 'login' ? 'New here?' : 'Already have an account?' }}
        <button type="button" class="font-medium text-foreground underline-offset-2 hover:underline" @click="mode = mode === 'login' ? 'register' : 'login'; error = ''">
          {{ mode === 'login' ? 'Create an account' : 'Sign in' }}
        </button>
      </p>

      <p v-if="demoEnabled" class="mt-4 text-center text-xs text-muted-foreground">
        Preview the demo as
        <button type="button" class="font-medium text-foreground underline-offset-2 hover:underline" @click="demoFill('member')">Team member</button>
        ·
        <button type="button" class="font-medium text-foreground underline-offset-2 hover:underline" @click="demoFill('client')">Client</button>
      </p>
    </form>
  </div>
</template>
