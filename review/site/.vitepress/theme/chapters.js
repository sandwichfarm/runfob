export const chapters = [
  ['index', 'Overview', 'Approved technical scope'],
  ['specification', 'User experience', 'What happens from setup to shutdown'],
  ['host', 'Live OS', 'Boot media, hardware and RAM'],
  ['interface', 'CLI and dashboard', 'Rendering, controls and fallback'],
  ['architecture', 'Architecture', 'Boundaries, data flow and recovery'],
  ['media', 'USB provisioning', 'Drive selection and safe writes'],
  ['github', 'GitHub access', 'One credential, single-use workers'],
  ['isolation', 'Worker isolation', 'Namespaces, networking and limits'],
  ['capacity', 'Capacity model', 'Try an example machine'],
  ['plan', 'Delivery plan', 'Build order and exit criteria'],
  ['verification', 'Tests and releases', 'Evidence for each claim'],
  ['content', 'Docs and website', 'From first visit to troubleshooting'],
  ['brand', 'Brand directions', 'Three names and original marks'],
  ['market', 'Market research', 'Products, competition and positioning'],
  ['mockups', 'Interactive mockups', 'Explore the runfob interfaces']
].map(([slug, name, summary], index) => ({
  slug, name, summary, number: String(index).padStart(2,'0'), href: slug === 'index' ? '/' : '/' + slug + '.html'
}))
