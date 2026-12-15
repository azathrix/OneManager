import { build } from 'vite'
import vue from '@vitejs/plugin-vue'
import { createHash } from 'node:crypto'
import { resolve } from 'node:path'
import { writeFileSync } from 'node:fs'

// A plugin ships one ESM factory with scoped CSS. The host supplies the Vue
// runtime so composition APIs, injection and slots use the same component tree.
export async function buildPluginUI(manifest) {
  const id = manifest.gameId
  const result = await build({
    configFile: false,
    publicDir: false,
    logLevel: 'warn',
    plugins: [vue()],
    define: { 'process.env.NODE_ENV': JSON.stringify('production') },
    build: {
      target: 'es2022', write: false, cssCodeSplit: false,
      lib: { entry: resolve('src/game-plugins', id, 'index.ts'), name: 'pluginEntry', formats: ['iife'] },
      rolldownOptions: {
        external: ['vue'],
        output: { globals: { vue: 'Vue' }, exports: 'default' },
      },
    },
  })
  const output = (Array.isArray(result) ? result[0] : result).output
  const chunks = output.filter(asset => asset.type === 'chunk')
  const styles = output.filter(asset => asset.type === 'asset' && asset.fileName.endsWith('.css'))
  if (chunks.length !== 1 || chunks.length + styles.length !== output.length) throw Error(id + ' 插件界面必须独立打包')
  const chunk = chunks[0]
  if (Object.keys(chunk.modules).some(path => path.includes('/@tauri-apps/') || path.includes('/src/pluginRuntime.'))) {
    throw Error(id + ' 插件应使用 SDK 接口')
  }
  const css = styles.map(style => style.source).join('\n')
  const source = 'export default function(Vue) {\n' + chunk.code + '\nreturn {ui:pluginEntry,css:' + JSON.stringify(css) + '}\n}\n'
  if (Buffer.byteLength(source) > 2097152 || source.includes(process.cwd())) throw Error(id + ' 插件界面文件不符合要求')
  const exported = await import('data:text/javascript;base64,' + Buffer.from(source).toString('base64'))
  const { ui } = exported.default(await import('vue'))
  if (ui.api !== 1 || ui.gameId !== id || ui.version !== manifest.version || !ui.detail) throw Error(id + ' 插件界面与清单不匹配')
  const hash = createHash('sha256').update(source).digest('hex')
  writeFileSync('registry/' + hash + '.js', source)
  console.log(id + ' UI ' + hash)
  return hash
}
