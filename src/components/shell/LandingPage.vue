<script setup lang="ts">
import {
  ArrowRight, AtSign, Bell, Bot, Braces, Check, Columns3, Command, Cpu, Database, FileText, GanttChart,
  IterationCw, KeyRound, Keyboard, Layers, LayoutList, Lock, Radio, Rocket, Search, Server, Sheet, Sparkles, X, Zap,
} from '@lucide/vue'
import StatusIcon from '@/components/props/StatusIcon.vue'
import PriorityIcon from '@/components/props/PriorityIcon.vue'
import MemberAvatar from '@/components/props/MemberAvatar.vue'
import type { Member, Priority, Status } from '@/lib/types'
import Logo from './Logo.vue'
import Github from './GithubIcon.vue'

/*
 * Public marketing page for logged-out visitors. The product shot is a live HTML mock built from the
 * real UI atoms (status glyphs, priority bars, avatars), so it stays crisp at any size and in both themes.
 */
const REPO = 'https://github.com/AVMG20/arnotes'
const login = () => { location.hash = '#/login' }
const scrollTo = (id: string) => document.getElementById(id)?.scrollIntoView({ behavior: 'smooth', block: 'start' })

const people: Member[] = [
  { id: 1, name: 'Olivia Rhye', email: '', color: '#a855f7', role: 'Admin' },
  { id: 2, name: 'Phoenix Baker', email: '', color: '#f97316', role: 'Member' },
  { id: 3, name: 'Lana Steiner', email: '', color: '#14b8a6', role: 'Member' },
  { id: 4, name: 'Demi Wilkinson', email: '', color: '#ec4899', role: 'Member' },
]
type Card = { key: string; title: string; status: Status; priority: Priority; who: number; label?: [string, string]; due?: string; progress?: string }
const columns: { name: string; status: Status; cards: Card[] }[] = [
  { name: 'Todo', status: 'todo', cards: [
    { key: 'WEB-12', title: 'Audit current website', status: 'todo', priority: 'medium', who: 0, label: ['Research', '#14b8a6'], due: 'Oct 1' },
    { key: 'WEB-15', title: 'Fix navbar overlap on mobile', status: 'todo', priority: 'urgent', who: 1, label: ['Bug', '#ef4444'], due: 'Today' },
  ] },
  { name: 'In Progress', status: 'in_progress', cards: [
    { key: 'WEB-9', title: 'Design new homepage', status: 'in_progress', priority: 'high', who: 3, label: ['Design', '#ec4899'], progress: '3/5' },
    { key: 'APP-4', title: 'Prototype onboarding flow', status: 'in_progress', priority: 'medium', who: 2, due: 'Oct 7' },
  ] },
  { name: 'In Review', status: 'in_review', cards: [
    { key: 'WEB-7', title: 'Update component library', status: 'in_review', priority: 'low', who: 0, label: ['Feature', '#6366f1'], progress: '5/5' },
  ] },
  { name: 'Done', status: 'done', cards: [
    { key: 'WEB-3', title: 'Kickoff & project brief', status: 'done', priority: 'medium', who: 1 },
  ] },
]

// Measured on a laptop: release build, SQLite (WAL), 64 concurrent clients hitting the full workspace snapshot.
const metrics = [
  { value: '~2 ms', label: 'Full workspace sync', note: 'Projects, tasks, fields and people in one request' },
  { value: '3,600+', label: 'Requests per second', note: 'Authenticated snapshot endpoint, 64 concurrent clients' },
  { value: '~20 MB', label: 'Memory in production', note: 'The whole server, under load' },
  { value: '8.5 MB', label: 'Single binary', note: 'Rust server with the web app built in' },
]

const features = [
  { icon: Layers, title: 'Five views, one source of truth', text: 'List, Board, Table, Calendar and Timeline over the same tasks. Group, filter and save views per project.' },
  { icon: Radio, title: 'Realtime to the keystroke', text: 'Live presence, "is typing…" in comments and descriptions that update while your teammate writes.' },
  { icon: Sheet, title: 'Your workflow, your fields', text: 'Custom states per project and typed properties — select, number, date, person, URL and more.' },
  { icon: AtSign, title: 'Inbox that respects your time', text: 'Mentions, assignments and replies in one inbox, with context from the actual message.' },
  { icon: Lock, title: 'Access you can reason about', text: 'Per-project roles for admins, editors and viewers. Invite clients to exactly what they should see.' },
  { icon: Command, title: 'Keyboard-first', text: 'Command palette, C to create, J/K to move, bulk edits, undo. Fast enough to never touch the mouse.' },
]

// What developers actually want from a tracker, each one shipped in the app today.
const devFeatures = [
  { icon: Bot, title: 'Your AI agent is on the team', text: 'Built-in MCP server. Claude Code and Codex read the board, pick up tasks, move them and comment — scoped to the projects you choose.' },
  { icon: Keyboard, title: 'Type it, don\'t fill a form', text: '"Fix login tomorrow p1 @olivia #bug +WEB" becomes a task with a due date, priority, assignee, label and project.' },
  { icon: Search, title: 'Search that finds WEB-12', text: 'Task keys jump straight to the task. Quoted phrases, typo tolerance and custom fields, answered in milliseconds.' },
  { icon: Braces, title: 'A real API', text: 'REST with an OpenAPI spec and scoped keys. No marketplace app, no rate-limit tiers, no JQL to learn.' },
  { icon: IterationCw, title: 'Sprints without the ceremony', text: 'Cycles with a burndown, estimates and "blocks" arrows on the timeline. Switch them on per project, or don\'t.' },
  { icon: FileText, title: 'Markdown in, Markdown out', text: 'Paste Markdown and it renders. Checklists, code blocks and notes export as plain .md files.' },
]

// Kept to things you can check: Jira workflow/permission schemes, Data Center-only self-hosting, per-seat pricing.
const versus: { label: string; jira: string; us: string }[] = [
  { label: 'Price', jira: 'Per seat, per month — and per app', us: '$0. MIT licensed, every feature' },
  { label: 'Self-hosting', jira: 'Data Center, enterprise licence only', us: 'One container, one command' },
  { label: 'Changing a workflow', jira: 'Workflow, screen and permission schemes', us: 'Rename a column on the board' },
  { label: 'Server footprint', jira: 'JVM, database server, sizing guide', us: '~20 MB RAM, one SQLite file' },
  { label: 'Creating a task', jira: 'A create screen full of fields', us: 'Press C, type one line' },
  { label: 'Finding things', jira: 'JQL for anything past the basics', us: 'Type words, a phrase or WEB-12' },
]

const stack = [
  { icon: Cpu, title: 'Rust + axum', text: 'Async, memory-safe server with a pooled SQLite connection per reader.' },
  { icon: Database, title: 'SQLite, zero ops', text: 'One file on one volume. WAL mode, automatic daily backups, restore in one command.' },
  { icon: Server, title: 'Ships as one container', text: 'Docker image with health checks and graceful shutdown. Coolify compose included.' },
  { icon: KeyRound, title: 'Secure by default', text: 'Hashed sessions, CSRF and origin checks, rate limits, strict CSP and upload sandboxing.' },
]
</script>

<template>
  <div class="min-h-full overflow-y-auto bg-background text-foreground">
    <!-- Nav -->
    <header class="sticky top-0 z-40 border-b border-border/60 bg-background/90 backdrop-blur-sm">
      <div class="mx-auto flex h-14 max-w-6xl items-center gap-6 px-5">
        <a href="/" class="flex items-center gap-2"><Logo :size="24" /><span class="text-[15px] font-bold tracking-tight">arnotes</span></a>
        <nav class="hidden items-center gap-5 text-[13px] text-muted-foreground md:flex">
          <button class="hover:text-foreground" @click="scrollTo('features')">Features</button>
          <button class="hover:text-foreground" @click="scrollTo('vs-jira')">vs Jira</button>
          <button class="hover:text-foreground" @click="scrollTo('performance')">Performance</button>
          <button class="hover:text-foreground" @click="scrollTo('self-host')">Self-host</button>
          <a :href="REPO" target="_blank" rel="noopener" class="hover:text-foreground">GitHub</a>
        </nav>
        <div class="ml-auto flex items-center gap-2">
          <button class="h-8 rounded-md px-3 text-[13px] font-medium text-muted-foreground hover:text-foreground" @click="login">Sign in</button>
          <button class="h-8 rounded-md bg-primary px-3.5 text-[13px] font-semibold text-primary-foreground shadow-[0_0_24px_-6px_var(--primary)] hover:brightness-110" @click="login">Get started</button>
        </div>
      </div>
    </header>

    <!-- Hero -->
    <section class="relative overflow-hidden">
      <div class="pointer-events-none absolute inset-0 opacity-[.06] [background-image:linear-gradient(var(--foreground)_1px,transparent_1px),linear-gradient(90deg,var(--foreground)_1px,transparent_1px)] [background-size:56px_56px] [mask-image:radial-gradient(ellipse_at_top,black_30%,transparent_75%)]" />
      <div class="pointer-events-none absolute -top-48 left-1/2 h-[520px] w-[900px] -translate-x-1/2 bg-[radial-gradient(closest-side,color-mix(in_srgb,var(--primary)_35%,transparent),transparent)]" />
      <div class="relative mx-auto max-w-6xl px-5 pt-20 pb-10 text-center md:pt-28">
        <a :href="REPO" target="_blank" rel="noopener" class="mx-auto inline-flex items-center gap-2 rounded-full border bg-card/70 px-3 py-1 text-xs text-muted-foreground hover:text-foreground">
          <span class="rounded-full bg-primary/15 px-1.5 py-px text-[10px] font-semibold tracking-wide text-primary uppercase">Open source</span>
          The Jira alternative · MIT licensed <ArrowRight class="size-3" />
        </a>
        <h1 class="mx-auto mt-6 max-w-4xl text-[40px] leading-[1.05] font-bold tracking-[-0.035em] md:text-[68px]">
          Everything Jira can do.<br /><span class="bg-gradient-to-r from-primary to-[#ffb35c] bg-clip-text text-transparent">Faster and cheaper.</span>
        </h1>
        <p class="mx-auto mt-5 max-w-2xl text-base text-muted-foreground md:text-lg">
          Boards, sprints, timelines, custom workflows and an API — without the spinners, the schemes or the per-seat bill. Keyboard-first, AI-agent ready, built in Rust and yours to host.
        </p>
        <div class="mt-8 flex flex-wrap items-center justify-center gap-3">
          <button class="inline-flex h-11 items-center gap-2 rounded-lg bg-primary px-5 text-sm font-semibold text-primary-foreground shadow-[0_8px_30px_-8px_var(--primary)] hover:brightness-110" @click="login">
            Get started free <ArrowRight class="size-4" />
          </button>
          <a :href="REPO" target="_blank" rel="noopener" class="inline-flex h-11 items-center gap-2 rounded-lg border bg-card/60 px-5 text-sm font-semibold hover:bg-accent">
            <Github class="size-4" /> Star on GitHub
          </a>
        </div>
        <p class="mt-3 text-xs text-faint">No credit card. No tracking. Your data stays on your server.</p>
      </div>

      <!-- Product shot (live HTML mock) -->
      <div class="relative mx-auto max-w-6xl px-5 pb-20">
        <div class="absolute -inset-x-10 -top-10 bottom-0 bg-[radial-gradient(closest-side,color-mix(in_srgb,var(--primary)_22%,transparent),transparent)]" />
        <div class="relative overflow-hidden rounded-2xl border bg-sidebar shadow-[0_40px_120px_-30px_rgb(0_0_0/.8)] [transform:perspective(2400px)_rotateX(6deg)]">
          <div class="flex h-9 items-center gap-1.5 border-b px-3">
            <span class="size-2.5 rounded-full bg-[#ff5f57]" /><span class="size-2.5 rounded-full bg-[#febc2e]" /><span class="size-2.5 rounded-full bg-[#28c840]" />
            <span class="mx-auto rounded-md bg-muted px-3 py-0.5 font-mono text-[10px] text-faint">arnotes.yourcompany.com</span>
          </div>
          <div class="flex h-[420px] text-left md:h-[480px]">
            <aside class="hidden w-48 shrink-0 flex-col gap-0.5 p-2.5 text-[12px] text-muted-foreground md:flex">
              <div class="mb-2 flex items-center gap-2 px-1.5 py-1 font-semibold text-foreground"><span class="grid size-5 place-items-center rounded bg-foreground text-[10px] text-background">S</span>Studio North</div>
              <div class="flex items-center gap-2 rounded-md px-2 py-1.5"><Bell class="size-3.5" /> Inbox <span class="ml-auto rounded bg-primary px-1 text-[10px] font-semibold text-primary-foreground">3</span></div>
              <div class="flex items-center gap-2 rounded-md px-2 py-1.5"><LayoutList class="size-3.5" /> My work</div>
              <p class="section-label mt-3 mb-1 px-2 !text-[10px]">Projects</p>
              <div class="flex items-center gap-2 rounded-md bg-sidebar-accent px-2 py-1.5 font-medium text-foreground"><Sparkles class="size-3.5" color="#ff5f3d" /> Website refresh</div>
              <div class="flex items-center gap-2 rounded-md px-2 py-1.5"><Rocket class="size-3.5" color="#6366f1" /> Product launch</div>
              <div class="flex items-center gap-2 rounded-md px-2 py-1.5"><Zap class="size-3.5" color="#10b981" /> Mobile app</div>
            </aside>
            <div class="flex min-w-0 flex-1 flex-col overflow-hidden rounded-tl-xl border-t border-l bg-background md:mt-1.5">
              <div class="flex h-10 items-center gap-2 border-b px-3 text-[12px]">
                <Sparkles class="size-3.5" color="#ff5f3d" /><span class="font-semibold">Website refresh</span>
                <span class="ml-2 flex items-center rounded-md bg-muted p-0.5 text-[11px] text-muted-foreground">
                  <span class="flex items-center gap-1 px-1.5 py-0.5"><LayoutList class="size-3" />List</span>
                  <span class="flex items-center gap-1 rounded bg-background px-1.5 py-0.5 text-foreground shadow-sm"><Columns3 class="size-3" />Board</span>
                  <span class="hidden items-center gap-1 px-1.5 py-0.5 sm:flex"><Sheet class="size-3" />Table</span>
                  <span class="hidden items-center gap-1 px-1.5 py-0.5 sm:flex"><GanttChart class="size-3" />Timeline</span>
                </span>
                <div class="ml-auto flex -space-x-1.5">
                  <span v-for="p in people" :key="p.id" class="relative rounded-full ring-2 ring-background">
                    <MemberAvatar :member="p" :size="20" />
                    <span v-if="p.id < 3" class="absolute -right-0.5 -bottom-0.5 size-2 rounded-full bg-emerald-500 ring-2 ring-background" />
                  </span>
                </div>
              </div>
              <div class="flex flex-1 gap-3 overflow-hidden p-3">
                <div v-for="col in columns" :key="col.name" class="flex w-[250px] shrink-0 flex-col gap-2 rounded-lg bg-muted/40 p-2">
                  <div class="flex items-center gap-1.5 px-1 text-[12px] font-semibold"><StatusIcon :status="col.status" :size="13" />{{ col.name }}<span class="font-normal text-faint">{{ col.cards.length }}</span></div>
                  <div v-for="c in col.cards" :key="c.key" class="rounded-lg border bg-card p-2.5" :class="c.key === 'WEB-9' && 'border-primary/60 shadow-[0_0_0_3px_color-mix(in_srgb,var(--primary)_15%,transparent)]'">
                    <div class="flex items-center justify-between font-mono text-[10px] text-faint">{{ c.key }}<StatusIcon :status="c.status" :size="12" /></div>
                    <p class="mt-1 text-[12.5px] font-medium leading-snug">{{ c.title }}</p>
                    <div class="mt-2 flex flex-wrap items-center gap-1.5 text-[10.5px] text-muted-foreground">
                      <span v-if="c.label" class="inline-flex items-center gap-1 rounded border px-1.5 py-px"><span class="size-1.5 rounded-full" :style="{ background: c.label[1] }" />{{ c.label[0] }}</span>
                      <span class="inline-flex items-center rounded border px-1 py-px"><PriorityIcon :priority="c.priority" :size="11" /></span>
                      <span v-if="c.progress" class="inline-flex items-center gap-1 rounded border px-1.5 py-px"><Check class="size-2.5" />{{ c.progress }}</span>
                      <span v-if="c.due" class="rounded border px-1.5 py-px" :class="c.due === 'Today' && 'border-destructive/40 text-destructive'">{{ c.due }}</span>
                      <MemberAvatar :member="people[c.who]" :size="16" class="ml-auto" />
                    </div>
                    <div v-if="c.key === 'WEB-9'" class="mt-2 flex items-center gap-1.5 border-t pt-2 text-[10.5px] text-muted-foreground">
                      <span class="flex gap-0.5"><i class="size-1 animate-bounce rounded-full bg-primary" /><i class="size-1 animate-bounce rounded-full bg-primary [animation-delay:.15s]" /><i class="size-1 animate-bounce rounded-full bg-primary [animation-delay:.3s]" /></span>
                      Demi is typing a comment…
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      </div>
    </section>

    <!-- Metrics strip -->
    <section id="performance" class="border-y bg-sidebar/60">
      <div class="mx-auto max-w-6xl px-5 py-16">
        <div class="mb-10 max-w-2xl">
          <p class="text-xs font-semibold tracking-widest text-primary uppercase">Performance</p>
          <h2 class="mt-2 text-3xl font-bold tracking-tight md:text-4xl">Fast because it's small.</h2>
          <p class="mt-3 text-muted-foreground">No microservices, no queue, no cache layer to babysit. A single Rust binary and a SQLite file — measured, not promised.</p>
        </div>
        <div class="grid gap-px overflow-hidden rounded-2xl border bg-border sm:grid-cols-2 lg:grid-cols-4">
          <div v-for="m in metrics" :key="m.label" class="bg-background p-6">
            <p class="text-4xl font-bold tracking-tight tabular-nums">{{ m.value }}</p>
            <p class="mt-2 text-sm font-semibold">{{ m.label }}</p>
            <p class="mt-1 text-xs text-muted-foreground">{{ m.note }}</p>
          </div>
        </div>
        <p class="mt-4 text-xs text-faint">Measured on a laptop with the release build: SQLite in WAL mode, authenticated requests, 64 concurrent clients, 5,000 requests.</p>
      </div>
    </section>

    <!-- Features -->
    <section id="features" class="mx-auto max-w-6xl px-5 py-20">
      <div class="mb-10 max-w-2xl">
        <p class="text-xs font-semibold tracking-widest text-primary uppercase">Features</p>
        <h2 class="mt-2 text-3xl font-bold tracking-tight md:text-4xl">Everything a team needs. Nothing it doesn't.</h2>
      </div>
      <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        <div v-for="f in features" :key="f.title" class="group rounded-2xl border bg-card p-6 transition-colors hover:border-primary/40">
          <span class="grid size-10 place-items-center rounded-xl border bg-background text-primary transition-transform group-hover:-translate-y-0.5"><component :is="f.icon" class="size-5" /></span>
          <h3 class="mt-5 text-[15px] font-semibold">{{ f.title }}</h3>
          <p class="mt-1.5 text-sm leading-relaxed text-muted-foreground">{{ f.text }}</p>
        </div>
      </div>
    </section>

    <!-- Developers / vs Jira -->
    <section id="vs-jira" class="border-t bg-sidebar/60">
      <div class="mx-auto max-w-6xl px-5 py-20">
        <div class="mb-10 max-w-2xl">
          <p class="text-xs font-semibold tracking-widest text-primary uppercase">Built for developers</p>
          <h2 class="mt-2 text-3xl font-bold tracking-tight md:text-4xl">The tracker your engineers won't route around.</h2>
          <p class="mt-3 text-muted-foreground">Jira is where tickets go to be updated on Friday afternoon. Arnotes is fast enough to keep open, and it works from the terminal your team already lives in.</p>
        </div>
        <div class="grid items-start gap-8 lg:grid-cols-[1fr_440px]">
          <div class="grid gap-x-8 gap-y-7 sm:grid-cols-2">
            <div v-for="f in devFeatures" :key="f.title">
              <p class="flex items-center gap-2 text-sm font-semibold"><component :is="f.icon" class="size-4 shrink-0 text-primary" />{{ f.title }}</p>
              <p class="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">{{ f.text }}</p>
            </div>
          </div>
          <div class="min-w-0 overflow-hidden rounded-2xl border bg-background shadow-pop">
            <div class="flex h-9 items-center gap-1.5 border-b px-3"><span class="size-2.5 rounded-full bg-muted-foreground/30" /><span class="size-2.5 rounded-full bg-muted-foreground/30" /><span class="size-2.5 rounded-full bg-muted-foreground/30" /><span class="ml-2 font-mono text-[11px] text-faint">claude</span></div>
            <pre class="overflow-x-auto p-5 font-mono text-[12px] leading-6 whitespace-pre-wrap"><span class="text-primary">›</span> fix WEB-15, then move it to review and
  tell Phoenix what changed

<span class="text-faint">● arnotes · get_task</span> WEB-15 Fix navbar overlap on mobile
<span class="text-faint">● edit</span> src/components/Navbar.vue <span class="text-emerald-500">+4</span> <span class="text-destructive">-2</span>
<span class="text-faint">● arnotes · move_task</span> WEB-15 → In Review
<span class="text-faint">● arnotes · add_comment</span> @Phoenix the menu now
  collapses below 640px, fix is in Navbar.vue
<span class="text-emerald-500">✔</span> Done. WEB-15 is in review.</pre>
          </div>
        </div>

        <div class="mt-16 overflow-hidden rounded-2xl border bg-background">
          <div class="grid grid-cols-[1fr_1fr] border-b text-[13px] font-semibold sm:grid-cols-[180px_1fr_1fr]">
            <span class="hidden px-5 py-3 text-faint sm:block" />
            <span class="px-5 py-3 text-muted-foreground">Jira</span>
            <span class="flex items-center gap-2 bg-primary/[.06] px-5 py-3"><Logo :size="16" />Arnotes</span>
          </div>
          <div v-for="(r, i) in versus" :key="r.label" class="grid grid-cols-[1fr_1fr] text-[13px] sm:grid-cols-[180px_1fr_1fr]" :class="{ 'border-t': i > 0 }">
            <span class="col-span-2 px-5 pt-3 text-xs font-semibold text-faint sm:col-span-1 sm:py-3.5 sm:text-[13px] sm:text-foreground">{{ r.label }}</span>
            <span class="flex items-start gap-2 px-5 py-3 text-muted-foreground sm:py-3.5"><X class="mt-0.5 size-3.5 shrink-0 text-faint" />{{ r.jira }}</span>
            <span class="flex items-start gap-2 bg-primary/[.06] px-5 py-3 font-medium sm:py-3.5"><Check class="mt-0.5 size-3.5 shrink-0 text-primary" />{{ r.us }}</span>
          </div>
        </div>
        <p class="mt-4 text-xs text-faint">Jira is a trademark of Atlassian. Arnotes is not affiliated with Atlassian.</p>
      </div>
    </section>

    <!-- Self-host -->
    <section id="self-host" class="border-t">
      <div class="mx-auto grid max-w-6xl items-center gap-12 px-5 py-20 lg:grid-cols-2">
        <div>
          <p class="text-xs font-semibold tracking-widest text-primary uppercase">Self-host</p>
          <h2 class="mt-2 text-3xl font-bold tracking-tight md:text-4xl">Your server. Your data. One command.</h2>
          <p class="mt-3 text-muted-foreground">Deploy on any Docker host or one-click on Coolify. Backups, health checks and HTTPS-ready defaults included.</p>
          <div class="mt-8 grid gap-5 sm:grid-cols-2">
            <div v-for="s in stack" :key="s.title">
              <p class="flex items-center gap-2 text-sm font-semibold"><component :is="s.icon" class="size-4 text-primary" />{{ s.title }}</p>
              <p class="mt-1 text-[13px] leading-relaxed text-muted-foreground">{{ s.text }}</p>
            </div>
          </div>
        </div>
        <div class="overflow-hidden rounded-2xl border bg-background shadow-pop">
          <div class="flex h-9 items-center gap-1.5 border-b px-3"><span class="size-2.5 rounded-full bg-muted-foreground/30" /><span class="size-2.5 rounded-full bg-muted-foreground/30" /><span class="size-2.5 rounded-full bg-muted-foreground/30" /><span class="ml-2 font-mono text-[11px] text-faint">terminal</span></div>
          <pre class="overflow-x-auto p-5 font-mono text-[12.5px] leading-7"><span class="text-faint">$</span> git clone {{ REPO }}
<span class="text-faint">$</span> cd arnotes
<span class="text-faint">$</span> docker compose up -d --build
<span class="text-emerald-500">✔</span> arnotes  <span class="text-faint">healthy ·</span> http://localhost:3000
<span class="text-faint"># or on Coolify: Docker Compose →</span> <span class="text-primary">/docker-compose.coolify.yml</span></pre>
        </div>
      </div>
    </section>

    <!-- Open source CTA -->
    <section class="relative overflow-hidden border-t">
      <div class="pointer-events-none absolute -bottom-40 left-1/2 h-80 w-[700px] -translate-x-1/2 bg-[radial-gradient(closest-side,color-mix(in_srgb,var(--primary)_30%,transparent),transparent)]" />
      <div class="relative mx-auto max-w-3xl px-5 py-24 text-center">
        <Logo :size="40" class="mx-auto" />
        <h2 class="mt-6 text-3xl font-bold tracking-tight md:text-5xl">Free and open source. Forever.</h2>
        <p class="mt-4 text-muted-foreground">Arnotes is MIT licensed. Use it, fork it, ship it to your clients — contributions welcome.</p>
        <div class="mt-8 flex flex-wrap justify-center gap-3">
          <button class="inline-flex h-11 items-center gap-2 rounded-lg bg-primary px-5 text-sm font-semibold text-primary-foreground hover:brightness-110" @click="login">Open the app <ArrowRight class="size-4" /></button>
          <a :href="REPO" target="_blank" rel="noopener" class="inline-flex h-11 items-center gap-2 rounded-lg border px-5 text-sm font-semibold hover:bg-accent"><Github class="size-4" /> View source</a>
        </div>
      </div>
    </section>

    <footer class="border-t">
      <div class="mx-auto flex max-w-6xl flex-wrap items-center gap-4 px-5 py-6 text-xs text-faint">
        <span class="flex items-center gap-2"><Logo :size="16" /> arnotes</span>
        <span>MIT License</span>
        <a :href="REPO" target="_blank" rel="noopener" class="hover:text-foreground">GitHub</a>
        <button class="ml-auto hover:text-foreground" @click="login">Sign in</button>
      </div>
    </footer>
  </div>
</template>
