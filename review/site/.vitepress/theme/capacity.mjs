export const scenarios = [
  { title: 'USB boot', cpu: 8, memory: 13, images: 0, scratch: 8, cap: 4 },
  { title: 'Same PC in RAM', cpu: 8, memory: 13, images: 3, scratch: 8, cap: 4 },
  { title: 'Low memory', cpu: 4, memory: 6, images: 2, scratch: 4, cap: 2 }
]
export const controls = [
  ['cpu', 'Effective CPUs', 1, 32, .5, ''],
  ['memory', 'Available after boot', 1, 64, .5, ' GiB'],
  ['images', 'Extra images in RAM', 0, 16, .5, ' GiB'],
  ['scratch', 'Workspace allowance', 0, 32, 1, ' GiB'],
  ['cap', 'Worker limit', 0, 16, 1, '']
]
export function estimate({cpu, memory, images, scratch, cap}) {
  const limits = [
    ['CPU',Math.floor(Math.max(0,cpu-.5)/2)],
    ['Memory',Math.floor(Math.max(0,memory-images-1)/4)],
    ['Workspace',Math.floor(scratch/2)],
    ['Worker limit',cap]
  ]
  const count = Math.min(...limits.map(([,value])=>value))
  const bound = limits.filter(([,value])=>value === count).map(([name])=>name).join(' + ')
  const messages = []
  if (cap === 0) messages.push('New jobs are paused. Raise the worker limit to resume.')
  if (cpu < 2.5) messages.push('This profile needs at least 2.5 effective CPUs.')
  if (memory-images < 5) messages.push('Free ' + (5-memory+images) + ' GiB or reduce the amount copied to RAM.')
  if (scratch < 2) messages.push('Allow at least 2 GiB of workspace.')
  return { limits, count, bound, messages }
}
