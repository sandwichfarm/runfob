import { chromium, firefox, webkit } from 'playwright'
import { serve } from './site.mjs'
import { chapters } from '../site/.vitepress/theme/chapters.js'
import { writeFile } from 'node:fs/promises'
import assert from 'node:assert/strict'

const root=process.argv[2]
assert(root,'Provide the site directory extracted from the review archive')
const {server,base}=await serve(root)
const results=[]
try{
  for(const engine of [chromium,firefox,webkit]) {
    const b=await engine.launch()
    const p=await b.newPage({viewport:{width:1170,height:950}})
    try {
      const requests=[],failures=[]
      p.on('response',r=>{if(r.status()>=400)failures.push([r.status(),r.url()])})
      p.on('pageerror',err=>failures.push(err.message))
      await p.route('**/*',r=>{
        const url=r.request().url()
        if(url.startsWith(base+'/'))return r.continue()
        requests.push(url)
        return r.abort()
      })
      for(const c of chapters) {
        await p.goto(base+c.href)
        await p.locator('h1').first().waitFor({timeout:3000})
        await p.evaluate(()=>document.fonts.ready)
      }
      const screens=['setup','boot','safe','site','docs','runs','live']
      for(const key of screens) {
        await p.goto(base+'/mockups.html?screen='+key+'#'+key)
        await p.locator('html.screen-only [data-view="'+key+'"]').waitFor({timeout:3000})
        await p.waitForFunction(()=>document.querySelector('.frame')?.contains(document.activeElement),null,{timeout:2500})
        await p.evaluate(()=>Promise.all([document.fonts.ready,...Array.from(document.images,img=>img.decode())]))
        if (key==='docs')assert.equal(await p.locator('.schematic button span').count(),3)
        if (key==='runs'){
          await p.locator('.history .row').nth(1).click()
          await p.locator('.compare').click()
          await p.locator('[data-step="3"]').click()
          await p.locator('.measures button').nth(1).click()
          await p.locator('.plot').hover()
          await p.locator('.plot circle').waitFor({timeout:2000})
        }
      }
      await p.keyboard.press('s')
      await p.getByRole('dialog').waitFor({timeout:2000})
      await p.keyboard.press('Escape')
      const result={browser:engine.name(),pages:chapters.length,previews:screens.length,requests,failures}
      console.log(result)
      assert.deepEqual(requests,[])
      assert.deepEqual(failures,[])
      results.push(result)
    }finally{await b.close()}
  }
  await writeFile('qa/offline-results.json',JSON.stringify(results,null,2)+'\n')
}finally{server.close()}
