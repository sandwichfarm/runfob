import { readFile } from 'node:fs/promises'
import { createServer } from 'node:http'
import { extname, resolve, sep } from 'node:path'

const root = resolve('.vitepress/dist')
const types = {
  '.html': 'text/html', '.css': 'text/css', '.js': 'text/javascript', '.txt': 'text/plain',
  '.json': 'application/json', '.md': 'text/markdown', '.svg': 'image/svg+xml', '.xml': 'application/xml',
  '.woff': 'font/woff', '.woff2': 'font/woff2'
}

// Match the deployed subdirectory and MIME types without relying on a global server.
export const server = createServer(async (req, res) => {
  try {
    const { pathname } = new URL(req.url, 'http://localhost')
    if (!pathname.startsWith('/docs/')) throw new Error('Outside documentation')
    const file = resolve(root, decodeURIComponent(pathname.slice(6)) || 'index.html')
    if (!file.startsWith(root + sep)) throw new Error('Outside documentation')
    const data = await readFile(file)
    res.writeHead(200, { 'Content-Type': types[extname(file)] || 'application/octet-stream' })
    res.end(data)
  } catch {
    res.writeHead(404, { 'Content-Type': 'text/html' })
    res.end(await readFile(resolve(root, '404.html')).catch(() => 'Run npm run build before previewing.'))
  }
})
