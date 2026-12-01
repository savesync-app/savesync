import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// One build serves both the web console (served by the server) and the desktop app (Tauri).
export default defineConfig({
  plugins: [svelte()],
  base: './',
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    // During development the API runs on the default server port.
    proxy: { '/api': 'http://127.0.0.1:7283' },
    // The language files live in savesync-core, shared with the desktop app.
    fs: { allow: ['..'] },
  },
  build: { target: 'es2022', chunkSizeWarningLimit: 900 },
});
