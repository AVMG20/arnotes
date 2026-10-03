import type { Priority } from '@/lib/types'
import { addDays } from '@/lib/meta'

/*
 * Natural-language task title parsing for the New task modal (QuickCreate.vue):
 *   "Fix login tomorrow p1 @olivia #bug +WEB" → title "Fix login", due tomorrow, urgent, assignee, label, project.
 * Only tokens that resolve are taken out of the title; anything unknown (an unknown #tag, @nobody) stays text.
 * Syntax: dates (today, tomorrow/tmr, mon…sun, next week, in N days/weeks, oct 12 / 12 oct, 2026-10-12; optional
 * "due " prefix), priority (p0/p1 urgent · p2 high · p3 medium · p4 low · !urgent/!high/!medium/!low),
 * @assignee (first-name / name prefix, @me), #label, +PROJECT (identifier or name prefix).
 */

export type TokenKind = 'due' | 'priority' | 'assignee' | 'label' | 'project'
export interface Token { kind: TokenKind; start: number; end: number; text: string; value: string | number; label: string }
export interface SyntaxContext {
  today: string
  people: { id: number; name: string }[]
  meId?: number | null
  labels: { id: number; name: string }[]
  projects: { id: number; name: string; identifier: string }[]
}

const DAYS = ['sunday', 'monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday']
const MONTHS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec']
const PRIORITIES: Record<string, Priority> = {
  p0: 'urgent', p1: 'urgent', p2: 'high', p3: 'medium', p4: 'low',
  '!urgent': 'urgent', '!high': 'high', '!medium': 'medium', '!low': 'low',
}
const PRIORITY_LABEL: Record<Priority, string> = { urgent: 'Urgent', high: 'High', medium: 'Medium', low: 'Low', none: 'No priority' }

const norm = (s: string) => s.toLowerCase().replace(/[-_]/g, ' ')
const weekday = (iso: string) => new Date(`${iso}T12:00:00`).getDay()

const DAY_WORDS: Record<string, number> = {}
DAYS.forEach((d, i) => { for (const w of [d, d.slice(0, 3)]) DAY_WORDS[w] = i })
Object.assign(DAY_WORDS, { tues: 2, thur: 4, thurs: 4 })
const dayName = (word: string) => DAY_WORDS[word.toLowerCase()] ?? -1
const MONTH_WORDS: Record<string, number> = {}
'january february march april may june july august september october november december'.split(' ')
  .forEach((m, i) => { MONTH_WORDS[m] = i; MONTH_WORDS[MONTHS[i]] = i })
Object.assign(MONTH_WORDS, { sept: 8 })
const monthIndex = (word: string) => MONTH_WORDS[word.toLowerCase()] ?? -1

/** Next occurrence of a month/day (this year, or next year when already past). */
function monthDay(today: string, month: number, day: number) {
  if (day < 1 || day > 31) return null
  const year = Number(today.slice(0, 4))
  for (const y of [year, year + 1]) {
    const d = new Date(y, month, day, 12)
    if (d.getMonth() !== month) return null
    const iso = d.toLocaleDateString('en-CA')
    if (iso >= today) return iso
  }
  return null
}

function dueLabel(iso: string, today: string) {
  if (iso === today) return 'Today'
  if (iso === addDays(today, 1)) return 'Tomorrow'
  const d = new Date(`${iso}T12:00:00`)
  return d.toLocaleDateString('en-US', { weekday: 'short', month: 'short', day: 'numeric' })
}

interface Word { text: string; start: number; end: number }
function words(input: string): Word[] {
  const out: Word[] = []
  for (const m of input.matchAll(/\S+/g)) out.push({ text: m[0], start: m.index!, end: m.index! + m[0].length })
  return out
}

/** Date phrase starting at word i → [iso, words consumed] (without the optional "due" prefix). */
function dateAt(ws: Word[], i: number, today: string): [string, number] | null {
  const w = ws[i]?.text.toLowerCase().replace(/[.,]$/, '')
  if (!w) return null
  const next = ws[i + 1]?.text.toLowerCase().replace(/[.,]$/, '')
  if (w === 'today' || w === 'tod') return [today, 1]
  if (w === 'tomorrow' || w === 'tmr' || w === 'tmrw') return [addDays(today, 1), 1]
  if (w === 'next' && next === 'week') return [addDays(today, ((8 - weekday(today)) % 7) || 7), 2]
  if (w === 'in' && next && /^\d{1,3}$/.test(next)) {
    const unit = ws[i + 2]?.text.toLowerCase().replace(/[.,]$/, '')
    const n = Number(next)
    if (unit && /^days?$/.test(unit)) return [addDays(today, n), 3]
    if (unit && /^weeks?$/.test(unit)) return [addDays(today, n * 7), 3]
  }
  if (/^\d{4}-\d{2}-\d{2}$/.test(w)) {
    const d = new Date(`${w}T12:00:00`)
    return Number.isNaN(d.getTime()) || d.toLocaleDateString('en-CA') !== w ? null : [w, 1]
  }
  const day = dayName(w)
  if (day !== -1) {
    const ahead = (day - weekday(today) + 7) % 7 || 7
    return [addDays(today, ahead), 1]
  }
  const month = monthIndex(w)
  if (month !== -1 && next && /^\d{1,2}(st|nd|rd|th)?$/.test(next)) {
    const iso = monthDay(today, month, parseInt(next, 10))
    return iso ? [iso, 2] : null
  }
  if (/^\d{1,2}(st|nd|rd|th)?$/.test(w) && next && monthIndex(next) !== -1) {
    const iso = monthDay(today, monthIndex(next), parseInt(w, 10))
    return iso ? [iso, 2] : null
  }
  return null
}

function matchPerson(handle: string, ctx: SyntaxContext) {
  const h = norm(handle)
  if (h === 'me' && ctx.meId != null) return ctx.people.find(p => p.id === ctx.meId) ?? null
  const exact = ctx.people.filter(p => norm(p.name.split(' ')[0]) === h || norm(p.name).replace(/ /g, '') === h.replace(/ /g, ''))
  if (exact.length === 1) return exact[0]
  const prefix = ctx.people.filter(p => norm(p.name).startsWith(h) || norm(p.name).split(' ').some(part => part.startsWith(h)))
  return prefix.length === 1 ? prefix[0] : null
}
function matchLabel(name: string, ctx: SyntaxContext) {
  const n = norm(name)
  return ctx.labels.find(l => norm(l.name) === n) ?? ctx.labels.find(l => norm(l.name).replace(/ /g, '') === n.replace(/ /g, '')) ?? null
}
function matchProject(name: string, ctx: SyntaxContext) {
  const n = norm(name)
  const byKey = ctx.projects.find(p => p.identifier.toLowerCase() === n)
  if (byKey) return byKey
  const prefix = ctx.projects.filter(p => norm(p.name).replace(/ /g, '').startsWith(n.replace(/ /g, '')))
  return prefix.length === 1 ? prefix[0] : null
}

/** All resolvable tokens in the title, in order; the last one of each kind wins (labels accumulate). */
export function parseTaskSyntax(input: string, ctx: SyntaxContext): Token[] {
  const ws = words(input)
  const tokens: Token[] = []
  for (let i = 0; i < ws.length; i++) {
    const w = ws[i]
    // Keep at least the first word as title text ("Monday standup notes", "Today page").
    if (i === 0) continue
    const lower = w.text.toLowerCase()
    const trail = lower.match(/[.,;:]$/) ? 1 : 0
    const core = trail ? lower.slice(0, -1) : lower
    const raw = trail ? w.text.slice(0, -1) : w.text
    if (PRIORITIES[core]) {
      const p = PRIORITIES[core]
      tokens.push({ kind: 'priority', start: w.start, end: w.end - trail, text: raw, value: p, label: PRIORITY_LABEL[p] })
      continue
    }
    if (core.length > 1 && core[0] === '@') {
      const person = matchPerson(raw.slice(1), ctx)
      if (person) tokens.push({ kind: 'assignee', start: w.start, end: w.end - trail, text: raw, value: person.id, label: person.name })
      continue
    }
    if (core.length > 1 && core[0] === '#') {
      const label = matchLabel(raw.slice(1), ctx)
      if (label) tokens.push({ kind: 'label', start: w.start, end: w.end - trail, text: raw, value: label.id, label: label.name })
      continue
    }
    if (core.length > 1 && core[0] === '+') {
      const p = matchProject(raw.slice(1), ctx)
      if (p) tokens.push({ kind: 'project', start: w.start, end: w.end - trail, text: raw, value: p.id, label: p.name })
      continue
    }
    const prefixed = core === 'due' ? 1 : 0
    const date = dateAt(ws, i + prefixed, ctx.today)
    if (date) {
      const last = ws[i + prefixed + date[1] - 1]
      const end = last.end - (/[.,;:]$/.test(last.text) ? 1 : 0)
      tokens.push({ kind: 'due', start: w.start, end, text: input.slice(w.start, end), value: date[0], label: dueLabel(date[0], ctx.today) })
      i += prefixed + date[1] - 1
    }
  }
  // One value per kind except labels; the last mention wins.
  const seen = new Set<string>()
  return tokens.reverse().filter(t => {
    const key = t.kind === 'label' ? `label:${t.value}` : t.kind
    if (seen.has(key)) return false
    seen.add(key)
    return true
  }).reverse()
}

/** The title with the given tokens cut out and whitespace collapsed. */
export function stripTokens(input: string, tokens: Token[]) {
  let out = input
  for (const t of [...tokens].sort((a, b) => b.start - a.start)) out = out.slice(0, t.start) + out.slice(t.end)
  return out.replace(/\s+([.,;:])/g, '$1').replace(/\s{2,}/g, ' ').trim()
}
