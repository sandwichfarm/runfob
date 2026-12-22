import { readFileSync } from 'node:fs'
import { tools, type Sizes } from './plan.ts'

const required = ['efi', 'host', 'worker', ...tools.map(tool => tool.id)] as const
type ComponentId = typeof required[number]
type PublicComponent = { bytes: number, version: string }
type Components = Record<ComponentId, PublicComponent>

export function readRelease(path = process.env.RUNFOB_MANIFEST) {
  if (!path) return undefined
  const manifest = JSON.parse(readFileSync(path, 'utf8'))
  if (manifest?.schema !== 1 || typeof manifest.version !== 'string' || !manifest.version.trim()
    || !Array.isArray(manifest.components)) {
    throw new Error('Expected a schema 1 runfob release manifest with a version and components.')
  }
  // Release CI checks the signature. Only expose the fields used for display.
  const components = {} as Components
  for (const id of required) {
    const matches = manifest.components.filter((item: { id?: string } | null) => item?.id === id)
    const item = matches[0]
    if (matches.length !== 1 || typeof item.version !== 'string' || !item.version.trim()
      || !Number.isSafeInteger(item.bytes) || item.bytes <= 0) {
      throw new Error('Expected exactly one version and positive byte count for ' + id + '.')
    }
    components[id] = { version: item.version, bytes: item.bytes }
  }
  const sizes: Sizes = {
    system: components.efi.bytes + components.host.bytes,
    worker: components.worker.bytes,
    node: components.node.bytes,
    python: components.python.bytes,
    rust: components.rust.bytes,
    native: components.native.bytes
  }
  return { version: manifest.version as string, components, sizes }
}
