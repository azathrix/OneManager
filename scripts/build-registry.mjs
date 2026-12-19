import { buildPluginUI } from './build-plugin-ui.mjs'
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { deflateRawSync } from 'node:zlib'

const MAX_OMPKG_BYTES = 96 * 1024 * 1024

// 标准 IEEE 802.3 CRC-32 查找表（ZIP 规范要求）。
const CRC32_TABLE = (() => {
  const table = new Uint32Array(256)
  for (let i = 0; i < 256; i++) {
    let c = i
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1)
    table[i] = c >>> 0
  }
  return table
})()

function crc32(bytes) {
  let crc = 0xffffffff
  for (let i = 0; i < bytes.length; i++) {
    crc = CRC32_TABLE[(crc ^ bytes[i]) & 0xff] ^ (crc >>> 8)
  }
  return (crc ^ 0xffffffff) >>> 0
}

/**
 * 确定性无依赖 ZIP 打包器（用于生成 .ompkg）。
 * 固定 DOS 时间戳为 0 并按路径字典序排列，确保相同文件内容始终产生相同 SHA-256。
 * @param {Array<{ name: string, data: Buffer | Uint8Array | string }>} entries
 * @returns {Buffer}
 */
export function buildZip(entries) {
  const sorted = [...entries]
    .map(({ name, data }) => ({
      name: name.replace(/\\/g, '/').replace(/^\/+/, ''),
      data: Buffer.isBuffer(data) ? data : Buffer.from(data),
    }))
    .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))

  const localParts = []
  const centralParts = []
  let offset = 0

  for (const item of sorted) {
    const nameBytes = Buffer.from(item.name, 'utf8')
    const raw = item.data
    const deflated = deflateRawSync(raw, { level: 9 })
    const useDeflate = deflated.length < raw.length
    const method = useDeflate ? 8 : 0
    const body = useDeflate ? deflated : raw
    const checksum = crc32(raw)
    const flags = 0x0800 // UTF-8 文件名标记

    const local = Buffer.alloc(30 + nameBytes.length)
    local.writeUInt32LE(0x04034b50, 0)
    local.writeUInt16LE(20, 4) // version needed
    local.writeUInt16LE(flags, 6)
    local.writeUInt16LE(method, 8)
    local.writeUInt16LE(0, 10) // mod time
    local.writeUInt16LE(0, 12) // mod date
    local.writeUInt32LE(checksum, 14)
    local.writeUInt32LE(body.length, 18)
    local.writeUInt32LE(raw.length, 22)
    local.writeUInt16LE(nameBytes.length, 26)
    local.writeUInt16LE(0, 28) // extra len
    nameBytes.copy(local, 30)

    localParts.push(local, body)

    const central = Buffer.alloc(46 + nameBytes.length)
    central.writeUInt32LE(0x02014b50, 0)
    central.writeUInt16LE(20, 4) // version made by
    central.writeUInt16LE(20, 6) // version needed
    central.writeUInt16LE(flags, 8)
    central.writeUInt16LE(method, 10)
    central.writeUInt16LE(0, 12) // mod time
    central.writeUInt16LE(0, 14) // mod date
    central.writeUInt32LE(checksum, 16)
    central.writeUInt32LE(body.length, 20)
    central.writeUInt32LE(raw.length, 24)
    central.writeUInt16LE(nameBytes.length, 28)
    central.writeUInt16LE(0, 30) // extra len
    central.writeUInt16LE(0, 32) // comment len
    central.writeUInt16LE(0, 34) // disk number
    central.writeUInt16LE(0, 36) // internal attrs
    central.writeUInt32LE(0, 38) // external attrs
    central.writeUInt32LE(offset, 42)
    nameBytes.copy(central, 46)

    centralParts.push(central)
    offset += local.length + body.length
  }

  const centralDir = Buffer.concat(centralParts)
  const eocd = Buffer.alloc(22)
  eocd.writeUInt32LE(0x06054b50, 0)
  eocd.writeUInt16LE(0, 4)
  eocd.writeUInt16LE(0, 6)
  eocd.writeUInt16LE(sorted.length, 8)
  eocd.writeUInt16LE(sorted.length, 10)
  eocd.writeUInt32LE(centralDir.length, 12)
  eocd.writeUInt32LE(offset, 16)
  eocd.writeUInt16LE(0, 20)

  return Buffer.concat([...localParts, centralDir, eocd])
}

function collectFiles(rootDir, rel = '') {
  const full = rel ? join(rootDir, rel) : rootDir
  const out = []
  for (const dirent of readdirSync(full, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
    const childRel = rel ? `${rel}/${dirent.name}` : dirent.name
    if (dirent.isDirectory()) {
      out.push(...collectFiles(rootDir, childRel))
    } else if (dirent.isFile()) {
      out.push({ name: childRel, data: readFileSync(join(rootDir, childRel)) })
    }
  }
  return out
}

/**
 * 将 Lua 插件目录打包为 .ompkg，并生成仓库索引条目。
 * @param {string} sourceDir 包含 manifest.json 与 scripts/ 的插件目录
 * @param {string} [outDir] 若指定，则写入 <outDir>/<gameId>-<version>.ompkg
 * @param {{ manifestOverrides?: Record<string, unknown> }} [options]
 */
export function packLuaPlugin(sourceDir, outDir, options = {}) {
  const files = collectFiles(sourceDir)
  const manifestItem = files.find(f => f.name === 'manifest.json')
  if (!manifestItem) throw new Error(`Lua 插件目录缺少 manifest.json：${sourceDir}`)
  const manifest = {
    ...JSON.parse(manifestItem.data.toString('utf8')),
    ...(options.manifestOverrides ?? {}),
  }
  if (options.manifestOverrides) {
    manifestItem.data = Buffer.from(JSON.stringify(manifest, null, 2) + '\n', 'utf8')
  }
  if (!manifest.gameId || !manifest.version || !manifest.name) {
    throw new Error(`Lua 插件 manifest.json 缺少 gameId/name/version：${sourceDir}`)
  }

  const bytes = buildZip(files)
  if (bytes.length > MAX_OMPKG_BYTES) {
    throw new Error(`Lua 插件包体积超出 96 MiB 上限：${manifest.gameId}`)
  }
  const sha256 = createHash('sha256').update(bytes).digest('hex')
  const filename = `${manifest.gameId}-${manifest.version}.ompkg`
  if (outDir) {
    mkdirSync(outDir, { recursive: true })
    writeFileSync(join(outDir, filename), bytes)
  }

  const entry = {
    id: manifest.gameId,
    name: manifest.name,
    version: manifest.version,
    notes: manifest.releaseNotes || manifest.description || '',
    kind: 'lua-pack',
    minEngineVersion: manifest.minEngineVersion,
    taskId: manifest.taskId,
    sha256,
    ...(Array.isArray(manifest.dependencies) && manifest.dependencies.length
      ? { dependencies: manifest.dependencies }
      : {}),
  }
  return { bytes, sha256, filename, manifest, entry }
}

async function main() {
  process.chdir(fileURLToPath(new URL('../', import.meta.url)))
  if (process.platform !== 'win32') throw new Error('请在 Windows 上构建仓库。')
  const readJson = path => JSON.parse(readFileSync(path, 'utf8'))
  const manifests = 'src-tauri/src/plugins/'
  const luaPluginsDir = 'plugins-lua'
  const luaPluginIds = new Set()
  const luaPluginDirs = []
  if (existsSync(luaPluginsDir)) {
    for (const dirent of readdirSync(luaPluginsDir, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      if (!dirent.isDirectory()) continue
      const dir = join(luaPluginsDir, dirent.name)
      const manifestPath = join(dir, 'manifest.json')
      if (!existsSync(manifestPath)) continue
      const manifest = readJson(manifestPath)
      if (manifest.gameId) {
        luaPluginIds.add(manifest.gameId)
        luaPluginDirs.push(dir)
      }
    }
  }
  const plugins = readdirSync(manifests)
    .filter(file => file.endsWith('.json'))
    .sort()
    .map(file => readJson(manifests + file))
    .filter(plugin => !luaPluginIds.has(plugin.gameId))
  const { version } = readJson('package.json')
  const pluginsOnly = process.argv.includes('--plugins-only')
  const luaOnly = process.argv.includes('--lua-only')
  const noNativePlugins = luaOnly || process.argv.includes('--no-native-plugins')
  const includeExamples = process.argv.includes('--include-examples')
  const releaseBaseArg = process.argv.find(a => a.startsWith('--release-base-url='))?.slice('--release-base-url='.length).replace(/\/+$/, '')
  const releaseDirArg = process.argv.find(a => a.startsWith('--release-dir='))?.slice('--release-dir='.length)
  const pluginRepos = process.argv.filter(a => a.startsWith('--plugin-repo=')).map(a => a.slice('--plugin-repo='.length).trim()).filter(Boolean)
  const registryOnly = process.argv.includes('--registry-only')
  const previous = pluginsOnly || luaOnly || process.argv.includes('--reuse-plugins') ? readJson('registry/index.json') : null
  if ((pluginsOnly || luaOnly) && (previous.app?.id !== 'onemanager' || previous.app.version !== version ||
      createHash('sha256').update(readFileSync('registry/onemanager-' + version + '.exe')).digest('hex') !== previous.app.sha256)) {
    throw Error('现有管理器版本或摘要不匹配，无法单独更新插件')
  }
  const activeNativePlugins = (noNativePlugins || registryOnly) ? [] : plugins
  const activeLuaDirs = registryOnly ? [] : luaPluginDirs
  const ui = new Map()
  mkdirSync('registry', { recursive: true })
  for (const plugin of activeNativePlugins) {
    const previousUI = published(plugin.gameId, plugin.version)?.uiSha256
    if (previousUI) {
      const bytes = readFileSync('registry/' + previousUI + '.js')
      if (createHash('sha256').update(bytes).digest('hex') !== previousUI) throw Error(plugin.gameId + ' 插件界面校验失败')
    }
    ui.set(plugin.gameId, previousUI ?? await buildPluginUI(plugin))
  }
  const release = 'src-tauri/target/release/'
  // Keep dependency source locations in panic messages without publishing the build user's home.
  const flags = process.env.CARGO_ENCODED_RUSTFLAGS?.split('\x1f') ?? process.env.RUSTFLAGS?.split(/\s+/).filter(Boolean) ?? []
  flags.push('--remap-path-prefix=' + homedir() + '=/build', '--remap-path-prefix=' + process.cwd() + '=/OneManager')
  process.env.CARGO_ENCODED_RUSTFLAGS = flags.join('\x1f')
  function published(id, version) {
    if (process.argv.includes('--rebuild=' + id)) return undefined
    return previous?.plugins.find(item => item.id === id && item.version === version)
  }
  for (const plugin of activeNativePlugins) {
    if (published(plugin.gameId, plugin.version)) continue
    // tauri-build also embeds Windows version information into example binaries.
    const config = { version: plugin.version, productName: 'OneManager ' + plugin.gameId }
    execFileSync('cargo', ['build', '--manifest-path', 'src-tauri/Cargo.toml', '--release', '--locked',
      '--example', plugin.gameId], { stdio: 'inherit', env: { ...process.env, TAURI_CONFIG: JSON.stringify(config) } })
  }
  if (!pluginsOnly && !luaOnly) execFileSync(process.execPath, ['node_modules/@tauri-apps/cli/tauri.js', 'build', '--no-bundle', '--', '--locked'], { stdio: 'inherit' })

  function bundle(id, name, version, notes, path, options = {}) {
    const bytes = readFileSync(release + path)
    if (bytes.includes(homedir()) || bytes.includes(Buffer.from(homedir(), 'utf16le'))) throw new Error('构建文件包含用户目录 ' + path)
    if (bytes.readUInt16LE(0) !== 0x5a4d || bytes.length > 96 * 1024 * 1024) throw new Error('无效的 Windows 程序 ' + path)
    const sha256 = createHash('sha256').update(bytes).digest('hex')
    const filename = id + '-' + version + '.exe'
    const outDir = options.outDir ?? 'registry'
    mkdirSync(outDir, { recursive: true })
    writeFileSync(join(outDir, filename), bytes)
    return {
      id, name, version, notes, sha256,
      ...(options.assetUrl ? { assetUrl: options.assetUrl + '/' + filename } : {}),
    }
  }
  function artwork(id, suffix) {
    const bytes = readFileSync('src/assets/games/' + id + suffix + '.jpg')
    if (bytes.length > 1024 * 1024 || bytes.readUInt16BE(0) !== 0xffd8 || bytes.readUInt16BE(bytes.length - 2) !== 0xffd9) {
      throw new Error('插件图片必须是 1 MiB 以内的 JPEG ' + id + suffix)
    }
    const digest = createHash('sha256').update(bytes).digest('hex')
    writeFileSync('registry/' + digest + '.jpg', bytes)
    return digest
  }

  function pluginEntry({gameId: id, version, name, releaseNotes: notes}) {
    const entry = published(id, version) ?? bundle(id, name, version, notes, 'examples/' + id + '.exe')
    if (!entry || entry.name !== name || createHash('sha256').update(readFileSync('registry/' + id + '-' + version + '.exe')).digest('hex') !== entry.sha256) {
      throw new Error('已有插件版本或摘要不匹配，请重新编译 ' + id)
    }
    return { ...entry, notes, uiSha256: ui.get(id), coverSha256: artwork(id, ''), iconSha256: artwork(id, '-icon') }
  }

  const pluginEntries = activeNativePlugins.map(pluginEntry)
  for (const dir of activeLuaDirs) {
    const packed = packLuaPlugin(dir, 'registry')
    const id = packed.entry.id
    const coverPath = 'src/assets/games/' + id + '.jpg'
    const iconPath = 'src/assets/games/' + id + '-icon.jpg'
    pluginEntries.push({
      ...packed.entry,
      ...(existsSync(coverPath) ? { coverSha256: artwork(id, '') } : {}),
      ...(existsSync(iconPath) ? { iconSha256: artwork(id, '-icon') } : {}),
    })
  }
  pluginEntries.sort((a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0))
  if (includeExamples && existsSync('examples-lua')) {
    for (const dirent of readdirSync('examples-lua', { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : 1))) {
      if (!dirent.isDirectory()) continue
      const dir = join('examples-lua', dirent.name)
      if (!existsSync(join(dir, 'manifest.json'))) continue
      const packed = packLuaPlugin(dir, 'registry')
      pluginEntries.push(packed.entry)
    }
  }

  const hasLuaPack = pluginEntries.some(entry => entry.kind === 'lua-pack') || pluginRepos.length > 0
  const index = {
    protocol: hasLuaPack ? 2 : 1,
    app: (pluginsOnly || luaOnly) ? previous.app : bundle(
      'onemanager',
      'OneManager',
      version,
      '0.4.13 内嵌 om-engine 升至 0.4.5，修复模板匹配 target_height 误将小模板放大至 target_height 像素导致的战斗与搜花严重卡顿（改为按帧高比例等比缩小搜索 ROI 与模板坐标空间），适配 om-ww 0.4.31。',
      'onemanager.exe',
      { outDir: releaseDirArg || 'registry', assetUrl: releaseBaseArg },
    ),
    ...(pluginRepos.length ? { pluginRepos } : {}),
    plugins: pluginEntries,
  }
  writeFileSync('registry/index.json', JSON.stringify(index, null, 2) + '\n')
}

const isMain = process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)
if (isMain) {
  await main()
}
