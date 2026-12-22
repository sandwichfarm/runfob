import { createServer } from 'node:http'
import { readFileSync, readdirSync } from 'node:fs'
import { extname, join, relative, sep } from 'node:path'
import { once } from 'node:events'

const types = {
  '.html': 'text/html; charset=utf-8', '.md': 'text/markdown; charset=utf-8',
  '.css': 'text/css', '.js': 'text/javascript', '.woff2': 'font/woff2', '.json': 'application/json',
  '.png': 'image/png', '.webp': 'image/webp', '.svg': 'image/svg+xml'
}

// Serve only the built files. No dynamic routes, external requests or disk access from clients.
export async function serve(root) {
  const files = new Map()
  for (const entry of readdirSync(root, { withFileTypes: true, recursive: true })) {
    if (!entry.isFile()) continue
    const path = join(entry.parentPath, entry.name)
    files.set('/' + relative(root, path).split(sep).join('/'), path)
  }
  const server = createServer((request, response) => {
    const path = files.get(request.url === '/' ? '/index.html' : request.url)
    if (!path) return response.writeHead(404).end()
    const type = request.url === '/api/openapi.json' ? 'application/vnd.oai.openapi+json' : types[extname(path)]
    response.writeHead(200, { 'Content-Type': type ?? 'application/octet-stream' })
    response.end(readFileSync(path))
  })
  server.listen(0, '127.0.0.1')
  await once(server, 'listening')
  return {
    url: 'http://127.0.0.1:' + server.address().port,
    close: () => new Promise(resolve => server.close(resolve))
  }
}
