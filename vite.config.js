import { defineConfig } from 'vite';

export default defineConfig({
  root: './src',
  build: {
    outDir: '../dist',
    emptyOutDir: true,
    // Le finestre moderne di Windows e macOS non hanno bisogno di codice per browser vecchi.
    target: ['chrome111', 'safari16'],
    modulePreload: false,
  },
  server: {
    port: 5173,
    strictPort: true,
  },
});
