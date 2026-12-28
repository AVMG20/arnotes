import { afterEach, describe, expect, it, vi } from 'vitest'
import { boot, call, calls, cleanup, NOW, tick, toastError } from './storeHarness'
import type { Note } from '@/lib/types'

const note = (id: number, extra: Partial<Note> = {}): Note => ({
  id, title: `Note ${id}`, excerpt: '', tags: [], pinned: false, visibility: 'private', project_id: null, author_id: 7,
  created_at: NOW, updated_at: NOW, content: '', can_edit: true, ...extra,
})
const LATER = '2026-10-03 12:00:05'

/** The notes store on a fake socket; `event` delivers a realtime message. */
async function start() {
  const ws = await boot([])
  let socket: { readyState: number; onopen?: () => void; onmessage?: (e: { data: string }) => void; send: () => void; close: () => void } | undefined
  vi.stubGlobal('WebSocket', Object.assign(class { readyState = 1; send() {} close() {} constructor() { socket = this as never } }, { OPEN: 1 }))
  const store = await import('@/stores/notes')
  ws.route.value = { name: 'notes', noteId: 1 }
  void store.loadNotes()
  call('GET', '/notes').answer(200, [note(1), note(2)])
  await tick()
  ws.connectRealtime()
  const event = (m: object) => socket!.onmessage!({ data: JSON.stringify({ group_id: 1, ...m }) })
  return { ws, store, event }
}
afterEach(cleanup)

describe('notes store', () => {
  it('keeps text that could not be saved and sends it when the connection is back', async () => {
    const { ws, store } = await start()
    store.noteSaves.save(1, { content: 'offline text' })
    call('PATCH', '/notes/1').answer(503, { error: 'down' })
    await tick()
    expect(toastError).toHaveBeenCalledTimes(1)
    expect(store.noteSaves.unsaved(1)).toEqual({ content: 'offline text' })
    ws.connected.value = false
    await tick()
    ws.connected.value = true
    await tick()
    const again = call('PATCH', '/notes/1')
    expect(again.body).toEqual({ content: 'offline text' })
    again.answer(200, note(1, { content: 'offline text', updated_at: LATER }))
    await tick()
    expect(store.noteSaves.unsaved(1)).toBeNull()
  })

  it('drops unsaved text when someone else signs in, not when the session expires', async () => {
    const { ws, store } = await start()
    store.noteSaves.save(1, { content: 'mine' })
    call('PATCH', '/notes/1').answer(401)
    const me = ws.me.value
    ws.me.value = null
    await tick()
    expect(store.notes.value).toEqual([])
    ws.me.value = me
    await tick()
    expect(store.noteSaves.unsaved(1)).toEqual({ content: 'mine' })
    ws.me.value = { ...me!, id: 8 }
    await tick()
    expect(store.noteSaves.unsaved(1)).toBeNull()
  })

  it('shows a pin from my other tab, but not the echo of a save this tab is making', async () => {
    const { store, event } = await start()
    event({ type: 'note', actor_id: 7, note: note(1, { pinned: true }) }) // a pin leaves updated_at alone
    expect(store.noteById.value.get(1)?.pinned).toBe(true)
    void store.setPinned(1, false)
    event({ type: 'note', actor_id: 7, note: note(1, { pinned: true }) })
    expect(store.noteById.value.get(1)?.pinned).toBe(false)
  })

  it('does not report notes deleted in this tab as gone', async () => {
    const { store, event } = await start()
    void store.deleteNote(1)
    event({ type: 'note', actor_id: 7, id: 1, deleted: true })
    expect(store.remoteNote.value).toBeNull()
    event({ type: 'note', actor_id: 7, id: 2, deleted: true }) // my other tab
    expect(store.remoteNote.value).toMatchObject({ id: 2, deleted: true })
  })

  it('keeps a save that finished while an older list was on its way', async () => {
    const { store } = await start()
    void store.loadNotes()
    const list = call('GET', '/notes')
    void store.saveNote(1, { title: 'New' })
    call('PATCH', '/notes/1').answer(200, note(1, { title: 'New', updated_at: LATER }))
    await tick()
    list.answer(200, [note(1), note(2)])
    await tick()
    expect(store.noteById.value.get(1)?.title).toBe('New')
  })

  it('asks for no notes after switching to a workspace where I am a Client', async () => {
    const { ws } = await start()
    calls.length = 0
    ws.data.value = { ...ws.data.value, group: { id: 2, name: 'Client side', role: 'Client' } }
    await tick()
    expect(calls.map(c => c.path)).not.toContain('/notes')
  })
})
