import { ref, watch } from 'vue'
import { isDark, modeFor, type ThemeMode } from './themeMode'

export type { ThemeMode }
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
export const dark = ref(isDark(themeMode.value, systemDark()))

watch(themeMode, m => {
  dark.value = isDark(m, systemDark())
  try { localStorage.setItem(KEY, m) } catch { /* private mode */ }
})
watch(dark, v => {
  document.documentElement.classList.toggle('dark', v)
  // A manual toggle stores the explicit mode it lands on, so it survives a reload.
  themeMode.value = modeFor(themeMode.value, v, systemDark())
}, { immediate: true })
mq?.addEventListener('change', () => { if (themeMode.value === 'system') dark.value = systemDark() })
