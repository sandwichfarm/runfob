import { defineConfig } from 'vitepress'

export default defineConfig({
  title: 'USB runner · project review',
  description: 'A proposed live operating system for running GitHub Actions on a USB-booted PC.',
  lang: 'en',
  appearance: false,
  head: [
    ['meta', { name: 'robots', content: 'noindex,nofollow,noarchive' }],
    ['meta', { name: 'theme-color', content: '#f8f8f4' }],
    ['link', { rel: 'icon', href: 'data:,' }]
  ],
  lastUpdated: false,
  markdown: { headers: { level: [2] } },
  vite: { server: { fs: { strict: true } } }
})
