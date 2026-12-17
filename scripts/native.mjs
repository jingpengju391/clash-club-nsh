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
const manifestPath = join(native, 'nsh.json')
const manifest = JSON.parse(readFileSync(manifestPath, 'utf8'))
const mac = process.platform === 'darwin'
const win = process.platform === 'win32'
const suffix = win ? '.exe' : ''
const bundledCore = 'mihomo-smart' + suffix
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

// Only the release job runs this command, in its disposable checkout.
function applyReleaseTag(tag) {
  if (!tag || !/^v(?:0|[1-9]\d*)(?:\.(?:0|[1-9]\d*)){2}$/.test(tag))
    throw new Error('Expected an NSH release tag in the form vX.Y.Z')
  const version = tag.slice(1)
  const path = join(native, 'Cargo.toml')
  const toml = readFileSync(path, 'utf8')
  const pkg = toml.split(/(?=^\[)/m).find((section) => section.startsWith('[package]'))
  const field = /^version\s*=\s*"[^"]+"/m
  if (!pkg || !field.test(pkg)) throw new Error('Missing [package] version in native/Cargo.toml')

  writeFileSync(
    path,
    toml.replace(pkg, () => pkg.replace(field, `version = "${version}"`))
  )
  // Let Cargo refresh the workspace package without upgrading locked dependencies.
  cargo(['update', '--workspace'])
  writeFileSync(manifestPath, JSON.stringify({ ...manifest, version }, null, 2) + '\n')
  process.stdout.write(`NSH release version: ${version}\n`)
}

function copy(source, dest, exe = false) {
  copyFileSync(source, dest)
  if (exe && !win) chmodSync(dest, 0o755)
}
function signingIdentity() {
  if (!mac || process.argv[2] !== 'package') return '-'
  if (process.env.NSH_MACOS_SIGN_IDENTITY) return process.env.NSH_MACOS_SIGN_IDENTITY
  const list = run('/usr/bin/security', ['find-identity', '-v', '-p', 'codesigning'], native, true)
  const matches = [
    ...list.matchAll(/([0-9A-F]{40}) "(Developer ID Application|Apple Development):/g)
  ]
  if (matches.length > 1) throw new Error('Select one identity with NSH_MACOS_SIGN_IDENTITY')
  if (!matches.length) console.warn('Ad hoc build. Set NSH_MACOS_SIGN_IDENTITY for signed builds.')
  return matches[0]?.[1] ?? '-'
}
const identity = signingIdentity()
function sign(binary, hardened = false, id) {
  const options = hardened ? ['--options', 'runtime'] : []
  if (id) options.push('--identifier', id)
  if (identity === '-') options.push('--timestamp=none')
  run('/usr/bin/codesign', ['--force', '--sign', identity, ...options, binary])
}
async function fileSha256(file) {
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(file)) hash.update(chunk)
  return hash.digest('hex')
}

async function sidecars(dir, arch) {
  const { targets } = JSON.parse(
    readFileSync(new URL('./native-smart.json', import.meta.url), 'utf8')
  )
  const pin = targets[`${process.platform}-${arch}`]
  const sidecar = join(dir, 'sidecar')
  mkdirSync(sidecar, { recursive: true })
  const bin = join(sidecar, bundledCore)
  copy(join(root, 'extra', 'sidecar', bundledCore), bin, true)
  if ((await fileSha256(bin)) !== pin?.binarySha256) {
    throw new Error(`SHA-256 mismatch for ${bundledCore}. Run nub run prepare:native`)
  }
  if (mac) sign(bin, true, manifest.id + '.core')
}
function resources(dir) {
  const files = join(dir, 'files')
  mkdirSync(files, { recursive: true })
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
  copy(join(root, 'LICENSE'), join(dir, 'LICENSE'))
  copy(join(native, 'assets', 'services', 'LICENSE.md'), join(dir, 'service-icons-LICENSE.md'))
}

function macInstaller(staging, app, output) {
  const payload = join(staging, 'payload')
  const scripts = join(staging, 'scripts')
  const components = join(staging, 'components.plist')
  const core = join(app, 'Contents', 'Resources', 'sidecar', bundledCore)
  const helper = 'party.mihomo.helper'
  const bin = join(scripts, helper)
  const plist = bin + '.plist'
  mkdirSync(scripts)
  for (const name of ['preinstall', 'postinstall']) {
    copy(join(native, 'macos', 'pkg', name), join(scripts, name), true)
  }
  copy(join(root, 'extra', 'files', helper), bin, true)
  sign(bin, true, helper)
  run('/usr/bin/codesign', ['--verify', '--strict', bin])
  copy(join(root, 'build', 'pkg-scripts', helper + '.plist'), plist)
  run('/usr/bin/plutil', [
    '-insert',
    'AssociatedBundleIdentifiers.1',
    '-string',
    manifest.id,
    plist
  ])
  run('/usr/bin/pkgbuild', ['--analyze', '--root', payload, components])
  run('/usr/bin/plutil', ['-replace', '0.BundleIsRelocatable', '-bool', 'NO', components])
  run('/usr/bin/plutil', ['-replace', '0.BundleOverwriteAction', '-string', 'upgrade', components])
  const installer = process.env.NSH_MACOS_INSTALLER_IDENTITY
  // Record root ownership and the exact mode in the package BOM. Never grant
  // privileges to a path supplied by a running application or a user profile.
  chmodSync(core, 0o4755)
  try {
    run('/usr/bin/pkgbuild', [
      '--root',
      payload,
      '--component-plist',
      components,
      '--identifier',
      manifest.id,
      '--version',
      manifest.version,
      '--ownership',
      'recommended',
      '--install-location',
      '/Applications',
      '--scripts',
      scripts,
      ...(installer ? ['--sign', installer] : []),
      output
    ])
  } finally {
    chmodSync(core, 0o755)
  }
}

function macBundle(output, exe) {
  const contents = join(output, 'Contents')
  const bin = join(contents, 'MacOS')
  mkdirSync(bin, { recursive: true })
  const res = join(contents, 'Resources')
  copy(join(root, 'build', 'icon.icns'), join(res, 'AppIcon.icns'))
  const name = 'clash-party-native'
  copy(exe, join(bin, name), true)
  const arch = run('/usr/bin/lipo', ['-archs', join(bin, name)], native, true)
  run('/usr/bin/lipo', [join(res, 'sidecar', bundledCore), '-verify_arch', arch])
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
    LSMinimumSystemVersion: arch === 'arm64' ? '13.0' : '12.0'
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
  sign(output, true)
  run('/usr/bin/codesign', ['--verify', '--deep', '--strict', output])
}

function windowsInstaller(app, output) {
  const programFiles = process.env['ProgramFiles(x86)'] || process.env.ProgramFiles
  const nsis = programFiles && join(programFiles, 'NSIS', 'makensis.exe')
  const compiler = nsis && existsSync(nsis) ? nsis : 'makensis.exe'
  run(compiler, [
    '/V2',
    '/WX',
    '/INPUTCHARSET',
    'UTF8',
    '/DVERSION=' + manifest.version,
    '/DSOURCE=' + app,
    '/DOUTPUT=' + output,
    join(native, 'windows', 'installer.nsi')
  ])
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
  if (!existsSync(join(root, 'extra', 'sidecar', bundledCore)))
    throw new Error('Prepare Mihomo Smart first with nub run prepare:native')
  // Keep stripping in Cargo. Xcode 16's strip can reject __LINKEDIT after
  // signature removal, and macOS shell wrappers can hide libLLVM from rust-objcopy.
  if (mac) process.env.RUSTC_WRAPPER = ''
  const target = process.env.CARGO_BUILD_TARGET
    ? join(cargoMeta.target_directory, host)
    : cargoMeta.target_directory
  const exe = join(target, 'release', 'clash-party-native' + suffix)
  const dist = resolve(root, process.env.NSH_DIST_DIR || 'dist/native')
  mkdirSync(dist, { recursive: true })
  const staging = mkdtempSync(join(dist, '.bundle-'))
  const name = mac ? 'Clash Party Native.app' : 'Clash Party Native'
  const os = mac ? 'macos' : win ? 'windows' : 'linux'
  const cpu = host.split('-')[0]
  const arch = { x86_64: 'x64', aarch64: 'arm64', i686: 'ia32' }[cpu]
  const archive =
    'clash-party-native-' +
    manifest.version +
    '-' +
    os +
    '-' +
    cpu +
    (mac ? '.pkg' : win ? '.zip' : '.tar.gz')
  const app = mac ? join(staging, 'payload', name) : join(staging, name)
  const output = join(staging, archive)
  try {
    const res = mac ? join(app, 'Contents', 'Resources') : join(app, 'resources')
    await sidecars(res, arch)
    resources(res)
    cargo(['build', '--release', '--locked', '--bin', 'clash-party-native'])
    if (mac) {
      macBundle(app, exe)
      macInstaller(staging, app, output)
    } else {
      copy(exe, join(app, 'clash-party-native' + suffix), true)
      copy(
        join(root, 'resources', win ? 'icon.ico' : 'icon.png'),
        join(app, win ? 'icon.ico' : 'icon.png')
      )
      run('tar', [win ? '-acf' : '-czf', output, name], staging)
    }
    const artifacts = [archive]
    if (win && host.startsWith('x86_64-')) {
      const installer = archive.replace(/\.zip$/, '-setup.exe')
      windowsInstaller(app, join(staging, installer))
      artifacts.push(installer)
    }
    for (const file of artifacts) {
      const hash = await fileSha256(join(staging, file))
      writeFileSync(join(staging, file + '.sha256'), hash + '  ' + file + '\n')
    }
    const final = join(dist, name)
    if (existsSync(final)) renameSync(final, join(staging, 'previous'))
    try {
      renameSync(app, final)
    } catch (error) {
      if (existsSync(join(staging, 'previous'))) renameSync(join(staging, 'previous'), final)
      throw error
    }
    for (const file of artifacts) {
      renameSync(join(staging, file), join(dist, file))
      renameSync(join(staging, file + '.sha256'), join(dist, file + '.sha256'))
      process.stdout.write(join(dist, file) + '\n')
    }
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
  case 'release-version':
    applyReleaseTag(process.env.GITHUB_REF_NAME)
    break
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
    throw new Error('Usage: node scripts/native.mjs dev|check|test|package|release-version')
}
