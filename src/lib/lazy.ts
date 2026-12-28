import { defineAsyncComponent, defineComponent, h, type Component } from 'vue'

/*
 * Code splitting: pages, project views, the task panel and the rich text editor are separate chunks.
 * App.vue loads the chunk of the page being opened together with the data and fetches the others
 * once the browser is idle, so opening something later normally doesn't wait.
 *
 * Chunk files are hashed and replaced on every deploy: a tab still running the old version can ask
 * for a file that is gone. Then the page reloads into the new version (same address), once.
 */
type Loader<T extends Component> = () => Promise<{ default: T }>
const RELOADED_KEY = 'arnotes-reloaded-from'
const entrySrc = () => document.querySelector('script[type=module][src]')?.getAttribute('src') ?? ''

/** Is the server running another build than this tab? */
async function newVersion(): Promise<boolean> {
  const src = entrySrc()
  if (!src) return false
  try {
    const response = await fetch('/', { cache: 'no-store' })
    return response.ok && !(await response.text()).includes(src)
  } catch { return false } // offline
}
/** Reloads into the new version; false when there is none or a reload from this one didn't help. */
async function reloadForNewVersion(): Promise<boolean> {
  if (!await newVersion()) return false
  try {
    if (sessionStorage.getItem(RELOADED_KEY) === entrySrc()) return false
    sessionStorage.setItem(RELOADED_KEY, entrySrc())
  } catch { return false } // no storage: could loop
  location.reload()
  return true
}

const LoadError = defineComponent({
  name: 'LoadError',
  setup: () => () => h('div', { class: 'grid min-h-24 flex-1 place-content-center gap-2 p-4 text-center text-[13px] text-muted-foreground', role: 'alert' }, [
    h('p', "Couldn't load this part of the app."),
    h('button', { type: 'button', class: 'chip mx-auto', onClick: () => location.reload() }, 'Reload'),
  ]),
})

/**
 * An async component that survives a network blip (one retry) and a new deploy (reload). `reload: false`
 * where that would throw away what someone is typing: it shows a Reload button instead.
 */
export function lazy<T extends Component>(loader: Loader<T>, options: { loading?: Component; delay?: number; reload?: boolean } = {}): T {
  return defineAsyncComponent<T>({
    loader,
    loadingComponent: options.loading,
    delay: options.delay ?? 150,
    errorComponent: LoadError,
    onError(_error, retry, fail, attempts) {
      if (attempts === 1) setTimeout(retry, 500)
      else if (options.reload === false) fail()
      else void reloadForNewVersion().then(reloading => { if (!reloading) fail() })
    },
  })
}

/** Loads chunks one by one while the browser is idle (not on a metered connection). Failures wait for the real use. */
export function prefetchIdle(loaders: (() => Promise<unknown>)[]) {
  if ((navigator as { connection?: { saveData?: boolean } }).connection?.saveData) return
  const idle = (fn: () => void) => ('requestIdleCallback' in window ? requestIdleCallback(fn, { timeout: 3000 }) : setTimeout(fn, 300))
  const queue = [...loaders]
  const next = () => {
    const load = queue.shift()
    if (load) idle(() => { load().then(next, () => {}) })
  }
  next()
}
