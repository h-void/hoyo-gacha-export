import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'
import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import tailwindcss from '@tailwindcss/vite'

const __dirname = dirname(fileURLToPath(import.meta.url))

function resolve(dir) {
  return join(__dirname, dir)
}

const root = resolve('src/renderer')

export default defineConfig({
  root,
  resolve: {
    alias: {
      '@renderer': root,
      '@games': resolve('src/games')
    }
  },
  base: './',
  clearScreen: false,
  build: {
    outDir: resolve('dist'),
    emptyOutDir: true,
    chunkSizeWarningLimit: 2000
  },
  server: {
    port: Number(process.env.PORT) || 9080,
    strictPort: true
  },
  plugins: [
    vue(),
    tailwindcss()
  ],
  publicDir: resolve('static')
})
