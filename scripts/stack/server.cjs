const fs = require('node:fs')
const http = require('node:http')
const net = require('node:net')
const { randomBytes } = require('node:crypto')
const { once } = require('node:events')
const { execFileSync, spawn, spawnSync } = require('node:child_process')
const { setTimeout: delay } = require('node:timers/promises')
const { id, dir, home, data } = require('./instance.cjs')
const { seed } = require('./seed.cjs')

const label = 'stack.id=' + id
const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8' }).trim()

const agentTargets = [
  'x86_64-unknown-linux-musl',
  'aarch64-unknown-linux-musl',
  'x86_64-apple-darwin',
  'aarch64-apple-darwin',
]

function down() {
  for (const kind of ['container', 'volume']) {
    let error = ''
    for (let i = 0; ; i++) {
      const ids = docker(kind, 'ls', kind === 'container' ? '-aq' : '-q', '--filter', 'label=' + label)
      if (!ids) break
      if (i === 100) throw new Error('Could not remove the ' + kind + 's labeled ' + label + ': ' + error)
      const result = spawnSync('docker', [kind, 'rm', '-f', ...ids.split('\n')], { encoding: 'utf8' })
      if (result.status) {
        error = result.stderr.trim()
        spawnSync('sleep', ['0.1'])
      }
    }
  }
  for (const file of [dir + '/url', dir + '/url.tmp', data]) {
    fs.rmSync(file, { recursive: true, force: true })
  }
}

async function port(skip = []) {
  const socket = net.createServer().listen(0, '127.0.0.1')
  await once(socket, 'listening')
  const { port: number } = socket.address()
  socket.close()
  return [8080, 5173, 55441, ...skip].includes(number) ? port(skip) : number
}

function tailscaleSelf() {
  const raw = execFileSync('tailscale', ['status', '--json'], { encoding: 'utf8' })
  const status = JSON.parse(raw)
  const ip = status?.Self?.TailscaleIPs?.[0]
  const userId = String(status?.Self?.UserID ?? '')
  const login = status?.User?.[userId]?.LoginName
  if (!ip || !login) {
    throw new Error('Could not resolve local Tailscale IP and login from tailscale status --json')
  }
  return { ip, login }
}

function prepareAgents(agentsDir) {
  fs.mkdirSync(agentsDir, { recursive: true })
  for (const target of agentTargets) {
    const name = 'sewa-agent-' + target
    const src = 'target/sewa-agent/' + name
    const dst = agentsDir + '/' + name
    if (fs.existsSync(src)) {
      fs.copyFileSync(src, dst)
      fs.chmodSync(dst, 0o755)
    } else {
      fs.writeFileSync(dst, '#!/bin/sh\necho "stack stub ' + name + '"\n', { mode: 0o755 })
    }
  }
}

async function serve() {
  if (home !== dir + '/home') throw new Error('Expected a private Stack home')
  fs.mkdirSync(data, { recursive: true })
  let child
  let proxy
  let stopping = false
  function stop() {
    stopping = true
    proxy?.close()
    child?.kill('SIGTERM')
  }
  process.on('SIGTERM', stop)
  process.on('SIGINT', stop)
  try {
    const { ip: tailnetIp, login } = tailscaleSelf()
    const agentsDir = data + '/agents'
    prepareAgents(agentsDir)

    const volume = docker('volume', 'create', '--label', label, 'sewa-' + randomBytes(12).toString('hex'))
    const dbPort = await port()
    const db = docker('run', '-d', '--label', label, '-v', volume + ':/var/lib/postgresql',
      '--network', 'host', '-e', 'POSTGRES_PASSWORD_FILE=/dev/shm/db.secret',
      '-e', 'POSTGRES_INITDB_ARGS=--no-sync',
      'postgres:19', 'bash', '-ec', `
        chown postgres /var/lib/postgresql
        (umask 077; cat /proc/sys/kernel/random/uuid > "$POSTGRES_PASSWORD_FILE")
        chown postgres "$POSTGRES_PASSWORD_FILE"
        exec docker-entrypoint.sh postgres -F -c listen_addresses=127.0.0.1 -c port=${dbPort}
      `)
    for (let i = 0; ; i++) {
      if (stopping) return
      if (i === 80) throw new Error('PostgreSQL did not start')
      await delay(150)
      const ready = spawnSync('docker', ['exec', db, 'pg_isready', '-q', '-h', '127.0.0.1', '-p', String(dbPort), '-U', 'postgres'])
      if (ready.status === 0) break
    }
    const password = docker('exec', db, 'cat', '/dev/shm/db.secret')

    const ctrlPort = await port([dbPort])
    const publicPort = await port([dbPort, ctrlPort])
    const origin = 'http://localhost:' + publicPort

    child = spawn('target/debug/sewa-controller', [], {
      stdio: ['ignore', 'inherit', 'inherit'],
      env: {
        HOME: home,
        PATH: '/usr/bin',
        TMPDIR: data,
        DATABASE_URL: 'postgres://postgres:' + password + '@127.0.0.1:' + dbPort + '/postgres',
        SEWA_LISTEN: '127.0.0.1:' + ctrlPort,
        SEWA_PUBLIC_URL: origin,
        SEWA_ADMINS: login,
        SEWA_AGENT_DIR: agentsDir,
        SEWA_TRUST_PROXY: '127.0.0.1,::1',
        SEWA_LOG_FORMAT: 'json',
      },
    })
    const stopped = once(child, 'exit')

    proxy = http.createServer((req, res) => {
      const headers = { ...req.headers, 'x-forwarded-for': tailnetIp }
      const upstream = http.request({
        hostname: '127.0.0.1',
        port: ctrlPort,
        method: req.method,
        path: req.url,
        headers,
      }, (upRes) => {
        res.writeHead(upRes.statusCode || 502, upRes.headers)
        upRes.pipe(res)
      })
      upstream.on('error', () => {
        if (!res.headersSent) res.writeHead(502)
        res.end('Bad Gateway')
      })
      req.pipe(upstream)
    })
    proxy.listen(publicPort, '127.0.0.1')
    await once(proxy, 'listening')

    for (let i = 0; ; i++) {
      if (stopping) return
      if (child.exitCode !== null || child.signalCode || i === 100) {
        throw new Error('sewa-controller did not start')
      }
      await delay(100)
      const health = await fetch(origin + '/api/instance', { signal: AbortSignal.timeout(1000) }).catch(() => null)
      if (health?.ok) break
    }

    await seed({ origin, dbContainer: db, dbPort, login })

    fs.writeFileSync(dir + '/url.tmp', origin + '\n')
    fs.renameSync(dir + '/url.tmp', dir + '/url')
    await stopped
    if (!stopping) throw new Error('sewa-controller stopped unexpectedly')
  } finally {
    stop()
    try {
      down()
    } catch (error) {
      console.error(error.message)
    }
  }
}

if (process.argv[2] === 'down') down()
else serve().catch(error => {
  console.error(error.message)
  process.exitCode = 1
})
