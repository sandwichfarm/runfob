import { strict as assert } from 'node:assert'
import { existsSync, readFileSync } from 'node:fs'
import { server } from './server.mjs'
import { chromium } from 'playwright'
import { AxeBuilder } from '@axe-core/playwright'
import { guides } from '../.vitepress/guides.mjs'
import { toolkitTable } from '../.vitepress/toolkits.mjs'

const production = 'https://runfob.sandwich.farm/docs/'

function verifyCatalog() {
  const manifest = {
    schema: 1,
    version: '0.1.0-test.2',
    components: ['efi', 'host', 'worker', 'node', 'python', 'rust', 'native'].map(id =>
      ({ id, version: '1.2.3', bytes: 1048576, label: id + '-test', unused: 'never-publish-me' }))
  }
  const rendered = toolkitTable(manifest)
  assert(rendered.includes('1,048,576 bytes'))
  assert(rendered.includes('node-test'))
  assert(!rendered.includes('never-publish-me'))
  assert.match(toolkitTable(undefined, { runner: { version: 'A.2' } }), /A\.2/)
  assert.throws(() => toolkitTable({ ...manifest, schema: 2 }))
  assert.throws(() => toolkitTable({ ...manifest, version: '<script>' }))
  assert.throws(() => toolkitTable({ ...manifest, components: manifest.components.slice(1) }))
  assert.throws(() => toolkitTable({ ...manifest, components: [...manifest.components, manifest.components[0]] }))
  manifest.components[1].bytes = -2
  assert.throws(() => toolkitTable(manifest))
}

verifyCatalog()

await new Promise(r => server.listen(0, '127.0.0.1', r))
const host = 'http://127.0.0.1:' + server.address().port
const base = host + '/docs/'
const browser = await chromium.launch().catch(error => {
  server.close()
  throw error
})
const errors = []

async function tab(options) {
  const context = await browser.newContext(options)
  const page = await context.newPage()
  page.setDefaultTimeout(5000)
  page.on('pageerror', e => errors.push(e.message))
  page.on('response', r => {
    if (r.status() >= 400 && !r.url().endsWith('/missing.html')) errors.push(r.status() + ' ' + r.url())
  })
  await page.route('**/*', route => {
    const url = new URL(route.request().url())
    if (url.origin === host) return route.continue()
    errors.push('External request during local reading: ' + url.origin)
    return route.abort()
  })
  return page
}

async function audit(page) {
  const { violations } = await new AxeBuilder({ page }).analyze()
  assert.deepEqual(violations.map(v => ({
    id: v.id, nodes: v.nodes.map(n => [n.target, n.failureSummary])
  })), [], 'Accessibility issue on ' + page.url())
}

async function load(page, path) {
  const result = await page.goto(base + path)
  assert.equal(result.status(), 200)
  await page.locator('.ready').waitFor()
  await page.evaluate(() => document.fonts.ready)
}

async function verifyPages() {
  const titles = new Set()
  const descriptions = new Set()
  const links = new Set()
  const anchors = new Map()
  const sitemap = await (await fetch(base + 'sitemap.xml')).text()
  const textIndex = await (await fetch(base + 'llms.txt')).text()
  const p = await tab({ viewport: { width: 1220, height: 900 } })

  for (const guide of guides) {
    const path = guide.path.slice(1)
    const canonical = production + path
    const response = await fetch(base + path)
    assert.equal(response.status, 200)
    const source = await response.text()
    assert.match(source, /<h1[^>]*>.+<\/h1>/, 'Server-rendered guide missing')
    assert(source.includes('rel="canonical" href="' + canonical + '"'))
    assert(sitemap.includes('<loc>' + canonical + '</loc>'))
    assert(textIndex.includes(production + guide.slug + '.md'))
    const text = await fetch(base + guide.slug + '.md')
    assert.equal(text.headers.get('content-type'), 'text/markdown')
    const markdown = await text.text()
    assert.match(markdown, /^# .+/)
    assert.doesNotMatch(markdown, /<SetupPath|toolkit-catalog|\bRunfob\b|\bRUNFOB\b/)
    for (const [, href] of markdown.matchAll(/\]\((\.\/[^)]+)\)/g)) {
      links.add(new URL(href, base).href)
    }

    await load(p, path)
    assert.equal(await p.locator('h1').count(), 1)
    if (guide.slug === 'reference') {
      assert.equal(await p.locator('table').nth(2).locator('tbody tr').count(), 5)
      assert(markdown.includes('Node.js with npm, pnpm and Yarn'))
    }
    if (guide.slug === 'prepare') {
      const fixture = '../crates/cli/tests/fixtures/setup.txt'
      const excerpt = await p.locator('.language-text code').textContent()
      if (existsSync(fixture)) assert(readFileSync(fixture, 'utf8').replaceAll('\r\n', '\n').includes(excerpt.trim()))
    }
    assert.equal(await p.locator('#contents [aria-current]').textContent(), guide.name)
    titles.add(await p.title())
    descriptions.add(await p.locator('meta[name="description"]').getAttribute('content'))
    const article = JSON.parse(await p.locator('script[type="application/ld+json"]').textContent())
    assert.equal(article.url, canonical)
    assert.equal(article.headline, await p.locator('h1').textContent())
    assert.equal(await p.locator('meta[property="og:url"]').getAttribute('content'), canonical)
    assert.equal(await p.locator('link[type="text/markdown"]').getAttribute('href'), production + guide.slug + '.md')
    assert.equal(await p.locator('link[rel="describedby"]').getAttribute('href'), production + 'llms.txt')
    const ids = await p.locator('[id]').evaluateAll(nodes => nodes.map(n => n.id))
    assert.equal(new Set(ids).size, ids.length, 'Duplicate ID on ' + path)
    anchors.set('/docs/' + path, new Set(ids))
    for (const href of await p.locator('a').evaluateAll(nodes => nodes.map(n => n.href))) links.add(href)
    await audit(p)

    for (const width of [765, 375, 280]) {
      await p.setViewportSize({ width, height: 860 })
      const extra = await p.evaluate(() => document.documentElement.scrollWidth - innerWidth)
      assert.equal(extra, 0, path + ' overflows at ' + width)
    }
    await audit(p)
    await p.setViewportSize({ width: 1220, height: 900 })
  }
  assert.equal(titles.size, guides.length)
  assert.equal(descriptions.size, guides.length)
  const allowed = new Set(['docs.github.com', 'github.com', 'jqlang.org', 'wicg.github.io', 'runfob.sandwich.farm'])
  for (const href of links) {
    const url = new URL(href)
    if (url.origin !== host) {
      assert.equal(url.protocol, 'https:')
      assert(allowed.has(url.hostname), 'Unexpected destination ' + href)
      continue
    }
    assert.equal((await fetch(href)).status, 200, 'Broken link ' + href)
    assert(!href.endsWith('#'), 'Empty target ' + href)
    if (!url.hash) continue
    const path = url.pathname.replace(/\.md$/, '.html').replace(/index\.html$/, '')
    assert(anchors.get(path)?.has(decodeURIComponent(url.hash.slice(1))), 'Missing anchor ' + href)
  }
  console.log('Checked ' + guides.length + ' guides, ' + links.size + ' links, SEO, Markdown and desktop/mobile accessibility.')
  await p.context().close()
}

async function verifyStableStartup() {
  const p = await tab({ viewport: { width: 412, height: 823 }, deviceScaleFactor: 1.75, isMobile: true })
  const scripts = Promise.withResolvers()
  const fonts = Promise.withResolvers()
  const position = () => p.evaluate(() => ['.book-body', '#guide', '.article li:last-child'].map(selector =>
    document.querySelector(selector).getBoundingClientRect().top
  ))
  try {
    // Let the server-rendered guide paint, then hydrate, then finish the font downloads.
    await p.route('**/*.js', async route => { await scripts.promise; await route.continue() })
    await p.route('**/*.woff2', async route => { await fonts.promise; await route.continue() })
    await p.goto(base, { waitUntil: 'commit' })
    await p.waitForFunction(() => performance.getEntriesByName('first-contentful-paint').length > 0)
    const initial = await position()
    const links = await p.locator('link[rel="preload"][as="font"][crossorigin]').evaluateAll(nodes => nodes.map(n => n.href))
    assert.equal(new Set(links).size, 3)
    for (const url of links) assert(url.startsWith(base + 'assets/'), 'Incorrect font base path ' + url)
    scripts.resolve()
    await p.locator('.ready .finder').waitFor()
    assert.deepEqual(await position(), initial, 'The mobile header moved the guide during hydration')
    fonts.resolve()
    await p.waitForLoadState('load')
    await p.evaluate(() => document.fonts.ready)
    assert.deepEqual(await position(), initial, 'A late font download moved the checklist')
  } finally {
    scripts.resolve()
    fonts.resolve()
    await p.context().close()
  }
  console.log('Checked mobile guide positions before and after script and font loading.')
}

async function verifyControls() {
  const p = await tab({ permissions: ['clipboard-read', 'clipboard-write'] })
  await load(p, '')
  await p.keyboard.press('Tab')
  await p.keyboard.press('Enter')
  assert.equal(await p.evaluate(() => document.activeElement.id), 'guide')
  for (const [phrase, slug] of [
    ['safe graphics', 'boot'], ['run history', 'history'], ['WebUSB', 'webusb'],
    ['lost drive', 'credentials'], ['workflow dispatch', 'first-job'], ['clock error', 'troubleshooting']
  ]) {
    await p.keyboard.press('/')
    await p.getByRole('combobox').fill(phrase)
    await p.keyboard.press('Enter')
    await p.waitForURL(base + slug + '.html')
    await p.locator('#contents [aria-current][href$="' + slug + '.html"]').waitFor()
    assert.equal(await p.evaluate(() => document.activeElement.id), 'guide')
  }
  await p.keyboard.press('/')
  await p.getByRole('combobox').fill('zzzzzz')
  assert(await p.locator('.matches [role=status]').isVisible())
  await audit(p)
  await p.keyboard.press('Escape')
  await p.keyboard.press('/')
  await p.keyboard.press('ArrowUp')
  await audit(p)
  await p.keyboard.press('Enter')
  await p.waitForURL(base + 'security.html')
  await p.locator('.docs-link').click()
  await p.waitForURL(base)
  for (const [caption, dest] of [['Connect GitHub', 'connect'], ['Write USB', 'prepare'], ['Boot & run', 'first-job']]) {
    await p.locator('.schematic').getByRole('link', { name: caption }).click()
    await p.waitForURL(base + dest + '.html')
    await p.locator('.docs-link').click()
    await p.waitForURL(base)
  }

  await p.locator('.forward').click()
  await p.waitForURL(base + 'install.html')
  const commands = [
    'curl -fsSL https://runfob.sandwich.farm/get | sh',
    'wget -qO- https://runfob.sandwich.farm/get | sh',
    'curl.exe -fsSL https://runfob.sandwich.farm/ps | pwsh -'
  ]
  for (const [i, command] of commands.entries()) {
    await p.locator('button.copy').nth(i).click()
    await p.locator('button.copied').nth(i).waitFor()
    assert.equal(await p.evaluate(() => navigator.clipboard.readText()), command)
  }
  await p.evaluate(() => Object.defineProperty(navigator, 'clipboard', { value: undefined }))
  await p.locator('button.copy').first().click()
  assert.equal(await p.evaluate(() => window.getSelection().toString()), commands[0])
  assert.match(await p.locator('.notice').textContent(), /Text selected/)
  for (const step of ['connect', 'prepare', 'boot', 'first-job', 'workers']) {
    await p.locator('.forward').click()
    await p.waitForURL(base + step + '.html')
    await p.locator('#contents [aria-current][href$="' + step + '.html"]').waitFor()
  }
  await p.context().close()

  const mobile = await tab({ viewport: { width: 280, height: 720 }, hasTouch: true, isMobile: true })
  await load(mobile, '')
  await mobile.locator('.contents-toggle').tap()
  await mobile.locator('#contents [aria-current]').waitFor()
  await mobile.keyboard.press('Escape')
  assert.equal(await mobile.locator('#contents').isVisible(), false)
  await mobile.locator('.contents-toggle').tap()
  await mobile.locator('#contents a[href$="history.html"]').tap()
  await mobile.waitForURL(base + 'history.html')
  await mobile.getByRole('combobox').fill('USB flashing')
  await mobile.getByRole('option').first().tap()
  await mobile.waitForURL(base + 'webusb.html')
  await mobile.context().close()

  const staticPage = await tab({ javaScriptEnabled: false, viewport: { width: 350, height: 730 } })
  await staticPage.goto(base)
  assert.equal(await staticPage.locator('#contents a:visible').count(), guides.length)
  await staticPage.locator('.forward').click()
  await staticPage.waitForURL(base + 'install.html')
  assert((await staticPage.locator('pre').first().textContent()).includes(commands[0]))
  assert.equal(await staticPage.locator('button.copy:visible').count(), 0)
  const missing = await staticPage.goto(base + 'missing.html')
  assert.equal(missing.status(), 404)
  assert.equal(await staticPage.locator('h1').textContent(), 'Guide not found')
  await staticPage.context().close()
  console.log('Checked keyboard and touch navigation, search, clipboard fallback, no-JS reading and 404.')
}

try {
  await verifyPages()
  await verifyStableStartup()
  await verifyControls()
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
  server.close()
}
