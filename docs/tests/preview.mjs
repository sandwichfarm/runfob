import { server } from './server.mjs'

const option = process.argv.indexOf('--port')
const port = option > 0 ? Number(process.argv[option + 1]) : 4173
server.listen(port, '127.0.0.1', () => {
  console.log('Serving http://127.0.0.1:' + server.address().port + '/docs/')
})
