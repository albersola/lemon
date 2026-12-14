import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

const host = process.env.HOST && process.env.HOST !== '0.0.0.0' ? process.env.HOST : '127.0.0.1'
const backend = `http://${host}:${process.env.PORT ?? 3000}`

export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      '/api': backend,
      '/ws': { target: backend, ws: true },
    },
  },
})
