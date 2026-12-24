import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { fileURLToPath } from 'node:url'

test(
  'macOS batches proxy changes and restores only owned proxy, route and DNS settings',
  { skip: process.platform !== 'darwin' },
  (t) => {
    const dir = mkdtempSync(join(tmpdir(), 'club-network-'))
    t.after(() => rmSync(dir, { recursive: true, force: true }))
    for (const name of ['ProxyTests', 'tunTests']) {
      const binary = join(dir, name)
      execFileSync('/usr/bin/clang', [
        '-fobjc-arc',
        '-Wall',
        '-Wextra',
        '-Werror',
        '-framework',
        'Foundation',
        '-framework',
        'SystemConfiguration',
        fileURLToPath(new URL('./macos/' + name + '.m', import.meta.url)),
        '-o',
        binary
      ])
      execFileSync(binary)
    }
  }
)

function releaseFixture(t) {
  const dir = mkdtempSync(join(tmpdir(), 'party-release-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const native = join(dir, 'native')
  const script = join(dir, 'scripts', 'native.mjs')
  mkdirSync(join(dir, 'scripts'))
  mkdirSync(join(native, 'src'), { recursive: true })
  for (const file of ['native.mjs', 'native-concord.json']) {
    copyFileSync(new URL('../../scripts/' + file, import.meta.url), join(dir, 'scripts', file))
  }
  copyFileSync(new URL('../version.rs', import.meta.url), join(native, 'version.rs'))
  writeFileSync(join(native, 'build.rs'), 'mod version; fn main() { version::generate(); }')
  writeFileSync(
    join(native, 'src', 'main.rs'),
    `fn main() {
      println!("{} {} {}", env!("CLASH_CLUB_APP_NAME"), env!("CLASH_CLUB_VERSION"), env!("CLASH_CLUB_BUILD"));
      print!("{}", include_str!(concat!(env!("OUT_DIR"), "/nsh.json")));
    }`
  )
  const manifest = { name: 'Fixture', id: 'org.example.fixture' }
  writeFileSync(join(native, 'nsh.json'), JSON.stringify(manifest))
  writeFileSync(
    join(native, 'Cargo.toml'),
    `[package]
name = "clash-club-native"
version = "0.0.0"
edition = "2024"

[build-dependencies]
serde_json = "1"
semver = "1"
`
  )
  const env = { ...process.env, CARGO_NET_OFFLINE: 'true', CARGO_TARGET_DIR: join(dir, 'target') }
  for (const key of Object.keys(env)) {
    if (/^(GITHUB_REF|GIT_|CARGO_BUILD_TARGET$)/.test(key)) delete env[key]
  }
  const git = (...args) => execFileSync('git', args, { cwd: dir, env, encoding: 'utf8' })
  git('init', '--quiet')
  git('config', 'user.name', 'Fixture')
  git('config', 'user.email', 'fixture@example.org')
  git('config', 'commit.gpgSign', 'false')
  git('config', 'tag.gpgSign', 'false')
  execFileSync('cargo', ['generate-lockfile', '--offline'], { cwd: native, env, stdio: 'pipe' })
  git('add', 'native', 'scripts')
  git('commit', '-m', 'Initial')
  return { dir, native, script, manifest, git, env }
}

test('Cargo regenerates native metadata from Git history and release tags', (t) => {
  const { dir, native, manifest, git, env } = releaseFixture(t)
  const run = (ref = '', cwd = native) =>
    spawnSync('cargo', ['run', '--locked', '--quiet'], {
      cwd,
      encoding: 'utf8',
      env: { ...env, GITHUB_REF: ref }
    })
  const check = (version, build, ref) => {
    const result = run(ref)
    assert.equal(result.status, 0, result.stderr)
    const [header, ...json] = result.stdout.trim().split(/\r?\n/)
    assert.equal(header, `${manifest.name} ${version} ${build}`)
    assert.deepEqual(JSON.parse(json.join('\n')), { ...manifest, version, build })
  }

  for (const tag of ['9.0.0', 'v9.0', 'v9.00.0', 'v9.0.0-rc1', 'v9.0.0/other']) git('tag', tag)
  assert.match(run().stderr, /No vX\.Y\.Z release tag/)
  git('tag', 'v2.0.6')
  check('2.0.6', 1)
  git('commit', '--allow-empty', '-m', 'Next')
  check('2.0.6', 2)
  git('tag', 'v3.0.0-rc1')
  check('2.0.6', 2)
  git('tag', '-a', 'v3.0.0', '-m', 'Release')
  check('3.0.0', 2)
  check('3.0.0', 2, 'refs/tags/v3.0.0')
  assert.match(run('refs/tags/v2.0.6').stderr, /Release tag does not point to HEAD/)
  assert.match(run('refs/tags/v3.0.0-rc1').stderr, /Expected a release tag/)
  assert.equal(git('status', '--porcelain', '--untracked-files=no'), '')

  const shallow = join(dir, 'shallow')
  git('clone', '--quiet', '--no-local', '--depth=1', dir, shallow)
  assert.match(run('', join(shallow, 'native')).stderr, /Build numbers require full history/)
})

test(
  'macOS packages the worker without setuid and embeds a signed XPC launch daemon',
  { skip: process.platform !== 'darwin' },
  (t) => {
    const { dir, native, script, git, env } = releaseFixture(t)
    git('commit', '--allow-empty', '-m', 'Next')
    git('tag', 'v3.0.0')
    symlinkSync(new URL('../../build/', import.meta.url), join(dir, 'build'))
    symlinkSync(new URL('../macos/', import.meta.url), join(native, 'macos'))
    symlinkSync(new URL('../assets/', import.meta.url), join(native, 'assets'))
    writeFileSync(join(dir, 'LICENSE'), 'fixture')
    const files = join(dir, 'extra', 'files')
    const sidecar = join(dir, 'extra', 'sidecar')
    mkdirSync(files, { recursive: true })
    mkdirSync(sidecar)
    for (const file of [
      'country.mmdb',
      'geoip.metadb',
      'geosite.dat',
      'geoip.dat',
      'Model.bin',
      'ASN.mmdb'
    ]) {
      writeFileSync(join(files, file), 'fixture')
    }
    execFileSync('cc', ['-x', 'c', '-', '-o', join(sidecar, 'concord')], {
      input: 'int main(void) { return 0; }'
    })
    const worker = join(dir, 'worker')
    execFileSync('cc', ['-x', 'c', '-', '-o', worker], { input: 'int main(void) { return 42; }' })
    writeFileSync(
      join(dir, 'scripts', 'build-concord-worker.mjs'),
      `export function buildConcordWorker(arch) {
      if (arch !== process.arch) throw new Error('wrong worker architecture')
      return ${JSON.stringify(worker)}
    }`
    )

    env.NSH_MACOS_SIGN_IDENTITY = '-'
    env.CARGO_PROFILE_RELEASE_STRIP = 'symbols'
    delete env.NSH_DIST_DIR
    delete env.NSH_MACOS_INSTALLER_IDENTITY
    const stale = spawnSync(process.execPath, [script, 'package'], {
      cwd: dir,
      env,
      encoding: 'utf8'
    })
    assert.notEqual(stale.status, 0)
    assert.match(stale.stderr, /SHA-256 mismatch for concord/)
    const lock = join(dir, 'scripts', 'native-concord.json')
    const pins = JSON.parse(readFileSync(lock, 'utf8'))
    pins.targets['darwin-' + process.arch].binarySha256 = createHash('sha256')
      .update(readFileSync(join(sidecar, 'concord')))
      .digest('hex')
    const library = pins.targets['darwin-' + process.arch].library
    execFileSync('cc', ['-dynamiclib', '-x', 'c', '-', '-o', join(sidecar, library)], {
      input: 'int fixture(void) { return 1; }'
    })
    execFileSync('/usr/bin/codesign', ['--force', '--sign', '-', join(sidecar, library)])
    for (const name of ['LICENSE', 'THIRD_PARTY_NOTICES.md'])
      writeFileSync(join(sidecar, name), 'fixture')
    writeFileSync(lock, JSON.stringify(pins))
    const staleLibrary = spawnSync(process.execPath, [script, 'package'], {
      cwd: dir,
      env,
      encoding: 'utf8'
    })
    assert.notEqual(staleLibrary.status, 0)
    assert.match(staleLibrary.stderr, /SHA-256 mismatch for libconcord_tsnet/)
    pins.targets['darwin-' + process.arch].librarySha256 = createHash('sha256')
      .update(readFileSync(join(sidecar, library)))
      .digest('hex')
    writeFileSync(lock, JSON.stringify(pins))
    const output = execFileSync(process.execPath, [script, 'package'], {
      cwd: dir,
      env,
      encoding: 'utf8'
    })
    const executable = output.match(/^Cargo executable: (.+)$/m)?.[1]
    assert.ok(executable, 'Missing Cargo executable path')
    const app = join(dir, 'dist', 'native', 'Clash Club.app')
    execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', app])
    const bundled = join(app, 'Contents', 'Resources', 'sidecar')
    assert.deepEqual(readFileSync(join(bundled, library)), readFileSync(join(sidecar, library)))
    const entitlements = (file) =>
      execFileSync('/usr/bin/codesign', ['-d', '--entitlements', '-', file], { encoding: 'utf8' })
    assert.match(
      entitlements(join(bundled, 'concord')),
      /com.apple.security.cs.disable-library-validation/
    )
    assert.doesNotMatch(entitlements(app), /disable-library-validation/)
    const infoPlist = JSON.parse(
      execFileSync('/usr/bin/plutil', [
        '-convert',
        'json',
        '-o',
        '-',
        join(app, 'Contents', 'Info.plist')
      ])
    )
    assert.equal(infoPlist.CFBundleShortVersionString, '3.0.0')
    assert.equal(infoPlist.CFBundleVersion, '2')
    assert.equal(infoPlist.CFBundleDisplayName, 'Fixture')
    assert.equal(infoPlist.CFBundleName, 'Fixture')
    assert.equal(infoPlist.LSMinimumSystemVersion, process.arch === 'arm64' ? '13.0' : '12.0')
    assert.deepEqual(
      readFileSync(join(app, 'Contents', 'Resources', 'service-icons-LICENSE.md')),
      readFileSync(join(native, 'assets', 'services', 'LICENSE.md'))
    )
    const arch = process.arch === 'arm64' ? 'aarch64' : 'x86_64'
    const name = 'clash-club-3.0.0-macos-' + arch + '.pkg'
    const pkg = join(dir, 'dist', 'native', name)
    const digest = createHash('sha256').update(readFileSync(pkg)).digest('hex')
    assert.equal(readFileSync(pkg + '.sha256', 'utf8'), digest + '  ' + name + '\n')
    const product = join(dir, 'expanded')
    execFileSync('/usr/sbin/pkgutil', ['--expand-full', pkg, product])
    const distribution = readFileSync(join(product, 'Distribution'), 'utf8')
    assert.match(distribution, /<title>Fixture<\/title>/)
    assert.match(distribution, /<must-close>\s*<app id="org\.example\.fixture"\s*\/>/)
    const expanded = join(product, 'ClashClub.pkg')
    const bom = execFileSync('/usr/bin/lsbom', [join(expanded, 'Bom')], { encoding: 'utf8' })
    const elevated = bom.split('\n').filter((line) => /\t10[4567]\d{3}\t/.test(line))
    assert.deepEqual(elevated, [], bom)
    assert.match(bom, /Clash Club\.app\/Contents\/Resources\/sidecar\/concord\t100755\t0\/0\t/)
    assert.match(bom, /Clash Club\.app\/Contents\/MacOS\/club-network\t100755\t0\/0\t/)
    assert.doesNotMatch(bom, /geoip\.dat|Model\.bin/)
    assert.doesNotMatch(bom, /smart-service|smart-tun|ClashPartyHelper\.pkg|party\.mihomo\.helper/)
    assert.equal(
      statSync(join(app, 'Contents', 'Resources', 'sidecar', 'concord')).mode & 0o7777,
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
    assert.deepEqual(readdirSync(scripts).sort(), ['postinstall', 'preinstall'])
    const service = join(app, 'Contents', 'MacOS', 'club-network')
    const label = 'org.clash.club.network'
    const idOf = (file) =>
      spawnSync('/usr/bin/codesign', ['-dvv', file], { encoding: 'utf8' }).stderr.match(
        /^Identifier=(.+)$/m
      )?.[1]
    assert.equal(idOf(service), label)
    assert.equal(idOf(join(bundled, 'concord')), 'org.clash.club.core')
    assert.equal(spawnSync(join(bundled, 'concord')).status, 42)
    assert.doesNotMatch(entitlements(service), /disable-library-validation/)
    const plist = JSON.parse(
      execFileSync('/usr/bin/plutil', [
        '-convert',
        'json',
        '-o',
        '-',
        join(app, 'Contents', 'Library', 'LaunchDaemons', label + '.plist')
      ])
    )
    assert.equal(plist.Label, label)
    assert.equal(plist.BundleProgram, 'Contents/MacOS/club-network')
    assert.deepEqual(plist.MachServices, { [label]: true })
    assert.equal(plist.Program, undefined)
    const post = readFileSync(join(scripts, 'postinstall'), 'utf8')
    assert.doesNotMatch(post, /party\.mihomo\.helper|\/Applications\//)
    assert.match(post, /\/Library\/PrivilegedHelperTools\//)
    assert.match(post, /\/Library\/LaunchDaemons\//)
    const symbols = (path) => execFileSync('nm', ['-j', path])
    assert.ok(
      symbols(executable).equals(symbols(join(app, 'Contents', 'MacOS', 'clash-club'))),
      'Signing the bundle must preserve the symbol table produced by Cargo'
    )
  }
)

test(
  'Arch sources follow the version supplied by the native build',
  { skip: process.platform !== 'linux' },
  () => {
    const recipe = fileURLToPath(new URL('../linux/PKGBUILD', import.meta.url))
    for (const version of ['3.9.2', '10.12.34']) {
      const output = execFileSync(
        'bash',
        ['-ec', 'source "$1"; printf "%s\\n" "$pkgver" "${source[0]}"', 'bash', recipe],
        { encoding: 'utf8', env: { ...process.env, CLASH_CLUB_VERSION: version } }
      )
      assert.equal(output, `${version}\nclash-club-${version}-linux-x86_64.tar.gz\n`)
    }
  }
)
