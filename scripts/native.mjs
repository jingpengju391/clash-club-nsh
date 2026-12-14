import { spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  chmodSync,
  copyFileSync,
  createReadStream,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync
} from 'node:fs'
import { join, resolve } from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'

const root = fileURLToPath(new URL('../', import.meta.url))
const native = join(root, 'native')
const manifest = JSON.parse(readFileSync(join(native, 'nsh.json'), 'utf8'))
const mac = process.platform === 'darwin'
const win = process.platform === 'win32'
const suffix = win ? '.exe' : ''
const toolchain = process.env.RUSTUP_TOOLCHAIN || 'stable'
const rustup =
  spawnSync('rustup', ['which', '--toolchain', toolchain, 'cargo'], { stdio: 'ignore' }).status ===
  0

function run(program, args, cwd = native, capture = false) {
  const result = spawnSync(program, args, {
    cwd,
    encoding: 'utf8',
    stdio: capture ? ['ignore', 'pipe', 'inherit'] : 'inherit'
  })
  if (result.error) throw result.error
  if (result.status !== 0)
    throw new Error(program + ' failed (' + (result.status ?? result.signal) + ')')
  return result.stdout?.trim()
}

function cargo(args, capture = false) {
  return rustup
    ? run('rustup', ['run', toolchain, 'cargo', ...args], native, capture)
    : run('cargo', args, native, capture)
}

function copy(source, dest, exe = false) {
  copyFileSync(source, dest)
  if (exe && !win) chmodSync(dest, 0o755)
}
function sign(binary) {
  run('/usr/bin/codesign', ['--force', '--sign', '-', '--timestamp=none', binary])
}
function resources(dir) {
  const files = join(dir, 'files')
  const sidecar = join(dir, 'sidecar')
  mkdirSync(files, { recursive: true })
  mkdirSync(sidecar, { recursive: true })
  for (const core of ['mihomo', 'mihomo-alpha', 'mihomo-smart']) {
    const bin = join(sidecar, core + suffix)
    copy(join(root, 'extra', 'sidecar', core + suffix), bin, true)
    if (mac) sign(bin)
  }
  for (const name of [
    'country.mmdb',
    'geoip.metadb',
    'geosite.dat',
    'geoip.dat',
    'ASN.mmdb',
    'Model.bin'
  ]) {
    const src = join(root, 'extra', 'files', name)
    if (name === 'Model.bin' && !existsSync(src)) continue
    copy(src, join(files, name))
  }
  if (mac) helperPackage(files)
  copy(join(root, 'LICENSE'), join(dir, 'LICENSE'))
}

// Kept separate so normal installs never need privileges. The macOS
// Installer checks for an existing shared helper before installing.
function helperPackage(files) {
  const helper = 'party.mihomo.helper'
  const staging = mkdtempSync(join(root, 'dist', 'native', '.pkg-'))
  try {
    const bin = join(staging, 'Library', 'PrivilegedHelperTools', helper)
    const plist = join(staging, 'Library', 'LaunchDaemons', helper + '.plist')
    mkdirSync(join(staging, 'Library', 'PrivilegedHelperTools'), { recursive: true })
    mkdirSync(join(staging, 'Library', 'LaunchDaemons'), { recursive: true })
    copy(join(root, 'extra', 'files', helper), bin, true)
    copy(join(root, 'build', 'pkg-scripts', helper + '.plist'), plist)
    run('/usr/bin/plutil', [
      '-insert',
      'AssociatedBundleIdentifiers.1',
      '-string',
      manifest.id,
      plist
    ])
    run('/usr/bin/pkgbuild', [
      '--root',
      staging,
      '--identifier',
      manifest.id + '.helper',
      '--version',
      manifest.version,
      '--ownership',
      'recommended',
      '--install-location',
      '/',
      '--scripts',
      join(native, 'macos', 'helper'),
      join(files, 'ClashPartyHelper.pkg')
    ])
  } finally {
    rmSync(staging, { force: true, recursive: true })
  }
}

function macBundle(output, exe) {
  const contents = join(output, 'Contents')
  const bin = join(contents, 'MacOS')
  mkdirSync(bin, { recursive: true })
  const res = join(contents, 'Resources')
  resources(res)
  copy(join(root, 'build', 'icon.icns'), join(res, 'AppIcon.icns'))
  const name = 'clash-party-native'
  const main = join(bin, name)
  copy(exe, main, true)
  // Some compiler wrappers drop the LLVM loader path needed by rust-objcopy.
  // Strip only the staged binary with Xcode's tools before signing the bundle.
  if (spawnSync('/usr/bin/codesign', ['-d', main], { stdio: 'ignore' }).status === 0) {
    run('/usr/bin/codesign', ['--remove-signature', main])
  }
  run('/usr/bin/strip', [main])
  const fields = {
    CFBundleDevelopmentRegion: 'zh_CN',
    CFBundleDisplayName: manifest.name,
    CFBundleName: manifest.name,
    CFBundleIdentifier: manifest.id,
    CFBundleExecutable: name,
    CFBundleIconFile: 'AppIcon',
    CFBundlePackageType: 'APPL',
    CFBundleShortVersionString: manifest.version,
    CFBundleVersion: String(manifest.build),
    CFBundleInfoDictionaryVersion: '6.0',
    LSApplicationCategoryType: 'public.app-category.utilities',
    LSMinimumSystemVersion: '12.0'
  }
  const plist = join(contents, 'Info.plist')
  const values = Object.entries(fields)
    .map(([k, v]) => '<key>' + k + '</key><string>' + v + '</string>')
    .join('\n')
  writeFileSync(
    plist,
    '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n<plist version="1.0"><dict>\n' +
      values +
      '\n<key>NSHighResolutionCapable</key><true/>\n</dict></plist>\n'
  )
  run('/usr/bin/plutil', ['-lint', plist])
  const arch = run('/usr/bin/lipo', ['-archs', join(bin, name)], native, true)
  for (const core of ['mihomo', 'mihomo-alpha', 'mihomo-smart']) {
    run('/usr/bin/lipo', [join(res, 'sidecar', core), '-verify_arch', arch])
  }
  sign(output)
  run('/usr/bin/codesign', ['--verify', '--deep', '--strict', output])
}

async function pack() {
  const cargoMeta = JSON.parse(
    cargo(['metadata', '--locked', '--no-deps', '--format-version', '1'], true)
  )
  const pkg = cargoMeta.packages.find((p) => p.name === 'clash-party-native')
  if (pkg.version !== manifest.version)
    throw new Error('Update both native/Cargo.toml and native/nsh.json')
  const targets = runRustVersion()
  const host = targets.match(/^host: (.+)$/m)?.[1]
  if (!host || (process.env.CARGO_BUILD_TARGET && process.env.CARGO_BUILD_TARGET !== host))
    throw new Error('Package on the target OS and CPU architecture')
  if (!existsSync(join(root, 'extra', 'sidecar', 'mihomo' + suffix)))
    throw new Error('Prepare Mihomo assets first with nub run prepare:native')
  const build = ['--release', '--locked', '--bin', 'clash-party-native']
  cargo(mac ? ['rustc', ...build, '--', '-Cstrip=none'] : ['build', ...build])
  const target = process.env.CARGO_BUILD_TARGET
    ? join(cargoMeta.target_directory, host)
    : cargoMeta.target_directory
  const exe = join(target, 'release', 'clash-party-native' + suffix)
  const dist = resolve(root, 'dist', 'native')
  mkdirSync(dist, { recursive: true })
  const staging = mkdtempSync(join(dist, '.bundle-'))
  const name = mac ? 'Clash Party Native.app' : 'Clash Party Native'
  const os = mac ? 'macos' : win ? 'windows' : 'linux'
  const archive =
    'clash-party-native-' +
    manifest.version +
    '-' +
    os +
    '-' +
    host.split('-')[0] +
    (mac || win ? '.zip' : '.tar.gz')
  const app = join(staging, name)
  const zip = join(staging, archive)
  try {
    if (mac) {
      macBundle(app, exe)
      run('/usr/bin/ditto', ['--norsrc', '-c', '-k', '--keepParent', app, zip])
    } else {
      resources(join(app, 'resources'))
      copy(exe, join(app, 'clash-party-native' + suffix), true)
      copy(
        join(root, 'resources', win ? 'icon.ico' : 'icon.png'),
        join(app, win ? 'icon.ico' : 'icon.png')
      )
      run('tar', [win ? '-acf' : '-czf', zip, name], staging)
    }
    const hash = createHash('sha256')
    for await (const chunk of createReadStream(zip)) hash.update(chunk)
    const digest = hash.digest('hex')
    const final = join(dist, name)
    if (existsSync(final)) renameSync(final, join(staging, 'previous'))
    try {
      renameSync(app, final)
    } catch (error) {
      if (existsSync(join(staging, 'previous'))) renameSync(join(staging, 'previous'), final)
      throw error
    }
    renameSync(zip, join(dist, archive))
    writeFileSync(join(dist, archive + '.sha256'), digest + '  ' + archive + '\n')
    process.stdout.write(join(dist, archive) + '\n')
  } finally {
    rmSync(staging, { force: true, recursive: true })
  }
}

function runRustVersion() {
  return rustup
    ? run('rustup', ['run', toolchain, 'rustc', '-vV'], native, true)
    : run('rustc', ['-vV'], native, true)
}

switch (process.argv[2]) {
  case 'dev':
    cargo(['run', '--locked', '--bin', 'clash-party-native'])
    break
  case 'test':
    cargo(['test', '--locked', '--all-targets'])
    break
  case 'check':
    cargo(['fmt', '--all', '--', '--check'])
    cargo(['clippy', '--locked', '--all-targets', '--', '-D', 'warnings'])
    break
  case 'package':
    await pack()
    break
  default:
    throw new Error('Usage: node scripts/native.mjs dev|check|test|package')
}
