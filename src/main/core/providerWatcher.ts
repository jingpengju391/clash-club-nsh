import { createHash } from 'crypto'
import { existsSync } from 'fs'
import path from 'path'
import chokidar, { type FSWatcher } from 'chokidar'
import { getAppConfig, getProfileConfig } from '../config'
import { mihomoProfileWorkDir, mihomoWorkDir } from '../utils/dirs'
import { mainWindow } from '../window'
import { getRuntimeConfig } from './factory'

const DEBOUNCE_MS = 250

let generation = 0
let watcher: FSWatcher | null = null
let debounceTimer: NodeJS.Timeout | null = null

function normalizePath(filePath: string): string {
  const resolved = path.resolve(filePath)
  return process.platform === 'win32' ? resolved.toLowerCase() : resolved
}

export function resolveProxyProviderPaths(
  runtime: IMihomoConfig | undefined,
  workDir: string
): string[] {
  const raw = (runtime as (IMihomoConfig & { 'proxy-providers'?: unknown }) | undefined)?.[
    'proxy-providers'
  ]
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return []

  const seen = new Set<string>()
  const paths: string[] = []

  for (const entry of Object.values(raw)) {
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) continue
    const { type, path: rawPath, url } = entry as { type?: unknown; path?: unknown; url?: unknown }
    if (type === 'inline') continue

    let resolved: string | undefined
    if (typeof rawPath === 'string' && rawPath.trim()) {
      resolved = path.resolve(workDir, rawPath.trim())
    } else if (type === 'http' && typeof url === 'string' && url.trim()) {
      resolved = path.join(workDir, 'proxies', createHash('md5').update(url).digest('hex'))
    }

    if (!resolved) continue
    const key = normalizePath(resolved)
    if (seen.has(key)) continue
    seen.add(key)
    paths.push(resolved)
  }

  return paths
}

export function stopProxyProviderWatcher(): void {
  generation++
  if (debounceTimer) {
    clearTimeout(debounceTimer)
    debounceTimer = null
  }
  if (watcher) {
    const current = watcher
    watcher = null
    void current.close()
  }
}

export async function startProxyProviderWatcher(): Promise<void> {
  stopProxyProviderWatcher()
  const currentGeneration = generation

  const [runtime, appConfig, profileConfig] = await Promise.all([
    getRuntimeConfig(),
    getAppConfig(),
    getProfileConfig()
  ])
  if (currentGeneration !== generation) return

  const workDir = appConfig?.diffWorkDir
    ? mihomoProfileWorkDir(profileConfig?.current)
    : mihomoWorkDir()
  const providerPaths = resolveProxyProviderPaths(runtime, workDir)
  if (providerPaths.length === 0) return

  const targetKeys = new Set(providerPaths.map(normalizePath))
  const watchTargets = new Set<string>()
  const missing = new Map<string, string>()
  const workDirExists = existsSync(workDir)
  for (const filePath of providerPaths) {
    if (existsSync(filePath)) {
      watchTargets.add(filePath)
      continue
    }
    missing.set(normalizePath(filePath), filePath)
    if (existsSync(path.dirname(filePath))) watchTargets.add(path.dirname(filePath))
    else if (workDirExists) watchTargets.add(workDir)
  }
  if (watchTargets.size === 0) return

  const onFileEvent = (changedPath: string): void => {
    const key = normalizePath(changedPath)
    if (currentGeneration !== generation || !targetKeys.has(key)) return
    missing.delete(key)
    if (debounceTimer) clearTimeout(debounceTimer)
    debounceTimer = setTimeout(() => {
      debounceTimer = null
      if (currentGeneration !== generation || !mainWindow || mainWindow.isDestroyed()) return
      mainWindow.webContents.send('groupsUpdated')
      mainWindow.webContents.send('proxyProvidersUpdated')
    }, DEBOUNCE_MS)
  }

  const nextWatcher = chokidar.watch(Array.from(watchTargets), {
    ignoreInitial: true,
    depth: 2
  })
  watcher = nextWatcher
  nextWatcher.on('error', () => {})
  nextWatcher.on('add', onFileEvent)
  nextWatcher.on('change', onFileEvent)

  await new Promise<void>((resolve) => {
    nextWatcher.once('ready', resolve)
    nextWatcher.once('error', () => resolve())
  })

  // A new provider directory can appear before the OS watch takes effect.
  // Reconcile once and attach any files whose creation event was missed.
  if (missing.size > 0) {
    setTimeout(() => {
      if (currentGeneration !== generation) return
      for (const file of missing.values()) {
        if (!existsSync(file)) continue
        nextWatcher.add(file)
        onFileEvent(file)
      }
      missing.clear()
    }, DEBOUNCE_MS).unref()
  }
}
