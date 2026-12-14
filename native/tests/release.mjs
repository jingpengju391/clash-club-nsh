import assert from 'node:assert/strict'
import { spawnSync } from 'node:child_process'
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'

test('release tags set the native version without changing dependency versions', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'party-release-'))
  t.after(() => rmSync(dir, { recursive: true, force: true }))
  const native = join(dir, 'native')
  const script = join(dir, 'scripts', 'native.mjs')
  mkdirSync(join(dir, 'scripts'))
  mkdirSync(join(native, 'src'), { recursive: true })
  copyFileSync(new URL('../../scripts/native.mjs', import.meta.url), script)
  writeFileSync(join(native, 'src', 'main.rs'), 'fn main() {}')
  writeFileSync(join(native, 'nsh.json'), '{"name":"Fixture","version":"2.0.5","build":1}')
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
  const read = (file) => readFileSync(join(native, file), 'utf8')
  const apply = (tag) =>
    spawnSync(process.execPath, [script, 'release-version'], {
      cwd: dir,
      encoding: 'utf8',
      env: { ...process.env, CARGO_NET_OFFLINE: 'true', GITHUB_REF_NAME: tag }
    })

  for (const version of ['2.0.6', '3.12.0']) {
    const result = apply('v' + version)
    assert.equal(result.status, 0, result.stderr)
    assert.equal(read('Cargo.toml'), toml.replace('2.0.5', version))
    assert.ok(read('Cargo.lock').includes(`name = "clash-party-native"\nversion = "${version}"`))
    assert.deepEqual(JSON.parse(read('nsh.json')), { name: 'Fixture', version, build: 1 })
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
