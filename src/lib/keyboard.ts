/** Shared guards for the window-level keyboard shortcuts. */

/** Is this a text field (or anything else that takes the keystroke as text)? */
export function isTyping(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null
  return !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName))
}

/** A dialog, popover, menu or option list is open: it owns the keyboard. */
export const overlayOpen = () => !!document.querySelector('[role=dialog], [role=menu], [role=listbox]')
