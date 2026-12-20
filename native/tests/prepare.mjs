import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import {
  copyFileSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync
} from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { pathToFileURL } from 'node:url'

const lock = new URL('../../scripts/native-concord.json', import.meta.url)

test('Concord pins each supported target to its archive, core and tsnet SHA-256 values', () => {
  const { sources, targets } = JSON.parse(readFileSync(lock, 'utf8'))
  assert.equal(sources.desktop.repository, 'concord-net/concord')
  for (const target of [
    'darwin-arm64',
    'darwin-x64',
    'win32-arm64',
    'win32-x64',
    'linux-x64',
    'linux-arm64'
  ]) {
    assert.equal(targets[target].source, 'desktop')
  }
  for (const asset of Object.values(targets)) {
    assert.ok(sources[asset.source].version)
    assert.match(asset.name, /^concord-/)
    assert.match(asset.name, /\.(tar\.gz|zip)$/)
    assert.notEqual(asset.sha256, asset.binarySha256)
    assert.match(asset.library, /^(libconcord_tsnet\.(dylib|so)|concord_tsnet\.dll)$/)
    assert.match(asset.librarySha256, /^[a-f0-9]{64}$/)
    assert.match(asset.sha256, /^[a-f0-9]{64}$/)
    assert.match(asset.binarySha256, /^[a-f0-9]{64}$/)
  }
})

test('native setup needs no JS packages and preserves existing assets on failure', async (t) => {
  const cwd = process.cwd()
  const dir = mkdtempSync(join(tmpdir(), 'party-prepare-'))
  const script = join(dir, 'prepare.mjs')
  const args = process.argv
  t.after(() => {
    process.argv = args
    process.chdir(cwd)
    rmSync(dir, { recursive: true, force: true })
  })
  copyFileSync(new URL('../../scripts/prepare.mjs', import.meta.url), script)
  process.chdir(dir)
  process.argv = [process.execPath, script, '--native', '--x64']

  const win = process.platform === 'win32'
  const payload = 'fixture'
  const pins = JSON.parse(readFileSync(lock, 'utf8'))
  const asset = pins.targets[process.platform + '-x64']
  const { repository, version, tag = version } = pins.sources[asset.source]
  const downloadURL = `https://github.com/${repository}/releases/download/${tag}/${asset.name}`
  const targetFile = win ? 'concord.exe' : 'concord'
  const cores = [targetFile, asset.library, 'LICENSE', 'THIRD_PARTY_NOTICES.md']
  for (const file of cores) writeFileSync(file, payload)
  execFileSync('tar', [
    win ? '-acf' : '-czf',
    asset.name,
    ...cores.map((name) => (win ? name : './' + name))
  ])
  let binary = readFileSync(asset.name)
  asset.sha256 = createHash('sha256').update(binary).digest('hex')
  asset.binarySha256 = createHash('sha256').update(payload).digest('hex')
  asset.librarySha256 = asset.binarySha256
  writeFileSync('native-concord.json', JSON.stringify(pins))
  let fail = false
  t.mock.method(console, 'log', () => {})
  t.mock.method(console, 'error', () => {})
  // Keep this isolated test process offline for all retries, including late callbacks.
  t.mock.method(globalThis, 'fetch', async (url) => {
    assert.doesNotMatch(url, /sub-store|nodejs\.org/i)
    assert.doesNotMatch(url, /github\.com\/metacubex\/mihomo\/releases\//i)
    assert.doesNotMatch(url, /version\.txt$/)
    if (url === downloadURL) return new Response(binary)
    assert.doesNotMatch(url, /\.(gz|zip)$/)
    if (fail && url.endsWith('/country-lite.mmdb')) return new Response(null, { status: 503 })
    return new Response(payload)
  })

  const entry = pathToFileURL(script).href
  await import(entry)
  const files = ['country.mmdb', 'geoip.metadb', 'geosite.dat', 'ASN.mmdb']
  if (process.platform === 'darwin') files.push('party.mihomo.helper')
  for (const [folder, names] of [
    ['files', files],
    ['sidecar', cores]
  ]) {
    const path = join(dir, 'extra', folder)
    assert.deepEqual(readdirSync(path).sort(), names.sort())
    for (const name of names) assert.equal(readFileSync(join(path, name), 'utf8'), payload)
  }
  assert(!readdirSync(dir).includes('node_modules'))

  fail = true
  await assert.rejects(import(entry + '?retry'), /503/)
  assert.equal(readFileSync('extra/files/country.mmdb', 'utf8'), payload)

  fail = false
  asset.librarySha256 = '0'.repeat(64)
  writeFileSync('native-concord.json', JSON.stringify(pins))
  await assert.rejects(import(entry + '?wrong-library'), /SHA-256 mismatch for .*concord_tsnet/)
  assert.equal(readFileSync(join('extra/sidecar', asset.library), 'utf8'), payload)
  asset.librarySha256 = asset.binarySha256
  asset.binarySha256 = '0'.repeat(64)
  writeFileSync('native-concord.json', JSON.stringify(pins))
  await assert.rejects(import(entry + '?wrong-binary'), /SHA-256 mismatch for concord/)
  assert.equal(readFileSync(join('extra/sidecar', targetFile), 'utf8'), payload)

  binary = Buffer.from('corrupt binary')
  await assert.rejects(import(entry + '?corrupt'), /SHA-256 mismatch for concord-/)
  assert.deepEqual(readdirSync('extra/sidecar'), cores)
  assert.equal(readFileSync(join('extra/sidecar', targetFile), 'utf8'), payload)

  delete asset.sha256
  writeFileSync('native-concord.json', JSON.stringify(pins))
  await assert.rejects(import(entry + '?missing'), /Invalid Concord pin/)
})
