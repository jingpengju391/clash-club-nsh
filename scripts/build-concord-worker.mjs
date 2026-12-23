import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  unlinkSync,
  writeFileSync
} from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

const native = fileURLToPath(new URL('../native/', import.meta.url))
const worker = join(native, 'worker')
const target = join(native, 'target')
const upstream = join(target, 'concord-upstream.git')
const sourceRepository = 'kalicyh/concord'
const revision = 'eb1ee878a466212c0c0fd7795dd2a3d438b50596'
const manifest = JSON.parse(readFileSync(new URL('./native-concord.json', import.meta.url), 'utf8'))

function digest(bytes) {
  return createHash('sha256').update(bytes).digest('hex')
}

function prepareSource() {
  const { tag } = manifest.sources.desktop
  if (decodeURIComponent(tag) !== 'v0.1.1+3')
    throw new Error('Rebase the macOS Concord worker patch before updating Concord')
  const patch = readFileSync(join(worker, 'inherit.patch'))
  const source = readFileSync(join(worker, 'club.rs'))
  const directory = join(
    target,
    'concord-' + digest(Buffer.concat([Buffer.from(revision), patch, source]))
  )
  if (existsSync(directory)) return directory

  mkdirSync(target, { recursive: true })
  if (!existsSync(join(upstream, 'HEAD'))) execFileSync('git', ['init', '--bare', '-q', upstream])
  const git = (...args) => execFileSync('git', ['-C', upstream, ...args])
  const hasRevision =
    spawnSync('git', ['-C', upstream, 'cat-file', '-e', revision + '^{commit}'], {
      stdio: 'ignore'
    }).status === 0
  if (!hasRevision) {
    git(
      'fetch',
      '--depth=1',
      process.env.NSH_CONCORD_REPOSITORY || 'https://github.com/' + sourceRepository + '.git',
      revision
    )
  }
  if (
    git('rev-parse', revision + '^{commit}')
      .toString()
      .trim() !== revision
  )
    throw new Error('Concord source revision mismatch')
  const tmp = mkdtempSync(join(target, '.concord-'))
  const archive = join(tmp, 'source.tar')
  git('archive', '--output=' + archive, revision)
  execFileSync('tar', ['xf', archive], { cwd: tmp })
  unlinkSync(archive)
  execFileSync('/usr/bin/patch', ['-p1', '-F0', '-f'], { cwd: tmp, input: patch })
  const module = join(tmp, 'crates/engine/src/engine/tun')
  mkdirSync(module, { recursive: true })
  writeFileSync(join(module, 'club.rs'), source)
  renameSync(tmp, directory)
  return directory
}

export function buildConcordWorker(arch = process.arch, test = false) {
  if (process.platform !== 'darwin' || arch !== process.arch)
    throw new Error('Build the Concord worker on the target Mac architecture')
  const cwd = prepareSource()
  const env = {
    ...process.env,
    CARGO_PROFILE_RELEASE_LTO: 'off',
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS: '8',
    CONCORD_MACOS_INFO_PLIST: join(worker, 'Info.plist'),
    CONCORD_TSNET_SHA256: manifest.targets['darwin-' + arch].librarySha256
  }
  // Use the exact upstream tsnet dylib checked by sidecars(), not a local Go build.
  delete env.CONCORD_DIST_RELEASE
  delete env.CONCORD_TSNET_REQUIRED
  const toolchain = env.RUSTUP_TOOLCHAIN || 'stable'
  const rustup =
    spawnSync('rustup', ['which', '--toolchain', toolchain, 'cargo'], { stdio: 'ignore' })
      .status === 0
  const cargo = (...args) =>
    execFileSync(
      rustup ? 'rustup' : 'cargo',
      rustup ? ['run', toolchain, 'cargo', ...args] : args,
      {
        cwd,
        env,
        stdio: test ? 'inherit' : ['ignore', 'pipe', 'inherit'],
        maxBuffer: 32 * 1024 * 1024,
        encoding: 'utf8'
      }
    )
  if (test)
    return cargo(
      'test',
      '--locked',
      '--release',
      '-p',
      'concord-engine',
      '--lib',
      'engine::tun::club::tests'
    )
  const client = join(native, 'macos/network/Client.m')
  // Cargo cannot track the contents of a raw -C link-arg. Include the compiled
  // object hash in its filename to relink when the XPC client changes.
  const object = execFileSync('/usr/bin/clang', [
    arch === 'x64' ? '-mmacosx-version-min=12.0' : '-mmacosx-version-min=13.0',
    '-fobjc-arc',
    '-fblocks',
    '-c',
    client,
    '-o',
    '-'
  ])
  const path = join(cwd, 'client-' + digest(object) + '.o')
  writeFileSync(path, object)
  const messages = cargo(
    'rustc',
    '--message-format=json-render-diagnostics',
    '--locked',
    '--release',
    '-p',
    'concord-desktop',
    '--bin',
    'concord',
    '--',
    '-C',
    'link-arg=' + path,
    '-l',
    'framework=Foundation',
    '-l',
    'framework=IOKit',
    '-l',
    'framework=Security',
    '-l',
    'framework=ServiceManagement',
    '-l',
    'objc'
  )
  const binary = messages
    .trim()
    .split('\n')
    .map((line) => JSON.parse(line))
    .find((m) => m.reason === 'compiler-artifact' && m.target.name === 'concord' && m.executable)
  if (!binary) throw new Error('Missing macOS Concord worker executable')
  return binary.executable
}
