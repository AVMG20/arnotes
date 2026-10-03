/**
 * Duration custom properties are stored as whole minutes. The server (`tasks::parse_duration`)
 * accepts the same grammar for imports and MCP, so keep the two in sync.
 */

/** Largest storable duration: 100 000 hours. */
export const MAX_DURATION_MINUTES = 6_000_000

const NUM = String.raw`(\d+(?:\.\d+)?|\.\d+)`
const UNITS = new RegExp(String.raw`^(?:${NUM}h(?:ours?|rs?)?)?(?:${NUM}m(?:in(?:ute)?s?)?)?$`)

/**
 * Parses "2h 30m", "2h30m", "2h", "200h", "45m", "1.5h", "2:30" (h:mm) or a bare number of hours ("2").
 * Case and whitespace don't matter; a comma works as decimal separator. Returns whole minutes, or
 * null when the input isn't a duration (or is out of range).
 */
export function parseDuration(input: string): number | null {
  const s = input.toLowerCase().replace(/\s+/g, '').replace(/,/g, '.')
  if (!s) return null
  let minutes: number
  const clock = /^(\d+):([0-5]\d)$/.exec(s)
  if (clock) minutes = Number(clock[1]) * 60 + Number(clock[2])
  else if (/^(\d+(?:\.\d+)?|\.\d+)$/.test(s)) minutes = Number(s) * 60
  else {
    const m = UNITS.exec(s)
    if (!m || (m[1] == null && m[2] == null)) return null
    minutes = Number(m[1] ?? 0) * 60 + Number(m[2] ?? 0)
  }
  minutes = Math.round(minutes)
  return Number.isFinite(minutes) && minutes >= 0 && minutes <= MAX_DURATION_MINUTES ? minutes : null
}

/** 150 → "2h 30m", 120 → "2h", 45 → "45m", 0 → "0m". */
export function formatDuration(minutes: number): string {
  const total = Math.max(0, Math.round(Number(minutes) || 0))
  const h = Math.floor(total / 60)
  const m = total % 60
  if (h && m) return `${h}h ${m}m`
  return h ? `${h}h` : `${m}m`
}
