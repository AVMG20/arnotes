/** Accepts `#rrggbb` (the `#` optional, any case) and returns the lowercase `#rrggbb`, or null when invalid. */
export function normalizeHex(input: string): string | null {
  const v = input.trim()
  return /^#?[0-9a-fA-F]{6}$/.test(v) ? `#${v.replace('#', '').toLowerCase()}` : null
}
