import { chromium } from 'playwright'
import { chapters } from '../site/.vitepress/theme/chapters.js'
import { readFile } from 'node:fs/promises'
import assert from 'node:assert/strict'
import { testSite } from './site.mjs'
const source = await testSite()
const browser = await chromium.launch()
try {
  const page = await browser.newPage()
  const records = []
  for (const chapter of chapters.slice(0,12)) {
    await page.goto(source+chapter.href)
    const html = await page.locator('main').evaluate(el=>{
      const clone = el.cloneNode(true)
      clone.querySelector('footer')?.remove()
      return clone.innerHTML
    })
    records.push({...chapter,html})
  }
  await page.goto(source+'/')
  const css = await page.evaluate(()=>[...document.styleSheets].flatMap(s=>Array.from(s.cssRules,r=>r.cssText)).join('\n'))
  const content = await page.evaluate(records=>{
    const article = document.createElement('main')
    const routes = new Map(records.map(r=>[r.href,r.slug]))
    for (const {html,slug} of records) {
      const section = document.createElement('section')
      section.id = 'chapter-'+slug
      section.className = 'chapter'
      section.innerHTML = html
      if (slug !== 'index') {
        for (const node of section.querySelectorAll('[id]')) node.id = slug+'-'+node.id
      }
      for (const a of section.querySelectorAll('a[href]')) {
        if (a.origin !== location.origin) continue
        const destination = a.getAttribute('href').startsWith('#') ? slug : routes.get(a.pathname)
        if (!destination && (a.hasAttribute('download')||a.closest('.index-list,.closing'))) {
          a.remove()
          continue
        }
        if (!destination) throw new Error('Unresolved route '+a.href)
        a.href = a.hash ? '#'+destination+'-'+a.hash.slice(1) : '#chapter-'+destination
      }
      article.appendChild(section)
    }
    return article.outerHTML
  },records)
  const fonts = [...new Set(css.match(/\/assets\/ibm-plex-[\w.-]+\.woff2?/g) ?? [])]
  let styles = css
  for (const font of fonts) {
    const data = await readFile('site/.vitepress/dist'+font)
    styles = styles.replaceAll(font,'data:font/'+font.split('.').at(-1)+';base64,'+data.toString('base64'))
  }
  const offline = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><meta name="robots" content="noindex"><title>GitHub runners from a USB drive · Technical review</title><style>${styles}
  .chapter {break-before:page}
  .chapter:first-child {break-before:auto}
  .chapter:not(:first-child) {max-width:820px;margin:80px auto}
  main {width:89%;max-width:1120px;margin:auto}
  .return {position:fixed;right:18px;bottom:18px;background:#f8f8f4;border:1px solid #cbd6cc;border-radius:4px;padding:8px 14px;font-size:.86em}
  @media print {
    .return,.closing,.presets {display:none!important}
    main {width:100%}
    .chapter:not(:first-child){margin:0 auto}
    .chapter:first-child .summary p {font-size:10pt}
    .chapter:first-child .keypoints a span {grid-row:auto}
    .chapter:first-child .decisions {display:block}
    .chapter:first-child .decisions h2 {max-width:none;margin:5px 0}
    .chapter:first-child .decisions p {max-width:none}
    .chapter:first-child .keypoints {margin-top:8px}
    .chapter:first-child .keypoints a {break-inside:avoid}
    .chapter:first-child .directory h2 {margin-top:6px}
    .chapter:first-child .hero {padding-block:0 12px}
    .chapter:first-child .index-list a {line-height:1.28}
    .chapter:first-child .eyebrow {color:#18533f}
    .article h1 {font-size:27pt; margin-bottom:16px}
    .article h2 {font-size:17pt; margin-bottom:12px}
    .article .intro {margin-bottom:14px}
    .article p,.article ul,.article ol {margin-bottom:1em}
    .article tr,.article li {break-inside:avoid}
    .article table {display:table}
    #chapter-plan .article {font-size:10pt;line-height:1.4}
    #chapter-plan .article table {font-size:9.55pt}
    #chapter-plan .article td, #chapter-plan .article th {padding:6px}
    #chapter-plan .article p {margin-bottom:.8em}
    .chapter:first-child .hero {grid-template-columns:1.13fr 1fr}
    .chapter:first-child .drive {max-height:160pt}
    .chapter:first-child .directory {padding-top:17px}
    .chapter:first-child .decisions {padding:17px 0;gap:18px}
    .chapter:first-child h1 {font-size:25pt}
    .chapter:first-child .keypoints a {padding:7px 0;grid-template-columns:105px 1fr 10px;gap:7px}
    .chapter:first-child .index-list {display:grid;grid-template-columns:1fr 1fr;gap:0 6%;margin-top:10px}
    .chapter:first-child .index-list a {padding-block:5px}
    .chapter:first-child .index-list small {margin-top:0;font-size:.81em}
    .article h2 {margin-top:22px;padding-top:16px}
    .article p,.article ul,.article ol {widows:3;orphans:3}
    .article a {color:#185842}
    .article pre code {font-size:9pt}
    .article table {margin-block:14px}
    .calculator .calc-body {grid-template-columns:1fr 1fr}
    .calculator label input {display:none}
    .calculator .inputs {align-content:center}
  }</style></head><body>${content}<a class="return" href="#chapter-index">Back to overview ↑</a></body></html>`
  await page.setContent(offline)
  await page.evaluate(()=>document.fonts.ready)
  const missing = await page.evaluate(()=>[...document.querySelectorAll('a[href^="#"]')].map(a=>a.hash).filter(h=>!document.getElementById(decodeURIComponent(h.slice(1)))))
  assert.deepEqual(missing,[])
  assert.equal(await page.locator('main h1').count(),records.length)
  await page.pdf({path:'qa/technical-review.pdf',format:'A4',printBackground:true,preferCSSPageSize:true,outline:true,tagged:true,displayHeaderFooter:true,
    headerTemplate:'<div style="width:100%;margin:0 15mm;font:9px monospace;letter-spacing:1px;color:#42584a;display:flex;justify-content:space-between"><span>SANDWICH.FARM &nbsp; / &nbsp; ENGINEERING REVIEW</span><span>TECHNICAL PROPOSAL &nbsp; 01 / 03</span></div>',
    footerTemplate:'<div style="width:100%;margin:0 15mm;font:9px monospace;color:#42584a;display:flex;justify-content:space-between"><span>LIVE USB FOR GITHUB ACTIONS &nbsp; • &nbsp; 21 DEC 2026</span><span><span class="pageNumber"></span> / <span class="totalPages"></span></span></div>'
  })
  console.log('Exported',records.length,'chapters with',await page.locator('a[href^="#"]').count(),'internal links and',fonts.length,'embedded font files.')
} finally { await browser.close() }
