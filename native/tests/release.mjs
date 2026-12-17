import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

function releaseFixture(t) {
  const dir = mkdtempSync(join(tmpdir(), 'party-release-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const native = join(dir, 'native')
  const script = join(dir, 'scripts', 'native.mjs')
  mkdirSync(join(dir, 'scripts'))
  mkdirSync(join(native, 'src'), { recursive: true })
  for (const file of ['native.mjs', 'native-smart.json']) {
    copyFileSync(new URL('../../scripts/' + file, import.meta.url), join(dir, 'scripts', file))
  }
  writeFileSync(join(native, 'src', 'main.rs'), 'fn main() {}')
  const manifest = { name: 'Fixture', id: 'org.example.fixture', version: '2.0.5', build: 1 }
  writeFileSync(join(native, 'nsh.json'), JSON.stringify(manifest))
  const toml = [
    '[package]',
    'name = "clash-party-native"',
    'version = "2.0.5"',
    'edition = "2024"',
    '[workspace]',
    '[workspace.dependencies.fixture]',
    'version = "1.2.3"'
  ].join('\r\n')
  writeFileSync(join(native, 'Cargo.toml'), toml)
  const apply = (tag) =>
    spawnSync(process.execPath, [script, 'release-version'], {
      cwd: dir,
      encoding: 'utf8',
      env: { ...process.env, CARGO_NET_OFFLINE: 'true', GITHUB_REF_NAME: tag }
    })

  return { dir, native, script, manifest, toml, apply }
}

test('release tags set the native version without changing dependency versions', (t) => {
  const { native, manifest, toml, apply } = releaseFixture(t)
  const read = (file) => readFileSync(join(native, file), 'utf8')
  for (const version of ['2.0.6', '3.12.0']) {
    const result = apply('v' + version)
    assert.equal(result.status, 0, result.stderr)
    assert.equal(read('Cargo.toml'), toml.replace('2.0.5', version))
    assert.ok(read('Cargo.lock').includes(`name = "clash-party-native"\nversion = "${version}"`))
    assert.deepEqual(JSON.parse(read('nsh.json')), { ...manifest, version })
  }

  const files = ['Cargo.toml', 'Cargo.lock', 'nsh.json']
  const before = files.map(read)
  for (const tag of ['2.0.6', 'v2.0', 'v2.00.6', 'v2.0.6-rc1', 'v2.0.6/other']) {
    const result = apply(tag)
    assert.notEqual(result.status, 0)
    assert.match(result.stderr, /Expected an NSH release tag/)
    assert.deepEqual(files.map(read), before)
  }
})

test(
  'macOS packages only the signed bundled core as setuid and ships the proxy helper separately',
  { skip: process.platform !== 'darwin' },
  (t) => {
    const { dir, native, script, apply } = releaseFixture(t)
    const result = apply('v3.0.0')
    assert.equal(result.status, 0, result.stderr)
    symlinkSync(new URL('../../build/', import.meta.url), join(dir, 'build'))
    symlinkSync(new URL('../macos/', import.meta.url), join(native, 'macos'))
    symlinkSync(new URL('../assets/', import.meta.url), join(native, 'assets'))
    writeFileSync(join(dir, 'LICENSE'), 'fixture')
    const files = join(dir, 'extra', 'files')
    const sidecar = join(dir, 'extra', 'sidecar')
    mkdirSync(files, { recursive: true })
    mkdirSync(sidecar)
    for (const file of ['country.mmdb', 'geoip.metadb', 'geosite.dat', 'geoip.dat', 'ASN.mmdb']) {
      writeFileSync(join(files, file), 'fixture')
    }
    execFileSync('cc', ['-x', 'c', '-', '-o', join(sidecar, 'mihomo-smart')], {
      input: 'int main(void) { return 0; }'
    })
    copyFileSync(join(sidecar, 'mihomo-smart'), join(files, 'party.mihomo.helper'))

    const target = join(dir, 'target')
    const env = {
      ...process.env,
      CARGO_NET_OFFLINE: 'true',
      CARGO_TARGET_DIR: target,
      NSH_MACOS_SIGN_IDENTITY: '-',
      CARGO_PROFILE_RELEASE_STRIP: 'symbols'
    }
    delete env.CARGO_BUILD_TARGET
    delete env.NSH_DIST_DIR
    delete env.NSH_MACOS_INSTALLER_IDENTITY
    const stale = spawnSync(process.execPath, [script, 'package'], {
      cwd: dir,
      env,
      encoding: 'utf8'
    })
    assert.notEqual(stale.status, 0)
    assert.match(stale.stderr, /SHA-256 mismatch for mihomo-smart/)
    const lock = join(dir, 'scripts', 'native-smart.json')
    const pins = JSON.parse(readFileSync(lock, 'utf8'))
    pins.targets['darwin-' + process.arch].binarySha256 = createHash('sha256')
      .update(readFileSync(join(sidecar, 'mihomo-smart')))
      .digest('hex')
    writeFileSync(lock, JSON.stringify(pins))
    execFileSync(process.execPath, [script, 'package'], { cwd: dir, env, stdio: 'pipe' })
    const app = join(dir, 'dist', 'native', 'Clash Party Native.app')
    execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', app])
    const infoPlist = JSON.parse(
      execFileSync('/usr/bin/plutil', [
        '-convert',
        'json',
        '-o',
        '-',
        join(app, 'Contents', 'Info.plist')
      ])
    )
    assert.equal(infoPlist.LSMinimumSystemVersion, process.arch === 'arm64' ? '13.0' : '12.0')
    assert.deepEqual(
      readFileSync(join(app, 'Contents', 'Resources', 'service-icons-LICENSE.md')),
      readFileSync(join(native, 'assets', 'services', 'LICENSE.md'))
    )
    const arch = process.arch === 'arm64' ? 'aarch64' : 'x86_64'
    const name = 'clash-party-native-3.0.0-macos-' + arch + '.pkg'
    const pkg = join(dir, 'dist', 'native', name)
    const digest = createHash('sha256').update(readFileSync(pkg)).digest('hex')
    assert.equal(readFileSync(pkg + '.sha256', 'utf8'), digest + '  ' + name + '\n')
    const expanded = join(dir, 'expanded')
    execFileSync('/usr/sbin/pkgutil', ['--expand-full', pkg, expanded])
    const bom = execFileSync('/usr/bin/lsbom', [join(expanded, 'Bom')], { encoding: 'utf8' })
    const elevated = bom.split('\n').filter((line) => /\t10[4567]\d{3}\t/.test(line))
    assert.equal(elevated.length, 1, bom)
    assert.match(
      elevated[0],
      /Clash Party Native\.app\/Contents\/Resources\/sidecar\/mihomo-smart\t104755\t0\/0\t/
    )
    assert.doesNotMatch(bom, /smart-service|smart-tun|ClashPartyHelper\.pkg|party\.mihomo\.helper/)
    assert.equal(
      statSync(join(app, 'Contents', 'Resources', 'sidecar', 'mihomo-smart')).mode & 0o7777,
      0o755
    )
    const info = readFileSync(join(expanded, 'PackageInfo'), 'utf8')
    assert.match(info, /install-location="\/Applications"/)
    assert.match(info, /auth="root"/)
    assert.match(info, /relocatable="false"/)
    assert.match(info, /<upgrade-bundle>\s*<bundle id="org\.example\.fixture"/)
    assert.match(info, /<preinstall file="\.\/preinstall"/)
    assert.match(info, /<postinstall file="\.\/postinstall"/)
    assert.doesNotMatch(info, /<relocate>\s*<bundle/)
    const scripts = join(expanded, 'Scripts')
    for (const file of ['preinstall', 'postinstall']) {
      const path = join(scripts, file)
      assert.ok(statSync(path).mode & 0o100)
      execFileSync('/bin/sh', ['-n', path])
    }
    const helper = join(scripts, 'party.mihomo.helper')
    execFileSync('/usr/bin/codesign', ['--verify', '--strict', helper])
    const plist = JSON.parse(
      execFileSync('/usr/bin/plutil', ['-convert', 'json', '-o', '-', helper + '.plist'])
    )
    assert.equal(plist.Label, 'party.mihomo.helper')
    assert.deepEqual(plist.AssociatedBundleIdentifiers, ['party.mihomo.app', 'org.example.fixture'])
    const symbols = (path) => execFileSync('nm', ['-j', join(path, 'clash-party-native')])
    assert.ok(
      symbols(join(target, 'release')).equals(symbols(join(app, 'Contents', 'MacOS'))),
      'Signing the bundle must preserve the symbol table produced by Cargo'
    )
  }
)
