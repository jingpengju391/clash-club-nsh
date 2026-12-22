import { execFileSync } from 'node:child_process'
import { copyFileSync, existsSync, readdirSync, rmSync, statSync } from 'node:fs'
import { join } from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))
const dist = join(root, 'dist/native')
const linux = join(root, 'native/linux')

function run(program, args, cwd = root) {
  execFileSync(program, args, { cwd, stdio: 'inherit' })
}

if (process.platform !== 'linux') {
  throw new Error('Arch 打包只能在 Linux 上执行')
}

if (!existsSync(join(linux, 'PKGBUILD'))) {
  throw new Error('缺少 native/linux/PKGBUILD')
}

run(process.execPath, ['scripts/native.mjs', 'package'])

const archive = readdirSync(dist)
  .filter((name) => /^clash-club-\d+\.\d+\.\d+-linux-x86_64\.tar\.gz$/.test(name))
  .map((name) => ({ name, mtime: statSync(join(dist, name)).mtimeMs }))
  .sort((a, b) => b.mtime - a.mtime)[0]?.name

if (!archive) {
  throw new Error('未找到 Linux tar.gz 构建产物')
}

const source = join(dist, archive)
const localSource = join(linux, archive)
copyFileSync(source, localSource)

try {
  run('makepkg', ['--nodeps', '--force', '--cleanbuild', '--clean'], linux)
  const packageFile = readdirSync(linux)
    .filter((name) => /^clash-club-.*\.pkg\.tar\.zst$/.test(name))
    .map((name) => ({ name, mtime: statSync(join(linux, name)).mtimeMs }))
    .sort((a, b) => b.mtime - a.mtime)[0]?.name

  if (!packageFile) {
    throw new Error('makepkg 没有生成 pkg.tar.zst')
  }

  const output = join(dist, packageFile)
  copyFileSync(join(linux, packageFile), output)
  process.stdout.write('Arch package: ' + output + '\n')
} finally {
  rmSync(localSource, { force: true })
  for (const name of readdirSync(linux)) {
    if (/^clash-club-.*\.pkg\.tar\.zst$/.test(name)) {
      rmSync(join(linux, name), { force: true })
    }
  }
}
