import { describe, expect, it } from 'vitest'
import { normalizeLinkInput, safeLinkHref, safeMediaSrc } from './urls'

describe('safeLinkHref', () => {
  it('allows http, https and mailto', () => {
    expect(safeLinkHref('https://example.com/a?b#c')).toBe('https://example.com/a?b#c')
    expect(safeLinkHref(' http://x.io ')).toBe('http://x.io')
    expect(safeLinkHref('mailto:me@x.io')).toBe('mailto:me@x.io')
  })
  it('rejects scripts, data, relative and malformed URLs', () => {
    for (const bad of ['javascript:alert(1)', 'JaVaScRiPt:alert(1)', 'data:text/html,x', 'vbscript:x', '/relative', '//evil.com', 'https://', 'https:///x', 'java\u0000script:x', 'https://a\nb', 42, null]) {
      expect(safeLinkHref(bad)).toBeNull()
    }
  })
})

describe('normalizeLinkInput', () => {
  it('adds a scheme to bare domains and emails', () => {
    expect(normalizeLinkInput('example.com')).toBe('https://example.com')
    expect(normalizeLinkInput('me@x.io')).toBe('mailto:me@x.io')
    expect(normalizeLinkInput('')).toBe('')
    expect(normalizeLinkInput('javascript:alert(1)')).toBeNull()
  })
})

describe('safeMediaSrc', () => {
  it('only allows same-origin /api paths', () => {
    expect(safeMediaSrc('/api/attachments/12')).toBe('/api/attachments/12')
    expect(safeMediaSrc('/api/note-attachments/3?download=1')).toBe('/api/note-attachments/3?download=1')
    for (const bad of ['https://evil.com/x.png', '//evil.com/api/x', '/api/../auth/logout', '/api/x/../../y', '/api/%2e%2e/x', '/api/.%2E/x', '/other/x', 'javascript:x', '/api/x\\y', '/api/"onerror=x', 'data:image/png;base64,AAAA', 'blob:https://x/1']) {
      expect(safeMediaSrc(bad)).toBeNull()
    }
  })
  it('reduces absolute same-origin URLs to their path', () => {
    expect(safeMediaSrc('https://arnotes.test/api/attachments/1', { origin: 'https://arnotes.test' })).toBe('/api/attachments/1')
    expect(safeMediaSrc('https://evil.test/api/attachments/1', { origin: 'https://arnotes.test' })).toBeNull()
  })
  it('allows blob: and data:image only while uploading', () => {
    expect(safeMediaSrc('blob:https://x/1', { transient: true })).toBe('blob:https://x/1')
    expect(safeMediaSrc('data:image/png;base64,AAAA', { transient: true })).toBe('data:image/png;base64,AAAA')
    expect(safeMediaSrc('data:text/html;base64,AAAA', { transient: true })).toBeNull()
  })
})
