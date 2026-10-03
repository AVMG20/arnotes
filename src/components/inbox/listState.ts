import type { InjectionKey, Ref } from 'vue'

/**
 * Inbox row UI state (keyboard selection, expanded "+N" lists), provided by InboxPage and read by each
 * InboxListItem. Kept out of the list's slot so j/k re-renders only the two affected rows, never the
 * animated TransitionGroups (which measure every row on each render).
 */
export interface InboxListState { selected: Ref<string | null>; expanded: Ref<Set<string>> }
export const inboxListState: InjectionKey<InboxListState> = Symbol('inboxListState')
