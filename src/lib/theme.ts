import { ref, watch } from 'vue'

export type ThemeMode = 'light' | 'dark' | 'system'
const KEY = 'arnotes-theme'

function read(): ThemeMode {
  try {
    const v = localStorage.getItem(KEY)
    return v === 'light' || v === 'dark' ? v : 'system'
  } catch { return 'system' }
}
const mq = typeof window !== 'undefined' && window.matchMedia ? window.matchMedia('(prefers-color-scheme: dark)') : null
const systemDark = () => mq?.matches ?? true

/** The user's choice (Profile → Theme, per browser): light, dark, or follow the OS (live, the default). */
export const themeMode = ref<ThemeMode>(read())
/** The effective theme. Writable for the quick toggles (`dark = !dark` picks an explicit light/dark mode). */
export const dark = ref(themeMode.value === 'system' ? systemDark() : themeMode.value === 'dark')

watch(themeMode, m => {
  dark.value = m === 'system' ? systemDark() : m === 'dark'
  try { localStorage.setItem(KEY, m) } catch { /* private mode */ }
})
watch(dark, v => {
  document.documentElement.classList.toggle('dark', v)
  // A manual toggle away from what the OS reports leaves "system" mode.
  if (themeMode.value === 'system' && v !== systemDark()) themeMode.value = v ? 'dark' : 'light'
}, { immediate: true })
mq?.addEventListener('change', () => { if (themeMode.value === 'system') dark.value = systemDark() })
