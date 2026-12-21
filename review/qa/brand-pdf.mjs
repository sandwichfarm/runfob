import { chromium } from 'playwright'
import { testSite } from './site.mjs'
import assert from 'node:assert/strict'
const base=await testSite()
const browser=await chromium.launch()
try {
  const page=await browser.newPage({viewport:{width:1440,height:1040}})
  await page.goto(base+'/brand.html')
  const board=[]
  for(const name of ['Bootjay','runfob','Jithop']) {
    await page.getByRole('button',{name:new RegExp('^'+name)}).click()
    await page.locator('.lockup img').evaluate(img=>img.decode())
    const slug=name.toLowerCase()
    const html=await page.locator('.focus').evaluate((el,{name,slug})=>{
      const clone=el.cloneNode(true)
      const modes=clone.querySelector('.modes')
      modes.remove()
      clone.querySelector('.size-row a').remove()
      const variants=document.createElement('div')
      variants.className='variants'
      variants.innerHTML='<img width="58" src="/brand/'+slug+'-mono.svg" alt=""/> <img width="58" src="/brand/'+slug+'-reverse.svg" alt=""/>'
      clone.querySelector('.size-row').append(variants)
      return '<section class="choice"><h1>'+name+'</h1>'+clone.outerHTML+'</section>'
    },{name,slug})
    board.push(html)
  }
  await page.evaluate(board=>{
    const lead=document.querySelector('.lead')
    const goals=document.querySelector('.research')
    const evidence=document.querySelector('.evidence')
    const study=document.querySelector('.sketches')
    const content=document.createElement('main')
    content.className='study'
    content.innerHTML='<section class="first">'+lead.outerHTML+study.outerHTML+goals.outerHTML+'</section>'+board.join('')+'<section class="last">'+evidence.outerHTML+'</section>'
    for(const a of content.querySelectorAll('a[href]')){
      if(a.origin!==location.origin)continue
      if(a.closest('.lead')){a.replaceWith(a.textContent);continue}
      if(a.querySelector('img')){a.replaceWith(a.querySelector('img'));continue}
      a.remove()
    }
    content.querySelector('.sketches p:last-of-type').textContent = 'AI-generated concept studies informed the separately drawn SVG marks on the following pages.'
    for (const img of content.querySelectorAll('img')) img.loading='eager'
    document.body.replaceChildren(content)
  },board)
  await page.addStyleTag({content:`
    @page {size:A4;margin:18mm}
    * {box-sizing:border-box}
    body,main {margin:0;padding:0!important;width:100%;color:#0E271C;print-color-adjust:exact;-webkit-print-color-adjust:exact}
    .lead,.research {display:block!important;padding:0!important;border:none!important}
    .lead h1,.choice h1 {font-size:30pt;letter-spacing:-.05em;line-height:1.04;margin:8pt 0 12pt!important}
    .first .lead {margin-bottom:20pt}
    .first .sketches{display:flex!important;flex-direction:column-reverse;gap:12pt}
    .first .sketches img {display:block;width:85%!important;margin:0 auto 2pt!important}
    .first .research h2,.last h2 {max-width:none!important;font-size:17pt;margin:5pt 0 8pt!important}
    .first p,.last p {font-size:10pt;line-height:1.4;margin-bottom:8pt!important}
    .first .research p:empty {display:none}
    .choice,.last {break-before:page}
    .choice h1 {margin-bottom:22pt!important}
    .focus {display:block!important}
    .board,.rationale {padding:24pt!important}
    .lockup {padding:38pt 0!important}
    .lockup span {font-size:60pt!important}
    .lockup img {width:105pt!important}
    .rationale h2 {font-size:23pt!important;max-width:none}
    .rationale p {font-size:11pt!important}
    .variants {display:flex;gap:14pt;align-items:center;margin-left:auto}
    .variants img {padding:6px;border-radius:4pt}
    .variants img+img {background:var(--ink)}
    .size-row {gap:26px!important;align-items:center!important}
    .size-row span {flex-direction:row!important;align-items:center!important}
    .evidence h2 {font-size:26pt!important;margin:12pt 0 22pt!important}
    .last table {margin:20pt 0!important}
    .last p,.last small {font-size:11pt!important;line-height:1.55!important}
  `})
  await page.evaluate(()=>Promise.all([document.fonts.ready,...Array.from(document.images,img=>img.decode())]))
  assert.equal(await page.locator('.focus').count(),3)
  await page.pdf({path:'qa/brand-review.pdf',format:'A4',printBackground:true,preferCSSPageSize:true,outline:true,tagged:true,displayHeaderFooter:true,
    headerTemplate:'<div style="width:100%;margin:0 18mm;font:9px monospace;letter-spacing:1px;color:#42584a;display:flex;justify-content:space-between"><span>SANDWICH.FARM &nbsp; / &nbsp; PROJECT REVIEW</span><span>BRAND DIRECTIONS &nbsp; 02 / 03</span></div>',
    footerTemplate:'<div style="width:100%;margin:0 18mm;font:9px monospace;color:#42584a;display:flex;justify-content:space-between"><span>LIVE USB FOR GITHUB ACTIONS &nbsp; • &nbsp; 21 DEC 2026</span><span><span class="pageNumber"></span> / <span class="totalPages"></span></span></div>'
  })
  console.log('Exported the three brand directions to qa/brand-review.pdf')
}finally{await browser.close()}
