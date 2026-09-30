import { describe, expect, it } from 'vitest'
import { crc32, dosDateTime, makeZip } from './zip'

const enc = (s: string) => new TextEncoder().encode(s)

/** Reads the archive back through its central directory, like an unzip tool does. */
function readZip(zip: Uint8Array) {
  const view = new DataView(zip.buffer, zip.byteOffset, zip.byteLength)
  const eocd = zip.length - 22
  expect(view.getUint32(eocd, true)).toBe(0x06054b50)
  const count = view.getUint16(eocd + 10, true)
  expect(view.getUint16(eocd + 8, true)).toBe(count)
  let pos = view.getUint32(eocd + 16, true)
  expect(view.getUint32(eocd + 12, true)).toBe(eocd - pos) // central directory runs up to the end record
  const files: { name: string; text: string; crc: number; date: number; time: number }[] = []
  for (let i = 0; i < count; i++) {
    expect(view.getUint32(pos, true)).toBe(0x02014b50)
    const flags = view.getUint16(pos + 8, true)
    expect(flags & 0x0800).toBe(0x0800)
    expect(view.getUint16(pos + 10, true)).toBe(0) // stored
    const time = view.getUint16(pos + 12, true)
    const date = view.getUint16(pos + 14, true)
    const crc = view.getUint32(pos + 16, true)
    const size = view.getUint32(pos + 24, true)
    expect(view.getUint32(pos + 20, true)).toBe(size)
    const nameLen = view.getUint16(pos + 28, true)
    const offset = view.getUint32(pos + 42, true)
    const name = new TextDecoder().decode(zip.subarray(pos + 46, pos + 46 + nameLen))
    // local header agrees
    expect(view.getUint32(offset, true)).toBe(0x04034b50)
    expect(view.getUint32(offset + 14, true)).toBe(crc)
    const localName = view.getUint16(offset + 26, true)
    const localExtra = view.getUint16(offset + 28, true)
    const start = offset + 30 + localName + localExtra
    const data = zip.subarray(start, start + size)
    expect(crc32(data)).toBe(crc)
    files.push({ name, text: new TextDecoder().decode(data), crc, date, time })
    pos += 46 + nameLen
  }
  return files
}

describe('crc32', () => {
  it('matches the standard check values', () => {
    expect(crc32(enc('123456789'))).toBe(0xcbf43926)
    expect(crc32(enc(''))).toBe(0)
    expect(crc32(enc('The quick brown fox jumps over the lazy dog'))).toBe(0x414fa339)
  })
})

describe('dosDateTime', () => {
  it('packs local date and time', () => {
    expect(dosDateTime(new Date(2026, 8, 30, 13, 45, 10))).toEqual({ date: ((2026 - 1980) << 9) | (9 << 5) | 30, time: (13 << 11) | (45 << 5) | 5 })
  })
  it('clamps years before 1980', () => {
    expect(dosDateTime(new Date(1970, 0, 1, 0, 0, 0)).date >> 9).toBe(0)
  })
})

describe('makeZip', () => {
  it('writes an empty archive that is just the end record', () => {
    const zip = makeZip([])
    expect(zip.length).toBe(22)
    expect(Array.from(zip.subarray(0, 4))).toEqual([0x50, 0x4b, 0x05, 0x06])
  })

  it('stores files, folders and UTF-8 names readable through the central directory', () => {
    const when = new Date(2026, 8, 30, 12, 0, 0)
    const zip = makeZip([
      { name: 'a.md', data: '# A\n', date: when },
      { name: 'projects/Ünï cødé/b.md', data: new Uint8Array([104, 105]), date: when },
      { name: 'empty.md', data: '', date: when },
    ])
    const files = readZip(zip)
    expect(files.map(f => f.name)).toEqual(['a.md', 'projects/Ünï cødé/b.md', 'empty.md'])
    expect(files.map(f => f.text)).toEqual(['# A\n', 'hi', ''])
    expect(files[0].crc).toBe(crc32(enc('# A\n')))
    expect({ date: files[0].date, time: files[0].time }).toEqual(dosDateTime(when))
  })

  it('handles a few thousand bytes of multi-byte text', () => {
    const text = 'héllo wörld — 你好\n'.repeat(500)
    expect(readZip(makeZip([{ name: 'big.md', data: text }]))[0].text).toBe(text)
  })
})
