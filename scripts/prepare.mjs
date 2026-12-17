import fs from 'fs'
import path from 'path'
import { createHash } from 'node:crypto'
import { pipeline } from 'node:stream/promises'
import zlib from 'zlib'
import { execFileSync } from 'child_process'

const cwd = process.cwd()
const platform = process.platform

// 目标架构解析优先级：命令行参数 > npm_config_arch 环境变量 > 当前进程架构
const SUPPORTED_ARCHS = ['x64', 'ia32', 'arm64']
function resolveTargetArch() {
  const args = process.argv.slice(2).filter((arg) => arg !== '--native')
  if (args.length !== 0) {
    return args[0].replace('--', '')
  }
  const npmArch = process.env.npm_config_arch
  if (npmArch && SUPPORTED_ARCHS.includes(npmArch)) {
    return npmArch
  }
  return process.arch
}
const arch = resolveTargetArch()

function nativeSmart() {
  const { sources, targets } = JSON.parse(
    fs.readFileSync(new URL('./native-smart.json', import.meta.url), 'utf8')
  )
  const target = `${platform}-${arch}`
  const asset = targets[target]
  if (!asset) throw new Error(`Unsupported Concord target "${target}"`)
  const { name, sha256, binarySha256, source } = asset
  const { repository, version, tag = version } = sources[source]
  if (!version || !/^[a-f0-9]{64}$/.test(sha256) || !/^[a-f0-9]{64}$/.test(binarySha256)) {
    throw new Error(`Invalid Concord pin for "${target}" in scripts/native-smart.json`)
  }
  const win = platform === 'win32'
  const direct = name.startsWith('concord-')
  const zipFile = direct ? name : `${name}-${version}.${win ? 'zip' : 'gz'}`
  return {
    name: 'concord',
    targetFile: win ? 'concord.exe' : 'concord',
    exeFile: direct ? name : win ? name + '.exe' : name,
    zipFile,
    downloadURL: `https://github.com/${repository}/releases/download/${tag}/${zipFile}`,
    sha256,
    binarySha256
  }
}

async function verifySha256(file, expected) {
  const hash = createHash('sha256')
  for await (const chunk of fs.createReadStream(file)) hash.update(chunk)
  const actual = hash.digest('hex')
  if (actual !== expected) {
    throw new Error(
      `SHA-256 mismatch for ${path.basename(file)}: expected ${expected}, got ${actual}`
    )
  }
}

const smartPin = nativeSmart()

async function resolveSidecar(binInfo) {
  const { name, targetFile, zipFile, exeFile, downloadURL } = binInfo

  const sidecarDir = path.join(cwd, 'extra', 'sidecar')
  const sidecarPath = path.join(sidecarDir, targetFile)

  fs.mkdirSync(sidecarDir, { recursive: true })
  const tempDir = fs.mkdtempSync(path.join(sidecarDir, '.prepare-'))
  const tempZip = path.join(tempDir, zipFile)
  const tempExe = path.join(tempDir, exeFile)

  try {
    if (!fs.existsSync(tempZip)) {
      await downloadFile(downloadURL, tempZip)
    }

    await verifySha256(tempZip, binInfo.sha256)

    if (zipFile.endsWith('.zip')) {
      execFileSync('tar', ['-xf', tempZip, '-C', tempDir, exeFile])
      await verifySha256(tempExe, binInfo.binarySha256)
      fs.renameSync(tempExe, sidecarPath)
      console.log(`[INFO]: "${name}" unzip finished`)
    } else if (zipFile === exeFile) {
      await verifySha256(tempZip, binInfo.binarySha256)
      if (process.platform !== 'win32') fs.chmodSync(tempZip, 0o755)
      fs.renameSync(tempZip, sidecarPath)
    } else {
      await pipeline(
        fs.createReadStream(tempZip),
        zlib.createGunzip(),
        fs.createWriteStream(tempExe)
      )
      await verifySha256(tempExe, binInfo.binarySha256)
      fs.chmodSync(tempExe, 0o755)
      fs.renameSync(tempExe, sidecarPath)
    }
  } finally {
    fs.rmSync(tempDir, { recursive: true, force: true })
  }
}

async function resolveResource(binInfo) {
  const { file, downloadURL } = binInfo

  const resDir = path.join(cwd, 'extra', 'files')
  const targetPath = path.join(resDir, file)

  fs.mkdirSync(resDir, { recursive: true })
  await downloadFile(downloadURL, targetPath)

  console.log(`[INFO]: ${file} finished`)
}

async function downloadFile(url, target) {
  const response = await fetch(url, {
    method: 'GET',
    headers: { 'Content-Type': 'application/octet-stream' }
  })
  if (!response.ok || !response.body) {
    throw new Error(`Download failed (${response.status}) for "${url}"`)
  }
  const staging = fs.mkdtempSync(path.join(path.dirname(target), '.download-'))
  const file = path.join(staging, path.basename(target))
  try {
    await pipeline(response.body, fs.createWriteStream(file))
    if (!fs.statSync(file).size) throw new Error(`Empty download for "${url}"`)
    fs.renameSync(file, target)
  } finally {
    fs.rmSync(staging, { recursive: true, force: true })
  }

  console.log(`[INFO]: download finished "${url}"`)
}

const resolveMmdb = () =>
  resolveResource({
    file: 'country.mmdb',
    downloadURL:
      'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/country-lite.mmdb'
  })
const resolveMetadb = () =>
  resolveResource({
    file: 'geoip.metadb',
    downloadURL: 'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb'
  })
const resolveGeosite = () =>
  resolveResource({
    file: 'geosite.dat',
    downloadURL: 'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat'
  })
const resolveGeoIP = () =>
  resolveResource({
    file: 'geoip.dat',
    downloadURL: 'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.dat'
  })
const resolveASN = () =>
  resolveResource({
    file: 'ASN.mmdb',
    downloadURL:
      'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/GeoLite2-ASN.mmdb'
  })
const resolveHelper = () =>
  resolveResource({
    file: 'party.mihomo.helper',
    downloadURL: `https://github.com/mihomo-party-org/mihomo-party-helper/releases/download/${arch}/party.mihomo.helper`
  })

const tasks = [
  { name: 'concord', func: () => resolveSidecar(smartPin), retry: 5 },
  { name: 'mmdb', func: resolveMmdb, retry: 5 },
  { name: 'metadb', func: resolveMetadb, retry: 5 },
  { name: 'geosite', func: resolveGeosite, retry: 5 },
  { name: 'geoip', func: resolveGeoIP, retry: 5 },
  { name: 'asn', func: resolveASN, retry: 5 },
  { name: 'helper', func: resolveHelper, retry: 5, darwinOnly: true }
]

async function runTask() {
  const task = tasks.shift()
  if (!task) return
  if (task.darwinOnly && platform !== 'darwin') return runTask()

  for (let i = 0; i < task.retry; i++) {
    try {
      await task.func()
      break
    } catch (err) {
      console.error(`[ERROR]: task::${task.name} try ${i} ==`, err.message)
      if (i === task.retry - 1) {
        tasks.length = 0
        throw err
      }
    }
  }
  return runTask()
}

const results = await Promise.allSettled([runTask(), runTask()])
const failure = results.find((result) => result.status === 'rejected')
if (failure) throw failure.reason
