const fs = require('node:fs')
const { dir } = require('./instance.cjs')
const { open, read, save } = require(process.env.STACK_LOGIN_HELPER)

async function main() {
  const origin = fs.readFileSync(dir + '/url', 'utf8').trim()
  const login = process.argv[2] === 'login'
  const browser = login ? { url: origin + '/' } : read()
  if (!/^http:\/\/localhost:\d+$/.test(origin) || new URL(browser.url).origin !== origin) {
    throw new Error('Wrong sewa instance')
  }
  const { page, context } = await open(browser)
  context.setDefaultTimeout(10000)
  try {
    await page.goto(origin + '/', { waitUntil: 'networkidle' })
    await page.getByRole('heading', { name: 'Hosts', exact: true }).waitFor()
    const instance = await context.request.get(origin + '/api/instance')
    if (!instance.ok()) throw new Error('GET /api/instance failed: ' + instance.status())
    const hosts = await context.request.get(origin + '/api/hosts')
    if (!hosts.ok()) throw new Error('GET /api/hosts failed: ' + hosts.status())
    if (login) await save(page)
    else console.log('sewa stack session verified at ' + origin)
  } finally {
    await context.close()
  }
}

main().catch(error => {
  console.error('sewa stack check failed: ' + error.message)
  process.exit(1)
})
