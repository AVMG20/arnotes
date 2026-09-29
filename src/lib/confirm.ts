import { shallowRef } from 'vue'

/** Promise-based replacement for window.confirm(), rendered by `ConfirmDialog.vue` (mounted once in App). */
export interface ConfirmOptions {
  title: string
  description?: string
  confirmLabel?: string
  cancelLabel?: string
  destructive?: boolean
}
interface Pending extends ConfirmOptions { resolve: (ok: boolean) => void }

export const pendingConfirm = shallowRef<Pending | null>(null)

export function confirmDialog(options: ConfirmOptions | string): Promise<boolean> {
  const opts = typeof options === 'string' ? { title: options } : options
  pendingConfirm.value?.resolve(false)
  // Deferred a frame: when triggered from a dropdown/context-menu item, the closing menu would
  // otherwise count as an outside interaction and dismiss the dialog immediately.
  return new Promise(resolve => { setTimeout(() => { pendingConfirm.value = { destructive: true, ...opts, resolve } }, 60) })
}
export function settleConfirm(ok: boolean) {
  const current = pendingConfirm.value
  pendingConfirm.value = null
  current?.resolve(ok)
}
