import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import Ajv2020 from 'ajv/dist/2020.js'
import { catalog } from '../src/lib/catalog.ts'
import { origin } from '../src/lib/product.ts'
import { readRelease } from '../src/lib/release.ts'
import { plannerTool } from '../src/lib/webmcp.ts'
import { manifestFile } from './release.mjs'
import { serve } from './serve.mjs'

const path = '/api/v1/plans.json'
const guide = origin + '/docs/reference.html#planning-api'
const document = JSON.parse(readFileSync('dist/api/openapi.json', 'utf8'))
const built = JSON.parse(readFileSync('dist' + path, 'utf8'))
const operation = document.paths[path].get
const schema = operation.responses['200'].content['application/json'].schema
const validate = new Ajv2020({ strict: true }).compile(schema)

test('the homepage links to a static read-only service with one public GET operation', async t => {
  const html = readFileSync('dist/index.html', 'utf8')
  const markdown = readFileSync('dist/index.md', 'utf8')
  assert(html.includes('rel="service-desc" type="application/vnd.oai.openapi+json" href="' + origin + '/api/openapi.json"'))
  for (const link of [guide, origin + '/api/openapi.json', origin + path]) assert(markdown.includes('](' + link + ')'))
  assert(markdown.includes('curl -fsSL ' + origin + path + ' -o plans.json'))
  assert.match(document.openapi, /^3\.1\.\d+$/)
  assert.deepEqual(document.servers, [{ url: origin }])
  assert.equal(document.externalDocs.url, guide)
  assert.deepEqual(document.security, [])
  assert.deepEqual(Object.keys(document.paths), [path])
  assert.deepEqual(Object.keys(document.paths[path]), ['get'])
  assert.equal(operation.operationId, 'listUsbPlans')
  for (const key of ['parameters', 'requestBody', 'security']) assert.equal(operation[key], undefined)
  const server = await serve('dist')
  t.after(() => server.close())
  for (const [url, type, content] of [
    ['/api/openapi.json', 'application/vnd.oai.openapi+json', document],
    [path, 'application/json', built]
  ]) {
    const response = await fetch(server.url + url)
    assert.equal(response.status, 200)
    assert.equal(response.headers.get('content-type'), type)
    assert.deepEqual(await response.json(), content)
  }
})

test('all catalogs match the published schema, release data and local planner for every choice', () => {
  const fixture = readRelease(manifestFile('test-results/api/release.json'))
  const ids = ['node', 'python', 'rust', 'native']
  for (const [data, release] of [[built, readRelease()], [catalog(fixture), fixture], [catalog(undefined), undefined]]) {
    assert(validate(data), JSON.stringify(validate.errors))
    assert.equal(data.version, 1)
    assert.equal(data.releaseVersion, release?.version ?? null)
    assert.equal(data.runnerVersion, release?.components.worker.version ?? null)
    assert.deepEqual(data.toolkitVersions, Object.fromEntries(ids.map(id => [id, release?.components[id].version ?? null])))
    assert.equal(data.guideUrl, guide)
    assert.match(data.guidance, /erases the selected drive/)
    assert.match(data.guidance, /Minimum USB capacity includes aligned partitions/)
    assert.doesNotMatch(JSON.stringify(data), /sha256|filename|squashfs|\.img/)
    const tool = plannerTool(release?.sizes)
    assert.equal(data.plans.length, 128)
    assert.equal(new Set(data.plans.map(row => row.command)).size, 128)
    for (const row of data.plans) {
      const { tools, delivery, workers } = row
      assert.deepEqual(tools, ids.filter(id => tools.includes(id)))
      const result = tool.execute({ tools, delivery, workers })
      assert.equal(row.command, result.command)
      assert.equal(row.onUsbBytes, result.onUsbBytes)
      if (release) assert.equal(row.onUsbBytes % (1024 ** 2), 0)
      assert.equal(row.downloadPerBootBytes, result.downloadPerBootBytes)
    }
  }
})

test('the published response schema rejects corrupt, incomplete or extended records', () => {
  for (const patch of [
    { token: 'unexpected' }, { workers: 4 }, { delivery: 'runtime' }, { tools: ['rust', 'rust'] },
    { tools: ['unexpected'] }, { command: 'unexpected' }, { onUsbBytes: -1 },
    { onUsbBytes: 1048577 }, { downloadPerBootBytes: 0.5 }
  ]) {
    const data = structuredClone(built)
    Object.assign(data.plans[0], patch)
    assert.equal(validate(data), false)
  }
  assert.equal(validate({ ...built, plans: built.plans.slice(1) }), false)
  assert.equal(validate({ ...built, manifest: {} }), false)
  assert.equal(validate({ ...built, toolkitVersions: {} }), false)
})
