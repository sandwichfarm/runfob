import test from 'node:test'
import assert from 'node:assert/strict'
import { formattedSize, plan } from '../src/lib/plan.ts'
import { readRelease } from '../src/lib/release.ts'
import { plannerTool } from '../src/lib/webmcp.ts'
import { fixture, manifestFile } from './release.mjs'

const mib = 1024 ** 2
const sizes = { efi: 64, host: 640, worker: 256, node: 212, python: 144, rust: 452, native: 328 }
const path = 'test-results/unit/release.json'

test('every one of the 128 plans emits a stable command and the right size breakdown', () => {
  const ids = ['node', 'python', 'rust', 'native']
  const release = readRelease(manifestFile(path))
  const tool = plannerTool(release.sizes)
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
          drive: 723 * mib + (delivery === 'preload' ? bytes : 0),
          boot: delivery === 'download' ? bytes : 0,
          limit
        })
        const preview = tool.execute({ tools: [...tools].reverse(), delivery, workers: limit })
        assert.equal(preview.command, result.command)
        assert.equal(preview.onUsbBytes, result.drive)
        assert.equal(preview.downloadPerBootBytes, result.boot)
      }
    }
  }
})

test('USB partitions round independently at byte boundaries and downloads use raw lengths', () => {
  const raw = {
    efi: mib + 1, host: 2 * mib + 1, worker: mib + 1,
    node: mib - 1, python: 1, rust: mib, native: 2 * mib
  }
  const selected = ['node', 'python', 'rust']
  const download = plan(selected, 'download', 'auto', raw)
  assert.equal(download.drive, 24 * mib) // 19 MiB reserved, 2 MiB EFI, 3 MiB OS
  assert.equal(download.boot, 3 * mib + 1)
  const preload = plan(selected, 'preload', 'auto', raw)
  assert.equal(preload.drive, 29 * mib) // 2 MiB worker, 3 × 1 MiB toolkits
  assert.equal(preload.boot, 0)
  assert.equal(plan([], 'preload', 'auto', raw).drive, 26 * mib)
})

test('the 0.1.0 release matches the signed CLI minimum capacities', () => {
  const raw = {
    efi: 142606336, host: 390123520, worker: 223248384,
    node: 48529408, python: 21577728, rust: 271544320, native: 114315264
  }
  const selected = ['node', 'python', 'rust']
  assert.equal(plan([], 'preload', 'auto', raw).drive, 776994816)
  assert.equal(plan(selected, 'preload', 'auto', raw).drive, 1119879168)
  assert.equal(plan([...selected, 'native'], 'preload', 'auto', raw).drive, 1235222528)
  const download = plan(selected, 'download', 'auto', raw)
  assert.equal(download.drive, 553648128)
  assert.equal(download.boot, 564899840)
})

test('WebMCP lists only planner choices and gives a useful default plan without a manifest', () => {
  const tool = plannerTool()
  assert.equal(tool.name, 'plan_runfob_usb')
  assert.deepEqual(tool.annotations, { readOnlyHint: true, consequentialHint: false })
  const { properties, additionalProperties } = tool.inputSchema
  assert.equal(additionalProperties, false)
  assert.deepEqual(Object.keys(properties), ['tools', 'delivery', 'workers'])
  assert.deepEqual(properties.tools.items.enum, ['node', 'python', 'rust', 'native'])
  assert.equal(properties.tools.uniqueItems, true)
  assert.equal(properties.tools.maxItems, 4)
  assert.deepEqual(properties.delivery.enum, ['preload', 'download'])
  assert.deepEqual(properties.workers.enum, ['auto', '1', '2', '4'])
  const preview = tool.execute({})
  assert.equal(preview.command, 'runfob setup --tools node,python,rust --delivery preload --workers auto')
  assert.equal(preview.onUsbBytes, null)
  assert.equal(preview.downloadPerBootBytes, null)
  assert.equal(preview.guideUrl, 'https://runfob.sandwich.farm/docs/prepare.html')
  assert.match(preview.guidance, /erases the selected drive/)
})

test('WebMCP rejects unknown fields, credentials and malformed options without reflecting input', () => {
  const tool = plannerTool()
  const accessor = { get() { assert.fail('Unexpected getter invocation') } }
  for (const input of [
    null, undefined, [], false, 'unexpected', Object.create({ tools: [] }),
    { token: 'unexpected' }, { repository: 'unexpected' }, { drive: 'unexpected' },
    { [Symbol()]: 'unexpected' }, Object.defineProperty({}, 'password', { value: 'unexpected' }),
    Object.defineProperty({}, 'tools', accessor), { tools: Object.defineProperty([], 0, accessor) },
    { tools: new Array(1) }, { tools: Object.assign(['node'], { token: 'unexpected' }) },
    { tools: undefined }, { tools: null }, { tools: 'node' }, { tools: ['node', 'node'] },
    { tools: ['node', 'python', 'rust', 'native', 'node'] }, { tools: ['node;unexpected'] },
    { tools: [{ token: 'unexpected' }] }, { delivery: 'fetch' }, { delivery: null },
    { workers: '3' }, { workers: 2 }, { workers: ['2'] }, { workers: 'auto --unexpected' }
  ]) {
    const result = tool.execute(input)
    assert.deepEqual(Object.keys(result), ['error'])
    assert(result.error.length > 10)
    assert.doesNotMatch(result.error, /unexpected/)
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
  assert.equal(formattedSize(1024 * mib + 1), '1.01 GiB')
  assert.equal(formattedSize(1068 * mib), '1.05 GiB')
})

test('a configured malformed release fails the build instead of displaying invented values', () => {
  const [first, ...rest] = fixture.components
  for (const candidate of [
    null, {}, { ...fixture, schema: 2 }, { ...fixture, version: '' },
    { ...fixture, components: rest },
    { ...fixture, components: [first, first, ...rest] },
    ...[0, -1, 0.1, '12', null, 2 ** 31, 2 ** 31 + 1, Number.MAX_SAFE_INTEGER].map(bytes =>
      ({ ...fixture, components: [{ ...first, bytes }, ...rest] })),
    ...[
      { version: '' }, { version: 'x'.repeat(129) }, { version: 'with space' },
      { label: 'x'.repeat(101) }, { label: 'bad/' }, { filename: 'efi.squashfs' },
      { sha256: 'A'.repeat(64) }, { sha256: 'a'.repeat(63) }, { extra: 'unexpected' }
    ].map(fields => ({ ...fixture, components: [{ ...first, ...fields }, ...rest] })),
    { ...fixture, components: [first, first, ...rest.slice(1)] },
    { ...fixture, version: 'x'.repeat(65536) }
  ]) assert.throws(() => readRelease(manifestFile(path, candidate)), /Expected/)
  const valid = { ...first, bytes: 2 ** 31 - 1, version: 'x'.repeat(128), label: 'a'.repeat(100) }
  assert.equal(readRelease(manifestFile(path, { ...fixture, components: [valid, ...rest] })).sizes.efi, valid.bytes)
  assert.throws(() => readRelease('test-results/missing-manifest.json'), /ENOENT/)
})
