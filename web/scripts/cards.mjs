import { readFile } from 'node:fs/promises'
import { chromium } from 'playwright'

// Render local social and touch artwork only when the design changes.
// Ordinary Astro builds do not need an installed browser.
const data = async (path, mime) => 'data:' + mime + ';base64,' + (await readFile(path)).toString('base64')
const logo = await data('public/brand/runfob.svg', 'image/svg+xml')
const drive = await data('src/assets/drive.png', 'image/png')
const display = await data('node_modules/@fontsource-variable/space-grotesk/files/space-grotesk-latin-wght-normal.woff2', 'font/woff2')
const mono = await data('node_modules/@fontsource/ibm-plex-mono/files/ibm-plex-mono-latin-500-normal.woff2', 'font/woff2')

const browser = await chromium.launch()
try {
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 } })
  await page.setContent(`<!doctype html><style>
    @font-face { font-family:display;src:url("${display}");font-weight:300 700 }
    @font-face { font-family:mono;src:url("${mono}");font-weight:500 }
    body { margin:0;background:#fffaf2;color:#211f1e;font:700 40px/1 display;letter-spacing:-.055em }
    header { position:absolute;top:66px;left:64px;display:flex;align-items:center;gap:12px }
    h1 { margin:0;position:absolute;top:213px;left:64px;font:700 76px/.99 display;letter-spacing:-.066em }
    span { color:#ef4c24 }
    .grid { position:absolute;inset:30px 0 30px 600px;background:radial-gradient(#9d7c584b .9px,transparent 1px) 0 0/14px 14px;mask-image:radial-gradient(#000 18%,transparent 73%) }
    .drive { position:absolute;top:61px;right:36px;width:520px;filter:drop-shadow(0 18px 15px #66320a24) drop-shadow(0 4px 2px #66320a15) }
    footer { position:absolute;bottom:76px;left:65px;font:500 24px/1 mono;letter-spacing:-.02em;color:#615b54 }
    </style>
    <header><img src="${logo}" width="54" height="54">runfob</header>
    <div class="grid"></div><img class="drive" src="${drive}">
    <h1>GitHub Actions<br>from a USB drive<span>.</span></h1>
    <footer>runfob.sandwich.farm</footer>`)
  await page.evaluate(() => document.fonts.ready)
  await page.screenshot({ path: 'public/social.png' })
  await page.setViewportSize({ width: 180, height: 180 })
  await page.setContent(`<!doctype html><body style="margin:22px;background:#fffaf2"><img width="136" height="136" src="${logo}">`)
  await page.screenshot({ path: 'public/apple-touch-icon.png' })
} finally {
  await browser.close()
}
