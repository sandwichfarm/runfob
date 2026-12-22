export const groups = [
  ['Get started', [
    ['index', 'Quick start'],
    ['install', 'Install runfob'],
    ['connect', 'Connect GitHub'],
    ['organization', 'Runner groups'],
    ['prepare', 'Prepare the USB'],
    ['first-job', 'Run a test job'],
    ['webusb', 'USB flashing FAQ']
  ]],
  ['Live system', [
    ['boot', 'Boot modes'],
    ['workers', 'Workers and limits'],
    ['history', 'Run history'],
    ['settings', 'Settings and controls'],
    ['update', 'Update or roll back']
  ]],
  ['Troubleshooting', [
    ['troubleshooting', 'Diagnose a problem'],
    ['credentials', 'Lost drive or key']
  ]],
  ['Reference', [
    ['reference', 'CLI and toolkits'],
    ['security', 'Security and privacy']
  ]]
]

export const guides = groups.flatMap(([chapter, entries]) =>
  entries.map(([slug, name]) => ({ chapter, slug, name, path: slug === 'index' ? '/' : '/' + slug + '.html' }))
)
