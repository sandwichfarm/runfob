import { existsSync, readFileSync } from 'node:fs'

const kits = [
  ['worker', 'runfob', 'GitHub Actions runner with Bash, Git, curl and a Python interpreter'],
  ['node', 'node24', 'Node.js with npm, pnpm and Yarn'],
  ['python', 'python313', 'Python with pip, venv and uv'],
  ['rust', 'rust1100', 'Rust with Cargo, rustfmt, Clippy and a C linker'],
  ['native', 'native', 'GCC, G++, Make, CMake and pkg-config']
]

function version(value) {
  if (typeof value !== 'string' || !/^[a-zA-Z0-9.+_:/~@-]{1,128}$/.test(value)) {
    throw new Error('Invalid release version')
  }
  return value
}

// Release CI authenticates the manifest. Only the public catalog fields enter Markdown.
export function toolkitTable(manifest, sources = {}) {
  const component = {}
  if (manifest !== undefined) {
    if (manifest?.schema !== 1 || !Array.isArray(manifest.components)) {
      throw new Error('Expected a schema 1 runfob release manifest')
    }
    const ids = ['efi', 'host', ...kits.map(([id]) => id)]
    for (const id of ids) {
      const match = manifest.components.filter(item => item?.id === id)
      const item = match[0]
      if (match.length !== 1 || !Number.isSafeInteger(item.bytes) || item.bytes <= 0 ||
          typeof item.label !== 'string' || !/^[a-zA-Z0-9._+-]{0,100}$/.test(item.label)) {
        throw new Error('Missing or invalid release component ' + id)
      }
      component[id] = { version: version(item.version), bytes: item.bytes, label: item.label }
    }
  }
  const lines = [
    manifest
      ? 'Versions and compressed image sizes come from the runfob ' + version(manifest.version) + ' release manifest.'
      : 'These are build targets. Check the release manifest for exact versions and compressed image sizes.',
    '',
    '| Component | Included tools and routing label |',
    '| --- | --- |'
  ]
  for (const [id, label, description] of kits) {
    const asset = component[id]
    const key = ({ worker: 'runner', rust: 'rustc' })[id] ?? id
    const target = sources[key]?.version ?? ({ python: '3.13', native: 'GCC 14' })[id]
    const details = asset ? asset.version + ' · ' + asset.bytes.toLocaleString('en-US') + ' bytes' : target
    const route = asset ? asset.label : label
    lines.push('| `' + id + '`' + (details ? ' ' + details : '') + ' | ' + description +
      (route ? '. Label `' + route + '`' : '') + ' |')
  }
  return lines.join('\n')
}

export function readToolkitTable() {
  const path = process.env.RUNFOB_MANIFEST
  if (path) return toolkitTable(JSON.parse(readFileSync(path, 'utf8')))
  const lock = new URL('../../os/packs/sources.lock.json', import.meta.url)
  return toolkitTable(undefined, existsSync(lock) ? JSON.parse(readFileSync(lock, 'utf8')) : {})
}
