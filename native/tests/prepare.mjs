import assert from 'node:assert/strict'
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
import { gzipSync } from 'node:zlib'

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
  let fail = false
  t.mock.method(console, 'log', () => {})
  t.mock.method(console, 'error', () => {})
  // Keep this isolated test process offline for all retries, including late callbacks.
  globalThis.fetch = async (url) => {
    assert.doesNotMatch(url, /sub-store|nodejs\.org/i)
    assert.doesNotMatch(url, /github\.com\/metacubex\/mihomo\/releases\//i)
    if (url.endsWith('/version.txt')) return new Response('v1.0.0')
    if (url.endsWith('.gz')) return new Response(gzipSync(payload))
    if (url.endsWith('.zip')) {
      const exe = url.split('/').pop().replace('-v1.0.0.zip', '.exe')
      writeFileSync(exe, payload)
      execFileSync('tar', ['-acf', exe + '.zip', exe])
      return new Response(readFileSync(exe + '.zip'))
    }
    if (fail && url.endsWith('/country-lite.mmdb')) return new Response(null, { status: 503 })
    return new Response(payload)
  }

  const entry = pathToFileURL(script).href
  await import(entry)
  const files = ['country.mmdb', 'geoip.metadb', 'geosite.dat', 'geoip.dat', 'ASN.mmdb']
  if (process.platform === 'darwin') files.push('party.mihomo.helper')
  const cores = ['mihomo-smart' + (win ? '.exe' : '')]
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
})
