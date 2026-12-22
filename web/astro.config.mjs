import { defineConfig } from 'astro/config'
import { origin } from './src/lib/product.ts'

export default defineConfig({
  site: origin + '/',
  output: 'static',
  build: { inlineStylesheets: 'never' },
  vite: { build: { assetsInlineLimit: 0 } },
  devToolbar: { enabled: false }
})
