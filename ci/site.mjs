import { lstat, mkdir, readdir, readFile, writeFile } from 'node:fs/promises'
import { dirname, isAbsolute, join, relative, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'
import { parseArgs } from 'node:util'
import { description, origin, repository } from '../web/src/lib/product.ts'

const web = fileURLToPath(new URL('../web/dist/', import.meta.url))
const docs = fileURLToPath(new URL('../docs/.vitepress/dist/', import.meta.url))

async function readTree(files, dir, base = '') {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name)
    const key = base + entry.name
    if (entry.isDirectory()) await readTree(files, path, key + '/')
    else if (!entry.isFile()) throw new Error('Expected a regular file at ' + path)
    else if (files.has(key)) throw new Error('Duplicate public path ' + key)
    else files.set(key, await readFile(path))
  }
}

function text(files, key) {
  const contents = files.get(key)?.toString('utf8').trim()
  if (!contents) throw new Error('Missing or empty build file ' + key)
  return contents
}

// In the combined manual, relative links still belong to their original guide.
// Preserve code examples verbatim, including shell comments and fragments.
function chapter(body, source) {
  let fence
  return body.split('\n').map(line => {
    const marker = line.match(/^\s*(`{3,}|~{3,})/)?.[1]
    if (marker && !fence) fence = marker
    else if (marker && marker === fence) fence = undefined
    if (fence || marker) return line
    return line.replace(/^(#{1,5}) /, '#$1 ')
      .replace(/\]\(([^)\s]+)\)/g, (_, href) => '](' + new URL(href, source).href + ')')
  }).join('\n')
}

function describe(files, page, index) {
  const html = text(files, page)
  if (!html.includes('</head>')) throw new Error('Missing HTML head in ' + page)
  if (html.includes('rel="describedby"')) return
  const link = '<link rel="describedby" type="text/plain" href="' + origin + index + '">'
  files.set(page, html.replace('</head>', link + '</head>'))
}

function discovery(files) {
  const index = text(files, 'docs/llms.txt')
  if (!index.includes('## ')) throw new Error('Missing guide sections in docs/llms.txt')
  const sections = index.slice(index.indexOf('## '))
  const pages = [origin + '/']
  const content = [text(files, 'index.md')]
  const sitemap = text(files, 'docs/sitemap.xml')
  describe(files, 'index.html', '/llms.txt')
  // VitePress already orders the guides by task. Use its index for both views.
  for (const [, href] of sections.matchAll(/^- \[[^\]]+\]\(([^)]+)\)/gm)) {
    const url = new URL(href)
    if (url.origin !== origin || !/^\/docs\/[a-z0-9-]+\.md$/.test(url.pathname)) {
      throw new Error('Expected a local Markdown guide at ' + href)
    }
    const key = url.pathname.slice(1)
    const html = key.replace(/\.md$/, '.html')
    const canonical = origin + '/' + html.replace(/index\.html$/, '')
    if (pages.includes(canonical) || !sitemap.includes('<loc>' + canonical + '</loc>')) {
      throw new Error('Inconsistent guide index for ' + canonical)
    }
    describe(files, html, '/docs/llms.txt')
    pages.push(canonical)
    content.push(chapter(text(files, key), url) + '\n\n[Source guide](' + href + ')')
  }
  const guides = [...files.keys()].filter(key => key.startsWith('docs/') && key.endsWith('.md'))
  if (!guides.length || pages.length !== guides.length + 1) throw new Error('Incomplete documentation index')

  return {
    'robots.txt': 'User-agent: *\nAllow: /\n\nSitemap: ' + origin + '/sitemap.xml\n',
    'sitemap.xml': [
      '<?xml version="1.0" encoding="UTF-8"?>',
      '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">',
      ...pages.map(url => '  <url><loc>' + url + '</loc></url>'),
      '</urlset>', ''
    ].join('\n'),
    'llms.txt': [
      '# runfob',
      '> ' + description,
      'Prepare a USB drive on macOS, Windows or Linux. The live PC needs x86-64, UEFI USB boot and internet access. Confirming a write erases the selected drive.',
      '## Overview',
      '- [Requirements and installation commands](' + origin + '/index.md)\n' +
      '- [Complete manual in one file](' + origin + '/llms-full.txt)',
      sections,
      '## Project',
      '- [Source code](' + repository + ')\n- [Releases](' + repository + '/releases)\n'
    ].join('\n\n'),
    'llms-full.txt': content.join('\n\n---\n\n') + '\n'
  }
}

async function assemble(assets, out) {
  for (const dir of [web, docs, assets]) {
    if (!(await lstat(dir)).isDirectory()) throw new Error('Expected a directory at ' + dir)
    const path = relative(dir, out)
    if (!isAbsolute(path) && !path.startsWith('..' + sep) && path !== '..') {
      throw new Error('Choose an output directory outside the build inputs')
    }
  }
  const files = new Map()
  await readTree(files, web)
  await readTree(files, docs, 'docs/')

  // Only the pinned bootstrap scripts belong on the website. Do not copy the
  // release directory or normalize the blank line that terminates PowerShell.
  for (const name of ['get', 'ps']) {
    const path = join(assets, name)
    if (!(await lstat(path)).isFile()) throw new Error('Expected a regular script at ' + path)
    const bytes = await readFile(path)
    if (!bytes.toString().trim() || bytes.includes('@@')) throw new Error('Missing installer pins in ' + name)
    if (files.has(name)) throw new Error('Duplicate public path ' + name)
    files.set(name, bytes)
  }
  for (const [name, body] of Object.entries(discovery(files))) {
    if (files.has(name)) throw new Error('Duplicate public path ' + name)
    files.set(name, body)
  }

  // Validate inputs before creating the output, and never merge into a stale deployment.
  await mkdir(dirname(out), { recursive: true })
  await mkdir(out)
  for (const [key, body] of files) {
    const path = join(out, key)
    await mkdir(dirname(path), { recursive: true })
    await writeFile(path, body, { flag: 'wx' })
  }
  console.log('Assembled ' + files.size + ' public files at ' + out)
}

try {
  const { values } = parseArgs({ options: { assets: { type: 'string' }, out: { type: 'string' } } })
  if (!values.assets || !values.out) throw new Error('Usage: node ci/site.mjs --assets DIR --out NEW_DIR')
  await assemble(resolve(values.assets), resolve(values.out))
} catch (error) {
  console.error(error.message)
  process.exitCode = 1
}
