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
export type Sizes = Record<ToolId | 'system' | 'worker', number>

// Only enum members may cross into the command, even if a form value is modified.
export function plan(selected: readonly unknown[], delivery: unknown, workers: unknown, sizes?: Sizes) {
  const ids = tools.filter(tool => selected.includes(tool.id)).map(tool => tool.id)
  const mode = delivery === 'download' ? 'download' : 'preload'
  const limit = limits.find(value => value === workers) ?? 'auto'
  const command = 'runfob setup --tools ' + (ids.join(',') || 'none') + ' --delivery ' + mode + ' --workers ' + limit
  if (!sizes) return { command, limit }
  const packages = ids.reduce((bytes, id) => bytes + sizes[id], sizes.worker)
  const boot = mode === 'download' ? packages : 0
  return { command, limit, boot, drive: sizes.system + packages - boot }
}

export function formattedSize(bytes?: number): string {
  if (bytes === undefined) return 'Unavailable'
  if (bytes === 0) return '0 MiB'
  const mib = bytes / 1024 ** 2
  return mib >= 1024 ? (mib / 1024).toFixed(2) + ' GiB' : Math.ceil(mib) + ' MiB'
}
