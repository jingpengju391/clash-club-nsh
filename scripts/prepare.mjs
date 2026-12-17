import fs from 'fs'
import path from 'path'
import { createHash } from 'node:crypto'
import { pipeline } from 'node:stream/promises'
import zlib from 'zlib'
import { execFileSync, execSync } from 'child_process'

const cwd = process.cwd()
const TEMP_DIR = path.join(cwd, 'node_modules/.temp')
const platform = process.platform
const nativeOnly = process.argv.includes('--native')

// The native build can run from a fresh checkout without JavaScript dependencies.
async function openZip(file) {
  const { default: AdmZip } = await import('adm-zip')
  return new AdmZip(file)
}

// 目标架构解析优先级：命令行参数 > npm_config_arch 环境变量 > 当前进程架构
// CI 交叉编译（如 ubuntu x64 宿主构建 arm64 包）时，若参数未传递到位，
// 会误用宿主机的 x64 架构下载 sidecar，导致 arm64 包内混入 x64 二进制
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

async function fetchVersion(url) {
  const response = await fetch(url)
  if (!response.ok) throw new Error(`Version lookup failed (${response.status}) for "${url}"`)
  const version = (await response.text()).trim()
  if (!/^[a-z0-9][a-z0-9._+-]*$/i.test(version)) throw new Error(`Invalid version from "${url}"`)
  return version
}

/* ======= mihomo alpha======= */
const MIHOMO_ALPHA_VERSION_URL =
  'https://github.com/MetaCubeX/mihomo/releases/download/Prerelease-Alpha/version.txt'
const MIHOMO_ALPHA_URL_PREFIX = `https://github.com/MetaCubeX/mihomo/releases/download/Prerelease-Alpha`
let MIHOMO_ALPHA_VERSION

const MIHOMO_ALPHA_MAP = {
  'win32-x64': 'mihomo-windows-amd64-compatible',
  'win32-ia32': 'mihomo-windows-386',
  'win32-arm64': 'mihomo-windows-arm64',
  'darwin-x64': 'mihomo-darwin-amd64-compatible',
  'darwin-arm64': 'mihomo-darwin-arm64',
  'linux-x64': 'mihomo-linux-amd64-compatible',
  'linux-arm64': 'mihomo-linux-arm64'
}

async function getLatestAlphaVersion() {
  MIHOMO_ALPHA_VERSION = await fetchVersion(MIHOMO_ALPHA_VERSION_URL)
}

/* ======= mihomo smart ======= */
const MIHOMO_SMART_VERSION_URL =
  'https://github.com/vernesong/mihomo/releases/download/Prerelease-Alpha/version.txt'
const MIHOMO_SMART_URL_PREFIX = `https://github.com/vernesong/mihomo/releases/download/Prerelease-Alpha`
let MIHOMO_SMART_VERSION

const MIHOMO_SMART_MAP = {
  'win32-x64': 'mihomo-windows-amd64-v2-go120',
  'win32-ia32': 'mihomo-windows-386-go120',
  'win32-arm64': 'mihomo-windows-arm64',
  'darwin-x64': 'mihomo-darwin-amd64-v2-go120',
  'darwin-arm64': 'mihomo-darwin-arm64',
  'linux-x64': 'mihomo-linux-amd64-v2-go120',
  'linux-arm64': 'mihomo-linux-arm64'
}

async function getLatestSmartVersion() {
  MIHOMO_SMART_VERSION = await fetchVersion(MIHOMO_SMART_VERSION_URL)
}

/* ======= mihomo release ======= */
const MIHOMO_VERSION_URL =
  'https://github.com/MetaCubeX/mihomo/releases/latest/download/version.txt'
const MIHOMO_URL_PREFIX = `https://github.com/MetaCubeX/mihomo/releases/download`
let MIHOMO_VERSION

const MIHOMO_MAP = {
  'win32-x64': 'mihomo-windows-amd64-compatible',
  'win32-ia32': 'mihomo-windows-386',
  'win32-arm64': 'mihomo-windows-arm64',
  'darwin-x64': 'mihomo-darwin-amd64-compatible',
  'darwin-arm64': 'mihomo-darwin-arm64',
  'linux-x64': 'mihomo-linux-amd64-compatible',
  'linux-arm64': 'mihomo-linux-arm64'
}

async function getLatestReleaseVersion() {
  MIHOMO_VERSION = await fetchVersion(MIHOMO_VERSION_URL)
}

/*
 * check available
 */
if (!nativeOnly && !MIHOMO_MAP[`${platform}-${arch}`]) {
  throw new Error(`unsupported platform "${platform}-${arch}"`)
}

if (!nativeOnly && !MIHOMO_ALPHA_MAP[`${platform}-${arch}`]) {
  throw new Error(`unsupported platform "${platform}-${arch}"`)
}

if (!nativeOnly && !MIHOMO_SMART_MAP[`${platform}-${arch}`]) {
  throw new Error(`unsupported platform "${platform}-${arch}"`)
}
const smartPin = nativeOnly ? nativeSmart() : null

/**
 * core info
 */
function MihomoAlpha() {
  const name = MIHOMO_ALPHA_MAP[`${platform}-${arch}`]
  const isWin = platform === 'win32'
  const urlExt = isWin ? 'zip' : 'gz'
  const downloadURL = `${MIHOMO_ALPHA_URL_PREFIX}/${name}-${MIHOMO_ALPHA_VERSION}.${urlExt}`
  const exeFile = `${name}${isWin ? '.exe' : ''}`
  const zipFile = `${name}-${MIHOMO_ALPHA_VERSION}.${urlExt}`

  return {
    name: 'mihomo-alpha',
    targetFile: `mihomo-alpha${isWin ? '.exe' : ''}`,
    exeFile,
    zipFile,
    downloadURL
  }
}

function mihomo() {
  const name = MIHOMO_MAP[`${platform}-${arch}`]
  const isWin = platform === 'win32'
  const urlExt = isWin ? 'zip' : 'gz'
  const downloadURL = `${MIHOMO_URL_PREFIX}/${MIHOMO_VERSION}/${name}-${MIHOMO_VERSION}.${urlExt}`
  const exeFile = `${name}${isWin ? '.exe' : ''}`
  const zipFile = `${name}-${MIHOMO_VERSION}.${urlExt}`

  return {
    name: 'mihomo',
    targetFile: `mihomo${isWin ? '.exe' : ''}`,
    exeFile,
    zipFile,
    downloadURL
  }
}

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

function mihomoSmart() {
  const name = MIHOMO_SMART_MAP[`${platform}-${arch}`]
  const isWin = platform === 'win32'
  const urlExt = isWin ? 'zip' : 'gz'
  const downloadURL = `${MIHOMO_SMART_URL_PREFIX}/${name}-${MIHOMO_SMART_VERSION}.${urlExt}`
  const exeFile = `${name}${isWin ? '.exe' : ''}`
  const zipFile = `${name}-${MIHOMO_SMART_VERSION}.${urlExt}`

  return {
    name: 'mihomo-smart',
    targetFile: `mihomo-smart${isWin ? '.exe' : ''}`,
    exeFile,
    zipFile,
    downloadURL
  }
}
/**
 * download sidecar and rename
 */
async function resolveSidecar(binInfo) {
  const { name, targetFile, zipFile, exeFile, downloadURL } = binInfo

  const sidecarDir = path.join(cwd, 'extra', 'sidecar')
  const sidecarPath = path.join(sidecarDir, targetFile)

  fs.mkdirSync(sidecarDir, { recursive: true })
  const tempDir = nativeOnly
    ? fs.mkdtempSync(path.join(sidecarDir, '.prepare-'))
    : path.join(TEMP_DIR, name)
  const tempZip = path.join(tempDir, zipFile)
  const tempExe = path.join(tempDir, exeFile)

  fs.mkdirSync(tempDir, { recursive: true })
  try {
    if (!fs.existsSync(tempZip)) {
      await downloadFile(downloadURL, tempZip)
    }

    if (nativeOnly) await verifySha256(tempZip, binInfo.sha256)

    if (zipFile.endsWith('.zip')) {
      if (nativeOnly) {
        // Windows ships bsdtar, also used to create the native ZIP.
        execFileSync('tar', ['-xf', tempZip, '-C', tempDir, exeFile])
        await verifySha256(tempExe, binInfo.binarySha256)
      } else {
        const zip = await openZip(tempZip)
        zip.extractAllTo(tempDir, true)
      }
      fs.renameSync(tempExe, sidecarPath)
      console.log(`[INFO]: "${name}" unzip finished`)
    } else if (zipFile.endsWith('.tgz')) {
      const { extract } = await import('tar')
      fs.mkdirSync(tempDir, { recursive: true })
      await extract({
        cwd: tempDir,
        file: tempZip
      })
      const files = fs.readdirSync(tempDir)
      console.log(`[DEBUG]: "${name}" files in tempDir:`, files)
      const extractedFile = files.find((file) => file.startsWith('虚空终端-'))
      if (extractedFile) {
        const extractedFilePath = path.join(tempDir, extractedFile)
        fs.renameSync(extractedFilePath, sidecarPath)
        console.log(`[INFO]: "${name}" file renamed to "${sidecarPath}"`)
        fs.chmodSync(sidecarPath, 0o755)
        console.log(`[INFO]: "${name}" chmod binary finished`)
      } else {
        throw new Error(`Expected file not found in ${tempDir}`)
      }
    } else if (zipFile === exeFile) {
      if (nativeOnly) await verifySha256(tempZip, binInfo.binarySha256)
      if (process.platform !== 'win32') fs.chmodSync(tempZip, 0o755)
      fs.renameSync(tempZip, sidecarPath)
    } else {
      await pipeline(
        fs.createReadStream(tempZip),
        zlib.createGunzip(),
        fs.createWriteStream(tempExe)
      )
      if (nativeOnly) await verifySha256(tempExe, binInfo.binarySha256)
      fs.chmodSync(tempExe, 0o755)
      fs.renameSync(tempExe, sidecarPath)
    }
  } finally {
    fs.rmSync(tempDir, { recursive: true, force: true })
  }
}

/**
 * download the file to the extra dir
 */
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
  if (!response.ok) {
    throw new Error(`download failed: ${response.status} ${response.statusText} for "${url}"`)
  }
  // Keep working assets available until their replacements are fully downloaded.
  const staging = fs.mkdtempSync(path.join(path.dirname(target), '.download-'))
  try {
    const file = path.join(staging, 'payload')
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
    downloadURL: `https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/country-lite.mmdb`
  })
const resolveMetadb = () =>
  resolveResource({
    file: 'geoip.metadb',
    downloadURL: `https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb`
  })
const resolveGeosite = () =>
  resolveResource({
    file: 'geosite.dat',
    downloadURL: `https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat`
  })
const resolveGeoIP = () =>
  resolveResource({
    file: 'geoip.dat',
    downloadURL: `https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.dat`
  })
const resolveASN = () =>
  resolveResource({
    file: 'ASN.mmdb',
    downloadURL: `https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/GeoLite2-ASN.mmdb`
  })
const resolveBundleMRS = () =>
  resolveResource({
    file: 'BundleMRS.7z',
    downloadURL: `https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/BundleMRS.7z`
  })
const resolveEnableLoopback = () =>
  resolveResource({
    file: 'enableLoopback.exe',
    downloadURL: `https://github.com/Kuingsmile/uwp-tool/releases/download/latest/enableLoopback.exe`
  })
/* ======= sysproxy-rs ======= */
const SYSPROXY_RS_URL_PREFIX =
  'https://github.com/mihomo-party-org/sysproxy-rs-opti/releases/latest/download'

// ELF e_machine 编号，用于校验下载的 .node 确为目标架构
const ELF_MACHINE = {
  x64: 62, // EM_X86_64
  ia32: 3, // EM_386
  arm64: 183 // EM_AARCH64
}

function assertElfMachine(filePath, targetArch) {
  const fd = fs.openSync(filePath, 'r')
  const header = Buffer.alloc(20)
  try {
    fs.readSync(fd, header, 0, 20, 0)
  } finally {
    fs.closeSync(fd)
  }
  if (header.toString('ascii', 0, 4) !== '\x7fELF') {
    throw new Error(`not a valid ELF file: ${filePath}`)
  }
  const machine = header.readUInt16LE(18)
  const expected = ELF_MACHINE[targetArch]
  if (expected !== undefined && machine !== expected) {
    throw new Error(
      `architecture mismatch for "${filePath}": expected ${targetArch} (ELF machine ${expected}), got ${machine}`
    )
  }
}

function getSysproxyNodeName() {
  // 检测是否为 musl 系统（与 src/native/sysproxy/index.js 保持一致）
  const isMusl = (() => {
    if (platform !== 'linux') return false
    try {
      const output = execSync('ldd --version 2>&1 || true').toString()
      return output.includes('musl')
    } catch {
      return false
    }
  })()

  const isWin7Build = process.env.LEGACY_BUILD === 'true'

  switch (platform) {
    case 'win32':
      if (arch === 'x64')
        return isWin7Build ? 'sysproxy.win32-x64-msvc-win7.node' : 'sysproxy.win32-x64-msvc.node'
      if (arch === 'arm64') return 'sysproxy.win32-arm64-msvc.node'
      if (arch === 'ia32')
        return isWin7Build ? 'sysproxy.win32-ia32-msvc-win7.node' : 'sysproxy.win32-ia32-msvc.node'
      break
    case 'darwin':
      if (arch === 'x64') return 'sysproxy.darwin-x64.node'
      if (arch === 'arm64') return 'sysproxy.darwin-arm64.node'
      break
    case 'linux':
      if (isMusl) {
        if (arch === 'x64') return 'sysproxy.linux-x64-musl.node'
        if (arch === 'arm64') return 'sysproxy.linux-arm64-musl.node'
      } else {
        if (arch === 'x64') return 'sysproxy.linux-x64-gnu.node'
        if (arch === 'arm64') return 'sysproxy.linux-arm64-gnu.node'
      }
      break
  }
  throw new Error(`Unsupported platform for sysproxy-rs: ${platform}-${arch}`)
}

const resolveSysproxy = async () => {
  const nodeName = getSysproxyNodeName()
  const sidecarDir = path.join(cwd, 'extra', 'sidecar')
  const targetPath = path.join(sidecarDir, nodeName)

  fs.mkdirSync(sidecarDir, { recursive: true })

  // 清理其他平台的 .node 文件
  const files = fs.readdirSync(sidecarDir)
  for (const file of files) {
    if (file.endsWith('.node') && file !== nodeName) {
      fs.rmSync(path.join(sidecarDir, file))
      console.log(`[INFO]: removed ${file}`)
    }
  }

  if (fs.existsSync(targetPath)) {
    fs.rmSync(targetPath)
  }

  await downloadFile(`${SYSPROXY_RS_URL_PREFIX}/${nodeName}`, targetPath)
  // 校验 .node 确为目标架构 ELF，避免交叉编译时把宿主机架构产物误打进包（仅 Linux）
  if (platform === 'linux') {
    assertElfMachine(targetPath, arch)
  }
  console.log(`[INFO]: ${nodeName} finished`)
}

const resolveMonitor = async () => {
  const tempDir = path.join(TEMP_DIR, 'TrafficMonitor')
  const tempZip = path.join(tempDir, `${arch}.zip`)
  fs.mkdirSync(tempDir, { recursive: true })
  try {
    await downloadFile(
      `https://github.com/mihomo-party-org/mihomo-party-run/releases/download/monitor/${arch}.zip`,
      tempZip
    )
    const zip = await openZip(tempZip)
    const resDir = path.join(cwd, 'extra', 'files')
    const targetPath = path.join(resDir, 'TrafficMonitor')
    fs.rmSync(targetPath, { recursive: true, force: true })
    zip.extractAllTo(targetPath, true)

    console.log(`[INFO]: TrafficMonitor finished`)
  } finally {
    fs.rmSync(tempDir, { recursive: true, force: true })
  }
}

const resolve7zip = () =>
  resolveResource({
    file: '7za.exe',
    downloadURL: `https://github.com/develar/7zip-bin/raw/master/win/${arch}/7za.exe`
  })
const resolveSubstore = () =>
  resolveResource({
    file: 'sub-store.bundle.cjs',
    downloadURL:
      'https://github.com/sub-store-org/Sub-Store/releases/latest/download/sub-store.bundle.js'
  })
const resolveHelper = () =>
  resolveResource({
    file: 'party.mihomo.helper',
    downloadURL: `https://github.com/mihomo-party-org/mihomo-party-helper/releases/download/${arch}/party.mihomo.helper`
  })
const resolveSubstoreFrontend = async () => {
  const tempDir = path.join(TEMP_DIR, 'substore-frontend')
  const tempZip = path.join(tempDir, 'dist.zip')
  fs.mkdirSync(tempDir, { recursive: true })
  try {
    await downloadFile(
      'https://github.com/sub-store-org/Sub-Store-Front-End/releases/latest/download/dist.zip',
      tempZip
    )
    const zip = await openZip(tempZip)
    const resDir = path.join(cwd, 'extra', 'files')
    const extractedDistPath = path.join(resDir, 'dist')
    const targetPath = path.join(resDir, 'sub-store-frontend')
    fs.rmSync(extractedDistPath, { recursive: true, force: true })
    fs.rmSync(targetPath, { recursive: true, force: true })
    zip.extractAllTo(resDir, true)
    fs.renameSync(extractedDistPath, targetPath)

    console.log(`[INFO]: sub-store-frontend finished`)
  } finally {
    fs.rmSync(tempDir, { recursive: true, force: true })
  }
}
const resolveFont = async () => {
  const targetPath = path.join(cwd, 'src', 'renderer', 'src', 'assets', 'NotoColorEmoji.ttf')

  if (fs.existsSync(targetPath)) {
    return
  }
  await downloadFile(
    'https://github.com/googlefonts/noto-emoji/raw/main/2D/fonts/NotoColorEmoji.ttf',
    targetPath
  )

  console.log(`[INFO]: NotoColorEmoji.ttf finished`)
}

const optionalCoreTasks = [
  {
    name: 'mihomo-alpha',
    func: () => getLatestAlphaVersion().then(() => resolveSidecar(MihomoAlpha())),
    retry: 5
  },
  {
    name: 'mihomo',
    func: () => getLatestReleaseVersion().then(() => resolveSidecar(mihomo())),
    retry: 5
  }
]
const coreTasks = [
  {
    name: 'mihomo-smart',
    func: nativeOnly
      ? () => resolveSidecar(smartPin)
      : () => getLatestSmartVersion().then(() => resolveSidecar(mihomoSmart())),
    retry: 5
  },
  { name: 'mmdb', func: resolveMmdb, retry: 5 },
  { name: 'metadb', func: resolveMetadb, retry: 5 },
  { name: 'geosite', func: resolveGeosite, retry: 5 },
  { name: 'geoip', func: resolveGeoIP, retry: 5 },
  { name: 'asn', func: resolveASN, retry: 5 }
]
const electronTasks = [
  { name: 'bundlemrs', func: resolveBundleMRS, retry: 5 },
  {
    name: 'font',
    func: resolveFont,
    retry: 5
  },
  {
    name: 'enableLoopback',
    func: resolveEnableLoopback,
    retry: 5,
    winOnly: true
  },
  {
    name: 'sysproxy',
    func: resolveSysproxy,
    retry: 5
  },
  {
    name: 'monitor',
    func: resolveMonitor,
    retry: 5,
    winOnly: true
  },
  {
    name: 'substore',
    func: resolveSubstore,
    retry: 5
  },
  {
    name: 'substorefrontend',
    func: resolveSubstoreFrontend,
    retry: 5
  },
  {
    name: '7zip',
    func: resolve7zip,
    retry: 5,
    winOnly: true
  }
]
const tasks = [
  ...(nativeOnly ? [] : optionalCoreTasks),
  ...coreTasks,
  ...(nativeOnly ? [] : electronTasks),
  {
    name: 'helper',
    func: resolveHelper,
    retry: 5,
    darwinOnly: true
  }
]

async function runTask() {
  const task = tasks.shift()
  if (!task) return
  if (task.winOnly && platform !== 'win32') return runTask()
  if (task.linuxOnly && platform !== 'linux') return runTask()
  if (task.unixOnly && platform === 'win32') return runTask()
  if (task.darwinOnly && platform !== 'darwin') return runTask()

  for (let i = 0; i < task.retry; i++) {
    try {
      await task.func()
      break
    } catch (err) {
      console.error(`[ERROR]: task::${task.name} try ${i} ==`, err.message)
      if (i === task.retry - 1) {
        if (task.optional) {
          console.log(`[WARN]: Optional task::${task.name} failed, skipping...`)
          break
        } else {
          tasks.length = 0
          throw err
        }
      }
    }
  }
  return runTask()
}

// Drain the other worker before cleanup, even when a download exhausts retries.
const results = await Promise.allSettled([runTask(), runTask()])
const failure = results.find((result) => result.status === 'rejected')
if (failure) throw failure.reason
