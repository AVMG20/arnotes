/*
 * Inbox snooze times (pure; local time zone). The server stores UTC (`POST /inbox/snooze {until}`),
 * so presets are computed here: later today = +3h, tomorrow = 09:00, next week = Monday 09:00.
 */
export type SnoozePreset = 'later' | 'tomorrow' | 'next_week'

export const SNOOZE_HOUR = 9

function at9(d: Date) { const x = new Date(d); x.setHours(SNOOZE_HOUR, 0, 0, 0); return x }

export function snoozeUntil(preset: SnoozePreset, now = new Date()): Date {
  if (preset === 'later') return new Date(now.getTime() + 3 * 3600_000)
  const d = at9(now)
  if (preset === 'tomorrow') d.setDate(d.getDate() + 1)
  // Next Monday; on a Monday that is a week out.
  else d.setDate(d.getDate() + (((8 - d.getDay()) % 7) || 7))
  return d
}

/** The server takes snoozes up to a year ahead (inbox.rs `snooze`). */
export const MAX_SNOOZE_MS = 365 * 86_400_000

/** A picked calendar day (`YYYY-MM-DD`, local) at `time` (HH:MM, default 09:00); null when that is not in the future or over a year ahead. */
export function snoozeOnDay(day: string, now = new Date(), time = '09:00'): Date | null {
  const [y, m, dd] = day.split('-').map(Number)
  const [hh, mm] = time.split(':').map(Number)
  if (!y || !m || !dd || Number.isNaN(hh) || Number.isNaN(mm)) return null
  const d = new Date(y, m - 1, dd, hh, mm || 0, 0, 0)
  return d.getTime() > now.getTime() && d.getTime() <= now.getTime() + MAX_SNOOZE_MS ? d : null
}

/** Server UTC "YYYY-MM-DD HH:MM:SS" → Date. */
export const fromServer = (value: string) => new Date(value.includes('T') ? value : `${value.replace(' ', 'T')}Z`)

/** "Today 15:30", "Tomorrow 09:00", "Mon 09:00" (within a week), "Oct 12 09:00". */
export function snoozeLabel(until: Date, now = new Date()): string {
  const time = until.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
  const days = Math.round((day(until) - day(now)) / 86400_000)
  if (days <= 0) return `Today ${time}`
  if (days === 1) return `Tomorrow ${time}`
  if (days < 7) return `${until.toLocaleDateString('en-US', { weekday: 'short' })} ${time}`
  return `${until.toLocaleDateString('en-US', { month: 'short', day: 'numeric' })} ${time}`
}
