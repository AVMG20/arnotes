// URL rules for rich text. Stored content is untrusted (any member can PATCH raw JSON), so every
// href/src is checked when content is loaded, parsed from pasted HTML and rendered read-only.
//   - links: http(s) and mailto only (never javascript:, data:, vbscript:, relative paths)
//   - images / file chips: same-origin `/api/...` only; `blob:`/`data:image` only transiently while uploading

// eslint-disable-next-line no-control-regex
const CONTROL = /[\u0000-\u001f\u007f]/

/** The href if it may be rendered as a link, else null. */
export function safeLinkHref(raw: unknown): string | null {
  if (typeof raw !== 'string') return null
  const url = raw.trim()
  if (!url || CONTROL.test(url)) return null
  return /^(https?:\/\/[^\s/]|mailto:\S)/i.test(url) ? url : null
}

/**
 * What a person typed into a link field, made into a safe href: `example.com` → `https://example.com`,
 * `me@x.io` → `mailto:me@x.io`. `''` removes the link; null means "not allowed".
 */
export function normalizeLinkInput(input: string): string | null {
  const value = input.trim()
  if (!value) return ''
  if (/^[a-z][a-z0-9+.-]*:/i.test(value)) return safeLinkHref(value)
  if (/^[^\s@/]+@[^\s@/]+\.[^\s@/]+$/.test(value)) return `mailto:${value}`
  return safeLinkHref(`https://${value.replace(/^\/+/, '')}`)
}

const API_PATH = /^\/api\/[A-Za-z0-9\-._~%!$&'()*+,;=:@/]*(\?[A-Za-z0-9\-._~%!$&'()*+,;=:@/?]*)?$/
const TRANSIENT_DATA = /^data:image\/(png|jpeg|gif|webp);base64,[A-Za-z0-9+/=]+$/i

/**
 * The src if it may be loaded by an `<img>` or used as a download link, else null. Absolute URLs to
 * this very origin are reduced to their path (browsers hand those out when HTML is copied).
 */
export function safeMediaSrc(raw: unknown, options: { transient?: boolean; origin?: string } = {}): string | null {
  if (typeof raw !== 'string') return null
  let src = raw.trim()
  if (!src || CONTROL.test(src) || src.includes('\\')) return null
  const origin = options.origin ?? (typeof location !== 'undefined' ? location.origin : '')
  if (origin && src.startsWith(`${origin}/api/`)) src = src.slice(origin.length)
  if (API_PATH.test(src)) {
    // Browsers resolve `%2e%2e` like `..`, so it would leave /api/ too.
    const path = src.split('?')[0]
    return path.split('/').some(part => /^(\.|%2e){1,2}$/i.test(part)) ? null : src
  }
  if (options.transient && (/^blob:/i.test(src) || TRANSIENT_DATA.test(src))) return src
  return null
}
