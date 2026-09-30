<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { toast } from 'vue-sonner'
import { Check, LogOut, Monitor, Moon, ShieldCheck, Sun, X } from '@lucide/vue'
import { Button } from '@/components/ui/button'
import WorkspaceSelect from '@/components/WorkspaceSelect.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import McpTokens from '@/components/pages/McpTokens.vue'
import { put } from '@/lib/api'
import type { Member, MemberStatus } from '@/lib/types'
import { PALETTE } from '@/lib/meta'
import { cn } from '@/lib/utils'
import { data, instanceAdmin, me, navigate, queueRefresh, signOut, themeMode } from '@/stores/workspace'
import { desktopEnabled, desktopPermission, refreshDesktopPermission, setDesktopNotifications } from '@/stores/inboxAlerts'
import { desktopNotificationsSupported } from '@/lib/desktopNotify'
import { Switch } from '@/components/ui/switch'
import type { ThemeMode } from '@/lib/theme'

const THEMES: { id: ThemeMode; label: string; icon: typeof Sun }[] = [
  { id: 'light', label: 'Light', icon: Sun },
  { id: 'dark', label: 'Dark', icon: Moon },
  { id: 'system', label: 'System', icon: Monitor },
]

/*
 * Personal settings: name, avatar colour, availability status, password, theme, shortcuts.
 * Backend: GET/PUT /me, PUT /me/password (profile.rs).
 */
type ProfilePatch = Partial<Pick<Member, 'name' | 'color' | 'status' | 'status_text' | 'status_until'>>
const saving = ref(false)

async function save(patch: ProfilePatch, message?: string) {
  saving.value = true
  try {
    const updated = await put<Member>('/me', patch)
    if (me.value) me.value = { ...me.value, ...updated, role: me.value.role }
    // Reflect immediately in the workspace member list (the member_changed event refetches too).
    data.value = { ...data.value, members: data.value.members.map(m => (m.id === updated.id ? { ...m, ...updated, role: m.role } : m)) }
    queueRefresh(300)
    if (message) toast.success(message)
    return true
  } catch (e) { toast.error(e instanceof Error ? e.message : String(e)); return false } finally { saving.value = false }
}

// ---------- identity ----------
const nameDraft = ref(me.value?.name ?? '')
watch(() => me.value?.name, v => { nameDraft.value = v ?? '' })
function saveName() {
  const name = nameDraft.value.trim()
  if (!name) { nameDraft.value = me.value?.name ?? ''; return }
  if (name !== me.value?.name) save({ name }, 'Name updated')
}
const preview = computed<Member | null>(() => (me.value ? { ...me.value, name: nameDraft.value.trim() || me.value.name } : null))

// ---------- status ----------
const STATUS_OPTIONS: { id: MemberStatus; label: string; hint: string }[] = [
  { id: 'active', label: 'Active', hint: 'Available' },
  { id: 'away', label: 'Away', hint: 'Out of office, on leave' },
  { id: 'busy', label: 'Busy', hint: 'Heads down, slow to reply' },
]
const PRESETS: { text: string; status: MemberStatus; clear: ClearAfter }[] = [
  { text: 'In a meeting', status: 'busy', clear: '1h' },
  { text: 'Focusing', status: 'busy', clear: '4h' },
  { text: 'Commuting', status: 'away', clear: '30m' },
  { text: 'Out sick', status: 'away', clear: 'today' },
  { text: 'On vacation', status: 'away', clear: 'never' },
]
type ClearAfter = 'never' | '30m' | '1h' | '4h' | 'today' | 'week'
const CLEAR_OPTIONS: { value: ClearAfter; label: string }[] = [
  { value: 'never', label: "Don't clear" }, { value: '30m', label: '30 minutes' }, { value: '1h', label: '1 hour' },
  { value: '4h', label: '4 hours' }, { value: 'today', label: 'Today' }, { value: 'week', label: 'This week' },
]
function clearAt(v: ClearAfter): string | null {
  const d = new Date()
  switch (v) {
    case 'never': return null
    case '30m': return new Date(d.getTime() + 30 * 60_000).toISOString()
    case '1h': return new Date(d.getTime() + 60 * 60_000).toISOString()
    case '4h': return new Date(d.getTime() + 4 * 60 * 60_000).toISOString()
    case 'today': d.setHours(23, 59, 59, 0); return d.toISOString()
    case 'week': d.setDate(d.getDate() + ((7 - d.getDay()) % 7)); d.setHours(23, 59, 59, 0); return d.toISOString()
  }
}

const statusDraft = ref<MemberStatus>(me.value?.status ?? 'active')
const textDraft = ref(me.value?.status_text ?? '')
const clearDraft = ref<ClearAfter>('never')
function resetStatusDraft() {
  statusDraft.value = me.value?.status ?? 'active'
  textDraft.value = me.value?.status_text ?? ''
  clearDraft.value = 'never'
}
watch(() => [me.value?.status, me.value?.status_text], resetStatusDraft)
const statusDirty = computed(() => statusDraft.value !== (me.value?.status ?? 'active') || textDraft.value.trim() !== (me.value?.status_text ?? '') || clearDraft.value !== 'never')
const hasStatus = computed(() => (me.value?.status ?? 'active') !== 'active' || !!me.value?.status_text)
const untilLabel = computed(() => {
  const v = me.value?.status_until
  if (!v) return ''
  const d = new Date(`${v.replace(' ', 'T')}Z`)
  const sameDay = d.toDateString() === new Date().toDateString()
  return `Clears ${sameDay ? 'at' : 'on'} ${new Intl.DateTimeFormat('en', sameDay ? { hour: 'numeric', minute: '2-digit' } : { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }).format(d)}`
})
function applyPreset(p: typeof PRESETS[number]) { statusDraft.value = p.status; textDraft.value = p.text; clearDraft.value = p.clear }
function saveStatus() {
  save({ status: statusDraft.value, status_text: textDraft.value.trim(), status_until: clearAt(clearDraft.value) }, 'Status updated')
    .then(ok => { if (ok) clearDraft.value = 'never' })
}
function clearStatus() { save({ status: 'active', status_text: '', status_until: null }, 'Status cleared') }

// ---------- password ----------
const pw = ref({ current: '', next: '', confirm: '' })
const pwError = computed(() => {
  if (pw.value.next && pw.value.next.length < 8) return 'At least 8 characters'
  if (pw.value.confirm && pw.value.confirm !== pw.value.next) return "Passwords don't match"
  return ''
})
const pwReady = computed(() => !!pw.value.current && pw.value.next.length >= 8 && pw.value.next === pw.value.confirm)
const pwSaving = ref(false)
async function changePassword() {
  if (!pwReady.value) return
  pwSaving.value = true
  try {
    await put('/me/password', { current: pw.value.current, new: pw.value.next })
    pw.value = { current: '', next: '', confirm: '' }
    toast.success('Password changed — other sessions were signed out')
  } catch (e) { toast.error(e instanceof Error ? e.message : String(e)) } finally { pwSaving.value = false }
}

// ---------- desktop notifications ----------
const notifySupported = desktopNotificationsSupported()
const notifyBlocked = computed(() => desktopPermission.value === 'denied')
const notifyOn = computed(() => desktopEnabled.value && desktopPermission.value === 'granted')
refreshDesktopPermission()
async function toggleDesktop(on: boolean) {
  const result = await setDesktopNotifications(on)
  if (result === 'on') toast.success('Desktop notifications on')
}

// ---------- shortcuts ----------
const SHORTCUTS: [string[], string][] = [
  [['C'], 'New task'], [['Ctrl', 'K'], 'Command palette'], [['/'], 'Search'], [['['], 'Toggle sidebar'],
  [['G', 'H'], 'Go to Home'], [['G', 'I'], 'Go to Inbox'], [['G', 'M'], 'Go to My tasks'], [['G', 'S'], 'Go to Settings'],
  [['1–5'], 'Switch project view'], [['J', 'K'], 'Move in lists'], [['Enter'], 'Open task'], [['E'], 'Archive (inbox)'],
  [['R'], 'Read / unread (inbox)'], [['?'], 'All shortcuts'],
]
const input = 'h-8 w-full rounded-md border bg-transparent px-2.5 text-[13px] outline-none focus:border-ring disabled:opacity-60 placeholder:text-faint'
</script>

<template>
  <div class="flex-1 min-h-0 overflow-y-auto">
    <div v-if="me" class="mx-auto max-w-3xl space-y-8 px-6 py-6">
      <!-- Profile -->
      <section>
        <div class="mb-3 flex items-center justify-between gap-2">
          <h2 class="text-[13px] font-semibold">Profile</h2>
          <Button v-if="instanceAdmin" size="sm" variant="outline" class="h-7 gap-1.5 text-xs" title="Instance admin: workspaces, users and backups" @click="navigate({ name: 'admin' })">
            <ShieldCheck class="size-3.5" /> Admin
          </Button>
        </div>
        <div class="divide-y rounded-lg border">
          <div class="flex items-center gap-3 p-3">
            <MemberAvatar :member="preview" :size="40" show-status />
            <div class="min-w-0 flex-1">
              <p class="truncate text-[13px] font-medium">{{ preview?.name }}</p>
              <p class="truncate text-xs text-muted-foreground">{{ me.email }} · {{ data.group.role }}</p>
            </div>
          </div>
          <div class="grid gap-1.5 p-3 sm:grid-cols-[140px_1fr] sm:items-center">
            <label for="profile-name" class="text-xs text-muted-foreground">Display name</label>
            <input id="profile-name" v-model="nameDraft" maxlength="100" :class="input" autocomplete="name"
              @keydown.enter.prevent="($event.target as HTMLInputElement).blur()" @blur="saveName" />
          </div>
          <div class="grid gap-1.5 p-3 sm:grid-cols-[140px_1fr] sm:items-center">
            <span class="text-xs text-muted-foreground">Avatar color</span>
            <div class="flex flex-wrap gap-1.5">
              <button v-for="c in PALETTE" :key="c" type="button" :title="c" :aria-label="`Color ${c}`"
                class="grid size-6 place-items-center rounded-full ring-offset-2 ring-offset-background transition-shadow"
                :class="me.color.toLowerCase() === c.toLowerCase() ? 'ring-2 ring-foreground' : 'hover:ring-2 hover:ring-border'"
                :style="{ background: c }" @click="save({ color: c })">
                <Check v-if="me.color.toLowerCase() === c.toLowerCase()" class="size-3.5 text-white" />
              </button>
            </div>
          </div>
        </div>
      </section>

      <!-- Status -->
      <section>
        <div class="mb-3 flex items-center gap-2">
          <h2 class="text-[13px] font-semibold">Status</h2>
          <span v-if="untilLabel" class="text-xs text-faint">{{ untilLabel }}</span>
        </div>
        <div class="divide-y rounded-lg border">
          <div class="grid gap-1.5 p-3 sm:grid-cols-[140px_1fr] sm:items-center">
            <span class="text-xs text-muted-foreground">Availability</span>
            <nav class="flex w-fit items-center rounded-lg bg-muted p-0.5" aria-label="Availability">
              <button v-for="s in STATUS_OPTIONS" :key="s.id" type="button" :title="s.hint"
                :class="cn('flex h-6 items-center gap-1.5 rounded-md px-2.5 text-xs font-medium text-muted-foreground transition-colors hover:text-foreground', statusDraft === s.id && 'bg-background text-foreground shadow-sm')"
                @click="statusDraft = s.id">
                <span class="size-2 rounded-full" :class="s.id === 'active' ? 'bg-emerald-500' : s.id === 'busy' ? 'bg-red-500' : 'border-2 border-amber-400'" />
                {{ s.label }}
              </button>
            </nav>
          </div>
          <div class="grid gap-1.5 p-3 sm:grid-cols-[140px_1fr] sm:items-start">
            <label for="profile-status" class="text-xs text-muted-foreground sm:pt-2">What's up?</label>
            <div class="space-y-2">
              <div class="relative">
                <input id="profile-status" v-model="textDraft" maxlength="80" placeholder="e.g. Back on Monday, ping Lana for urgent stuff" :class="cn(input, 'pr-12')" @keydown.enter.prevent="saveStatus" />
                <span class="pointer-events-none absolute top-1/2 right-2.5 -translate-y-1/2 text-[11px] tabular-nums text-faint">{{ 80 - textDraft.length }}</span>
              </div>
              <div class="flex flex-wrap gap-1">
                <button v-for="p in PRESETS" :key="p.text" type="button" class="chip" @click="applyPreset(p)">
                  <span class="size-1.5 rounded-full" :class="p.status === 'busy' ? 'bg-red-500' : 'bg-amber-400'" />{{ p.text }}
                </button>
              </div>
            </div>
          </div>
          <div class="grid gap-1.5 p-3 sm:grid-cols-[140px_1fr] sm:items-center">
            <span class="text-xs text-muted-foreground">Clear after</span>
            <div class="flex flex-wrap items-center gap-2">
              <WorkspaceSelect v-model="clearDraft" label="Clear after" :options="CLEAR_OPTIONS" />
              <div class="flex-1" />
              <Button v-if="hasStatus" size="sm" variant="ghost" class="h-8 text-xs" :disabled="saving" @click="clearStatus"><X class="size-3.5" /> Clear status</Button>
              <Button v-if="statusDirty" size="sm" variant="ghost" class="h-8 text-xs" @click="resetStatusDraft">Cancel</Button>
              <Button size="sm" class="h-8 text-xs" :disabled="!statusDirty || saving" @click="saveStatus">Save status</Button>
            </div>
          </div>
        </div>
      </section>

      <!-- Password -->
      <section>
        <h2 class="mb-3 text-[13px] font-semibold">Password</h2>
        <form class="divide-y rounded-lg border" @submit.prevent="changePassword">
          <input type="text" name="username" :value="me.email" autocomplete="username" class="hidden" readonly />
          <div class="grid gap-1.5 p-3 sm:grid-cols-[140px_1fr] sm:items-center">
            <label for="pw-current" class="text-xs text-muted-foreground">Current password</label>
            <input id="pw-current" v-model="pw.current" type="password" autocomplete="current-password" :class="input" />
          </div>
          <div class="grid gap-1.5 p-3 sm:grid-cols-[140px_1fr] sm:items-center">
            <label for="pw-new" class="text-xs text-muted-foreground">New password</label>
            <input id="pw-new" v-model="pw.next" type="password" autocomplete="new-password" minlength="8" placeholder="At least 8 characters" :class="input" />
          </div>
          <div class="grid gap-1.5 p-3 sm:grid-cols-[140px_1fr] sm:items-center">
            <label for="pw-confirm" class="text-xs text-muted-foreground">Confirm</label>
            <input id="pw-confirm" v-model="pw.confirm" type="password" autocomplete="new-password" :class="input" />
          </div>
          <div class="flex items-center gap-2 p-3">
            <span class="text-xs" :class="pwError ? 'text-destructive' : 'text-faint'">{{ pwError || 'Other devices will be signed out.' }}</span>
            <div class="flex-1" />
            <Button type="submit" size="sm" variant="outline" class="h-8 text-xs" :disabled="!pwReady || pwSaving">Change password</Button>
          </div>
        </form>
      </section>

      <!-- MCP tokens (Claude Code) -->
      <McpTokens />

      <!-- Notifications -->
      <section v-if="notifySupported">
        <h2 class="mb-3 text-[13px] font-semibold">Notifications</h2>
        <label class="flex min-h-12 items-center justify-between gap-3 rounded-lg border px-3 py-2" :class="notifyBlocked ? 'cursor-not-allowed' : 'cursor-pointer'">
          <span class="min-w-0 text-[13px]">Desktop notifications
            <span class="text-muted-foreground">— mentions, assignments and comments while this tab is in the background</span>
            <span v-if="notifyBlocked" class="mt-0.5 block text-xs text-destructive">Blocked in your browser settings — allow notifications for this site, then turn this on.</span>
          </span>
          <Switch :model-value="notifyOn" :disabled="notifyBlocked" @update:model-value="toggleDesktop(!!$event)" />
        </label>
      </section>

      <!-- Appearance -->
      <section>
        <h2 class="mb-3 text-[13px] font-semibold">Appearance</h2>
        <div class="flex h-12 items-center justify-between rounded-lg border px-3">
          <span class="text-[13px]">Theme</span>
          <nav class="flex items-center rounded-lg bg-muted p-0.5" aria-label="Theme">
            <button v-for="t in THEMES" :key="t.id" type="button" :aria-pressed="themeMode === t.id"
              :class="cn('flex h-6 items-center gap-1.5 rounded-md px-2.5 text-xs font-medium text-muted-foreground hover:text-foreground', themeMode === t.id && 'bg-background text-foreground shadow-sm')"
              @click="themeMode = t.id"><component :is="t.icon" class="size-3.5" /> {{ t.label }}</button>
          </nav>
        </div>
      </section>

      <!-- Shortcuts -->
      <section>
        <h2 class="mb-3 text-[13px] font-semibold">Keyboard shortcuts</h2>
        <div class="grid rounded-lg border sm:grid-cols-2">
          <div v-for="([keys, label], i) in SHORTCUTS" :key="label"
            class="flex h-9 items-center justify-between gap-2 border-b px-3 text-[13px]"
            :class="[i % 2 === 0 ? 'sm:border-r' : '', i >= SHORTCUTS.length - (SHORTCUTS.length % 2 || 2) ? 'sm:border-b-0' : '', i === SHORTCUTS.length - 1 ? 'border-b-0' : '']">
            <span class="text-muted-foreground">{{ label }}</span>
            <span class="flex items-center gap-1"><span v-for="k in keys" :key="k" class="kbd">{{ k }}</span></span>
          </div>
        </div>
      </section>

      <!-- Session -->
      <section class="flex justify-end">
        <Button size="sm" variant="ghost" class="h-8 text-xs text-muted-foreground" @click="signOut"><LogOut class="size-3.5" /> Sign out</Button>
      </section>
    </div>
  </div>
</template>
