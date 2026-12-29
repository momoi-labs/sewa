const fs = require('node:fs')
const path = require('node:path')

process.umask(0o077)
const { STACK_ID: id, STACK_DIR: dir, STACK_HOME: home } = process.env
if (!/^[a-z0-9][a-z0-9-]{0,49}$/.test(id || '') || !dir || !path.isAbsolute(dir) ||
    path.basename(dir) !== id || fs.realpathSync(dir) !== dir ||
    (fs.statSync(dir).mode & 0o777) !== 0o700) {
  throw new Error('Expected a private Stack instance directory')
}

module.exports = { id, dir, home, data: dir + '/sewa' }
