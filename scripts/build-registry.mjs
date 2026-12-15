import { createHash } from 'node:crypto'
import { execFileSync } from 'node:child_process'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { fileURLToPath } from 'node:url'

process.chdir(fileURLToPath(new URL('../', import.meta.url)))
if (process.platform !== 'win32') throw new Error('请在 Windows 上构建仓库。')
const readJson = path => JSON.parse(readFileSync(path, 'utf8'))
const plugins = ['wuthering', 'zenless'].map(name => readJson('src-tauri/src/plugins/' + name + '.json'))
const { version } = readJson('package.json')
const previous = process.argv.includes('--reuse-plugins') ? readJson('registry/index.json') : null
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
execFileSync(process.execPath, ['node_modules/@tauri-apps/cli/tauri.js', 'build', '--no-bundle', '--', '--locked'], { stdio: 'inherit' })

mkdirSync('registry', { recursive: true })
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
  return { ...entry, notes, coverSha256: artwork(id, ''), iconSha256: artwork(id, '-icon') }
}
const index = {
  protocol: 1,
  app: bundle('onemanager', 'OneManager', version, '鸣潮新增常驻辅助、战斗配置、队伍管理和插件设置。可编排功能任务、配置双队海墟与自定义战斗轴。请同步更新鸣潮插件。', 'onemanager.exe'),
  plugins: plugins.map(pluginEntry),
}
writeFileSync('registry/index.json', JSON.stringify(index, null, 2) + '\n')
