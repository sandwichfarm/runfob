import test, { after, before } from 'node:test'
import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { resolve } from 'node:path'
import { chromium, webkit } from 'playwright'
import AxeBuilder from '@axe-core/playwright'
import { platforms, repository } from '../src/lib/product.ts'
import { fixture, manifestFile } from './release.mjs'
import { serve } from './serve.mjs'

const engine = process.env.RUNFOB_TEST_BROWSER === 'webkit' ? webkit : chromium
const screenshots = 'test-results/' + engine.name()
let browser, server, withManifest, withBlog

function fixtureServer(name, blog = '') {
  const outDir = resolve('test-results/' + name)
  const manifest = manifestFile(resolve('test-results/fixture-release.json'))
  execFileSync(process.execPath, ['node_modules/astro/bin/astro.mjs', 'build', '--outDir', outDir], {
    env: { ...process.env, RUNFOB_MANIFEST: manifest, RUNFOB_BLOG_URL: blog, ASTRO_TELEMETRY_DISABLED: '1' }
  })
  return serve(outDir)
}

before(async () => {
  browser = await engine.launch()
  server = await serve('dist')
  withManifest = await fixtureServer('fixture-site')
  withBlog = await fixtureServer('fixture-blog', 'https://example.org/blog/(usb)?kit=node&mode=ram#install')
})
after(async () => {
  await browser?.close()
  await Promise.all([server?.close(), withManifest?.close(), withBlog?.close()])
})

async function open(t, { root = server, hash = '', js = true, client = browser, init } = {}) {
  const context = await client.newContext({ javaScriptEnabled: js })
  const unexpected = []
  t.after(async () => {
    await context.close()
    assert.deepEqual(unexpected, [])
  })
  await context.route('**/*', route => {
    const url = new URL(route.request().url())
    if (url.origin === root.url && !url.search) return route.continue()
    unexpected.push(url.toString())
    return route.abort()
  })
  if (init) await context.addInitScript(init)
  const page = await context.newPage()
  page.on('pageerror', error => unexpected.push(error.message))
  page.on('response', response => {
    if (response.status() >= 400) unexpected.push(response.url())
  })
  page.setDefaultTimeout(5000)
  await page.goto(root.url + '/' + hash)
  if (js) await page.evaluate(() => document.fonts.ready)
  return page
}

async function noViolations(page) {
  const { violations } = await new AxeBuilder({ page }).analyze()
  assert.deepEqual(violations.map(v => ({ rule: v.id, nodes: v.nodes.map(n => n.target) })), [])
}

const byName = (page, role, name) => page.getByRole(role, { name, exact: true })
async function mockClipboard(page) {
  await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', {
    configurable: true, value: { writeText: async value => { window.copied = value } }
  }))
}

test('the accessible installer works with scripting disabled', async t => {
  const page = await open(t, { js: false })
  assert.equal(await byName(page, 'link', 'Docs').getAttribute('href'), '/docs/')
  assert.equal(await byName(page, 'link', 'GitHub').getAttribute('href'), repository)
  assert.equal(await byName(page, 'link', 'Plan USB').getAttribute('href'), '/docs/webusb.html')
  assert.equal(await page.getByRole('button').count(), 0)
  for (const { name, command } of platforms) {
    await byName(page, 'radio', name).check()
    assert.equal(await page.getByRole('code').textContent(), command)
  }
})

test('optional Blog is a static link between Docs and GitHub, including on narrow screens', async t => {
  const plain = await open(t, { root: withManifest, js: false })
  assert.equal(await byName(plain, 'link', 'Blog').count(), 0)
  const page = await open(t, { root: withBlog })
  const url = 'https://example.org/blog/%28usb%29?kit=node&mode=ram#install'
  const blog = byName(page, 'link', 'Blog')
  assert.equal(await blog.getAttribute('href'), url)
  const markdown = await page.request.get(withBlog.url + '/index.md')
  assert((await markdown.text()).includes('- [Blog](' + url + ')'))
  const tab = engine === webkit ? 'Alt+Tab' : 'Tab'
  await byName(page, 'link', 'Docs').focus()
  await page.keyboard.press(tab)
  assert(await blog.evaluate(el => el === document.activeElement))
  await page.keyboard.press(tab)
  assert(await byName(page, 'link', 'GitHub').evaluate(el => el === document.activeElement))
  for (const width of [1220, 481, 390, 350, 336, 320, 316, 288, 280]) {
    await page.setViewportSize({ width, height: 720 })
    const wordmark = await page.locator('.wordmark').boundingBox()
    const nav = await page.locator('header nav').boundingBox()
    assert(nav.x >= wordmark.x + wordmark.width + 6, 'Logo clearance at ' + width)
    assert(nav.height <= 40 && nav.x + nav.width <= width, 'Single-row navigation at ' + width)
    assert(await blog.isVisible())
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width)
  }
  await noViolations(page)
})

test('the visible installer command and clipboard agree for every OS', async t => {
  const page = await open(t)
  await mockClipboard(page)
  for (const { name, command } of platforms) {
    await byName(page, 'radio', name).check()
    assert.equal(await page.getByRole('code').textContent(), command)
    await byName(page, 'button', 'Copy install command').click()
    assert.equal(await page.evaluate(() => window.copied), command)
    assert.equal(await page.getByRole('status').innerText(), 'Command copied.')
  }
})

test('a late clipboard result never acknowledges the wrong command', async t => {
  const page = await open(t)
  await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', {
    value: { writeText: () => new Promise(resolve => { window.complete = resolve }) }
  }))
  await byName(page, 'button', 'Copy install command').click()
  await byName(page, 'radio', 'Linux').check()
  await page.evaluate(() => window.complete())
  assert.match(await page.getByRole('status').innerText(), /Install the setup CLI/)
})

test('denied clipboard permission selects the exact command, including wrapped plans', async t => {
  const page = await open(t)
  await page.setViewportSize({ width: 350, height: 720 })
  await page.evaluate(() => Object.defineProperty(navigator, 'clipboard', {
    value: { writeText: () => Promise.reject(new Error('Permission denied')) }
  }))
  await byName(page, 'radio', 'Windows').check()
  for (const name of ['Copy install command', 'Copy setup command']) {
    if (name === 'Copy setup command') await byName(page, 'link', 'Plan USB').click()
    await byName(page, 'button', name).click()
    assert.match(await page.getByRole('status').innerText(), /Command selected/)
    assert.equal(await page.evaluate(() => getSelection().toString()), await page.getByRole('code').textContent())
  }
})

test('the planner consumes release sizes, works by keyboard, and keeps choices local', async t => {
  const page = await open(t, { root: withManifest, hash: '#plan' })
  await mockClipboard(page)
  const schema = JSON.parse(await page.locator('[type="application/ld+json"]').textContent())
  assert.equal(schema.softwareVersion, fixture.version)
  assert.equal(await page.locator('#plan').evaluate(el => el === document.activeElement), true)
  assert.deepEqual(await page.locator('.sizes dd').allTextContents(), ['1.75 GiB', '0 MiB'])
  const requests = []
  page.on('request', request => requests.push(request.url()))
  const tab = engine === webkit ? 'Alt+Tab' : 'Tab'
  await page.keyboard.press(tab)
  await page.keyboard.press('Space')
  for (let i = 0; i < 4; i++) await page.keyboard.press(tab)
  await page.keyboard.press('ArrowRight')
  await page.keyboard.press(tab)
  await page.keyboard.press('ArrowRight')
  assert.equal(await byName(page, 'radio', 'Download at boot').isChecked(), true)
  assert.equal(await byName(page, 'radio', '1').isChecked(), true)
  assert.deepEqual(await page.locator('.sizes dd').allTextContents(), ['723 MiB', '852 MiB'])
  const expected = 'runfob setup --tools python,rust --delivery download --workers 1'
  assert.equal(await page.getByRole('code').textContent(), expected)
  await byName(page, 'button', 'Copy setup command').click()
  assert.equal(await page.evaluate(() => window.copied), expected)
  await page.keyboard.press('Escape')
  await page.locator('.hero').waitFor()
  assert(await byName(page, 'link', 'Plan USB').evaluate(el => el === document.activeElement))
  await byName(page, 'link', 'Plan USB').click()
  await page.locator('#plan').waitFor()
  assert.equal(await page.getByRole('code').textContent(), expected)
  assert.deepEqual(requests, [])
  assert.equal(await page.evaluate(() => localStorage.length + sessionStorage.length), 0)
  assert.equal(new URL(page.url()).hash, '#plan')
  assert.equal(new URL(page.url()).search, '')
  await byName(page, 'link', 'Install runfob').click()
  await page.waitForURL(/#install$/)
  await page.locator('.hero').waitFor()
  assert(await byName(page, 'radio', 'macOS').evaluate(el => el === document.activeElement))
})

test('all and no optional tools produce usable commands and match the byte totals', async t => {
  const page = await open(t, { root: withManifest, hash: '#plan' })
  for (const checkbox of await page.getByRole('checkbox').all()) await checkbox.check()
  await byName(page, 'radio', '4').check()
  assert.equal(await page.getByRole('code').textContent(), 'runfob setup --tools node,python,rust,native --delivery preload --workers 4')
  assert.deepEqual(await page.locator('.sizes dd').allTextContents(), ['2.07 GiB', '0 MiB'])
  for (const checkbox of await page.getByRole('checkbox').all()) await checkbox.uncheck()
  await byName(page, 'radio', 'Download at boot').check()
  await byName(page, 'radio', '2').check()
  assert.equal(await page.getByRole('code').textContent(), 'runfob setup --tools none --delivery download --workers 2')
  assert.deepEqual(await page.locator('.sizes dd').allTextContents(), ['723 MiB', '256 MiB'])
  await byName(page, 'link', 'Back').click()
  await page.locator('.hero').waitFor()
  await page.goBack()
  await page.locator('#plan').waitFor()
  assert.equal(await page.getByRole('code').textContent(), 'runfob setup --tools none --delivery download --workers 2')
})

if (engine === chromium) test('native Chromium WebMCP previews plans without touching the page, clipboard or network', async t => {
  const client = await chromium.launch({ args: ['--enable-features=WebMCP'] })
  t.after(() => client.close())
  const page = await open(t, { client, root: withManifest, hash: '#plan' })
  const requests = []
  page.on('request', request => requests.push(request.url()))
  const result = await page.evaluate(async () => {
    const api = document.modelContext
    const [tool] = (await api.getTools()).filter(tool => tool.name === 'plan_runfob_usb')
    const effects = []
    for (const event of ['submit', 'change', 'click', 'input']) {
      document.addEventListener(event, () => effects.push(event), true)
    }
    Object.defineProperty(navigator, 'clipboard', { get() { effects.push('clipboard') } })
    const observer = new MutationObserver(() => effects.push('DOM mutation'))
    observer.observe(document, { subtree: true, childList: true, attributes: true, characterData: true })
    const values = () => JSON.stringify([...new FormData(document.querySelector('.plan'))])
    const before = values()
    const call = async input => JSON.parse(await api.executeTool(tool, input))
    const valid = await call({ tools: ['native', 'node'], delivery: 'download', workers: '2' })
    const invalid = await call({ token: 'unexpected' })
    const duplicate = await call({ tools: ['rust', 'rust'] })
    observer.disconnect()
    if (values() !== before || document.activeElement.id !== 'plan') effects.push('form change')
    if (localStorage.length || sessionStorage.length) effects.push('storage')
    return { valid, invalid, duplicate, effects, annotations: tool.annotations }
  })
  assert.equal(result.annotations.readOnlyHint, true)
  assert.equal(result.annotations.consequentialHint, false)
  assert.equal(result.valid.command, 'runfob setup --tools node,native --delivery download --workers 2')
  assert.equal(result.valid.onUsbBytes, 723 * 1024 ** 2)
  assert.equal(result.valid.downloadPerBootBytes, (256 + 212 + 328) * 1024 ** 2)
  assert.match(result.invalid.error, /credentials/)
  assert.match(result.duplicate.error, /at most once/)
  assert.deepEqual(result.effects, [])
  assert.deepEqual(requests, [])
  assert.equal(page.url(), withManifest.url + '/#plan')
})

test('early Navigator registration works, and a denied modern registration leaves the planner usable', async t => {
  const legacy = await open(t, { root: withManifest, init: () => {
    Object.defineProperty(document, 'modelContext', { value: undefined })
    Object.defineProperty(navigator, 'modelContext', { value: { registerTool(tool) { window.tool = tool } } })
  } })
  assert.equal(await legacy.evaluate(() => window.tool.name), 'plan_runfob_usb')
  assert.equal(await legacy.evaluate(() => window.tool.execute({ tools: [] }).onUsbBytes), 979 * 1024 ** 2)
  const restricted = await open(t, { init: () => {
    Object.defineProperty(document, 'modelContext', { value: { async registerTool() {
      window.attempted = true
      throw new DOMException('Denied', 'NotAllowedError')
    } } })
    Object.defineProperty(navigator, 'modelContext', { get() { window.fellBack = true } })
  } })
  assert.equal(await restricted.evaluate(() => window.attempted && !window.fellBack), true)
  await byName(restricted, 'link', 'Plan USB').click()
  await byName(restricted, 'radio', '4').check()
  assert.match(await restricted.getByRole('code').textContent(), /--workers 4$/)
})

test('landing page and planner pass axe and reflow at desktop, tablet and phone widths', async t => {
  const page = await open(t, { root: withManifest })
  for (const [width, height] of [[1440, 900], [1220, 680], [1024, 768], [720, 768], [600, 800], [390, 844], [350, 680], [320, 640], [288, 640]]) {
    await page.setViewportSize({ width, height })
    for (const view of ['landing', 'planner']) {
      if (view === 'planner') {
        await byName(page, 'link', 'Plan USB').click()
        await page.locator('#plan').waitFor()
      } else {
        for (const { name } of platforms) {
          await byName(page, 'radio', name).check()
          const box = await byName(page, 'button', 'Copy install command').boundingBox()
          assert(box.x + box.width <= width && box.y + box.height <= height, name + ' at ' + width)
        }
        await byName(page, 'radio', 'macOS').check()
      }
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width, view + ' at ' + width)
      if ([1220, 390, 320].includes(width)) {
        await page.mouse.move(0, 0)
        await page.screenshot({ path: screenshots + '/' + view + '-' + width + '.png', fullPage: true })
        await noViolations(page)
      }
    }
    await byName(page, 'link', 'Back').click()
    await page.locator('.hero').waitFor()
  }
})
