import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import tailwindcss from '@tailwindcss/vite'

export default defineConfig({
  plugins: [vue(), tailwindcss()],
  resolve: { alias: { '@': new URL('./src', import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1') } },
  // The entry and the (lazy) rich text editor are ~600 kB each before gzip: tiptap/ProseMirror and Vue + reka-ui don't split further.
  // Shared slivers (single icons, small helpers) are merged instead of each becoming a request.
  build: { chunkSizeWarningLimit: 650, rollupOptions: { output: { experimentalMinChunkSize: 10_000 } } },
  server: { proxy: { '/api': { target: 'http://127.0.0.1:3001', ws: true }, '/mcp': 'http://127.0.0.1:3001' } },
})
