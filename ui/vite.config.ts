import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';
import { viteSingleFile } from 'vite-plugin-singlefile';

// One self-contained bundle/index.html: no CDN links, no eval, works offline.
export default defineConfig({
  base: './',
  plugins: [react(), viteSingleFile({ removeViteModuleLoader: true })],
  build: { outDir: 'bundle', target: 'es2022', modulePreload: false, sourcemap: false },
  server: { proxy: { '/v1': 'http://127.0.0.1:8787' } },
});
