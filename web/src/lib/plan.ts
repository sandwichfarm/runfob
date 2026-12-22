export const tools = [
  { id: 'node', name: 'Node.js' },
  { id: 'python', name: 'Python' },
  { id: 'rust', name: 'Rust' },
  { id: 'native', name: 'Native builds' }
] as const

export const deliveries = [
  { id: 'preload', label: 'Preload on USB' },
  { id: 'download', label: 'Download at boot' },
] as const

export const limits = ['auto', '1', '2', '4'] as const
export const defaults = ['node', 'python', 'rust']
export type ToolId = typeof tools[number]['id']
export type Sizes = Record<ToolId | 'efi' | 'host' | 'worker', number>

const mib = 1024 ** 2
// Match runfob_media::Layout. The leading gap, metadata, encrypted vault and
// backup GPT reserve 19 MiB. Every component has its own aligned partition.
const reserved = (1 + 1 + 16 + 1) * mib
const aligned = (bytes: number) => Math.ceil(bytes / mib) * mib

// Only enum members may cross into the command, even if a form value is modified.
export function plan(selected: readonly unknown[], delivery: unknown, workers: unknown, sizes?: Sizes) {
  const ids = tools.filter(tool => selected.includes(tool.id)).map(tool => tool.id)
  const mode = delivery === 'download' ? 'download' : 'preload'
  const limit = limits.find(value => value === workers) ?? 'auto'
  const command = 'runfob setup --tools ' + (ids.join(',') || 'none') + ' --delivery ' + mode + ' --workers ' + limit
  if (!sizes) return { command, limit }
  const system = reserved + aligned(sizes.efi) + aligned(sizes.host)
  const packages = [sizes.worker, ...ids.map(id => sizes[id])]
  if (mode === 'download') {
    return { command, limit, drive: system, boot: packages.reduce((sum, bytes) => sum + bytes, 0) }
  }
  return { command, limit, drive: packages.reduce((sum, bytes) => sum + aligned(bytes), system), boot: 0 }
}

export function formattedSize(bytes?: number): string {
  if (bytes === undefined) return 'Unavailable'
  if (bytes === 0) return '0 MiB'
  // Displayed capacity must never round below the minimum required by the CLI.
  const amount = bytes / mib
  return amount >= 1024 ? (Math.ceil(amount * 100 / 1024) / 100).toFixed(2) + ' GiB' : Math.ceil(amount) + ' MiB'
}
