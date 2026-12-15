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
const release = 'src-tauri/target/release/'
// Keep dependency source locations in panic messages without publishing the build user's home.
const flags = process.env.CARGO_ENCODED_RUSTFLAGS?.split('\x1f') ?? process.env.RUSTFLAGS?.split(/\s+/).filter(Boolean) ?? []
flags.push('--remap-path-prefix=' + homedir() + '=/build', '--remap-path-prefix=' + process.cwd() + '=/OneManager')
process.env.CARGO_ENCODED_RUSTFLAGS = flags.join('\x1f')
for (const plugin of plugins) {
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
const index = {
  protocol: 1,
  app: bundle('onemanager', 'OneManager', version, '新增 GitHub 插件仓库、代理设置和手动调度。两款插件新安装时默认自动启动游戏。', 'onemanager.exe'),
  plugins: plugins.map(plugin => bundle(plugin.gameId, plugin.name, plugin.version, plugin.releaseNotes, 'examples/' + plugin.gameId + '.exe')),
  planned: ['azur-promilia', 'neverness-to-everness', 'endfield'],
}
writeFileSync('registry/index.json', JSON.stringify(index, null, 2) + '\n')
