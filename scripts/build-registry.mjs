import { buildPluginUI } from './build-plugin-ui.mjs'
import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { fileURLToPath } from 'node:url'

process.chdir(fileURLToPath(new URL('../', import.meta.url)))
if (process.platform !== 'win32') throw new Error('请在 Windows 上构建仓库。')
const readJson = path => JSON.parse(readFileSync(path, 'utf8'))
const manifests = 'src-tauri/src/plugins/'
const plugins = readdirSync(manifests).filter(file => file.endsWith('.json')).sort().map(file => readJson(manifests + file))
const { version } = readJson('package.json')
const pluginsOnly = process.argv.includes('--plugins-only')
const previous = pluginsOnly || process.argv.includes('--reuse-plugins') ? readJson('registry/index.json') : null
if (pluginsOnly && (previous.app?.id !== 'onemanager' || previous.app.version !== version ||
    createHash('sha256').update(readFileSync('registry/onemanager-' + version + '.exe')).digest('hex') !== previous.app.sha256)) {
  throw Error('现有管理器版本或摘要不匹配，无法单独更新插件')
}
const ui = new Map()
mkdirSync('registry', { recursive: true })
for (const plugin of plugins) {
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
for (const plugin of plugins) {
  if (published(plugin.gameId, plugin.version)) continue
  // tauri-build also embeds Windows version information into example binaries.
  const config = { version: plugin.version, productName: 'OneManager ' + plugin.gameId }
  execFileSync('cargo', ['build', '--manifest-path', 'src-tauri/Cargo.toml', '--release', '--locked',
    '--example', plugin.gameId], { stdio: 'inherit', env: { ...process.env, TAURI_CONFIG: JSON.stringify(config) } })
}
if (!pluginsOnly) execFileSync(process.execPath, ['node_modules/@tauri-apps/cli/tauri.js', 'build', '--no-bundle', '--', '--locked'], { stdio: 'inherit' })

function bundle(id, name, version, notes, path) {
  const bytes = readFileSync(release + path)
  if (bytes.includes(homedir()) || bytes.includes(Buffer.from(homedir(), 'utf16le'))) throw new Error('构建文件包含用户目录 ' + path)
  if (bytes.readUInt16LE(0) !== 0x5a4d || bytes.length > 96 * 1024 * 1024) throw new Error('无效的 Windows 程序 ' + path)
  const sha256 = createHash('sha256').update(bytes).digest('hex')
  writeFileSync('registry/' + id + '-' + version + '.exe', bytes)
  return { id, name, version, notes, sha256 }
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
const index = {
  protocol: 1,
  app: pluginsOnly ? previous.app : bundle('onemanager', 'OneManager', version, '顶栏新增全部停止，取消运行和排队任务，暂停手动和定时调度。重启后保持暂停，点击恢复调度后重新启用。', 'onemanager.exe'),
  plugins: plugins.map(pluginEntry),
}
writeFileSync('registry/index.json', JSON.stringify(index, null, 2) + '\n')
