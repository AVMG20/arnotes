import { ref } from 'vue'

/** True below Tailwind's `sm` breakpoint (phones). One shared listener for the whole app. */
export const isNarrow = ref(false)
if (typeof window !== 'undefined' && window.matchMedia) {
  const mq = window.matchMedia('(max-width: 639px)')
  isNarrow.value = mq.matches
  mq.addEventListener('change', e => { isNarrow.value = e.matches })
}

/** True from Tailwind's `lg` breakpoint (the Inbox shows the selected task beside the list). */
export const isSplit = ref(true)
if (typeof window !== 'undefined' && window.matchMedia) {
  const mq = window.matchMedia('(min-width: 1024px)')
  isSplit.value = mq.matches
  mq.addEventListener('change', e => { isSplit.value = e.matches })
}

/** True from Tailwind's `xl` breakpoint (e.g. the note comments rail beside the editor). */
export const isWide = ref(false)
if (typeof window !== 'undefined' && window.matchMedia) {
  const mq = window.matchMedia('(min-width: 1280px)')
  isWide.value = mq.matches
  mq.addEventListener('change', e => { isWide.value = e.matches })
}
