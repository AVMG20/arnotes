/*
 * Unread count in the browser tab: "(3) Arnotes" + a badge drawn on the favicon.
 * Pure helpers are unit-tested (unreadBadge.test.ts); the DOM/canvas part is best effort.
 */

export const BADGE_CAP = 99
const PREFIX = /^\(\d+\+?\)\s+/

/** "" for none, the number up to 99, then "99+". */
export function formatBadgeCount(n: number): string {
  const count = Math.floor(Number.isFinite(n) ? n : 0)
  if (count <= 0) return ''
  return count > BADGE_CAP ? `${BADGE_CAP}+` : String(count)
}

/** Removes a "(N) " count prefix so the page title can be re-prefixed without stacking. */
export function stripCount(title: string): string {
  return title.replace(PREFIX, '')
}

/** "(N) Title" for N > 0, else the bare title. Any existing count prefix is replaced. */
export function titleWithCount(title: string, n: number): string {
  const base = stripCount(title)
  const label = formatBadgeCount(n)
  return label ? `(${label}) ${base}` : base
}

/** Text drawn inside the favicon badge: a single digit fits, more becomes "9+". */
export function faviconBadgeText(n: number): string {
  const count = Math.floor(Number.isFinite(n) ? n : 0)
  if (count <= 0) return ''
  return count > 9 ? '9+' : String(count)
}

// ---------- DOM (browser only) ----------
const SIZE = 64
let originalHref: string | null | undefined   // undefined = not captured yet, null = page had no icon
let originalType = ''
let originalImage: Promise<HTMLImageElement> | null = null
let token = 0

function iconLink(create: boolean): HTMLLinkElement | null {
  let link = document.querySelector<HTMLLinkElement>('link[rel~="icon"]')
  if (!link && create) {
    link = document.createElement('link')
    link.rel = 'icon'
    document.head.appendChild(link)
  }
  return link
}

function loadOriginal(href: string) {
  originalImage ??= new Promise((resolve, reject) => {
    const img = new Image()
    img.onload = () => resolve(img)
    img.onerror = () => reject(new Error('favicon failed to load'))
    img.src = href
  })
  return originalImage
}

function accent(): string {
  const v = getComputedStyle(document.documentElement).getPropertyValue('--primary').trim()
  return v && !v.startsWith('var(') ? v : '#ff5a1f'
}

async function drawFavicon(n: number, mine: number) {
  const link = iconLink(false)
  if (!link) return
  if (originalHref === undefined) { originalHref = link.getAttribute('href'); originalType = link.type }
  if (!originalHref) return
  if (n <= 0) {
    if (link.getAttribute('href') !== originalHref) { link.type = originalType; link.setAttribute('href', originalHref) }
    return
  }
  try {
    const img = await loadOriginal(originalHref)
    if (mine !== token) return   // a newer count arrived while the image loaded
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = SIZE
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    ctx.drawImage(img, 0, 0, SIZE, SIZE)
    const text = faviconBadgeText(n)
    const r = text.length > 1 ? 24 : 20
    const cx = SIZE - r, cy = r
    ctx.beginPath(); ctx.arc(cx, cy, r, 0, Math.PI * 2)
    ctx.fillStyle = accent(); ctx.fill()
    ctx.lineWidth = 5; ctx.strokeStyle = '#ffffff'; ctx.stroke()
    ctx.fillStyle = '#ffffff'; ctx.textAlign = 'center'; ctx.textBaseline = 'middle'
    ctx.font = `700 ${text.length > 1 ? 26 : 30}px system-ui, sans-serif`
    ctx.fillText(text, cx, cy + 2)
    link.type = 'image/png'
    link.setAttribute('href', canvas.toDataURL('image/png'))
  } catch { /* the tab title still carries the count */ }
}

/** The un-badged favicon URL (for notification icons). */
export function baseIconHref(): string | undefined {
  if (typeof document === 'undefined') return undefined
  if (originalHref === undefined) { const link = iconLink(false); originalHref = link?.getAttribute('href') ?? null; originalType = link?.type ?? '' }
  return originalHref ?? undefined
}

/** Sets the tab title prefix and the favicon badge for `n` unread (0 restores both). */
export function applyUnreadBadge(n: number) {
  if (typeof document === 'undefined') return
  const count = Math.max(0, Math.floor(Number.isFinite(n) ? n : 0))
  const title = titleWithCount(document.title, count)
  if (document.title !== title) document.title = title
  void drawFavicon(count, ++token)
}
