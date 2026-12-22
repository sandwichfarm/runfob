import { defaults, deliveries, limits, plan, tools, type Sizes, type ToolId } from './plan.ts'
import { origin } from './product.ts'

const toolIds = tools.map(tool => tool.id)
const deliveryIds = deliveries.map(mode => mode.id)
const inputSchema = {
  type: 'object',
  additionalProperties: false,
  properties: {
    tools: {
      type: 'array', uniqueItems: true, maxItems: toolIds.length,
      items: { type: 'string', enum: toolIds },
      default: defaults,
      description: 'Optional toolkits. An empty list includes only the required runner and base tools.'
    },
    delivery: {
      type: 'string', enum: deliveryIds, default: 'preload',
      description: 'Preload tools on the USB or download them into RAM at each boot.'
    },
    workers: {
      type: 'string', enum: limits, default: 'auto',
      description: 'Automatic capacity or a ceiling on concurrent workers.'
    }
  }
}

const outputSchema = {
  anyOf: [
    {
      type: 'object',
      properties: {
        command: { type: 'string', description: 'Suggested command for a person to review and run locally.' },
        onUsbBytes: { type: ['integer', 'null'], description: 'Minimum USB capacity in bytes including aligned partitions and the vault, or null without release metadata.' },
        downloadPerBootBytes: { type: ['integer', 'null'], description: 'Runner and toolkit file bytes downloaded per boot, or null without release metadata.' },
        guidance: { type: 'string' },
        guideUrl: { type: 'string', format: 'uri' }
      },
      required: ['command', 'onUsbBytes', 'downloadPerBootBytes', 'guidance', 'guideUrl'],
      additionalProperties: false
    },
    { type: 'object', properties: { error: { type: 'string' } }, required: ['error'], additionalProperties: false }
  ]
}

// Check the elements before iterating so accessors and sparse lists are rejected.
function isSelection(value: unknown): value is ToolId[] {
  if (!Array.isArray(value) || Object.getPrototypeOf(value) !== Array.prototype ||
      value.length > toolIds.length || Reflect.ownKeys(value).length !== value.length + 1) return false
  for (let i = 0; i < value.length; i++) {
    if (!toolIds.includes(Object.getOwnPropertyDescriptor(value, i)?.value)) return false
  }
  return new Set(value).size === value.length
}

// A browser may pass input through without validating the advertised schema.
// Accept only plain data, and never echo rejected values into an agent response.
function preview(input: unknown, sizes?: Sizes) {
  if (input === null || typeof input !== 'object' || Array.isArray(input) ||
      ![null, Object.prototype].includes(Object.getPrototypeOf(input)) ||
      Reflect.ownKeys(input).some(key => !Object.hasOwn(inputSchema.properties, key) ||
        !Object.hasOwn(Object.getOwnPropertyDescriptor(input, key)!, 'value'))) {
    return { error: 'Supply only tools, delivery and workers. Never send credentials.' }
  }
  const options = input as Record<string, unknown>
  const selected = Object.hasOwn(options, 'tools') ? options.tools : defaults
  const delivery = Object.hasOwn(options, 'delivery') ? options.delivery : 'preload'
  const workers = Object.hasOwn(options, 'workers') ? options.workers : 'auto'
  if (!isSelection(selected)) {
    return { error: 'Use each tool at most once in an array of node, python, rust and native. Use [] for base tools only.' }
  }
  if (!deliveryIds.some(id => id === delivery)) return { error: 'Choose preload or download for delivery.' }
  if (!limits.some(limit => limit === workers)) return { error: 'Set workers to a string of auto, 1, 2 or 4.' }

  const result = plan(selected, delivery, workers, sizes)
  return {
    command: result.command,
    onUsbBytes: result.drive ?? null,
    downloadPerBootBytes: result.boot ?? null,
    guidance: 'Review the plan before running setup locally. Use trusted private workflows only. Confirming a write erases the selected drive.',
    guideUrl: origin + '/docs/prepare.html'
  }
}

export function plannerTool(sizes?: Sizes) {
  return {
    name: 'plan_runfob_usb',
    title: 'Plan a runfob USB',
    description: 'Preview a bootable USB for self-hosted GitHub Actions runners on an x86-64 UEFI PC. Planning runs locally and leaves the drive untouched. Never send secrets.',
    inputSchema,
    outputSchema,
    annotations: { readOnlyHint: true, consequentialHint: false },
    execute: (input: unknown) => preview(input, sizes)
  } satisfies WebMCP.ModelContextTool
}

export async function registerPlanner(sizes?: Sizes) {
  try {
    if (typeof document.modelContext?.registerTool === 'function') {
      await document.modelContext.registerTool(plannerTool(sizes))
    } else {
      // Early WebMCP implementations placed the same API on Navigator.
      const legacy = (navigator as Navigator & Pick<Document, 'modelContext'>).modelContext
      if (typeof legacy?.registerTool === 'function') await legacy.registerTool(plannerTool(sizes))
    }
  } catch {
    // Registration can be blocked by browser policy. The ordinary planner remains usable.
  }
}
