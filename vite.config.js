import { defineConfig } from 'vite';

export default defineConfig({
  root: './src',
  // Dove il finto backend trova i campioni di mondi veri (solo durante lo sviluppo).
  define: { __SAMPLES__: JSON.stringify(new URL('./src-tauri/target/campioni', import.meta.url).pathname.replace(/^\//, '')) },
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
