// Minimal ZIP writer: STORE method (no compression), UTF-8 names, CRC-32. Enough for bundles of
// text files (the Markdown export) without a dependency. No zip64: entries and the archive stay < 4 GiB.

const TABLE = (() => {
  const table = new Uint32Array(256)
  for (let n = 0; n < 256; n++) {
    let c = n
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
    table[n] = c >>> 0
  }
  return table
})()

/** CRC-32 (IEEE 802.3, the one zip uses) of `data`. */
export function crc32(data: Uint8Array): number {
  let crc = 0xffffffff
  for (let i = 0; i < data.length; i++) crc = TABLE[(crc ^ data[i]) & 0xff] ^ (crc >>> 8)
  return (crc ^ 0xffffffff) >>> 0
}

/** MS-DOS date/time words (local time, 2 s resolution, years 1980-2107; anything else is clamped). */
export function dosDateTime(date: Date): { date: number; time: number } {
  const year = Math.min(2107, Math.max(1980, date.getFullYear()))
  return {
    date: ((year - 1980) << 9) | ((date.getMonth() + 1) << 5) | date.getDate(),
    time: (date.getHours() << 11) | (date.getMinutes() << 5) | (date.getSeconds() >> 1),
  }
}

export interface ZipEntry {
  /** Path inside the archive, `/`-separated (a `/` makes folders). */
  name: string
  data: string | Uint8Array
  /** Modification time; defaults to now. */
  date?: Date
}

/** A zip archive holding `entries` uncompressed. */
export function makeZip(entries: ZipEntry[]): Uint8Array<ArrayBuffer> {
  const encoder = new TextEncoder()
  const prepared = entries.map(entry => {
    const data = typeof entry.data === 'string' ? encoder.encode(entry.data) : entry.data
    return { name: encoder.encode(entry.name), data, crc: crc32(data), stamp: dosDateTime(entry.date ?? new Date()) }
  })
  if (prepared.length > 0xffff) throw new Error('Too many files for a zip archive')

  const headerSize = 30
  const centralSize = 46
  let total = 22
  for (const p of prepared) total += headerSize + p.name.length + p.data.length + centralSize + p.name.length
  if (total > 0xffffffff) throw new Error('Archive too large')

  const out = new Uint8Array(total)
  const view = new DataView(out.buffer)
  let pos = 0
  const u16 = (v: number) => { view.setUint16(pos, v, true); pos += 2 }
  const u32 = (v: number) => { view.setUint32(pos, v, true); pos += 4 }
  const bytes = (b: Uint8Array) => { out.set(b, pos); pos += b.length }

  const offsets: number[] = []
  for (const p of prepared) {
    offsets.push(pos)
    u32(0x04034b50); u16(20); u16(0x0800) // version 2.0, flag: UTF-8 names
    u16(0); u16(p.stamp.time); u16(p.stamp.date) // method 0 = stored
    u32(p.crc); u32(p.data.length); u32(p.data.length)
    u16(p.name.length); u16(0)
    bytes(p.name); bytes(p.data)
  }
  const centralStart = pos
  prepared.forEach((p, i) => {
    u32(0x02014b50); u16(20); u16(20); u16(0x0800)
    u16(0); u16(p.stamp.time); u16(p.stamp.date)
    u32(p.crc); u32(p.data.length); u32(p.data.length)
    u16(p.name.length); u16(0); u16(0) // name, extra, comment lengths
    u16(0); u16(0); u32(0) // disk, internal attrs, external attrs
    u32(offsets[i])
    bytes(p.name)
  })
  const centralSizeBytes = pos - centralStart
  u32(0x06054b50); u16(0); u16(0)
  u16(prepared.length); u16(prepared.length)
  u32(centralSizeBytes); u32(centralStart); u16(0)
  return out
}
