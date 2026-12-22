import { createContentLoader } from 'vitepress'
import { guides } from '../guides.mjs'
import { readToolkitTable } from '../toolkits.mjs'

const catalog = readToolkitTable()

export default createContentLoader('*.md', {
  includeSrc: true,
  transform(pages) {
    return guides.map(guide => {
      const page = pages.find(p => p.url === guide.path)
      if (!page) throw new Error('Missing guide ' + guide.path)
      const text = page.src.replace('<!-- toolkit-catalog -->', catalog)
        .replace(/\]\([^)]+\)/g, ']').replace(/[\x60*_[\]#>]+/g, ' ')
      return {
        ...guide,
        keys: [guide.name, page.frontmatter.keywords, page.frontmatter.description].join(' ').toLowerCase(),
        text: text.toLowerCase().replace(/\s+/g, ' ')
      }
    })
  }
})
