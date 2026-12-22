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
let browser, server, withManifest

before(async () => {
  const outDir = resolve('test-results/fixture-site')
  const manifest = manifestFile(resolve('test-results/fixture-release.json'))
  execFileSync(process.execPath, ['node_modules/astro/bin/astro.mjs', 'build', '--outDir', outDir], {
    env: { ...process.env, RUNFOB_MANIFEST: manifest, ASTRO_TELEMETRY_DISABLED: '1' }
  })
  browser = await engine.launch()
  server = await serve('dist')
  withManifest = await serve(outDir)
})
after(async () => {
  await browser?.close()
  await Promise.all([server?.close(), withManifest?.close()])
})

async function open(t, { root = server, hash = '', js = true } = {}) {
  const context = await browser.newContext({ javaScriptEnabled: js })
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
  assert.deepEqual(await page.locator('.sizes dd').allTextContents(), ['1.73 GiB', '0 MiB'])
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
  assert.deepEqual(await page.locator('.sizes dd').allTextContents(), ['704 MiB', '852 MiB'])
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
  assert.deepEqual(await page.locator('.sizes dd').allTextContents(), ['2.05 GiB', '0 MiB'])
  for (const checkbox of await page.getByRole('checkbox').all()) await checkbox.uncheck()
  await byName(page, 'radio', 'Download at boot').check()
  await byName(page, 'radio', '2').check()
  assert.equal(await page.getByRole('code').textContent(), 'runfob setup --tools none --delivery download --workers 2')
  assert.deepEqual(await page.locator('.sizes dd').allTextContents(), ['704 MiB', '256 MiB'])
  await byName(page, 'link', 'Back').click()
  await page.locator('.hero').waitFor()
  await page.goBack()
  await page.locator('#plan').waitFor()
  assert.equal(await page.getByRole('code').textContent(), 'runfob setup --tools none --delivery download --workers 2')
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
