import test from 'node:test'
import assert from 'node:assert/strict'
import { formattedSize, plan } from '../src/lib/plan.ts'
import { readRelease } from '../src/lib/release.ts'
import { fixture, manifestFile } from './release.mjs'

const mib = 1024 ** 2
const sizes = { system: 704, worker: 256, node: 212, python: 144, rust: 452, native: 328 }
const path = 'test-results/unit/release.json'

test('every one of the 128 plans emits a stable command and the right size breakdown', () => {
  const ids = ['node', 'python', 'rust', 'native']
  const release = readRelease(manifestFile(path))
  assert.equal(release.version, fixture.version)
  for (const [id, value] of Object.entries(sizes)) assert.equal(release.sizes[id], value * mib)
  for (let mask = 0; mask < 16; mask++) {
    const tools = ids.filter((_, i) => mask & (1 << i))
    const bytes = tools.reduce((total, id) => total + sizes[id], 256) * mib
    for (const delivery of ['preload', 'download']) {
      for (const limit of ['auto', '1', '2', '4']) {
        const result = plan([...tools].reverse(), delivery, limit, release.sizes)
        assert.deepEqual(result, {
          command: 'runfob setup --tools ' + (tools.join(',') || 'none') + ' --delivery ' + delivery + ' --workers ' + limit,
          drive: 704 * mib + (delivery === 'preload' ? bytes : 0),
          boot: delivery === 'download' ? bytes : 0,
          limit
        })
      }
    }
  }
})

test('only allowlisted options reach the CLI and repeated values are deduplicated', () => {
  const result = plan(['rust', 'rust', 'unrecognized', 'python,unknown', 12], 'other', '8')
  assert.deepEqual(result, { command: 'runfob setup --tools rust --delivery preload --workers auto', limit: 'auto' })
  assert.equal(plan([], null, null).command, 'runfob setup --tools none --delivery preload --workers auto')
})

test('unavailable sizes stay distinct from zero and MiB values round up', () => {
  assert.equal(readRelease(''), undefined)
  assert.equal(formattedSize(undefined), 'Unavailable')
  assert.equal(formattedSize(0), '0 MiB')
  assert.equal(formattedSize(1), '1 MiB')
  assert.equal(formattedSize(mib + 1), '2 MiB')
  assert.equal(formattedSize(1024 * mib), '1.00 GiB')
})

test('a configured malformed release fails the build instead of displaying invented values', () => {
  const [first, ...rest] = fixture.components
  for (const candidate of [
    null, {}, { ...fixture, schema: 2 }, { ...fixture, version: '' },
    { ...fixture, components: rest },
    { ...fixture, components: [first, first, ...rest] },
    ...[0, -1, 0.1, '12', null, Number.MAX_SAFE_INTEGER + 2].map(bytes =>
      ({ ...fixture, components: [{ ...first, bytes }, ...rest] })),
    { ...fixture, components: [{ ...first, version: '' }, ...rest] }
  ]) assert.throws(() => readRelease(manifestFile(path, candidate)), /Expected/)
  assert.throws(() => readRelease('test-results/missing-manifest.json'), /ENOENT/)
})
