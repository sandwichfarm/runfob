import { defineConfig } from 'vitepress'
import { readFile, writeFile } from 'node:fs/promises'
import { join } from 'node:path'
import { guides } from './guides.mjs'
import { readToolkitTable } from './toolkits.mjs'

const origin = 'https://runfob.sandwich.farm'
const base = '/docs/'
const urlFor = guide => origin + '/docs' + guide.path
const textFor = guide => origin + base + guide.slug + '.md'
const catalog = readToolkitTable()
const renderCatalog = source => source.replace('<!-- toolkit-catalog -->', catalog)

export default defineConfig({
  base,
  title: 'runfob docs',
  description: 'Prepare a bootable USB and run trusted GitHub Actions jobs on a spare PC.',
  lang: 'en',
  appearance: false,
  cleanUrls: false,
  head: [
    ['link', { rel: 'icon', href: base + 'runfob.svg', type: 'image/svg+xml' }],
    ['link', { rel: 'describedby', href: origin + base + 'llms.txt', type: 'text/plain' }],
    ['meta', { name: 'theme-color', content: '#fffefa' }],
    ['meta', { property: 'og:site_name', content: 'runfob' }],
    ['meta', { property: 'og:image', content: origin + '/social.png' }],
    ['meta', { name: 'twitter:card', content: 'summary_large_image' }]
  ],
  transformHead({ assets }) {
    // Use Vite's emitted names so preloads always match the CSS, including its content hashes.
    return assets
      .filter(path => /\/(?:ibm-plex-sans-latin-wght|space-grotesk-latin-wght|ibm-plex-mono-latin-500)-normal\.[\w-]+\.woff2$/.test(path))
      .map(href => ['link', { rel: 'preload', as: 'font', href, type: 'font/woff2', crossorigin: 'anonymous' }])
  },
  markdown: {
    theme: 'github-dark',
    anchor: { permalink: false },
    config(md) {
      md.core.ruler.before('normalize', 'runfob-release', state => {
        state.src = renderCatalog(state.src)
      })
    }
  },
  transformHtml(html, path) {
    // VitePress leaves the 404 mount point empty for its client router.
    if (!path.endsWith('404.html')) return
    return html.replace('</head>', '<meta name="robots" content="noindex"></head>')
      .replace('<body>', '<body><noscript><main class="manual"><h1>Guide not found</h1><a href="/docs/">Start with your first runner</a></main></noscript>')
  },
  transformPageData(page) {
    const guide = guides.find(g => g.slug + '.md' === page.relativePath)
    if (!guide) return
    const url = urlFor(guide)
    const description = page.frontmatter.description
    const title = page.title + ' · runfob docs'
    if (!description || !page.title) throw new Error('Missing metadata for ' + page.relativePath)
    const schema = {
      '@context': 'https://schema.org',
      '@type': 'TechArticle',
      headline: page.title,
      description,
      url,
      inLanguage: 'en',
      image: origin + '/social.png',
      about: {
        '@type': 'SoftwareApplication',
        name: 'runfob',
        applicationCategory: 'DeveloperApplication',
        operatingSystem: 'Linux',
        url: origin + '/'
      }
    }
    page.frontmatter.head = [
      ['link', { rel: 'canonical', href: url }],
      ['link', { rel: 'alternate', type: 'text/markdown', href: textFor(guide) }],
      ['meta', { property: 'og:type', content: 'article' }],
      ['meta', { property: 'og:title', content: title }],
      ['meta', { property: 'og:description', content: description }],
      ['meta', { property: 'og:url', content: url }],
      ['script', { type: 'application/ld+json' }, JSON.stringify(schema).replaceAll('<', '\\u003c')]
    ]
  },
  async buildEnd({ srcDir, outDir, pages }) {
    const missing = pages.filter(path => !guides.some(g => g.slug + '.md' === path))
    if (missing.length) throw new Error('Missing from docs navigation: ' + missing.join(', '))
    const index = [
      '# runfob documentation',
      '',
      '> Run trusted GitHub Actions jobs on a spare x86-64 UEFI PC from a bootable USB drive.',
      ''
    ]
    const sitemap = ['<?xml version="1.0" encoding="UTF-8"?>', '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">']
    let chapter
    for (const guide of guides) {
      const file = guide.slug + '.md'
      const input = await readFile(join(srcDir, file), 'utf8')
      const body = renderCatalog(input).replace(/^---\r?\n[\s\S]*?\r?\n---\r?\n+/, '')
        .replace('<SetupPath />', '[Connect GitHub](./connect.md) → [Write the USB](./prepare.md) → [Boot and run](./first-job.md)')
      await writeFile(join(outDir, file), body)
      if (guide.chapter !== chapter) {
        if (chapter) index.push('')
        chapter = guide.chapter
        index.push('## ' + chapter, '')
      }
      index.push('- [' + guide.name + '](' + textFor(guide) + ')')
      sitemap.push('  <url><loc>' + urlFor(guide) + '</loc></url>')
    }
    sitemap.push('</urlset>')
    await writeFile(join(outDir, 'llms.txt'), index.join('\n') + '\n')
    await writeFile(join(outDir, 'sitemap.xml'), sitemap.join('\n') + '\n')
  }
})
