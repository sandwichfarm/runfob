import { deliveries, limits, plan, tools } from './plan.ts'
import { origin } from './product.ts'
import type { readRelease } from './release.ts'

export const plansPath = '/api/v1/plans.json'
export const planningGuide = origin + '/docs/reference.html#planning-api'
export const planCount = (2 ** tools.length) * deliveries.length * limits.length

export function catalog(release: ReturnType<typeof readRelease>) {
  const plans = []
  for (let mask = 0; mask < 2 ** tools.length; mask++) {
    const selected = tools.filter((_, i) => mask & (1 << i)).map(tool => tool.id)
    for (const { id: delivery } of deliveries) {
      for (const workers of limits) {
        const { command, drive, boot } = plan(selected, delivery, workers, release?.sizes)
        plans.push({
          tools: selected, delivery, workers, command,
          onUsbBytes: drive ?? null,
          downloadPerBootBytes: boot ?? null
        })
      }
    }
  }
  return {
    version: 1,
    releaseVersion: release?.version ?? null,
    runnerVersion: release?.components.worker.version ?? null,
    toolkitVersions: Object.fromEntries(tools.map(({ id }) => [id, release?.components[id].version ?? null])),
    guidance: 'Filter these plans locally. Minimum USB capacity includes aligned partitions, metadata, the encrypted vault and both partition tables. Boot downloads count only the runner and selected toolkit files. Review the command before running it locally. Confirming a write erases the selected drive. Use only trusted private workflows.',
    guideUrl: planningGuide,
    plans
  }
}
