import { ref } from 'vue'

/** True below Tailwind's `sm` breakpoint (phones). One shared listener for the whole app. */
export const isNarrow = ref(false)
if (typeof window !== 'undefined' && window.matchMedia) {
  const mq = window.matchMedia('(max-width: 639px)')
  isNarrow.value = mq.matches
  mq.addEventListener('change', e => { isNarrow.value = e.matches })
}
