import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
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
import { gzipSync } from 'node:zlib'

const lock = new URL('../../scripts/native-smart.json', import.meta.url)

test('Smart pins each supported target to its release and both SHA-256 values', () => {
  const { sources, targets } = JSON.parse(readFileSync(lock, 'utf8'))
  assert.equal(sources.desktop.repository, 'kalicyh/mihomo-smart')
  assert.equal(sources.compatibility.repository, 'vernesong/mihomo')
  for (const target of ['darwin-arm64', 'darwin-x64', 'win32-arm64', 'win32-x64']) {
    assert.equal(targets[target].source, 'desktop')
  }
  for (const target of ['linux-x64', 'linux-arm64', 'win32-ia32']) {
    assert.equal(targets[target].source, 'compatibility')
  }
  for (const asset of Object.values(targets)) {
    assert.ok(sources[asset.source].version)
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
  const zipFile = `${asset.name}-${version}.${win ? 'zip' : 'gz'}`
  const downloadURL = `https://github.com/${repository}/releases/download/${tag}/${zipFile}`
  const targetFile = win ? 'mihomo-smart.exe' : 'mihomo-smart'
  let archive = gzipSync(payload)
  if (win) {
    const exe = asset.name + '.exe'
    writeFileSync(exe, payload)
    execFileSync('tar', ['-acf', zipFile, exe])
    archive = readFileSync(zipFile)
  }
  asset.sha256 = createHash('sha256').update(archive).digest('hex')
  asset.binarySha256 = createHash('sha256').update(payload).digest('hex')
  writeFileSync('native-smart.json', JSON.stringify(pins))
  let fail = false
  t.mock.method(console, 'log', () => {})
  t.mock.method(console, 'error', () => {})
  // Keep this isolated test process offline for all retries, including late callbacks.
  t.mock.method(globalThis, 'fetch', async (url) => {
    assert.doesNotMatch(url, /sub-store|nodejs\.org/i)
    assert.doesNotMatch(url, /github\.com\/metacubex\/mihomo\/releases\//i)
    assert.doesNotMatch(url, /version\.txt$/)
    if (url === downloadURL) return new Response(archive)
    assert.doesNotMatch(url, /\.(gz|zip)$/)
    if (fail && url.endsWith('/country-lite.mmdb')) return new Response(null, { status: 503 })
    return new Response(payload)
  })

  const entry = pathToFileURL(script).href
  await import(entry)
  const files = ['country.mmdb', 'geoip.metadb', 'geosite.dat', 'geoip.dat', 'ASN.mmdb']
  if (process.platform === 'darwin') files.push('party.mihomo.helper')
  const cores = [targetFile]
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
  asset.binarySha256 = '0'.repeat(64)
  writeFileSync('native-smart.json', JSON.stringify(pins))
  await assert.rejects(
    import(entry + '?wrong-binary'),
    /SHA-256 mismatch for mihomo-(darwin|windows|linux)/
  )
  assert.equal(readFileSync(join('extra/sidecar', targetFile), 'utf8'), payload)

  archive = Buffer.from('corrupt archive')
  await assert.rejects(import(entry + '?corrupt'), /SHA-256 mismatch.*\.(zip|gz)/)
  assert.deepEqual(readdirSync('extra/sidecar'), cores)
  assert.equal(readFileSync(join('extra/sidecar', targetFile), 'utf8'), payload)

  delete asset.sha256
  writeFileSync('native-smart.json', JSON.stringify(pins))
  await assert.rejects(import(entry + '?missing'), /Invalid Mihomo Smart pin/)
})
