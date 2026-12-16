import assert from 'node:assert/strict'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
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
  copyFileSync(new URL('../../scripts/native.mjs', import.meta.url), script)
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
  'macOS signs the bundle without re-stripping the Cargo binary',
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
    for (const file of [
      'country.mmdb',
      'geoip.metadb',
      'geosite.dat',
      'geoip.dat',
      'ASN.mmdb',
      'party.mihomo.helper'
    ]) {
      writeFileSync(join(files, file), 'fixture')
    }
    execFileSync('cc', ['-x', 'c', '-', '-o', join(sidecar, 'mihomo-smart')], {
      input: 'int main(void) { return 0; }'
    })
    writeFileSync(
      join(native, 'src', 'main.rs'),
      `fn main() {
          let gate = std::env::current_exe().unwrap().parent().unwrap()
              .join("../Resources/sidecar/smart-tun");
          let identity = std::process::Command::new(&gate).output().unwrap();
          assert!(identity.status.success());
          assert!(!std::process::Command::new(&gate).arg("-v").status().unwrap().success());
          assert!(!std::process::Command::new(&gate).args(["--check-tcp", "local", "7890"]).status().unwrap().success());
          println!("{}", String::from_utf8(identity.stdout).unwrap().trim());
          println!("{}", env!("NSH_SMART_SHA256"));
          println!("{}", env!("NSH_TUN_GATE_SHA256"));
      }`
    )

    const target = join(dir, 'target')
    const env = {
      ...process.env,
      CARGO_NET_OFFLINE: 'true',
      CARGO_TARGET_DIR: target,
      CARGO_PROFILE_RELEASE_STRIP: 'symbols'
    }
    delete env.CARGO_BUILD_TARGET
    execFileSync(process.execPath, [script, 'package'], { cwd: dir, env, stdio: 'pipe' })
    const app = join(dir, 'dist', 'native', 'Clash Party Native.app')
    execFileSync('/usr/bin/codesign', ['--verify', '--deep', '--strict', app])
    assert.deepEqual(
      readFileSync(join(app, 'Contents', 'Resources', 'service-icons-LICENSE.md')),
      readFileSync(join(native, 'assets', 'services', 'LICENSE.md'))
    )
    const signature = spawnSync('/usr/bin/codesign', ['-dvvv', app], { encoding: 'utf8' })
    const hash = signature.stderr.match(/^CDHash=([0-9a-f]{40})$/m)[1]
    const probe = execFileSync(join(app, 'Contents', 'MacOS', 'clash-party-native'), {
      encoding: 'utf8'
    })
    const digest = (name) =>
      createHash('sha256')
        .update(readFileSync(join(app, 'Contents', 'Resources', 'sidecar', name)))
        .digest('hex')
    assert.deepEqual(probe.trim().split('\n'), [hash, digest('mihomo-smart'), digest('smart-tun')])
    const symbols = (path) => execFileSync('nm', ['-j', join(path, 'clash-party-native')])
    assert.ok(
      symbols(join(target, 'release')).equals(symbols(join(app, 'Contents', 'MacOS'))),
      'Signing the bundle must preserve the symbol table produced by Cargo'
    )
  }
)
