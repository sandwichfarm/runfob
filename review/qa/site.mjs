import { createServer } from 'node:http'
import { readFile } from 'node:fs/promises'
import { extname, resolve, sep } from 'node:path'
import { fileURLToPath } from 'node:url'

const types = {
  '.html':'text/html; charset=utf-8', '.js':'text/javascript; charset=utf-8', '.css':'text/css',
  '.json':'application/json','.pdf':'application/pdf','.png':'image/png','.svg':'image/svg+xml',
  '.woff':'font/woff','.woff2':'font/woff2','.txt':'text/plain; charset=utf-8','.webp':'image/webp'
}
export async function serve(dir,port=0) {
  const root=resolve(dir)
  const server=createServer(async (req,res)=>{
    try {
      const url = decodeURIComponent(new URL(req.url,'http://127.0.0.1').pathname)
      const file = resolve(root,'.'+url+(url.endsWith('/')?'index.html':''))
      if (!file.startsWith(root+sep) || !['HEAD','GET'].includes(req.method)) {
        res.writeHead(403).end()
        return
      }
      const data = await readFile(file)
      res.writeHead(200, {
        'Content-Type':types[extname(file)] || 'application/octet-stream',
        'Content-Length':data.length, 'Cache-Control':'no-cache', 'X-Content-Type-Options':'nosniff'
      })
      res.end(req.method==='HEAD' ? undefined : data)
    } catch {
      res.writeHead(404,{'Content-Type':'text/html; charset=utf-8'})
      res.end(await readFile(resolve(root,'404.html')).catch(()=> 'Page not found'))
    }
  })
  await new Promise((ok,fail)=>server.once('error',fail).listen(port,'127.0.0.1',ok))
  return {server,base:'http://127.0.0.1:'+server.address().port}
}
export async function testSite() {
  if (process.env.BASE) return process.env.BASE
  const {server,base}=await serve('site/.vitepress/dist')
  server.unref()
  return base
}
if (fileURLToPath(import.meta.url)===process.argv[1]) {
  const {base}=await serve('site/.vitepress/dist', Number(process.env.PORT ?? 4173))
  console.log('Private review at '+base+'/')
}
