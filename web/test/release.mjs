import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname } from 'node:path'

export const fixture = {
  schema: 1,
  version: '0.1.0-test.2',
  components: [
    ['efi', 64], ['host', 640], ['worker', 256],
    ['node', 212], ['python', 144], ['rust', 452], ['native', 328]
  ].map(([id, mib]) => ({
    id, bytes: mib * 1024 ** 2, version: '1.2.3', filename: id === 'efi' ? 'efi.img' : id + '.squashfs',
    label: id, sha256: '0'.repeat(64)
  }))
}

export function manifestFile(path, manifest = fixture) {
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, JSON.stringify(manifest))
  return path
}
