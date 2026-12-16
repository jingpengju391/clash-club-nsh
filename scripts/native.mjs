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
function sign(binary, hardened = false) {
  const options = hardened ? ['--options', 'runtime'] : []
  run('/usr/bin/codesign', ['--force', '--sign', '-', '--timestamp=none', ...options, binary])
}
function sidecars(dir) {
  const sidecar = join(dir, 'sidecar')
  mkdirSync(sidecar, { recursive: true })
  const bin = join(sidecar, bundledCore)
  copy(join(root, 'extra', 'sidecar', bundledCore), bin, true)
  if (!mac) return
  const gate = join(sidecar, 'smart-tun')
  run('/usr/bin/clang', [
    '-mmacosx-version-min=12.0',
    '-Os',
    '-Wall',
    '-Werror',
    '-framework',
    'Security',
    '-framework',
    'CoreFoundation',
    '-framework',
    'SystemConfiguration',
    join(native, 'macos', 'smart-tun.c'),
    join(native, 'macos', 'system-proxy.c'),
    '-o',
    gate
  ])
  sign(bin)
  sign(gate, true)
  // Pin the exact signed bytes before compiling the NSH authorization flow.
  const digest = (path) => createHash('sha256').update(readFileSync(path)).digest('hex')
  process.env.NSH_SMART_SHA256 = digest(bin)
  process.env.NSH_TUN_GATE_SHA256 = digest(gate)
}
function resources(dir) {
  const files = join(dir, 'files')
  mkdirSync(files, { recursive: true })
  if (!mac) sidecars(dir)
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
  copy(join(native, 'assets', 'services', 'LICENSE.md'), join(dir, 'service-icons-LICENSE.md'))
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
  copy(exe, join(bin, name), true)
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
  run('/usr/bin/lipo', [join(res, 'sidecar', bundledCore), '-verify_arch', arch])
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
    if (mac) sidecars(join(app, 'Contents', 'Resources'))
    cargo(['build', '--release', '--locked', '--bin', 'clash-party-native'])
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
    // Keep the ZIP for in-app updates. The installer wraps the same clean tree.
    const artifacts = [archive]
    if (win && host.startsWith('x86_64-')) {
      const installer = archive.replace(/\.zip$/, '-setup.exe')
      windowsInstaller(app, join(staging, installer))
      artifacts.push(installer)
    }
    for (const file of artifacts) {
      const hash = createHash('sha256')
      for await (const chunk of createReadStream(join(staging, file))) hash.update(chunk)
      writeFileSync(join(staging, file + '.sha256'), hash.digest('hex') + '  ' + file + '\n')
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
