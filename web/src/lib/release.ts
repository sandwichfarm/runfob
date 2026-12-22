import { readFileSync } from 'node:fs'
import { tools, type Sizes } from './plan.ts'

const required = ['efi', 'host', 'worker', ...tools.map(tool => tool.id)] as const
type ComponentId = typeof required[number]
type PublicComponent = { bytes: number, version: string }
type Components = Record<ComponentId, PublicComponent>

export function readRelease(path = process.env.RUNFOB_MANIFEST) {
  if (!path) return undefined
  const raw = readFileSync(path)
  if (raw.length > 64 * 1024) throw new Error('Expected a release manifest no larger than 64 KiB.')
  const manifest = JSON.parse(raw.toString('utf8'))
  if (manifest?.schema !== 1 || typeof manifest.version !== 'string' || !manifest.version.trim()
    || !Array.isArray(manifest.components) || manifest.components.length !== required.length
    || Object.keys(manifest).length !== 3) {
    throw new Error('Expected a schema 1 runfob release manifest with a version and seven components.')
  }
  // Release CI checks the signature. Only expose the fields used for display.
  const components = {} as Components
  for (const id of required) {
    const matches = manifest.components.filter((item: { id?: string } | null) => item?.id === id)
    const item = matches[0]
    if (matches.length !== 1 || Object.keys(item).length !== 6
      || typeof item.version !== 'string' || !/^[!-~]{1,128}$/.test(item.version)
      || !Number.isInteger(item.bytes) || item.bytes < 1 || item.bytes >= 2 ** 31
      || item.filename !== (id === 'efi' ? 'efi.img' : id + '.squashfs')
      || typeof item.sha256 !== 'string' || !/^[a-f0-9]{64}$/.test(item.sha256)
      || typeof item.label !== 'string' || !/^[A-Za-z0-9_.+-]{0,100}$/.test(item.label)) {
      throw new Error('Expected one valid ' + id + ' component under 2 GiB.')
    }
    components[id] = { version: item.version, bytes: item.bytes }
  }
  const sizes: Sizes = {
    efi: components.efi.bytes,
    host: components.host.bytes,
    worker: components.worker.bytes,
    node: components.node.bytes,
    python: components.python.bytes,
    rust: components.rust.bytes,
    native: components.native.bytes
  }
  return { version: manifest.version as string, components, sizes }
}
