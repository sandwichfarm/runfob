import { after, before, test } from 'node:test'
import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, sep } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))
const origin = 'https://runfob.sandwich.farm'
const temp = mkdtempSync(join(tmpdir(), 'runfob-site-'))
const assets = join(temp, 'release')
const out = join(temp, 'site')
const installers = {
  get: '#!/bin/sh\n# fixture only\nexit 1\n',
  ps: '# fixture only\n& {\n  exit 1\n}\n\n'
}

const read = key => readFileSync(join(out, key), 'utf8')
function inventory(dir) {
  return readdirSync(dir, { recursive: true })
    .filter(path => statSync(join(dir, path)).isFile())
    .map(path => path.split(sep).join('/'))
}

function run(source, destination) {
  return spawnSync(process.execPath, [
    join(root, 'ci/site.mjs'), '--assets', source, '--out', destination
  ], { cwd: temp, encoding: 'utf8' })
}

let files
before(() => {
  mkdirSync(assets)
  for (const [name, bytes] of Object.entries(installers)) writeFileSync(join(assets, name), bytes)
  for (const name of ['runfob.img', 'manifest.json', '.env', 'ps.ps1', 'get.sh']) {
    writeFileSync(join(assets, name), 'release-only')
  }
  mkdirSync(join(assets, 'private'))
  writeFileSync(join(assets, 'private', 'debug.txt'), 'release-only')
  const result = run(assets, out)
  assert.equal(result.status, 0, result.stderr)
  files = new Set(inventory(out))
})
after(() => rmSync(temp, { recursive: true, force: true }))

test('ships only the two builds, discovery documents and verbatim installers', () => {
  const expected = new Set([
    ...inventory(join(root, 'web/dist')),
    ...inventory(join(root, 'docs/.vitepress/dist')).map(file => 'docs/' + file),
    'get', 'ps', 'robots.txt', 'sitemap.xml', 'llms.txt', 'llms-full.txt',
    '.well-known/ai-catalog.json', '.well-known/api-catalog', '.well-known/agent-skills/index.json',
    '.well-known/agent-skills/runfob-plan/SKILL.md'
  ])
  assert.deepEqual(files, expected)
  for (const [name, contents] of Object.entries(installers)) assert.equal(read(name), contents)
  assert.match(read('index.html'), /<title>runfob/)
  assert.match(read('docs/index.html'), /runfob docs/)
})

test('rebuilding requires a fresh output directory and refuses nested destinations', () => {
  assert.notEqual(run(assets, out).status, 0)
  assert.equal(read('ps'), installers.ps)
  const nested = join(assets, 'nested')
  assert.notEqual(run(assets, nested).status, 0)
  assert(!existsSync(nested))
})

test('missing, unresolved or linked installers fail before creating public output', () => {
  const incomplete = join(temp, 'incomplete')
  const destination = join(temp, 'refused')
  mkdirSync(incomplete)
  writeFileSync(join(incomplete, 'get'), installers.get)
  for (const value of [undefined, '', '@@VERSION@@']) {
    if (value !== undefined) writeFileSync(join(incomplete, 'ps'), value)
    assert.notEqual(run(incomplete, destination).status, 0)
    assert(!existsSync(destination))
  }
  if (process.platform !== 'win32') {
    const source = join(temp, 'linked')
    mkdirSync(source)
    symlinkSync(join(assets, 'get'), join(source, 'get'))
    writeFileSync(join(source, 'ps'), installers.ps)
    assert.notEqual(run(source, destination).status, 0)
    assert(!existsSync(destination))
  }
})

function target(href, source) {
  const url = new URL(href.replaceAll('&amp;', '&'), origin + '/' + source)
  if (url.origin !== origin) return
  const path = decodeURIComponent(url.pathname)
  const key = path.slice(1) + (path.endsWith('/') ? 'index.html' : '')
  assert(files.has(key), source + ' points to missing file ' + key)
  if (url.hash) {
    // Each guide's Markdown version uses the heading IDs in its HTML counterpart.
    const html = read(key.replace(/\.md$/, '.html'))
    const anchor = decodeURIComponent(url.hash.slice(1))
    assert(html.includes('id="' + anchor + '"'), source + ' points to missing anchor ' + href)
  }
}

test('every internal HTML link, fragment, responsive image and stylesheet points to the built site', () => {
  for (const file of files) {
    if (file.endsWith('.html')) {
      const html = read(file)
      for (const [, url] of html.matchAll(/\b(?:href|src)="([^"]+)"/g)) target(url, file)
      for (const [, list] of html.matchAll(/\bsrcset="([^"]+)"/g)) {
        for (const src of list.split(',')) target(src.trim().split(/\s/)[0], file)
      }
      for (const [, url] of html.matchAll(/<meta (?:name|property)="(?:og:image|og:url|twitter:image)" content="([^"]+)"/g)) target(url, file)
    } else if (file.endsWith('.css')) {
      for (const [, url] of read(file).matchAll(/url\(\s*["']?([^)"'\s]+)["']?\s*\)/g)) {
        if (!url.startsWith('data:')) target(url, file)
      }
    } else if (file.endsWith('.js')) {
      for (const [, url] of read(file).matchAll(/\b(?:from\s*|import\s*\(?\s*)["'](\.{1,2}\/[^"']+)["']/g)) target(url, file)
    }
  }
  for (const [name, hash] of Object.entries(JSON.parse(read('docs/hashmap.json')))) {
    target('/docs/assets/' + name + '.' + hash + '.js', 'docs/hashmap.json')
    target('/docs/assets/' + name + '.' + hash + '.lean.js', 'docs/hashmap.json')
  }
})

test('robots and the combined sitemap expose every canonical HTML page exactly once', () => {
  assert.match(read('robots.txt'), /User-agent: \*\nAllow: \/\n/)
  assert.match(read('robots.txt'), /^Content-Signal: search=yes, ai-input=yes$/m)
  assert(read('robots.txt').includes('Sitemap: ' + origin + '/sitemap.xml'))
  const pages = [...files].filter(path => path.endsWith('.html') && !path.endsWith('404.html'))
  const canonical = pages.map(key => {
    const page = read(key)
    const expected = origin + '/' + key.replace(/index\.html$/, '')
    assert(page.includes('rel="canonical" href="' + expected + '"'), key)
    assert(page.includes('type="text/markdown" href="' + origin + '/' + key.replace(/\.html$/, '.md') + '"'), key)
    const index = key.startsWith('docs/') ? '/docs/llms.txt' : '/llms.txt'
    const descriptions = page.match(/<link\b[^>]*\brel="describedby"[^>]*>/g) ?? []
    assert.equal(descriptions.length, 1, key)
    assert(descriptions[0].includes('type="text/plain"'), key)
    assert(descriptions[0].includes('href="' + origin + index + '"'), key)
    return expected
  })
  const sitemap = read('sitemap.xml')
  assert(sitemap.includes('<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">'))
  const urls = [...sitemap.matchAll(/<loc>(.*?)<\/loc>/g)].map(match => match[1])
  assert.deepEqual(urls.sort(), canonical.sort())
})

test('the AI catalog and discovery index point to the reviewed planning guide', () => {
  const file = '.well-known/agent-skills/runfob-plan/SKILL.md'
  const instructions = readFileSync(join(root, 'skills/runfob-plan/SKILL.md'), 'utf8')
  assert.equal(read(file), instructions)
  const index = JSON.parse(read('.well-known/agent-skills/index.json'))
  assert.equal(index.$schema, 'https://schemas.agentskills.io/discovery/0.2.0/schema.json')
  assert.deepEqual(index.skills, [{
    name: 'runfob-plan',
    type: 'skill-md',
    url: origin + '/' + file,
    description: instructions.match(/^description: (.+)$/m)[1],
    digest: 'sha256:' + createHash('sha256').update(instructions).digest('hex')
  }])
  const path = '.well-known/ai-catalog.json'
  assert(read('index.html').includes('rel="ai-catalog" type="application/ai-catalog+json" href="/' + path + '"'))
  const catalog = JSON.parse(read(path))
  assert.equal(catalog.specVersion, '1.0')
  assert.equal(catalog.host.displayName, 'runfob')
  target(catalog.host.documentationUrl, path)
  target(catalog.host.logoUrl, path)
  assert.equal(catalog.entries.length, 1)
  const [entry] = catalog.entries
  assert.equal(entry.identifier, 'urn:air:runfob.sandwich.farm:runfob-plan')
  assert.equal(entry.type, 'application/agent-skills+md')
  assert.equal(entry.url, index.skills[0].url)
  assert.equal(entry.description, index.skills[0].description)
  assert.equal(new Set(entry.representativeQueries).size, 5)
  assert(read('llms.txt').includes('(' + entry.url + ')'))
})

test('the API catalog links the plan list, its schema and the corresponding guide', () => {
  const path = '.well-known/api-catalog'
  assert(read('index.html').includes('rel="api-catalog" type="application/linkset+json" href="/' + path + '"'))
  const { linkset } = JSON.parse(read(path))
  assert.equal(linkset.length, 1)
  const [service] = linkset
  assert.equal(service.anchor, origin + '/api/v1/plans.json')
  assert.equal(service['service-desc'][0].type, 'application/vnd.oai.openapi+json')
  assert.equal(service['service-doc'][0].type, 'text/html')
  target(service.anchor, path)
  for (const link of [...service['service-doc'], ...service['service-desc']]) target(link.href, path)
  const api = JSON.parse(read(new URL(service['service-desc'][0].href).pathname.slice(1)))
  assert.equal(api.paths[new URL(service.anchor).pathname].get.operationId, 'listUsbPlans')
  assert(read('llms.txt').includes('(' + service.anchor + ')'))
})

test('Markdown discovery is complete and every cross-guide link works in the combined manual', () => {
  const index = read('llms.txt')
  const manual = read('llms-full.txt')
  assert.match(index, /^# runfob\n\n> /)
  assert(index.includes(origin + '/llms-full.txt'))
  assert(manual.startsWith(read('index.md').trim()))
  for (const file of files) {
    const guide = file.endsWith('.md')
    if (!guide && !file.endsWith('llms.txt') && file !== 'llms-full.txt') continue
    const text = read(file)
    for (const [, href] of text.matchAll(/\]\(([^)\s]+)\)/g)) {
      if (file === 'llms-full.txt') assert.match(href, /^https:\/\//)
      target(href, file)
    }
    if (guide) {
      assert(index.includes('(' + origin + '/' + file + ')'), file)
      if (file.startsWith('docs/')) {
        const heading = text.trim().split('\n')[0]
        assert(manual.includes('#' + heading), file)
        assert(manual.includes('[Source guide](' + origin + '/' + file + ')'), file)
      }
      for (const block of text.match(/```[\s\S]*?```/g) ?? []) assert(manual.includes(block), file)
    }
  }
})
