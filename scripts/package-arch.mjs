import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdtempSync, readdirSync, renameSync, rmSync } from 'node:fs'
import { basename, dirname, join } from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'
import { pack } from './native.mjs'

if (process.platform !== 'linux' || process.arch !== 'x64') {
  throw new Error('Arch 打包仅支持 Linux x86_64')
}

const linux = fileURLToPath(new URL('../native/linux/', import.meta.url))
const { version, archive } = await pack()
const dist = dirname(archive)
const staging = mkdtempSync(join(dist, '.arch-'))

try {
  // Isolate makepkg's inputs and cleanup from previous builds in native/linux.
  for (const name of [
    'PKGBUILD',
    'clash-club.install',
    'clash-helper',
    'clash-helper.hook',
    'clash-helper.service'
  ]) {
    copyFileSync(join(linux, name), join(staging, name))
  }
  copyFileSync(archive, join(staging, basename(archive)))
  execFileSync('makepkg', ['--nodeps', '--clean'], {
    cwd: staging,
    stdio: 'inherit',
    env: {
      ...process.env,
      CLASH_CLUB_VERSION: version,
      BUILDDIR: staging,
      SRCDEST: staging,
      PKGDEST: staging,
      PKGEXT: '.pkg.tar.zst'
    }
  })
  const packageFile = readdirSync(staging).find(
    (name) => name.startsWith(`clash-club-${version}-`) && name.endsWith('-x86_64.pkg.tar.zst')
  )
  if (!packageFile) throw new Error('makepkg 没有生成对应版本的 pkg.tar.zst')

  const output = join(dist, packageFile)
  renameSync(join(staging, packageFile), output)
  process.stdout.write('Arch package: ' + output + '\n')
} finally {
  rmSync(staging, { recursive: true, force: true })
}
