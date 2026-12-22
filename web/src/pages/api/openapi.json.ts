import type { APIRoute } from 'astro'
import { planCount, planningGuide, plansPath } from '../../lib/catalog'
import { deliveries, limits, tools } from '../../lib/plan'
import { origin } from '../../lib/product'

function record(properties: Record<string, object>) {
  return { type: 'object', properties, required: Object.keys(properties), additionalProperties: false }
}

const toolIds = tools.map(tool => tool.id)
const deliveryIds = deliveries.map(mode => mode.id)
const version = { type: ['string', 'null'], minLength: 1, description: 'Null in a preview built without a release.' }
const bytes = { type: ['integer', 'null'], minimum: 0 }
const selection = toolIds.join('|')
const planSchema = record({
  tools: {
    type: 'array', uniqueItems: true, maxItems: toolIds.length,
    items: { type: 'string', enum: toolIds },
    description: 'Optional toolkits in CLI order. An empty array keeps the runner and base tools.'
  },
  delivery: {
    type: 'string', enum: deliveryIds,
    description: 'Preload the runner and toolkits on USB or download them into RAM on each boot.'
  },
  workers: {
    type: 'string', enum: limits,
    description: 'Automatic capacity or a ceiling on concurrent workers, subject to available CPU and RAM.'
  },
  command: {
    type: 'string', description: 'Suggested command for a person to review and run locally.',
    pattern: '^runfob setup --tools (none|(' + selection + ')(,(' + selection + '))*) --delivery (' +
      deliveryIds.join('|') + ') --workers (' + limits.join('|') + ')$'
  },
  onUsbBytes: { ...bytes, multipleOf: 1024 ** 2, description: 'Minimum USB capacity in bytes including partition alignment, metadata, the vault and both GPTs, or null without a release.' },
  downloadPerBootBytes: { ...bytes, description: 'Runner and toolkit file bytes downloaded at each boot, or null without a release.' }
})

const catalogSchema = record({
  version: { type: 'integer', const: 1, description: 'Catalog schema version.' },
  releaseVersion: version,
  runnerVersion: { ...version, description: 'GitHub Actions runner version, or null without a release.' },
  toolkitVersions: record(Object.fromEntries(toolIds.map(id => [id, version]))),
  guidance: { type: 'string', minLength: 1 },
  guideUrl: { type: 'string', const: planningGuide },
  plans: { type: 'array', items: planSchema, minItems: planCount, maxItems: planCount, uniqueItems: true }
})

export const GET: APIRoute = () => Response.json({
  openapi: '3.1.2',
  info: {
    title: 'runfob USB planning API',
    version: '1.0.0',
    description: 'Compare bootable USB configurations for trusted GitHub Actions jobs. This static catalog needs no credentials or device access.'
  },
  servers: [{ url: origin }],
  externalDocs: { description: 'Compare plans offline', url: planningGuide },
  security: [],
  paths: {
    [plansPath]: {
      get: {
        operationId: 'listUsbPlans',
        summary: 'List all ' + planCount + ' USB setup plans',
        description: 'Download the catalog once and filter it locally. This endpoint accepts no inputs and runs no commands.',
        responses: {
          '200': {
            description: 'Setup commands, minimum drive capacities, boot downloads and component versions for the current site build.',
            content: { 'application/json': { schema: catalogSchema } }
          }
        }
      }
    }
  }
}, { headers: { 'Content-Type': 'application/vnd.oai.openapi+json' } })
