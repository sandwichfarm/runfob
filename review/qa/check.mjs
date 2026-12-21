import { chromium, webkit } from 'playwright'
import { AxeBuilder } from '@axe-core/playwright'
import { chapters } from '../site/.vitepress/theme/chapters.js'
import { estimate, scenarios } from '../site/.vitepress/theme/capacity.mjs'
import assert from 'node:assert/strict'
import { writeFile } from 'node:fs/promises'
import { testSite } from './site.mjs'
const site = await testSite()
assert.deepEqual(scenarios.map(s=>estimate(s).count), [3,2,0])
const defaults = scenarios[0]
for(const [field, value, count] of [['cap',0,0],['cap',1,1],['cpu',2,0],['cpu',2.5,1],['cpu',4.5,2],['memory',4.5,0],['memory',5,1],['scratch',1,0],['scratch',2,1],['images',16,0]]) {
  assert.equal(estimate({...defaults,[field]:value}).count, count, field + ' ' + value)
}
const failures = []
let scans=0, renders=0
for (const engine of [chromium,webkit]) {
  const browser = await engine.launch()
  try {
    const context = await browser.newContext({ reducedMotion:'reduce' })
    const page = await context.newPage()
    page.on('pageerror', e=>failures.push('error ' + e.message))
    page.on('console', m=> {if(['error','warning'].includes(m.type())) failures.push(m.text().slice(0,200))})
    page.on('response', r=> { if (r.status()>=400) failures.push('HTTP '+r.status()+ ' '+ r.url()) })
    for (const width of engine===chromium ? [1440,390,320,768,1024] : [1280,375]) {
      await page.setViewportSize({width,height:width>900?960:844})
      for (const ch of chapters) {
        const response = await page.goto(site+ch.href)
        const key = engine.name()+' '+width+' '+ch.slug
        assert([200,304].includes(response.status()),key+" HTTP "+response.status())
        await page.evaluate(()=>document.fonts.ready)
        assert.equal(await page.locator('h1').count(),1,key)
        const metrics=await page.evaluate(()=> ({
          overflow: document.documentElement.scrollWidth-innerWidth,
          local:[...document.querySelectorAll('a[href]')].filter(a=>a.origin===location.origin).map(a=>a.pathname+a.hash),
          bad:[...document.querySelectorAll('a,button')].filter(e=>e.offsetWidth&&!(e.ariaLabel||e.textContent.trim()||e.title||e.querySelector('img[alt]')?.alt)).length
        }))
        if(metrics.overflow>1) failures.push(key+' overflow '+metrics.overflow)
        if(metrics.bad) failures.push(key+' unlabeled controls '+metrics.bad)
        if(engine===chromium && width===1440) {
          for (const local of new Set(metrics.local)) {
            const [pathname,anchor]=local.split('#')
            const target = await context.request.get(site+pathname)
            assert.equal(target.status(),200,local)
            if (anchor && !(await target.text()).includes('id="'+decodeURIComponent(anchor)+'"')) failures.push(key+' missing link '+local)
          }
        }
        if(engine===chromium && [1440,390].includes(width)) {
          const result = await new AxeBuilder({page}).withTags(['wcag2a','wcag2aa','wcag21a','wcag21aa']).analyze()
          for (const v of result.violations) failures.push([key,v.id,v.nodes.slice(0,2).map(n=>n.target+' '+n.failureSummary)])
          scans++
          if (['index','capacity','host','architecture','brand'].includes(ch.slug)) {
            await page.screenshot({path:'qa/'+ch.slug+'-'+width+'.png',fullPage:true})
          }
        }
        if(ch.slug==='brand') {
          for (const candidate of ['runfob', 'Jithop', 'Bootjay']) {
            await page.getByRole('button',{name:new RegExp('^'+candidate)}).click()
            assert.equal(await page.locator('.lockup span').innerText(),candidate.toLowerCase(),key)
            for(const view of ['Dark','Mono','Color']){
              await page.getByRole('button',{name:view,exact:true}).click()
              const path='/brand/'+candidate.toLowerCase()+(view==='Color'?'':view==='Mono'?'-mono':'-reverse')+'.svg'
              assert.equal(await page.locator('.lockup img').getAttribute('src'),path)
              await page.locator('.lockup img').evaluate(img=>img.decode())
              assert.equal(await page.locator('.size-row a').getAttribute('href'),path)
              if(engine===chromium&&width===1440&&view==='Dark'){
                await page.screenshot({path:'qa/'+candidate+'-dark.png'})
              }
            }
          }
        }
        if(ch.slug==='capacity') {
          await page.getByRole('button',{name:'Same PC in RAM'}).click()
          await page.getByText('2 workers',{exact:true}).waitFor({timeout:3000})
          await page.getByRole('button',{name:'Low memory'}).click()
          await page.getByText('0 workers',{exact:true}).waitFor({timeout:3000})
          await page.getByLabel('Extra images in RAM').press('Home')
          await page.getByText('1 worker',{exact:true}).waitFor({timeout:3000})
          await page.getByLabel('Worker limit').press('Home')
          await page.getByText('0 workers',{exact:true}).waitFor({timeout:3000})
        }
        if(ch.slug==='index' && width<861) {
          await page.getByRole('button',{name:/Contents/}).click()
          await page.getByRole('navigation').getByText('Architecture').click()
          await page.getByRole('heading',{name:'Where credentials and jobs live'}).waitFor({timeout:3000})
        }
        renders++
      }
      console.log(engine.name(),width,'completed')
    }
    await context.close()
  } finally {await browser.close()}
}
await writeFile('qa/results.json',JSON.stringify({scans,renders,failures},null,2))
console.log(JSON.stringify({scans,renders,failures:failures.slice(0,5)},null,2))
assert.equal(failures.length,0)
