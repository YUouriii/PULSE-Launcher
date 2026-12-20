import { defineConfig } from 'vite'

// Cargo writes into src-tauri/target while the dev server runs. Watching that
// folder can crash Vite with EBUSY during a link, so keep it out of the watcher.
export default defineConfig({
  server: {
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
})
