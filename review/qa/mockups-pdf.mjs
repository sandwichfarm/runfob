import { chromium } from 'playwright'
import assert from 'node:assert/strict'
import { testSite } from './site.mjs'

const source = await testSite()
const browser = await chromium.launch()
const screens = [
  ['setup', 'Which tools travel with you?', 'Select toolkits and choose whether to preload them on the drive or download them at boot.'],
  ['boot', 'Boot from USB or memory', 'USB mode keeps the drive attached. Safe graphics uses the text console. Memory mode checks for space before copying.'],
  ['boot', 'Unlock the encrypted profile', 'The boot passphrase protects settings and credentials. Use the local keyboard to unlock the drive.', async f => {
    await f.getByRole('button',{name:/Run from memory/}).click()
  }],
  ['boot', 'Wait before unplugging', 'In memory mode the drive can come out once the host has verified the copy and detached the drive.', async f => {
    for(const name of [/Run from memory/,/Unlock example/,/Finish checks/]) await f.getByRole('button',{name}).click()
  }],
  ['live', 'See what is running', 'The host reports load, memory and transfer rates. Select any worker with the keyboard or a gamepad.'],
  ['live', 'Inspect a worker', 'Open a job to see its source, elapsed time and resource use. This example has two CPU cores available.',async f => {
    await f.locator('.job').first().click()
  }],
  ['live', 'Limit new work', 'Lowering the worker limit lets running jobs finish. Sound and display preferences change immediately.', async f => {
    await f.locator('.options').click()
    await f.locator('.steps button').first().click()
  }],
  ['runs', 'Find a past job', 'Filter by result, worker and boot session. The trend shows completed jobs in chronological order.'],
  ['runs', 'Where did the time go?', 'Choose a step to examine CPU, memory or traffic during that interval. Compare it with the same step in an earlier job.', async f => {
    await f.locator('.history .row').nth(1).click()
    await f.locator('.compare').click()
    await f.locator('[data-step="3"]').click()
    await f.locator('.measures button').nth(1).click()
  }],
  ['safe', 'Run with safe graphics', 'A text console keeps worker status and local controls available when the graphical dashboard cannot start.'],
  ['site', 'Install the setup CLI', 'The site offers a command for each platform. Commands in this review are inactive examples.'],
  ['site', 'Plan the USB in a browser', 'Choose toolkits and a worker limit. The Rust CLI handles credentials, confirms the drive and verifies the write.', async f=>{
    await f.getByRole('button',{name:/Plan USB/}).click()
  }],
  ['docs', 'Find the first job guide', 'The quick start connects setup, boot and verification. Search for a task or follow the illustrated sequence.']
]
try {
  const page=await browser.newPage({viewport:{width:1190,height:950},deviceScaleFactor:1.75,reducedMotion:'reduce'})
  page.setDefaultTimeout(4500)
  const frames=[]
  for(const [key,title,text,act] of screens){
    console.log('Capturing', title)
    await page.goto(source+'/mockups.html?screen='+(frames.length+1)+'#'+key)
    const f=page.locator('html.screen-only [data-view="'+key+'"]')
    await f.waitFor()
    if(act)await act(f)
    await page.evaluate(async()=>{
      await document.fonts.ready
      await Promise.all([...document.images].map(img=>img.decode()))
      document.activeElement?.blur()
    })
    const bounds=await f.boundingBox()
    assert(bounds.height<735,title+' clipped at '+bounds.height)
    frames.push({key,title,text,src:(await f.screenshot()).toString('base64')})
  }
  await page.goto(source+'/')
  await page.evaluate(frames=>{
    const report=document.createElement('main')
    document.title='runfob · Interactive design review'
    for(const [i,{key,title,text,src}] of frames.entries()) {
      const section=document.createElement('section')
      section.innerHTML='<header><b><img alt="" src="/brand/runfob.svg"> runfob</b><span>Interface review &nbsp; / &nbsp; '+String(i+1).padStart(2,'0')+' of '+frames.length+'</span></header><h1>'+title+'</h1><p>'+text+'</p><img class="screen" alt="'+key+' mockup" src="data:image/png;base64,'+src+'"><div class="caption">Interactive mockups &nbsp; · &nbsp; Sample data &nbsp; · &nbsp; sandwich.farm</div>'
      report.append(section)
    }
    document.body.replaceChildren(report)
  },frames)
  await page.addStyleTag({content:`
    @page{size:1320px 970px;margin:0}
    body{background:#fffaf2;color:#211f1e;margin:0}
    section{height:970px;padding:35px 65px;position:relative;break-inside:avoid}
    header,header b{display:flex;align-items:center}
    header{justify-content:space-between;font:500 15px var(--mono);color:#61574b}
    header b{font:700 29px 'Space Grotesk Variable';letter-spacing:-.05em;gap:8px;color:#211f1e}
    header b img{width:37px}
    h1{font:670 40px/1.1 'Space Grotesk Variable';letter-spacing:-.045em;margin:19px 0 7px}
    p{font-size:19px;color:#544e48;margin:0 0 18px}
    .screen{border-radius:11px;width:1190px;display:block;box-shadow:0 0 0 1px #211f1e22}
    .caption{position:absolute;bottom:28px;color:#655f56;font:500 14px var(--mono)}
  `})
  await page.evaluate(()=>Promise.all([document.fonts.ready,...Array.from(document.images,img=>img.decode())]))
  await page.pdf({path:'qa/interface-review.pdf',printBackground:true,preferCSSPageSize:true,outline:true,tagged:true})
  console.log('Exported',frames.length,'mockup pages to qa/interface-review.pdf')
}finally{await browser.close()}
