import type { APIRoute } from 'astro'
import { description, origin, platforms, readBlogUrl, repository, title } from '../lib/product'
import { readRelease } from '../lib/release'
import { defaults, plan, tools } from '../lib/plan'
import { planCount, planningGuide, plansPath } from '../lib/catalog'

export const GET: APIRoute = () => {
  const release = readRelease()
  const blog = readBlogUrl()
  const guide = (topic: string) => origin + '/docs/' + topic + '.md'
  const content = [
    '# ' + title,
    description,
    'Use a supported x86-64 UEFI PC with USB boot, a keyboard, a display and internet access. Only run workflows you trust.',
    '## Install the setup CLI',
    ...platforms.flatMap(platform => [
      platform.name + (platform.id === 'windows' ? ' (PowerShell 7)' : ''),
      '```' + (platform.id === 'windows' ? 'powershell' : 'sh') + '\n' + platform.command + '\n```'
    ]),
    '## Prepare your own USB drive',
    'Use the [local planner](' + origin + '/#plan) to choose toolkits, preload or download at boot, and a worker limit. The planner collects no credentials and never accesses the drive.',
    'After installation, run this command to use the default plan.',
    '```sh\n' + plan(defaults, 'preload', 'auto').command + '\n```',
    'The CLI connects to GitHub and encrypts the profile. Confirming a write erases the selected drive. Boot from the drive and unlock it to start the runners.',
    release ? 'Release ' + release.version + ' includes optional toolkits for ' + tools.map(tool => tool.name + ' ' + release.components[tool.id].version).join(', ') + '.' : '',
    '## Compare USB plans offline',
    'Download [all ' + planCount + ' plans](' + origin + plansPath + ') to compare setup commands, minimum USB capacity and downloads per boot. No sign-in or drive access is needed.',
    '```sh\ncurl -fsSL ' + origin + plansPath + ' -o plans.json\n```',
    '[Planning API guide](' + planningGuide + ') · [OpenAPI description](' + origin + '/api/openapi.json)',
    '## Guides',
    '- [Install the CLI](' + guide('install') + ')\n' +
    '- [Connect GitHub](' + guide('connect') + ')\n' +
    '- [Prepare the USB](' + guide('prepare') + ')\n' +
    '- [Run your first job](' + guide('first-job') + ')\n' +
    '- [Boot options](' + guide('boot') + ')\n' +
    '- [Security](' + guide('security') + ')\n' +
    '- [Documentation](' + origin + '/docs/)\n' +
    (blog ? '- [Blog](' + blog + ')\n' : '') +
    '- [GitHub](' + repository + ')'
  ].filter(Boolean).join('\n\n')
  return new Response(content + '\n', { headers: { 'Content-Type': 'text/markdown; charset=utf-8' } })
}
