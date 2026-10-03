export type ThemeMode = 'light' | 'dark' | 'system'

/** Whether a mode renders dark, given what the OS currently prefers. */
export const isDark = (mode: ThemeMode, systemDark: boolean) => mode === 'system' ? systemDark : mode === 'dark'

/**
 * The mode to store after the effective theme became `dark` (e.g. a quick toggle). Unchanged when the
 * current mode already renders that way; otherwise the explicit light/dark mode, so it survives a reload.
 */
export const modeFor = (mode: ThemeMode, dark: boolean, systemDark: boolean): ThemeMode =>
  isDark(mode, systemDark) === dark ? mode : dark ? 'dark' : 'light'
