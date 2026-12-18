import { rejects } from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { access, copyFile, mkdir, mkdtemp, readFile, stat, writeFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { test } from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { expect as playwrightExpect } from 'playwright/test';
import { registerLuaPackTests } from './desktop-lua-pack.mjs';
import { registerWutheringDesktopTests } from './desktop-wuthering.mjs';
import { registerZenlessTests } from './desktop-zenless.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const executable = join(root, 'src-tauri', 'target', 'debug', 'onemanager.exe');
const expect = playwrightExpect.configure({ timeout: 5_000 });
const windowTasks = ['probe-window', 'inspect-daily', 'review-rewards'];
const legacyWuthering = {
  id: 'wuthering-waves',
  version: '0.3.15',
  // Use the published 0.3.19 editor that supported 0.3.15 to create genuine legacy tables.
  uiSha256: '45831c55cc97eb340d298cf5be5bc520a50050fce9cf118aa4469a0fd18e2315',
  notes: '按需启动后，常规操作表自动使用客户端保留的登录状态进入游戏。只读表不发送输入。新增独立插件包。',
  sha256: '45c97a18a66975b5adb85e20105ff1db0dd42fef8447694a38a1d78e313616a3',
};
const legacyWutheringTasks = [
  ['只读检查', ['probe-window', 'inspect-daily', 'review-rewards']],
  ['日常', ['claim-daily', 'return-world']],
  ['持续辅助', ['auto-login', 'skip-dialog', 'fast-travel', 'auto-pickup', 'auto-combat', 'reset-mouse', 'continuous-assist']],
  ['刷取与养成', ['tacet', 'forgery', 'simulation', 'cultivation', 'nightmare-nest', 'farm-echo', 'weekly-garden']],
  ['其他奖励', ['claim-mail', 'claim-all-mail', 'claim-monthly-card', 'claim-battle-pass', 'use-daily-echo-box']],
  ['声骸处理', ['merge-discarded-echoes', 'enhance-echoes', 'reconstruct-echo-primary']],
  ['账号', ['multi-account-daily']],
].flatMap(([category, tasks]) => tasks.map(id => ({ id, category })));
const zenless = JSON.parse(await readFile(new URL('../src-tauri/src/plugins/zenless.json', import.meta.url), 'utf8'));

async function desktopData(prefix) {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  return mkdtemp(join(local, prefix + '-'));
}

async function findLocalPort() {
  const server = createServer().listen(0, '127.0.0.1');
  await once(server, 'listening');
  const { port } = server.address();
  await new Promise((resolve, reject) => {
    server.close((error) => (error ? reject(error) : resolve()));
  });
  return port;
}

async function launchDesktop(t, dataDirectory, { repositoryDirectory } = {}) {
  const webviewDirectory = await mkdtemp(join(dataDirectory, 'webview-'));
  const port = await findLocalPort();
  const child = spawn(executable, [], {
    cwd: root,
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      ONEMANAGER_DEV_DATA_DIR: dataDirectory,
      ONEMANAGER_DEV_REGISTRY_DIR: repositoryDirectory,
      WEBVIEW2_USER_DATA_FOLDER: webviewDirectory,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: [
        `--remote-debugging-port=${port}`, '--disable-renderer-backgrounding',
        '--disable-background-timer-throttling', '--disable-backgrounding-occluded-windows',
      ].join(' '),
    },
  });

  let startupError;
  child.on('error', (error) => {
    startupError = error;
  });
  child.once('exit', (code, signal) => {
    startupError = new Error(`OneManager 进程已退出（${signal ?? code}）。`);
  });

  let browser;
  let stopping;
  function stop() {
    stopping ??= (async () => {
      try {
        if (child.pid && child.exitCode === null && child.signalCode === null) {
          const exited = once(child, 'exit', { signal: AbortSignal.timeout(5_000) });
          child.kill();
          await exited;
        }
      } finally {
        await browser?.close();
      }
    })();
    return stopping;
  }
  t.after(stop);

  const deadline = Date.now() + 15_000;
  let connectionError;
  // WebView2 在桌面进程启动后异步打开调试端口。
  while (Date.now() < deadline && !startupError) {
    try {
      browser = await chromium.connectOverCDP(`http://127.0.0.1:${port}`, {
        artifactsDir: dataDirectory,
        noDefaults: true,
        timeout: 1_000,
      });
      break;
    } catch (error) {
      connectionError = error;
      await delay(100);
    }
  }

  if (startupError) throw startupError;
  if (!browser) throw new Error('连接 OneManager WebView2 超时。', { cause: connectionError });
  const context = browser.contexts()[0];
  if (!context) throw new Error('OneManager WebView2 没有可用的浏览器上下文。');
  const page = context.pages()[0] ?? await context.waitForEvent('page', { timeout: 5_000 });
  page.setDefaultTimeout(5_000);
  page.on('pageerror', error => t.diagnostic(error.message));
  try {
    await page.getByTestId('groups-nav').waitFor({ state: 'attached', timeout: 10_000 });
  } catch (error) {
    t.diagnostic(JSON.stringify(context.pages().map(p => p.url())));
    t.diagnostic((await page.locator('body').innerText()).slice(0, 200));
    throw error;
  }
  return { page, stop };
}

async function launchLegacyDesktop(t, dataDirectory, { withUI = true } = {}) {
  const source = join(root, 'registry');
  const repositoryDirectory = join(dataDirectory, 'legacy-registry');
  const index = JSON.parse(await readFile(join(source, 'index.json'), 'utf8'));
  const legacy = withUI ? legacyWuthering : {
    version: '0.3.18', sha256: '3c79f12400361bf5b1d600d7d960dffe8215764d1060c959058d6d2328ab4733',
    notes: '鸣潮 0.3.18',
  };
  index.plugins = index.plugins.map(plugin => plugin.id === legacyWuthering.id
    ? { ...plugin, ...legacy, uiSha256: legacy.uiSha256 } : plugin);
  const files = new Set([index.app, ...index.plugins].filter(Boolean).flatMap(entry => [
    `${entry.id}-${entry.version}.exe`,
    ...(entry.uiSha256 ? [entry.uiSha256 + '.js'] : []),
    ...[entry.coverSha256, entry.iconSha256].filter(Boolean).map(hash => `${hash}.jpg`),
  ]));
  await mkdir(repositoryDirectory, { recursive: true });
  await Promise.all([...files].map(file => copyFile(join(source, file), join(repositoryDirectory, file))));
  await writeFile(join(repositoryDirectory, 'index.json'), JSON.stringify(index));
  return launchDesktop(t, dataDirectory, { repositoryDirectory });
}

async function expectGameOrder(page, ids) {
  const rows = page.getByTestId('game-row');
  await expect.poll(() => rows.evaluateAll((elements) =>
    elements.map((element) => element.dataset.gameId),
  )).toEqual(ids);
}

function sha256(value) {
  return createHash('sha256').update(value).digest('hex');
}

async function expectCatalogJpeg(image, hash) {
  await expect(image).toBeVisible();
  await expect(image).toHaveAttribute('src', /^data:image\/jpeg;base64,/);
  const src = await image.getAttribute('src');
  expect(sha256(Buffer.from(src.split(',')[1], 'base64'))).toBe(hash);
  await expect.poll(() => image.evaluate(img => img.complete && img.naturalWidth > 0 && img.naturalHeight > 0))
    .toBe(true);
}

async function openGame(page) {
  await page.getByTestId('plugins-nav').click();
  const card = page.getByTestId('plugin-wuthering-waves');
  await expect(card).toHaveAccessibleName('进入 鸣潮', { timeout: 15_000 });
  await card.click();
}

async function saveGamePath(page, path) {
  await page.getByTestId('field-gamePath').fill(path);
  await page.getByTestId('game-settings-save').click();
  await expect(page.getByTestId('game-settings').getByText('游戏设置已保存')).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
}

async function installWuthering(page) {
  await page.getByTestId('plugins-nav').click();
  const card = page.getByTestId('plugin-wuthering-waves');
  await expect(card).toHaveAccessibleName('安装插件 鸣潮');
  await card.click();
  await openGame(page);
}

async function createTable(page, name, path) {
  await installWuthering(page);
  await page.getByTestId('game-settings-tab').click();
  await expect(page.getByTestId('plugin-version')).toHaveText('v' + legacyWuthering.version);
  await expect(page.getByTestId('launch-on-demand')).toBeChecked();
  if (path) {
    await saveGamePath(page, path);
  } else {
    // 显式开启的实机只读验收只连接已经打开的窗口。
    await page.getByTestId('connect-only').check();
    await page.getByTestId('game-settings-save').click();
    await expect(page.getByTestId('game-settings').getByText('游戏设置已保存')).toBeVisible();
  }
  await page.getByTestId('game-tasks-tab').click();
  await expect(page.getByTestId('field-gamePath')).toBeHidden();
  await page.getByTestId('profile-new').click();
  await page.getByTestId('profile-name').fill(name);
  await expect.poll(() => page.getByTestId('task-type-to-add').locator('option').evaluateAll(options =>
    options.map(option => [option.value, option.closest('optgroup')?.label]),
  )).toEqual(legacyWutheringTasks.map(task => [task.id, task.category]));
  await expect(page.getByTestId('task-row')).toHaveCount(0);
  await addTask(page, 'probe-window');
  await expect(page.getByTestId('task-row')).toHaveCount(1);
  await expect(page.getByTestId('task-row')).toHaveAttribute('data-task-type', 'probe-window');
}

async function addTask(page, type) {
  const select = page.getByTestId('task-type-to-add');
  if (await select.count()) {
    await select.selectOption(type);
    await page.getByTestId('task-add').click();
    return;
  }
  await page.getByTestId('task-picker-open').click();
  const picker = page.getByTestId('task-picker');
  await expect(picker).toBeVisible();
  await picker.locator(`[data-task-type="${type}"] [data-testid="task-picker-add"]`).click();
  await expect(picker).toBeHidden();
}

async function saveTable(page, name) {
  await page.getByTestId('profile-save').click();
  await expect(page.getByTestId('profile-option').filter({ hasText: name })).toHaveAttribute('aria-current', 'true');
  await expect(page.getByTestId('profile-save')).toBeDisabled();
}

async function newSchedule(page, table, name = '鸣潮任务') {
  await page.getByTestId('groups-nav').click();
  await page.getByTestId('new-schedule').click();
  await expectGameOrder(page, []);
  await expect(page.getByTestId('save-group')).toBeDisabled();
  await page.getByTestId('group-name').fill(name);
  await page.getByTestId('add-schedule-game').click();
  await page.getByTestId('pick-wuthering-waves').click();
  await expect(page.getByTestId('group-profile')).toHaveValue('');
  await page.getByTestId('group-profile').selectOption({ label: table });
}

async function saved(page, name = '鸣潮任务') {
  const tab = page.getByTestId('group-link').filter({ hasText: name });
  await expect(tab).toHaveAttribute('aria-pressed', 'true');
  await expect(tab).not.toContainText('未保存');
  await expect(page.getByTestId('save-group')).toBeDisabled();
}

async function dashboard(page, name = '鸣潮任务') {
  await page.getByTestId('dashboard-nav').click();
  await expect(page.getByTestId('group-title')).toHaveText(name);
}

async function traceCatalogRequests(page, { pauseRemote = false } = {}) {
  // 只暂停远端目录请求，其他 IPC 和目录响应均交给真实后端。
  await page.addInitScript(({ pauseRemote }) => {
    const original = window.fetch.bind(window);
    const calls = [];
    const artwork = [];
    let gate;
    let release;
    const pause = () => { gate = new Promise(resolve => { release = resolve; }); };
    const resume = () => { release(); gate = undefined; };
    window.catalogTrace = { calls, artwork, pause, resume };
    if (pauseRemote) pause();
    window.fetch = async (input, options) => {
      const url = typeof input === 'string' ? new URL(input, location.href) : null;
      if (url?.hostname === 'ipc.localhost') {
        if (url.pathname === '/local_plugin_catalog') calls.push('local_plugin_catalog');
        if (url.pathname === '/plugin_image') artwork.push(JSON.parse(options.body).cached ?? false);
        if (url.pathname === '/plugin_catalog') {
          const { cached } = JSON.parse(options.body);
          calls.push(cached);
          if (cached === false && gate) await gate;
        }
      }
      return original(input, options);
    };
  }, { pauseRemote });
  await page.reload({ waitUntil: 'domcontentloaded' });
  return {
    calls: () => page.evaluate(() => window.catalogTrace.calls),
    artwork: () => page.evaluate(() => window.catalogTrace.artwork),
    pause: () => page.evaluate(() => window.catalogTrace.pause()),
    resume: () => page.evaluate(() => window.catalogTrace.resume()),
  };
}

test('启动只自动刷新一次，切页和详情返回复用目录，检测路径只读本地', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 45_000,
}, async t => {
  const data = await desktopData('desktop-catalog');
  const {page} = await launchDesktop(t, data);
  const id = key => page.getByTestId(key);
  const {calls} = await traceCatalogRequests(page);
  const startup = ['local_plugin_catalog', false];
  await expect(id('repository-plugin-row')).toHaveCount(2);
  await expect.poll(calls).toEqual(startup);
  await expect(id('repository-refresh')).toBeEnabled();
  for (let i = 0; i < 3; i++) {
    await id('plugins-nav').click();
    await expect(id('plugin-wuthering-waves')).toBeEnabled();
    await id('dashboard-nav').click();
  }
  expect(await calls()).toEqual(startup);
  await id('plugins-nav').click();
  await id('plugin-wuthering-waves').click();
  await openGame(page);
  await id('game-settings-tab').click();
  await id('game-detect').click();
  await expect(id('game-detect')).toBeEnabled();
  await id('game-center-back').click();
  await expect(id('plugin-wuthering-waves')).toHaveAccessibleName('进入 鸣潮');
  expect(await calls()).toEqual([...startup, true, true]);
  await id('settings-nav').click();
  await id('repository-refresh').click();
  await expect(id('repository-refresh')).toBeEnabled();
  expect(await calls()).toEqual([...startup, true, true, false]);
});

test('游戏中心首次启动等待目录，重启先显示缓存，离线与重试保留编辑', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 90_000,
}, async t => {
  const data = await desktopData('desktop-catalog-cache');
  const source = join(root, 'registry');
  const { app, plugins } = JSON.parse(await readFile(join(source, 'index.json'), 'utf8'));
  const plugin = plugins.find(entry => entry.id === 'wuthering-waves');
  const index = { protocol: 1, app, plugins: [plugin] };
  const cachedIndex = join(data, 'repository', 'catalogs', sha256('azathrix/OneManager') + '.json');
  const repositoryDirectory = join(data, 'empty-registry');
  const offlineRepository = join(data, 'offline-registry');
  await Promise.all([mkdir(repositoryDirectory), mkdir(offlineRepository)]);
  const first = await launchDesktop(t, data, { repositoryDirectory });
  let page = first.page;
  const id = key => page.getByTestId(key);
  const startup = ['local_plugin_catalog', false];
  const card = () => id('plugin-wuthering-waves');
  const expectCover = () => expectCatalogJpeg(card().locator('.game-cover'), plugin.coverSha256);
  async function expectSpinning(indicator) {
    await expect(indicator).toBeVisible();
    expect(await indicator.evaluate(node => node.matches('.spin') || !!node.querySelector('.spin'))).toBe(true);
  }

  // WebView2 接入调试端口前可能已发出启动请求。空仓库确保这次请求不会预填磁盘缓存。
  await id('settings-nav').click();
  await expect(id('repository-warning')).toContainText('没有可用缓存');
  const cold = await traceCatalogRequests(page, { pauseRemote: true });
  await expect.poll(cold.calls).toEqual(startup);
  await expect(access(cachedIndex)).rejects.toMatchObject({ code: 'ENOENT' });
  await id('plugins-nav').click();
  await expectSpinning(id('catalog-loading'));
  await expect(id('catalog-reload')).toHaveCount(0);
  if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({ path: join(data, 'loading.png') });
  await expect(id('catalog-checking')).toHaveCount(0);
  await expect(card()).toHaveCount(0);
  await id('groups-nav').click();
  await expect(page.getByRole('heading', { name: '还没有调度表' })).toBeVisible();
  await id('plugins-nav').click();
  await expect(id('catalog-loading')).toBeVisible();

  const artwork = [plugin.coverSha256 + '.jpg', plugin.iconSha256 + '.jpg'];
  await Promise.all([...artwork, `${plugin.id}-${plugin.version}.exe`, plugin.uiSha256 + '.js'].map(file =>
    copyFile(join(source, file), join(repositoryDirectory, file))));
  await writeFile(join(repositoryDirectory, 'index.json'), JSON.stringify(index));
  await cold.resume();
  await expect(id('catalog-loading')).toHaveCount(0);
  await expectCover();
  await access(cachedIndex);
  await installWuthering(page);
  const savedPath = join(data, 'saved.exe');
  const editedPath = join(data, 'edited-offline.exe');
  const table = '缓存回归任务表';
  const editedTable = '离线修改任务表';
  await id('game-settings-tab').click();
  await saveGamePath(page, savedPath);
  await id('game-tasks-tab').click();
  await id('profile-new').click();
  await id('profile-name').fill(table);
  await addTask(page, 'claim-daily');
  await saveTable(page, table);
  await first.stop();

  // 新进程继续使用同一个数据目录，第二个仓库没有索引，触发真实的磁盘回退。
  const cachedPackage = join(data, 'repository', 'packages', plugin.id, plugin.sha256);
  const cacheTimes = () => Promise.all(['manifest.json', 'plugin.exe', plugin.uiSha256 + '.js']
    .map(async name => (await stat(join(cachedPackage, name), { bigint: true })).mtimeNs));
  const installedAt = await cacheTimes();
  page = (await launchDesktop(t, data, { repositoryDirectory: offlineRepository })).page;
  const warm = await traceCatalogRequests(page, { pauseRemote: true });
  await expect.poll(warm.calls).toEqual(startup);
  await id('plugins-nav').click();
  const heading = id('plugin-catalog').locator('.catalog-heading');
  await expectSpinning(heading.getByTestId('catalog-checking'));
  await expect(id('catalog-loading')).toHaveCount(0);
  await expect(card()).toHaveAccessibleName('进入 鸣潮');
  await expectCover();
  if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({ path: join(data, 'checking.png') });
  await card().click();
  await id('game-settings-tab').click();
  await expect(id('field-gamePath')).toHaveValue(savedPath);
  await id('field-gamePath').fill(editedPath);
  await expect(id('game-settings-save')).toBeEnabled();
  await id('game-tasks-tab').click();
  await id('profile-option').filter({ hasText: table }).click();
  await expect(id('profile-name')).toHaveValue(table);
  await expect(id('task-row')).toHaveAttribute('data-task-type', 'claim-daily');
  await id('profile-name').fill(editedTable);
  await expect(id('profile-save')).toBeEnabled();
  expect(await warm.calls()).toEqual(startup);

  await warm.resume();
  await expect(id('repository-refresh')).toBeEnabled();
  await expect(id('repository-warning').filter({ hasText: '已使用上次索引' })).toHaveCount(1);
  await expect(id('profile-name')).toHaveValue(editedTable);
  await expect(id('task-row')).toHaveAttribute('data-task-type', 'claim-daily');
  await id('game-settings-tab').click();
  await expect(id('field-gamePath')).toHaveValue(editedPath);
  await saveGamePath(page, editedPath);
  await id('game-tasks-tab').click();
  await saveTable(page, editedTable);
  await id('game-center-back').click();
  await expectCover();
  await expect(id('catalog-checking')).toHaveCount(0);

  const retry = heading.getByTestId('catalog-reload');
  await expect(retry).toBeVisible();
  const notes = '恢复连接后的更新说明';
  const restored = { ...index, app: { ...app, notes } };
  await Promise.all(artwork.map(file => copyFile(join(source, file), join(offlineRepository, file))));
  await writeFile(join(offlineRepository, 'index.json'), JSON.stringify(restored));
  await warm.pause();
  await retry.click();
  await expect.poll(warm.calls).toEqual([...startup, false]);
  await expectSpinning(heading.getByTestId('catalog-checking'));
  await card().click();
  await expect(id('profile-name')).toHaveValue(editedTable);
  const retryDraft = '重新连接时编辑的草稿';
  await id('profile-name').fill(retryDraft);
  await warm.resume();
  await expect(id('repository-app-notes')).toHaveText(notes);
  await expect(id('repository-warning')).toHaveCount(0);
  await expect(id('profile-name')).toHaveValue(retryDraft);
  await saveTable(page, retryDraft);
  await id('game-center-back').click();
  await expect(retry).toHaveCount(0);
  await expectCover();
  expect(await cacheTimes()).toEqual(installedAt);
});

test('无界面包的旧安装可升级，损坏的界面可修复，停用后卸载样式并拒绝读取', {
  skip: process.platform !== 'win32', timeout: 65_000,
}, async t => {
  const data = await desktopData('desktop-ui-upgrade');
  const first = await launchLegacyDesktop(t, data, {withUI: false});
  await installWuthering(first.page);
  await first.page.getByTestId('game-settings-tab').click();
  await expect(first.page.getByTestId('plugin-version')).toHaveText('v0.3.18');
  const path = join(data, 'invalid.exe');
  await saveGamePath(first.page, path);
  await first.stop();
  await writeFile(join(data, 'repository', 'settings.json'), JSON.stringify({
    sources: ['azathrix/OneManager'], proxy: '', updatePolicy: 'notify',
  }), { flag: 'wx' });
  const current = await launchDesktop(t, data);
  let page = current.page;
  const id = key => page.getByTestId(key);
  const button = name => page.getByRole('button', {name, exact:true});
  const style = () => page.locator('style[data-plugin-ui="wuthering-waves"]');
  await openGame(page);
  await expect(style()).toHaveCount(0);
  await expect(button('停用插件')).toBeEnabled();
  await button('更新插件').click();
  await expect(id('game-teams-tab')).toBeVisible({timeout: 15_000});
  await id('game-settings-tab').click();
  await expect(id('field-gamePath')).toHaveValue(path);
  await id('game-detect').click();
  await expect(id('game-detect')).toBeEnabled();
  await expect(style()).toHaveCount(1);
  await current.stop();

  const entry = JSON.parse(await readFile(join(data, 'repository', 'installed', 'wuthering-waves.json'), 'utf8'));
  const file = join(data, 'repository', 'packages', entry.id, entry.sha256, entry.uiSha256 + '.js');
  expect(sha256(await readFile(file))).toBe(entry.uiSha256);
  await writeFile(file, 'throw Error("invalid fixture")');
  page = (await launchDesktop(t, data)).page;
  await openGame(page);
  await expect(page.getByRole('alert').filter({hasText:'本地插件界面不可用'})).toBeVisible();
  await expect(style()).toHaveCount(0);
  await button('修复插件').click();
  await expect(id('game-teams-tab')).toBeVisible({timeout: 15_000});
  await expect(style()).toHaveCount(1);
  expect(sha256(await readFile(file))).toBe(entry.uiSha256);
  await id('game-settings-tab').click();
  await id('game-disable').click();
  await button('确认停用').click();
  await expect(style()).toHaveCount(0);
  await expect(id('plugin-wuthering-waves')).toHaveAccessibleName('安装插件 鸣潮');
  const result = await page.evaluate(async ({id, uiSha256}) => {
    try { await window.__TAURI_INTERNALS__.invoke('plugin_ui', {gameId:id, digest:uiSha256}); }
    catch (error) { return String(error); }
    return 'unexpected access';
  }, entry);
  expect(result).toContain('请先安装或启用');
});

test('仅替换仓库的界面包即可更新游戏设置，无需更换管理器或游戏进程', {
  skip: process.platform !== 'win32', timeout: 45_000,
}, async t => {
  const data = await desktopData('desktop-custom-ui');
  const repositoryDirectory = join(data, 'custom-registry');
  await mkdir(repositoryDirectory);
  const source = join(root, 'registry');
  const index = JSON.parse(await readFile(join(source, 'index.json'), 'utf8'));
  const entry = index.plugins.find(row => row.id === zenless.gameId);
  const js = await readFile(join(source, entry.uiSha256 + '.js'), 'utf8');
  const variant = js.replace('两次识别的默认间隔', '插件自定义识别间隔');
  expect(variant !== js).toBe(true);
  entry.uiSha256 = sha256(variant);
  for (const file of [entry.id + '-' + entry.version + '.exe', entry.coverSha256 + '.jpg', entry.iconSha256 + '.jpg']) {
    await copyFile(join(source, file), join(repositoryDirectory, file));
  }
  await writeFile(join(repositoryDirectory, entry.uiSha256 + '.js'), variant);
  await writeFile(join(repositoryDirectory, 'index.json'), JSON.stringify({protocol:1, plugins:[entry]}));
  const {page} = await launchDesktop(t, data, {repositoryDirectory});
  await page.getByTestId('plugins-nav').click();
  const card = page.getByTestId('plugin-' + entry.id);
  await expect(card).toHaveAccessibleName('安装插件 绝区零');
  await card.click();
  await expect(card).toHaveAccessibleName('进入 绝区零', {timeout: 15_000});
  await card.click();
  await page.getByTestId('game-settings-tab').click();
  await expect(page.getByTestId('game-settings')).toContainText('插件自定义识别间隔');
});

test('真实插件只在确认后执行，任务表独立保存并按星期切换', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 60_000,
}, async (t) => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-plugin-'));
  const app = await launchLegacyDesktop(t, data);
  const { page } = app;
  const capture = async name => {
    if (process.env.ONEMANAGER_SCREENSHOTS) {
      await page.screenshot({ path: join(data, name + '.png'), animations: 'disabled' });
    }
  };
  const standard = '日常巡检';
  const weekend = '周六特别安排';
  const rows = page.getByTestId('task-row');
  await expect(page.getByTestId('dashboard-nav')).toHaveAttribute('aria-current','page');
  await capture('welcome');
  await page.getByTestId('create-table-cta').click();
  await expect(page.getByTestId('plugin-zenless-zone-zero')).toHaveAccessibleName('安装插件 绝区零');
  await expect(page.getByTestId('plugin-wuthering-waves')).toBeEnabled();
  const catalog = page.getByTestId('plugin-catalog');
  const cards = catalog.locator('.game-card');
  await expect(cards).toHaveCount(2);
  await expect(cards.locator('strong')).toHaveText(['鸣潮', '绝区零']);
  await expect(catalog).not.toContainText(/规划中|配置已保留/);
  await expect(page.getByTestId('catalog-reload')).toHaveCount(0);
  const { plugins: releases } = JSON.parse(await readFile(join(root, 'registry', 'index.json'), 'utf8'));
  for (const id of ['wuthering-waves', 'zenless-zone-zero']) {
    const release = releases.find(plugin => plugin.id === id);
    await expectCatalogJpeg(page.getByTestId('plugin-' + id).locator('.game-cover'), release.coverSha256);
  }
  await capture('games');
  await page.getByTestId('game-view-icons').click();
  await expect(cards.locator('strong')).toHaveText(['鸣潮', '绝区零']);
  for (const id of ['wuthering-waves', 'zenless-zone-zero']) {
    const release = releases.find(plugin => plugin.id === id);
    await expectCatalogJpeg(page.getByTestId('plugin-' + id).locator('.game-icon img'), release.iconSha256);
  }
  await page.getByTestId('game-view-cover').click();
  const invalidPath = join(data, 'invalid.exe');
  await createTable(page, standard, invalidPath);
  await expect(page.getByTestId('field-requireDailyPage')).not.toBeChecked();

  await saveTable(page, standard);
  await page.getByTestId('profile-copy').click();
  await page.getByTestId('profile-name').fill(weekend);
  await addTask(page, 'inspect-daily');
  await page.getByTestId('field-minimumScore').fill('110');
  await page.getByTestId('field-sampleIntervalMs').fill('250');
  await expect(page.getByTestId('profile-save')).toBeDisabled();
  await page.getByTestId('field-sampleIntervalMs').fill('850');
  await addTask(page, 'inspect-daily');
  await expect(page.getByTestId('field-minimumScore')).toHaveValue('0');
  await page.getByTestId('field-minimumScore').fill('75');
  await rows.nth(2).getByTestId('task-grip').dragTo(rows.nth(1));
  await rows.nth(2).getByTestId('task-select').click();
  await expect(page.getByTestId('field-minimumScore')).toHaveValue('110');
  await expect(page.getByTestId('field-sampleIntervalMs')).toHaveValue('850');
  await rows.nth(1).getByTestId('task-remove').click();
  await addTask(page, 'review-rewards');
  await page.getByTestId('field-requireExplicitStatus').check();
  await saveTable(page, weekend);
  await expect(rows).toHaveCount(3);
  await page.locator('main').evaluate(el => { el.scrollTop = 0; });
  await capture('plugins');
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setDeviceMetricsOverride', {
    width: 880, height: 640, deviceScaleFactor: 1, mobile: false,
  });
  expect(await page.locator('main').evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  await capture('plugin-compact');
  await cdp.send('Emulation.clearDeviceMetricsOverride');
  await cdp.detach();

  await page.getByTestId('profile-option').filter({ hasText: standard }).click();
  await expect(rows).toHaveCount(1);
  const nowDay = new Date().getDay() || 7;
  await page.getByTestId('profile-grip').nth(1).dragTo(page.getByTestId('profile-option').first());
  await expect(page.getByTestId('profile-option')).toHaveText([weekend,standard]);
  await newSchedule(page, standard);
  await expect(page.getByTestId('retry-value')).toHaveValue('0');
  await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
  await page.getByTestId('add-schedule-rule').click();
  const rules = page.getByTestId('schedule-rule');
  const dayButton = (i,day) => rules.nth(i).getByTestId('schedule-day-' + day);
  await rules.nth(1).getByTestId('group-profile').selectOption({ label: weekend });
  await dayButton(1,6).click();
  await rules.nth(1).getByTestId('move-rule').dragTo(rules.first());
  await expect(dayButton(0,6)).toHaveAttribute('aria-pressed','true');
  await expect(dayButton(0,7)).toHaveAttribute('aria-pressed','false');
  await rules.first().getByTestId('move-rule').press('ArrowDown');
  await expect(page.getByTestId('group-profile').locator('option:checked')).toHaveText([standard, weekend]);
  await page.getByTestId('group-time').fill(new Date(Date.now() + 3600_000).toTimeString().slice(0, 5));
  await capture('live-editor');
  await dayButton(0,6).click();
  await page.getByTestId('save-group').click();
  await saved(page);
  for (let day = 1; day <= 7; day++) {
    await expect(dayButton(0,day)).toHaveAttribute('aria-pressed',String(day !== 6));
    await expect(dayButton(1,day)).toHaveAttribute('aria-pressed',String(day === 6));
  }
  await capture('live-group');
  await page.getByTestId('schedule-enabled').check();
  await page.getByTestId('save-group').click();
  const schedule = page.getByRole('dialog', { name: '确认启用真实定时' });
  await expect(schedule).toContainText(weekend);
  await expect(schedule).toContainText(standard);
  await expect(schedule.getByTestId('confirmed-task')).toHaveCount(4);
  await expect(schedule.getByTestId('confirmed-task').filter({ hasText: '检查日常活跃度' })).toContainText('110');
  await expect(schedule).toContainText(invalidPath);
  await expect(schedule.getByTestId('execution-risk')).toContainText('消耗游戏资源');
  await schedule.getByRole('button', { name: '返回' }).click();
  await expect(page.getByTestId('group-link')).toContainText('未保存');
  await dashboard(page);
  await expect(page.getByTestId('group-clock')).toHaveText('定时关闭');
  await page.getByTestId('groups-nav').click();
  await page.getByTestId('save-group').click();
  await page.getByTestId('confirm-schedule').click();
  await saved(page);
  await expect(page.getByTestId('schedule-enabled')).toBeChecked();

  await page.getByTestId('plugins-nav').click();
  await page.getByTestId('profile-option').filter({ hasText: weekend }).click();
  await expect(page.getByTestId('profile-delete')).toBeDisabled();
  await rows.nth(1).getByTestId('task-select').click();
  await page.getByTestId('field-minimumScore').fill('120');
  await page.getByTestId('profile-save').click();
  await page.getByTestId('profile-confirm').click();
  await expect(page.getByTestId('profile-confirm')).toHaveCount(0);
  await dashboard(page);
  await capture('dashboard');
  await page.getByTestId('run-group').click();
  await expect(page.getByTestId('run-status')).toHaveCount(0);
  const confirmation = page.getByRole('dialog', { name: '确认真实运行' });
  const actual = nowDay === 6 ? weekend : standard;
  await expect(confirmation).toContainText(actual);
  await expect(confirmation).toContainText('检查后台画面');
  await expect(confirmation).toContainText(invalidPath);
  await expect(confirmation.getByTestId('confirmed-task')).toHaveCount(nowDay === 6 ? 3 : 1);
  await expect(confirmation).not.toContainText(nowDay === 6 ? standard : weekend);
  await capture('live-confirmation');
  await page.getByTestId('confirm-live').click();
  await expect(page.getByTestId('run-status')).toContainText('失败');
  await page.getByTestId('run-status').click();
  await expect(page.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  await expect(page.getByTestId('attempt-row')).toContainText('失败');
  await page.getByTestId('groups-nav').click();
  await page.getByTestId('schedule-enabled').uncheck();
  await dayButton(0,nowDay).click();
  await dayButton(1,nowDay).click();
  if (nowDay === 6) {
    await dayButton(0,7).click();
    await dayButton(1,7).click();
  }
  await page.getByTestId('save-group').click();
  await saved(page);
  await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
  await dashboard(page);
  await page.getByTestId('run-group').click();
  await expect(confirmation).toContainText(nowDay === 6 ? standard : weekend);
  await expect(confirmation).not.toContainText(actual);
  await confirmation.getByRole('button', { name: '返回' }).click();
  await expect(page.getByTestId('attempt-row')).toContainText(actual);
  await page.getByRole('button', {name:'已取消', exact:true}).click();
  await expect(page.locator('.summary')).toHaveCount(0);
  await page.getByRole('button', {name:'异常', exact:true}).click();
  await expect(page.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  await capture('live-history');
  await page.locator('.details').getByRole('button',{name:'游戏设置'}).click();
  await expect(page.getByTestId('field-gamePath')).toBeVisible();
  await expect(page.getByTestId('field-gamePath')).toHaveValue(invalidPath);
  await page.getByTestId('diagnose-game').click();
  await expect(page.getByTestId('diagnostic-result')).toContainText('Wuthering Waves.exe');
  await expect(page.getByTestId('run-status')).toHaveCount(1);
  await dashboard(page);
  await page.locator('.details').getByRole('button',{name:'查看任务表'}).click();
  await expect(page.getByTestId('profile-name')).toHaveValue(actual);
  await app.stop();

  const { page: restarted } = await launchLegacyDesktop(t, data);
  await openGame(restarted);
  await expect(restarted.getByTestId('profile-option')).toHaveText([weekend,standard]);
  await expect(restarted.getByTestId('profile-option')).toHaveCount(2);
  await restarted.getByTestId('profile-option').filter({ hasText: weekend }).click();
  await restarted.getByTestId('task-row').nth(1).getByTestId('task-select').click();
  await expect(restarted.getByTestId('field-minimumScore')).toHaveValue('120');
  await dashboard(restarted);
  await restarted.getByTestId('run-status').click();
  await expect(restarted.getByTestId('attempt-row')).toContainText(actual);
});

// 旧版编辑器建立显式探测行，当前插件由启动时的同源自动更新接管。
async function openUpgradedTable(t, data, first, name) {
  await first.stop();
  const { page } = await launchDesktop(t, data);
  const index = JSON.parse(await readFile(join(root, 'registry', 'index.json'), 'utf8'));
  const upgraded = index.plugins.find(plugin => plugin.id === legacyWuthering.id);
  await expect.poll(async () => {
    const entry = JSON.parse(await readFile(join(data, 'repository', 'installed', 'wuthering-waves.json'), 'utf8'));
    return entry.version;
  }, { timeout: 15_000 }).toBe(upgraded.version);
  await openGame(page);
  await expect(page.getByTestId('game-teams-tab')).toBeVisible({ timeout: 15_000 });
  await expect(page.getByTestId('profile-name')).toHaveValue(name);
  await expect(page.getByTestId('connect-only')).toBeChecked();
  return page;
}

// 只读实机验收需显式选择任务。
const windowAcceptanceTask = process.env.ONEMANAGER_ACCEPT_WINDOW;
if (windowTasks.includes(windowAcceptanceTask)) {
  test('鸣潮后台窗口实机验收', { timeout: 90_000 }, async (t) => {
    const local = join(root, '.local');
    await mkdir(local, { recursive: true });
    const data = await mkdtemp(join(local, 'accept-window-'));
    const first = await launchLegacyDesktop(t, data);
    await createTable(first.page, '只读验收');
    await expect(first.page.getByTestId('field-gamePath')).toHaveValue(/Wuthering Waves\.exe$/i);
    if (windowAcceptanceTask !== 'probe-window') {
      await addTask(first.page, windowAcceptanceTask);
    }
    await saveTable(first.page, '只读验收');
    const page = await openUpgradedTable(t, data, first, '只读验收');
    await newSchedule(page,'只读验收');
    await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
    await page.getByTestId('save-group').click();
    await saved(page);
    await dashboard(page);
    await page.getByTestId('run-group').click();
    await page.getByTestId('confirm-live').click();
    const status = page.getByTestId('run-status');
    await expect(status).toBeVisible();
    await expect(page.getByTestId('run-group')).toBeVisible({ timeout: 60000 });
    await status.click();
    await expect(page.getByTestId('attempt-row')).toHaveCount(1);
    if (await page.getByText('原始记录').count()) await page.getByText('原始记录').click();
    const result = page.getByTestId('attempt-message');
    console.log('运行记录', await result.innerText());
    await expect(page.getByTestId('attempt-row')).toContainText('成功');
    await expect(result).toContainText(/连续画面采集成功.+未发送输入/);
    if (windowAcceptanceTask === 'inspect-daily') await expect(result).toContainText(/日常活跃度 \d{1,3}$/);
    if (windowAcceptanceTask === 'review-rewards') await expect(result).toContainText(/本次未(点击|操作)/);
    if (process.env.ONEMANAGER_SCREENSHOTS) {
      await page.screenshot({ path: join(data, windowAcceptanceTask + '.png'), animations: 'disabled' });
    }
  });
}

test('空白桌面引导配置插件，任务组和真实运行记录重启后保留', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 90_000,
}, async (t) => {
  await access(executable).catch((error) => {
    throw new Error('请先运行 npm run build:desktop 生成调试版 OneManager。', { cause: error });
  });
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const dataDirectory = await mkdtemp(join(local, 'desktop-test-'));
  const first = await launchLegacyDesktop(t, dataDirectory);
  const page = first.page;
  const capture = async name => {
    if (process.env.ONEMANAGER_SCREENSHOTS) {
      await page.screenshot({ path: join(dataDirectory, name + '.png'), animations: 'disabled' });
    }
  };

  await expect(page.getByTestId('create-table-cta')).toBeVisible();
  await expect(page.getByTestId('group-link')).toHaveCount(0);
  await expect(page.getByTestId('profile-option')).toHaveCount(0);
  await page.getByTestId('groups-nav').click();
  await expect(page.getByRole('heading', { name: '还没有调度表' })).toBeVisible();
  await page.getByTestId('dashboard-nav').click();
  await page.getByTestId('create-table-cta').click();
  await expect(page.getByTestId('plugin-catalog')).toBeVisible();
  const table = '错误路径检查';
  await createTable(page, table, join(dataDirectory, 'invalid.exe'));
  await saveTable(page, table);
  await newSchedule(page, table);
  await expect(page.getByTestId('group-time')).toHaveValue('06:00');
  await expect(page.getByTestId('retry-value')).toHaveValue('0');
  await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
  await page.getByTestId('save-group').click();
  await saved(page);
  await expect(page.getByTestId('group-time')).toHaveValue('06:00');
  await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
  await expectGameOrder(page, ['wuthering-waves']);
  await capture('groups');
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('Emulation.setDeviceMetricsOverride', {
    width: 880, height: 640, deviceScaleFactor: 1, mobile: false,
  });
  await expect(page.getByTestId('game-row').first()).toBeVisible();
  expect(await page.locator('main').evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  await capture('compact');
  await cdp.send('Emulation.clearDeviceMetricsOverride');
  await cdp.detach();
  const groupName = '桌面测试组';
  const groupTime = new Date(Date.now() + 3_600_000).toTimeString().slice(0, 5);
  await newSchedule(page, table, groupName);
  await page.getByTestId('group-time').fill(groupTime);
  await page.getByTestId('retry-value').fill('1');
  await capture('editor');
  await page.getByTestId('save-group').click();
  await saved(page, groupName);
  await expectGameOrder(page, ['wuthering-waves']);
  await expect(page.getByTestId('group-profile').locator('option:checked')).toHaveText(table);
  await dashboard(page,groupName);
  await page.getByTestId('dashboard-select').selectOption({label:'鸣潮任务'});
  await expect(page.getByTestId('group-title')).toHaveText('鸣潮任务');
  await page.getByTestId('dashboard-select').selectOption({label:groupName});
  await page.getByTestId('run-group').click();
  await page.getByRole('dialog', { name: '确认真实运行' }).getByRole('button', { name: '返回' }).click();
  await expect(page.getByTestId('run-status')).toHaveCount(0);
  await page.getByTestId('run-group').click();
  await page.getByTestId('confirm-live').click();
  await expect(page.getByTestId('run-status')).toContainText('失败', { timeout: 25_000 });

  await page.getByTestId('run-status').click();
  await expect(page.getByTestId('attempt-row')).toHaveText([/鸣潮.*首次执行.*失败/s]);
  await expect(page.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  await capture('history');
  await page.getByTestId('pause-all').click();
  await expect(page.getByTestId('pause-all')).toHaveText('恢复调度');

  await first.stop();
  const restarted = await launchLegacyDesktop(t, dataDirectory);
  const reopened = restarted.page;
  await expect(reopened.getByTestId('pause-all')).toHaveText('恢复调度');
  await reopened.getByTestId('pause-all').click();
  await expect(reopened.getByTestId('pause-all')).toHaveText('全部停止');
  await reopened.getByTestId('run-status').click();
  await expect(reopened.getByTestId('attempt-row')).toHaveText([/鸣潮.*首次执行.*失败/s]);
  await expect(reopened.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  await reopened.getByTestId('groups-nav').click();
  await reopened.getByTestId('group-link').filter({ hasText: groupName }).click();
  await saved(reopened,groupName);
  await expect(reopened.getByTestId('group-time')).toHaveValue(groupTime);
  await expect(reopened.getByTestId('retry-value')).toHaveValue('1');
  await expectGameOrder(reopened, ['wuthering-waves']);
  await expect(reopened.getByTestId('group-profile').locator('option:checked')).toHaveText(table);
  await reopened.getByTestId('delete-schedule').click();
  await reopened.getByTestId('confirm-delete-schedule').click();
  await expect(reopened.getByTestId('group-link')).toHaveCount(1);
  await saved(reopened);
  await dashboard(reopened);
  await expect(reopened.getByTestId('attempt-row')).toHaveText([/鸣潮.*首次执行.*失败/s]);
});

test('旧版定时组关闭草稿跨页保存时保留最新任务表名称与路径', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 45_000,
}, async t => {
  const { DatabaseSync } = await import('node:sqlite');
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-legacy-'));
  const first = await launchLegacyDesktop(t, data);
  await createTable(first.page,'旧任务表',join(data,'invalid.exe'));
  await saveTable(first.page,'旧任务表');
  await first.stop();
  // 在隔离库中按 0.3.5 格式建立启用定时的旧组，不等待实际触发。
  const db = new DatabaseSync(join(data,'groups.sqlite3'));
  const name = '旧版定时';
  try {
    const profile = JSON.parse(db.prepare('SELECT data FROM profiles').get().data);
    profile.config.tasks.push({ id:'legacy', taskId:'auto-combat', params:{
      durationSeconds:30, sampleIntervalMs:500, useResonanceSkill:true, useLiberation:false,
    }});
    db.prepare('UPDATE profiles SET data=? WHERE id=?').run(JSON.stringify(profile),profile.id);
    const time = new Date(Date.now() + 3600_000).toTimeString().slice(0,5);
    const group = { id:'old', mode:'live', time, name, enabled:true, retries:0, items:[{
      gameId:profile.gameId, taskId:profile.taskId, profileName:profile.name, profileId:profile.id,
      config:profile.config, outcome:'success',
    }] };
    db.prepare('INSERT INTO groups(id,enabled,start_time,data) VALUES(?,1,?,?)').run(group.id,time,JSON.stringify(group));
  } finally {
    db.close();
  }
  // Simulate the first upgrade from the bundled manager with only its SQLite database.
  const upgraded = await mkdtemp(join(local, 'desktop-upgrade-'));
  await copyFile(join(data, 'groups.sqlite3'), join(upgraded, 'groups.sqlite3'));
  const {page} = await launchLegacyDesktop(t, upgraded);
  const id = key => page.getByTestId(key);
  const warning = /定时任务在安装前无法执行/;
  const dashboardWarning = page.getByRole('alert').filter({ hasText: warning });
  await expect(dashboardWarning).toContainText('鸣潮');
  await dashboardWarning.getByRole('button', { name: '去游戏中心' }).click();
  const install = page.getByRole('button', { name: '安装插件 鸣潮' });
  await expect(install).toBeEnabled();
  await expect(id('plugin-catalog')).not.toContainText(/配置已保留|定时任务在安装前无法执行/);
  await expect(id('catalog-reload')).toHaveCount(0);
  await expect(dashboardWarning).toHaveCount(0);
  await id('settings-nav').click();
  await expect(id('repository-plugin-row').filter({ hasText: '鸣潮' })).toBeVisible();
  await expect(id('repository-settings')).not.toContainText(warning);
  await id('plugins-nav').click();
  await install.click();
  await expect(id('plugin-wuthering-waves')).toHaveAccessibleName('进入 鸣潮');
  await id('groups-nav').click();
  await expect(id('schedule-enabled')).toBeChecked();
  await id('schedule-enabled').uncheck();
  await openGame(page);
  await id('task-row').filter({hasText:'自动战斗'}).getByTestId('task-select').click();
  await expect(id('field-rotateTeam')).not.toBeChecked();
  await expect(id('field-healerSlot')).toHaveValue('0');
  await expect(id('field-heavyAttackMs')).toHaveValue('0');
  await expect(id('field-healBelowPercent')).toHaveValue('40');
  await id('profile-name').fill('已更名');
  await id('profile-save').click();
  await id('profile-confirm').click();
  await expect(id('profile-option')).toHaveText('已更名');
  await id('game-settings-tab').click();
  const path = join(data,'new-invalid.exe');
  await id('field-gamePath').fill(path);
  await id('game-settings-save').click();
  await id('profile-confirm').click();
  await expect(page.getByTestId('game-settings').getByText('游戏设置已保存')).toBeVisible();
  await id('groups-nav').click();
  await expect(id('schedule-enabled')).not.toBeChecked();
  await id('save-group').click();
  await saved(page,name);
  await dashboard(page,name);
  await expect(id('group-clock')).toHaveText('定时关闭');
  await id('run-group').click();
  await expect(page.getByRole('dialog')).toContainText(path);
  await expect(page.getByRole('dialog')).toContainText('已更名');
  await expect(id('run-status')).toHaveCount(0);
});

test('预设只复制为草稿，停用保留数据，每天和周六可以组合执行', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 45_000,
}, async t => {
  const local = join(root, '.local');
  await mkdir(local, {recursive:true});
  const data = await mkdtemp(join(local, 'desktop-presets-'));
  const {page} = await launchLegacyDesktop(t, data);
  const id = key => page.getByTestId(key);
  await id('plugins-nav').click();
  await id('game-view-icons').click();
  await id('game-filter-installed').click();
  await expect(id('plugin-wuthering-waves')).toHaveCount(0);
  await id('game-filter-all').click();
  await expect(id('plugin-wuthering-waves')).toHaveAccessibleName('安装插件 鸣潮');
  await id('plugin-wuthering-waves').click();
  await openGame(page);
  await id('game-settings-tab').click();
  await id('field-gamePath').fill(join(data,'invalid.exe'));
  await id('game-settings-save').click();
  await expect(page.getByTestId('game-settings').getByText('游戏设置已保存')).toBeVisible();
  await id('game-tasks-tab').click();
  await id('profile-presets').click();
  await expect(id('preset-read-only')).toHaveAttribute('aria-pressed','true');
  await id('preset-combat').click();
  await expect(id('preset-copy')).toBeDisabled();
  await expect(page.getByRole('dialog')).toContainText('不领取挑战奖励');
  await id('preset-daily-simulation').click();
  await expect(id('preset-copy')).toBeDisabled();
  await expect(page.getByRole('dialog')).toContainText('40 波片');
  await id('preset-daily').click();
  await id('preset-copy').click();
  await expect(id('profile-option')).toHaveCount(0);
  await expect(id('task-row').nth(1)).toHaveAttribute('data-task-type','claim-daily');
  await saveTable(page,'日常');
  await id('profile-presets').click();
  await id('preset-weekly').click();
  await expect(id('preset-copy')).toBeDisabled();
  await id('preset-review').check();
  await id('preset-copy').click();
  await expect(id('task-row').last()).toHaveAttribute('data-task-type','weekly-garden');
  await saveTable(page,'周常');
  await expect(id('group-link')).toHaveCount(0);
  await newSchedule(page,'日常');
  await id('add-schedule-rule').click();
  const second = id('schedule-rule').nth(1);
  await second.getByTestId('group-profile').selectOption({ label:'日常' });
  await second.getByTestId('schedule-day-6').click();
  await expect(id('save-group')).toBeDisabled();
  await second.getByTestId('group-profile').selectOption({label:'周常'});
  await id('save-group').click();
  await saved(page);
  await id('schedule-enabled').check();
  await id('save-group').click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.locator('.plan').filter({hasText:'周六'}).locator('.games > li > b')).toHaveText(['鸣潮 · 日常','鸣潮 · 周常']);
  await expect(dialog.locator('.plan').filter({hasText:'周一'}).locator('.games > li > b')).toHaveText(['鸣潮 · 日常']);
  await dialog.getByRole('button',{name:'返回'}).click();
  await id('schedule-enabled').uncheck();
  await id('plugins-nav').click();
  await id('game-settings-tab').click();
  await id('game-disable').click();
  await id('profile-confirm').click();
  await expect(id('plugin-wuthering-waves')).toHaveAccessibleName('安装插件 鸣潮');
  await dashboard(page);
  await id('run-group').click();
  await expect(id('confirm-live')).toBeDisabled();
  await dialog.getByRole('button',{ name:'返回' }).click();
  await id('plugins-nav').click();
  await id('plugin-wuthering-waves').click();
  await openGame(page);
  await expect(id('profile-option')).toHaveText(['日常','周常']);
  await id('profile-presets').click();
  await id('preset-daily-rewards').click();
  await expect(id('preset-copy')).toBeDisabled();
  await id('preset-review').check();
  await id('preset-copy').click();
  await expect(id('task-row').filter({ hasText:'返回大世界' })).toHaveCount(3);
  await expect(id('task-row').filter({ hasText:'领取全部邮件附件' })).toHaveCount(1);
  await saveTable(page,'日常与福利');
  await expect(id('run-status')).toHaveCount(0);
});

test('多游戏任务组可按键盘和拖拽排序，并可取消运行和定位历史', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 45_000,
}, async (t) => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-multi-game-'));
  const { page } = await launchDesktop(t, data);
  const task = { id: 'window', name: '检查窗口', description: '', defaults: {} };
  const catalog = [['wuthering-waves', '鸣潮'], ['zenless-zone-zero', '绝区零']].map(([gameId, name]) => ({
    gameId, name, protocol: 1, taskId: task.id, version: '0.3.1', description: '', defaultConfig: {}, tasks: [task],
  }));
  const profiles = catalog.map(plugin => ({
    id: `profile-${plugin.gameId}`, name: `${plugin.name}检查`, gameId: plugin.gameId, taskId: task.id,
    config: {tasks:[{id:'a',taskId:task.id,params:{}},{id:'off',taskId:task.id,enabled:false,params:{}},{id:'b',taskId:task.id,params:{}}]},
  }));
  const items = profiles.map(profile => ({
    gameId: profile.gameId, profileId: profile.id, profileName: profile.name, taskId: profile.taskId, config: profile.config,
  }));
  const group = { id: 'group-sort', mode: 'live', name: '桌面测试组', time: '06:00', enabled: false, retries: 1, items };
  const nextGroup = { ...group, id: 'group-drag', name: '晨间任务组' };
  const time = Date.now();
  const initialRun = {
    id: 'run-retried', group: { ...group, items: [...items].reverse() }, mode: 'live', trigger: 'manual',
    status: 'failed', createdAt: time, finishedAt: time,
    attempts: [[items[1], 1, 'failed'], [items[1], 2, 'failed'], [items[0], 1, 'success']].map(([item, number, status]) => ({
      gameId: item.gameId, number, status, startedAt: time, finishedAt: time,
      steps: number === 2 ? [{id:'a',status:'unknown',message:'缺少领奖回执'}] : [],
    })),
  };
  // 仅在此隔离测试页面返回多游戏与进行中的 IPC 快照。
  await page.addInitScript(({ catalog, snapshot }) => {
    const fetchOriginal = window.fetch.bind(window);
    const calls = [];
    let catalogRevision = 0;
    window.testCommands = calls;
    window.fetch = async (input, options) => {
      const url = typeof input === 'string' ? new URL(input, location.href) : null;
      if (url?.hostname !== 'ipc.localhost') return fetchOriginal(input, options);
      const command = url.pathname.slice(1);
      const args = JSON.parse(options.body);
      let value;
      switch (command) {
        case 'snapshot':
          value = snapshot;
          break;
        case 'game_settings':
          value = catalog.map(({gameId}) => ({gameId, gamePath: '', launchOnDemand: false, paths: [], profileOrder: []}));
          break;
        case 'local_plugin_catalog':
        case 'plugin_catalog':
          value = { revision: ++catalogRevision, manifests: catalog, refreshFailed: false, status: { warnings: [], app: null, plugins: [] } };
          break;
        case 'save_group':
          value = args.group;
          snapshot.groups = snapshot.groups.map(group => group.id === value.id ? value : group);
          calls.push([command, args]);
          break;
        case 'run_group': {
          const group = args.confirmedSelection;
          const createdAt = Date.now();
          snapshot.runs.unshift({
            id: `run-${snapshot.runs.length}`, group, mode: 'live', trigger: 'manual', status: 'running', createdAt, finishedAt: null,
            attempts: [{ gameId: group.items[0].gameId, itemIndex: 0, number: 1, status: 'running', startedAt: createdAt, finishedAt: null,
              steps:[{id:'a',status:'success',message:'检查完成'},{id:'b',status:'running',message:'进行中'}] }],
          });
          calls.push([command, args]);
          value = null;
          break;
        }
        case 'cancel_run': {
          const run = snapshot.runs.find(run => run.id === args.id);
          run.status = 'cancelled';
          run.finishedAt = Date.now();
          Object.assign(run.attempts[0], { status: 'cancelled', finishedAt: run.finishedAt });
          run.attempts[0].steps[1].status = 'cancelled';
          calls.push([command, args]);
          value = null;
          break;
        }
        default:
          return fetchOriginal(input, options);
      }
      return new Response(JSON.stringify(value), { headers: { 'Content-Type': 'application/json', 'Tauri-Response': 'ok' } });
    };
  }, { catalog, snapshot: { groups: [group, nextGroup], runs: [initialRun], profiles } });
  await page.reload({ waitUntil: 'domcontentloaded' });

  await dashboard(page,group.name);
  await page.getByTestId('groups-nav').click();
  await expectGameOrder(page, ['wuthering-waves', 'zenless-zone-zero']);
  await page.getByTestId('game-row').nth(1).getByTestId('move-game').press('ArrowUp');
  const sorted = ['zenless-zone-zero', 'wuthering-waves'];
  await expectGameOrder(page, sorted);
  await page.getByTestId('save-group').click();
  await saved(page, group.name);
  await dashboard(page, group.name);
  await page.getByTestId('run-status').click();
  await expect(page.getByTestId('attempt-row')).toHaveText([/绝区零.*首次执行.*失败/s, /绝区零.*重试 1.*失败/s, /鸣潮.*成功/s]);
  await expect(page.getByTestId('review-needed')).toBeVisible();
  await expect(page.getByText(/请先在游戏内核对奖励或消耗/)).toBeVisible();
  await page.getByTestId('run-group').click();
  await page.getByTestId('confirm-live').click();
  const newest = page.getByTestId('run-status').first();
  await expect(newest).toContainText('执行中');
  await expect(page.getByTestId('live-message')).toContainText('检查窗口');
  await expect(page.getByTestId('live-detail')).toHaveText('进行中');
  await expect(page.locator('progress')).toHaveAttribute('max','4');
  await expect(page.locator('progress')).toHaveAttribute('value','1');
  await page.getByTestId('plugins-nav').click();
  await expect(page.locator('.live')).toContainText('绝区零检查');
  await page.locator('.live').click();
  await page.getByTestId('cancel-run').click();
  await expect(newest).toContainText('取消');
  await newest.click();
  await expect(page.getByTestId('report-step')).toHaveText([/已成功.*检查完成/s,/已取消/s]);
  await newest.click();

  await page.getByTestId('groups-nav').click();
  await page.getByTestId('group-link').filter({ hasText: nextGroup.name }).click();
  const rows = page.getByTestId('game-row');
  await rows.nth(0).getByTestId('move-game').dragTo(rows.nth(1));
  await expectGameOrder(page, sorted);
  await page.getByTestId('save-group').click();
  await saved(page,nextGroup.name);
  await dashboard(page,nextGroup.name);
  await page.getByTestId('run-group').click();
  await page.getByTestId('confirm-live').click();
  await expect(newest).toContainText('执行中');
  await page.getByTestId('groups-nav').click();
  await page.getByTestId('group-link').filter({ hasText: group.name }).click();
  await page.getByTestId('dashboard-nav').click();
  await page.getByTestId('run-status').nth(1).click();
  await expect(page.getByRole('button', { expanded: true })).toContainText(group.name);
  await expect(page.getByRole('button', { expanded: false }).filter({ hasText: nextGroup.name })).toBeVisible();
  await page.getByTestId('cancel-run').click();
  await expect(newest).toContainText('取消');
  await page.getByRole('button', { name: '已取消', exact:true }).click();
  await expect(page.getByTestId('run-status')).toHaveCount(2);

  const commands = await page.evaluate(() => window.testCommands);
  expect(commands.map(([command]) => command)).toEqual(['save_group', 'run_group', 'cancel_run', 'save_group', 'run_group', 'cancel_run']);
  for (const [command, args] of commands) {
    if (command !== 'run_group') continue;
    expect(args.confirmedGroup.mode).toBe('live');
    expect(args.confirmedSelection.items.map(item => item.gameId)).toEqual(sorted);
    expect(args.confirmedSelection.items[0]).not.toHaveProperty('outcome');
  }
});

test('按本地时钟自动启动，并在同一分钟内保持唯一', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 100_000,
}, async (t) => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-clock-'));
  const { page } = await launchLegacyDesktop(t, data);
  const table = '定时路径检查';
  const invalidPath = join(data, 'invalid.exe');
  await createTable(page, table, invalidPath);
  await saveTable(page, table);
  await newSchedule(page,table,'定时验证');
  // 等待真实的本地分钟边界，全程不改动系统时间。
  const due = (Math.floor((Date.now() + 10_000) / 60_000) + 1) * 60_000;
  await page.getByTestId('group-time').fill(new Date(due).toTimeString().slice(0, 5));
  await page.getByTestId('schedule-enabled').check();
  await page.getByTestId('save-group').click();
  const confirmation = page.getByRole('dialog', { name: '确认启用真实定时' });
  await expect(confirmation).toContainText(table);
  await expect(confirmation).toContainText(invalidPath);
  await confirmation.getByTestId('confirm-schedule').click();
  await saved(page,'定时验证');
  await expect(page.getByTestId('schedule-enabled')).toBeChecked();
  await dashboard(page,'定时验证');
  await expect(page.getByTestId('run-status')).toHaveCount(0);
  await expect(page.getByTestId('run-status')).toContainText('失败', { timeout: 75_000 });
  expect(Date.now()).toBeGreaterThanOrEqual(due);
  await page.getByTestId('run-status').click();
  await expect(page.locator('.details')).toContainText('定时真实运行');
  await expect(page.getByTestId('attempt-row')).toHaveText([/鸣潮.*失败/s]);
  await expect(page.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  const scheduledRuns = page.getByRole('button').filter({ hasText: '定时验证' }).filter({ hasText: '定时' }).filter({has:page.getByTestId('run-status')});
  await expect(scheduledRuns).toHaveCount(1);
  await delay(1_500);
  await expect(scheduledRuns).toHaveCount(1);
});

test('任务面板可复制和禁用任务，单表运行只执行确认内容且不创建调度', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 60_000,
}, async t => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-single-'));
  const first = await launchLegacyDesktop(t, data);
  let page = first.page;
  const id = name => page.getByTestId(name);
  const capture = async name => {
    if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({path: join(data, name + '.png'), animations: 'disabled'});
  };
  await createTable(page, '临时检查', join(data, 'invalid.exe'));
  await id('task-picker-open').click();
  await expect(id('task-picker')).toBeVisible();
  await capture('panel');
  await id('task-picker-search').fill('inspect-daily');
  await expect(id('task-picker-card')).toHaveCount(1);
  await expect(id('task-picker-card')).toHaveAttribute('data-task-type', 'inspect-daily');
  await expect(id('task-picker-card')).toContainText('只读取画面，无资源消耗');
  await expect(id('task-picker-card')).not.toContainText('实机状态');
  await id('task-picker-add').click();
  await id('field-minimumScore').fill('30');
  await id('task-copy').last().click();
  await expect(id('task-row')).toHaveCount(3);
  await expect(id('field-minimumScore')).toHaveValue('30');
  await id('field-minimumScore').fill('60');
  await id('task-select').nth(1).click();
  await expect(id('field-minimumScore')).toHaveValue('30');
  for (const index of [2, 1, 0]) await id('task-toggle').nth(index).click();
  await expect(id('profile-save')).toBeDisabled();
  await id('task-toggle').first().click();
  await saveTable(page, '临时检查');
  await id('game-settings-tab').click();
  await expect(id('launch-on-demand')).toBeChecked();
  await id('connect-only').check();
  await id('game-settings-save').click();
  await expect(id('game-settings').getByText('游戏设置已保存')).toBeVisible();
  await expect(id('game-settings-save')).toBeDisabled();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(id('connect-only')).toBeChecked();
  await id('launch-on-demand').check();
  await id('game-settings').getByRole('button', {name:'取消', exact:true}).click();
  await expect(id('connect-only')).toBeChecked();
  await id('launch-on-demand').check();
  await id('game-settings-save').click();
  const launchConfirmation = page.getByRole('dialog', { name: '确认保存游戏启动设置' });
  await expect(launchConfirmation).toContainText('若未打开，将尝试启动一次');
  await expect(launchConfirmation).not.toContainText('升级本地数据库');
  await id('profile-confirm').click();
  await expect(id('game-settings').getByText('游戏设置已保存')).toBeVisible();
  await capture('launch');
  await first.stop();
  page = (await launchLegacyDesktop(t, data)).page;
  await openGame(page);
  await expect(id('task-toggle').last()).toHaveAttribute('aria-checked','false');
  await id('task-select').last().click();
  await expect(id('field-minimumScore')).toHaveValue('60');
  await capture('table');
  await id('run-profile').click();
  await expect(id('confirmed-task')).toHaveCount(1);
  await expect(id('confirmed-task')).toContainText('检查后台画面');
  await expect(id('confirmed-launch')).toHaveCount(1);
  await expect(page.getByRole('dialog')).toContainText('invalid.exe');
  await id('confirm-live').click();
  await expect(id('run-status')).toContainText('失败');
  await id('run-status').click();
  await expect(id('attempt-message')).toContainText('Wuthering Waves.exe');
  await id('groups-nav').click();
  await expect(page.getByRole('heading', { name:'还没有调度表' })).toBeVisible();
  await id('plugins-nav').click();
  await id('profile-presets').click();
  await id('preset-login-daily').click();
  await id('preset-copy').click();
  await expect(id('field-durationSeconds')).toHaveValue('120');
  await expect.poll(() => id('task-row').evaluateAll(rows => rows.map(r => r.dataset.taskType)))
    .toEqual(['auto-login', 'claim-daily', 'review-rewards', 'return-world']);
  await saveTable(page, '登录与日常');
  await id('run-profile').click();
  const confirmation = page.getByRole('dialog', {name: '确认单表运行'});
  await expect(confirmation.getByTestId('confirmed-task')).toHaveCount(4);
  await expect(confirmation.getByTestId('confirmed-launch')).toHaveCount(1);
  await confirmation.getByRole('button', { name:'返回' }).click();
  await id('dashboard-nav').click();
  await expect(id('run-status')).toHaveCount(1);
});

test('鸣潮和绝区零分开配置，第一款路径错误时继续第二款', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 60_000,
}, async t => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-cross-game-'));
  const { page } = await launchLegacyDesktop(t, data);
  const id = key => page.getByTestId(key);
  await createTable(page, '鸣潮巡检', join(data, 'invalid-ww.exe'));
  await saveTable(page, '鸣潮巡检');
  await id('game-center-back').click();
  const card = id('plugin-zenless-zone-zero');
  await expect(card).toHaveAccessibleName('安装插件 绝区零');
  await card.click();
  await expect(card).toHaveAccessibleName('进入 绝区零', { timeout: 15_000 });
  await card.click();
  await id('game-settings-tab').click();
  await expect(id('plugin-version')).toHaveText('v' + zenless.version);
  await expect(id('launch-on-demand')).toBeChecked();
  await saveGamePath(page, join(data, 'invalid-zzz.exe'));
  await id('diagnose-game').click();
  await expect(id('diagnostic-result')).toContainText('ZenlessZoneZero.exe');
  await id('game-tasks-tab').click();
  await expect(id('profile-option')).toHaveCount(0);
  await id('profile-presets').click();
  await id('preset-daily').click();
  await expect(id('preset-copy')).toBeDisabled();
  await id('preset-review').check();
  await id('preset-copy').click();
  await expect(id('task-row')).toHaveCount(3);
  await expect(id('field-requireHandbook')).toBeChecked();
  await id('task-toggle').last().click();
  await expect(id('task-row').last()).toHaveAttribute('data-enabled','false');
  await id('task-toggle').last().click();
  await id('field-sampleIntervalMs').fill('299');
  await expect(id('profile-save')).toBeDisabled();
  await id('field-sampleIntervalMs').fill('600');
  if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({path:join(data,'zenless.png'),animations:'disabled'});
  await saveTable(page,'日常');
  await newSchedule(page, '鸣潮巡检', '双游戏');
  await id('add-schedule-game').click();
  await id('pick-zenless-zone-zero').click();
  await id('group-profile').last().selectOption({label:'日常'});
  await expectGameOrder(page, ['wuthering-waves','zenless-zone-zero']);
  await id('save-group').click();
  await saved(page,'双游戏');
  await dashboard(page,'双游戏');
  await id('run-group').click();
  const plan = page.getByRole('dialog');
  await expect(plan).toContainText('invalid-ww.exe');
  await expect(plan).toContainText('invalid-zzz.exe');
  await expect(plan).toContainText('领取活跃度奖励');
  await id('confirm-live').click();
  await expect(id('run-status')).toContainText('失败');
  await id('run-status').click();
  await expect(id('attempt-row')).toHaveText([/鸣潮.*失败/s,/绝区零.*失败/s]);
  await expect(id('attempt-message')).toHaveText([/Wuthering Waves\.exe/, /ZenlessZoneZero\.exe/]);
});

test('仓库设置校验应用内代理和来源，保存后按顺序刷新索引', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 45_000,
}, async t => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-repository-'));
  const { page } = await launchDesktop(t, data);
  const id = name => page.getByTestId(name);
  const proxy = id('repository-proxy');
  const sources = id('repository-source');
  const save = id('repository-settings-save');
  const warnings = id('repository-warning');
  const localVersion = JSON.parse(await readFile(join(root, 'package.json'), 'utf8')).version;
  const { app: officialRelease, plugins: officialPlugins } = JSON.parse(await readFile(join(root, 'registry', 'index.json'), 'utf8'));
  const first = 'test-owner/FirstRepo';
  const second = 'test-owner/SecondRepo';
  const official = 'azathrix/OneManager';
  const sourceValues = () => sources.evaluateAll(inputs => inputs.map(input => input.value));

  await id('settings-nav').click();
  await expect(id('repository-settings')).toBeVisible();
  await expect(id('repository-app-local')).toHaveText(localVersion);
  await expect(proxy).toBeEnabled();
  await expect(proxy).toHaveValue('');
  await expect(sources).toHaveCount(1);
  await expect(sources.first()).toHaveValue(official);
  await expect(sources.first()).not.toBeEditable();
  if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({path:join(data,'repository.png'),animations:'disabled'});
  await expect(id('repository-plugin-row').filter({ hasText: '鸣潮' })).toContainText(official);
  await expect(id('repository-plugin-row').filter({ hasText: '绝区零' })).toContainText(official);
  await expect(id('repository-app-version')).toHaveText(officialRelease.version);
  await expect(id('repository-app-notes')).toHaveText(officialRelease.notes);
  await expect(id('repository-download-manager')).toBeDisabled();

  await proxy.fill('http://user:password@127.0.0.1:7890');
  await expect(id('repository-settings')).toContainText('代理地址不能包含账号或密码');
  await expect(save).toBeDisabled();
  await proxy.fill('http://127.0.0.1:7890');
  await expect(save).toBeEnabled();
  const socks = 'socks5h://127.0.0.1:7890';
  await proxy.fill(socks);
  await expect(save).toBeEnabled();
  await id('repository-source-add').click();
  await sources.last().fill('https://example.test/repository');
  await expect(save).toBeDisabled();
  await sources.last().fill(first);
  await id('repository-source-add').click();
  await sources.last().fill(first.toLowerCase());
  await expect(id('repository-settings')).toContainText('请移除重复的仓库');
  await expect(save).toBeDisabled();
  await sources.last().fill(second);
  await save.click();
  await expect(warnings.filter({ hasText: first })).toBeVisible();
  await expect(warnings.filter({ hasText: second })).toBeVisible();

  await page.reload({ waitUntil: 'domcontentloaded' });
  await id('settings-nav').click();
  await expect(proxy).toHaveValue(socks);
  await expect.poll(sourceValues).toEqual([official, first, second]);
  await id('repository-source-remove').first().click();
  await proxy.fill('direct');
  await save.click();
  await expect(warnings.filter({ hasText: first })).toHaveCount(0);
  await expect(warnings.filter({ hasText: second })).toBeVisible();
  await id('repository-refresh').click();
  await expect(id('repository-refresh')).toBeEnabled();
  expect(JSON.parse(await readFile(join(data, 'repository', 'settings.json'), 'utf8')))
    .toEqual({ sources: [official, second], proxy: 'direct', updatePolicy: 'auto' });

  await id('plugins-nav').click();
  const reload = id('catalog-reload');
  await expect(reload).toHaveText('重新加载');
  await expect(id('plugin-catalog').locator('.catalog-heading').getByTestId('catalog-reload')).toBeVisible();
  await expect(id('plugin-catalog').getByRole('button', { name: /重新加载|重新检测插件/ })).toHaveCount(1);
  await expect(id('plugin-catalog')).not.toContainText(second);
  await expect(id('plugin-other-game')).toHaveCount(0);

  // Build distinct hashes for the third-party image cache with legal JPEG comment segments.
  const images = join(data, 'repository', 'images');
  await mkdir(images, { recursive: true });
  async function cacheJpeg(hash, label) {
    const original = await readFile(join(root, 'registry', hash + '.jpg'));
    const comment = Buffer.from(label, 'ascii');
    const header = Buffer.alloc(4);
    header.writeUInt16BE(0xfffe);
    header.writeUInt16BE(comment.length + 2, 2);
    const image = Buffer.concat([original.subarray(0, 2), header, comment, original.subarray(2)]);
    const digest = sha256(image);
    await writeFile(join(images, digest + '.jpg'), image, { flag: 'wx' });
    return digest;
  }
  const known = officialPlugins.find(plugin => plugin.id === 'wuthering-waves');
  const thirdParty = {
    id: 'other-game', name: '离线测试插件', version: '2.0.0', notes: '本地样本', sha256: 'a'.repeat(64),
    coverSha256: await cacheJpeg(known.coverSha256, 'test cover'),
    iconSha256: await cacheJpeg(known.iconSha256, 'test icon'),
  };
  const cachedIndex = join(data, 'repository', 'catalogs', sha256(second) + '.json');
  await writeFile(cachedIndex, JSON.stringify({ protocol: 1, plugins: [thirdParty] }), { flag: 'wx' });
  await reload.click();
  const cachedCard = id('plugin-other-game');
  await expect(cachedCard).toHaveAccessibleName('安装插件 离线测试插件');
  await expectCatalogJpeg(cachedCard.locator('.game-cover'), thirdParty.coverSha256);
  await id('game-view-icons').click();
  await expectCatalogJpeg(cachedCard.locator('.game-icon img'), thirdParty.iconSha256);

  // Cancel the trust prompt so the fixture never requires an executable package.
  await cachedCard.click();
  const trust = page.getByRole('dialog', {name:'确认第三方插件来源'});
  await expect(trust).toContainText(second);
  await expect(trust).toContainText('离线测试插件 v2.0.0');
  await trust.getByRole('button', {name:'取消'}).click();
  await expect(trust).toBeHidden();
  await expect(id('plugin-catalog')).not.toContainText('安装插件失败');

  await id('settings-nav').click();
  await expect(warnings.filter({ hasText: second })).toContainText('已使用上次索引');
  const renamed = { ...thirdParty, name: '已刷新的离线插件' };
  await writeFile(cachedIndex, JSON.stringify({ protocol: 1, plugins: [renamed] }));
  await id('plugins-nav').click();
  await expect(cachedCard).toHaveAccessibleName('安装插件 离线测试插件');
  await reload.click();
  await expect(cachedCard).toHaveAccessibleName('安装插件 已刷新的离线插件');
  await expect(reload).toHaveText('重新加载');
});

test('旧版仓库设置可升级，三种更新策略在重启后按设定检查和下载', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 75_000,
}, async t => {
  const data = await desktopData('desktop-update-policy');
  const repositoryDirectory = join(data, 'fixture-registry');
  const repository = join(data, 'repository');
  const configPath = join(repository, 'settings.json');
  const official = 'azathrix/OneManager';
  const legacy = { sources: [official], proxy: 'direct' };
  const cachedIndex = join(repository, 'catalogs', sha256(official) + '.json');
  const localVersion = JSON.parse(await readFile(join(root, 'package.json'), 'utf8')).version;
  const [major, minor, patch] = localVersion.split('.').map(Number);
  const versions = [1, 2, 3].map(offset => `${major}.${minor}.${patch + offset}`);
  const index = JSON.parse(await readFile(join(root, 'registry', 'index.json'), 'utf8'));
  const plugin = { ...index.plugins.find(entry => entry.id === legacyWuthering.id), iconSha256: undefined };
  const cover = plugin.coverSha256 + '.jpg';
  const cachedCover = join(repository, 'images', cover);
  await mkdir(repositoryDirectory);
  await mkdir(repository);
  await writeFile(configPath, JSON.stringify(legacy));

  const readIndex = async () => JSON.parse(await readFile(cachedIndex, 'utf8')).app.version;
  const updatePath = version => join(repository, 'updates', `onemanager-${version}.exe`);
  const payload = version => `不可执行的 OneManager 更新测试样本 ${version}`;
  async function publishRelease(version, plugins = []) {
    const app = { ...index.app, version, sha256: sha256(payload(version)), notes: `测试发布 ${version}` };
    // 仅提供用于校验和存储的文本，测试不执行重启或安装。
    await writeFile(join(repositoryDirectory, `onemanager-${version}.exe`), payload(version));
    await writeFile(join(repositoryDirectory, 'index.json'), JSON.stringify({ ...index, app, plugins }));
  }

  let desktop;
  let page;
  const id = name => page.getByTestId(name);
  const policy = () => id('repository-update-policy');
  const refresh = () => id('repository-refresh');
  const restart = () => id('manager-update-restart');
  async function start() {
    desktop = await launchDesktop(t, data, { repositoryDirectory });
    page = desktop.page;
    await id('settings-nav').click();
    await expect(policy()).toBeEnabled();
  }
  async function savePolicy(value) {
    await policy().selectOption(value);
    await id('repository-settings-save').click();
    await expect(id('repository-settings').getByText('仓库设置已保存。')).toBeVisible();
    await expect(refresh()).toBeEnabled();
    expect(JSON.parse(await readFile(configPath, 'utf8'))).toEqual({ ...legacy, updatePolicy: value });
  }

  const [automaticVersion, notifiedVersion, manualVersion] = versions;
  await publishRelease(automaticVersion);
  await start();
  await expect(policy()).toHaveValue('auto');
  await expect(id('repository-app-version')).toHaveText(automaticVersion);
  await expect(restart()).toBeEnabled();
  expect(await readFile(updatePath(automaticVersion), 'utf8')).toBe(payload(automaticVersion));
  expect(JSON.parse(await readFile(configPath, 'utf8'))).toEqual(legacy);
  await savePolicy('notify');
  const cachedManager = await page.evaluate(sha256 =>
    window.__TAURI_INTERNALS__.invoke('download_manager', {sha256}), sha256(payload(automaticVersion)));
  expect(cachedManager).toBe(updatePath(automaticVersion));
  await desktop.stop();

  await publishRelease(notifiedVersion, [plugin]);
  await start();
  await expect(policy()).toHaveValue('notify');
  await expect(id('repository-app-version')).toHaveText(notifiedVersion);
  await expect(id('manager-update-banner')).toContainText(notifiedVersion);
  await expect(id('repository-download-manager')).toBeEnabled();
  await expect(restart()).toBeHidden();
  await rejects(access(updatePath(notifiedVersion)), { code: 'ENOENT' });
  expect(await readIndex()).toBe(notifiedVersion);
  await savePolicy('manual');
  await desktop.stop();

  await publishRelease(manualVersion, [plugin]);
  await copyFile(join(root, 'registry', cover), join(repositoryDirectory, cover));
  await start();
  await expect(policy()).toHaveValue('manual');
  await expect(id('repository-app-version')).toHaveText(notifiedVersion);
  await expect(id('manager-update-banner')).toBeHidden();
  expect(await readIndex()).toBe(notifiedVersion);

  const { calls, artwork } = await traceCatalogRequests(page);
  await expect(id('repository-app-version')).toHaveText(notifiedVersion);
  await expect.poll(artwork).toEqual([true]);
  await rejects(access(cachedCover), { code: 'ENOENT' });
  await id('settings-nav').click();
  await expect(refresh()).toBeEnabled();
  await refresh().click();
  await expect(id('repository-app-version')).toHaveText(manualVersion);
  await expect(id('repository-download-manager')).toBeEnabled();
  expect(await calls()).toEqual(['local_plugin_catalog', false]);
  await expect.poll(artwork).toEqual([true, false]);
  await expect.poll(async () => access(cachedCover).then(() => true, () => false)).toBe(true);
  await rejects(access(updatePath(manualVersion)), { code: 'ENOENT' });
  await id('repository-download-manager').click();
  await expect(restart()).toBeEnabled();
  expect(await readFile(updatePath(manualVersion), 'utf8')).toBe(payload(manualVersion));
});

test('运行报告可取消删除、单条删除和清理当前筛选，重启后保留其余记录', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 45_000,
}, async t => {
  const { DatabaseSync } = await import('node:sqlite');
  const data = await desktopData('desktop-report-cleanup');
  const initial = await launchDesktop(t, data);
  await initial.stop();

  // 使用已结束的隔离数据库样本，避免运行真实游戏来构造多种结果。
  const reports = [
    { id: 'remove-one', name: '单条删除样本', status: 'failed' },
    { id: 'remove-filtered-a', name: '异常清理样本甲', status: 'failed' },
    { id: 'remove-filtered-b', name: '异常清理样本乙', status: 'interrupted' },
    { id: 'retain-cancelled', name: '保留取消样本', status: 'cancelled' },
  ];
  const db = new DatabaseSync(join(data, 'groups.sqlite3'));
  try {
    const insert = db.prepare('INSERT INTO runs(id, group_id, status, data) VALUES(?, ?, ?, ?)');
    for (const [index, { id, name, status }] of reports.entries()) {
      const group = { id: 'sample-' + id, name, mode: 'live', enabled: false, time: '06:00', retries: 0, items: [] };
      const createdAt = Date.now() - (index + 1) * 60_000;
      const report = { id, group, status, mode: 'live', trigger: 'manual', createdAt, finishedAt: createdAt + 1000, attempts: [] };
      insert.run(id, group.id, status, JSON.stringify(report));
    }
  } finally {
    db.close();
  }

  const desktop = await launchDesktop(t, data);
  const { page } = desktop;
  const id = name => page.getByTestId(name);
  const row = name => page.getByRole('button').filter({ hasText: name, has: id('run-status') });
  await expect(id('run-status')).toHaveCount(4);
  const single = row(reports[0].name);
  await single.click();
  await id('delete-report').click();
  await id('reports-cancel').click();
  await expect(single).toBeVisible();
  await expect(id('run-status')).toHaveCount(4);

  await id('delete-report').click();
  await id('reports-confirm').click();
  await expect(single).toHaveCount(0);
  await expect(id('run-status')).toHaveCount(3);

  await page.getByRole('button', { name: '异常', exact: true }).click();
  await expect(id('run-status')).toHaveCount(2);
  await id('clear-reports').click();
  await id('reports-confirm').click();
  await expect(id('run-status')).toHaveCount(0);
  await page.getByRole('button', { name: '全部', exact: true }).click();
  await expect(id('run-status')).toHaveCount(1);
  await expect(row(reports[3].name)).toBeVisible();

  await desktop.stop();
  const { page: reopened } = await launchDesktop(t, data);
  await expect(reopened.getByTestId('run-status')).toHaveText(['已取消']);
  await expect(reopened.getByRole('button').filter({ hasText: reports[3].name })).toBeVisible();
});

test('缺表游戏可加入定时草稿，手动队列独立保存顺序并生成报告', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 90_000,
}, async t => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-manual-queue-'));
  const { page } = await launchLegacyDesktop(t, data);
  const id = name => page.getByTestId(name);
  const standard = '鸣潮巡检一';
  const later = '鸣潮巡检二';
  const removed = '鸣潮临时表';
  const zen = '绝区零巡检';
  const scheduled = '固定定时安排';
  const wwPath = join(data, 'invalid-manual-ww.exe');
  const zenPath = join(data, 'invalid-manual-zzz.exe');
  const time = new Date(Date.now() + 2 * 3_600_000).toTimeString().slice(0, 5);

  await createTable(page, standard, wwPath);
  await saveTable(page, standard);
  for (const name of [later, removed]) {
    await id('profile-copy').click();
    await id('profile-name').fill(name);
    await saveTable(page, name);
  }
  await id('game-center-back').click();
  const zenCard = id('plugin-zenless-zone-zero');
  await expect(zenCard).toHaveAccessibleName('安装插件 绝区零');
  await zenCard.click();
  await expect(zenCard).toHaveAccessibleName('进入 绝区零', { timeout: 15_000 });
  await zenCard.click();
  await id('game-settings-tab').click();
  await expect(id('launch-on-demand')).toBeChecked();
  await saveGamePath(page, zenPath);
  await expect(id('profile-option')).toHaveCount(0);

  await id('groups-nav').click();
  await id('new-schedule').click();
  await id('group-name').fill(scheduled);
  await id('group-time').fill(time);
  await id('add-schedule-game').click();
  const emptyGame = id('pick-zenless-zone-zero');
  await expect(emptyGame).toContainText('暂无任务表');
  await expect(emptyGame).toBeEnabled();
  await emptyGame.click();
  await expectGameOrder(page, ['zenless-zone-zero']);
  await expect(id('schedule-no-tables')).toBeVisible();
  await expect(id('save-group')).toBeDisabled();
  await id('schedule-create-table').click();
  await expect(id('plugins-nav')).toHaveAttribute('aria-current', 'page');
  await expect(id('game-tasks')).toBeVisible();
  await expect(id('game-tasks-tab')).toHaveAttribute('aria-current', 'page');
  await id('profile-name').fill(zen);
  await addTask(page, 'check-window');
  await saveTable(page, zen);

  await id('groups-nav').click();
  await expect(id('group-name')).toHaveValue(scheduled);
  await expect(id('group-time')).toHaveValue(time);
  await expectGameOrder(page, ['zenless-zone-zero']);
  await expect(id('schedule-no-tables')).toHaveCount(0);
  await id('add-schedule-rule').click();
  await id('group-profile').selectOption({ label: zen });
  await id('schedule-every-day').click();
  await id('schedule-enabled').check();
  await id('save-group').click();
  await id('confirm-schedule').click();
  await saved(page, scheduled);

  await dashboard(page, scheduled);
  const choice = name => id('manual-profile').and(page.getByRole('checkbox', { name, exact: true }));
  const rows = id('manual-queue-row');
  const queueGame = gameId => id('manual-queue-game').and(page.locator(`[data-game-id="${gameId}"]`));
  const row = name => rows.filter({ hasText: name });
  await expect(id('run-manual')).toBeDisabled();
  for (const name of [standard, zen, later, removed]) await choice(name).check();
  await expect(rows).toHaveText([standard, later, removed, zen]);
  await row(later).getByTestId('manual-row-up').click();
  await queueGame('zenless-zone-zero').getByTestId('manual-game-up').click();
  await expect(rows).toHaveText([zen, later, standard, removed]);
  await row(removed).getByTestId('manual-row-remove').click();
  await expect(choice(removed)).not.toBeChecked();
  await expect(rows).toHaveText([zen, later, standard]);

  await choice(removed).check();
  await id('plugins-nav').click();
  await id('game-center-back').click();
  await openGame(page);
  const retiredTable = id('profile-option').filter({ hasText: removed });
  await retiredTable.click();
  await id('profile-delete').click();
  await id('profile-confirm').click();
  await expect(retiredTable).toHaveCount(0);
  await page.reload({ waitUntil: 'domcontentloaded' });
  await dashboard(page, scheduled);
  await expect(rows).toHaveCount(4);
  await expect(id('manual-queue-stale')).toBeVisible();
  await expect(id('run-manual')).toBeDisabled();
  await row('任务表已删除').getByTestId('manual-row-remove').click();
  await expect(rows).toHaveText([zen, later, standard]);
  await expect(id('manual-queue-stale')).toHaveCount(0);

  if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({path:join(data,'manual.png'),animations:'disabled'});
  await id('run-manual').click();
  const confirmation = page.getByRole('dialog', { name: '确认手动调度' });
  const planOrder = ['绝区零 · ' + zen, '鸣潮 · ' + later, '鸣潮 · ' + standard];
  await expect(confirmation.locator('.games > li > b')).toHaveText(planOrder);
  await expect(confirmation.getByTestId('confirmed-launch')).toHaveCount(2);
  await expect(confirmation).toContainText(zenPath);
  await expect(confirmation).toContainText(wwPath);
  await expect(id('run-status')).toHaveCount(0);
  await confirmation.getByRole('button', { name: '返回' }).click();
  await expect(id('run-status')).toHaveCount(0);
  await id('run-manual').click();
  await confirmation.getByTestId('confirm-live').click();
  await expect(id('run-status')).toContainText('失败', { timeout: 25_000 });
  await id('run-status').click();
  const report = page.locator('.details');
  await expect(report).toContainText('手动真实运行');
  await expect(report).toContainText('3 张任务表');
  // Invalid paths are non-retryable. The next game still runs, but further tables
  // of the same failed game must be reported separately without being started.
  await expect(id('attempt-row').locator('.task-name')).toHaveText([/绝区零巡检/, /鸣潮巡检二/]);
  await expect(id('queue-result')).toHaveText(['鸣潮 · 鸣潮巡检一 · 未执行']);
  await report.getByText('查看当次任务表和参数').click();
  await expect(report.locator('.games > li > b')).toHaveText(planOrder);

  await id('groups-nav').click();
  await expect(id('group-link')).toHaveCount(1);
  await saved(page, scheduled);
  await expect(id('schedule-enabled')).toBeChecked();
  await expect(id('group-time')).toHaveValue(time);
  await expectGameOrder(page, ['zenless-zone-zero']);
  await expect(id('group-profile').locator('option:checked')).toHaveText(zen);
  for (let day = 1; day <= 7; day++) await expect(id('schedule-day-' + day)).toHaveAttribute('aria-pressed', 'true');
});

test('鸣潮常规任务参数可保存，账号卡独立且运行前可核对', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 75_000,
}, async t => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-tasks-'));
  const app = await launchLegacyDesktop(t, data);
  const page = app.page;
  const name = '插件配置验证';
  await createTable(page, name, join(data,'invalid.exe'));
  const save = page.getByTestId('profile-save');
  const caption = { 'farm-echo': ['boss','测试首领'], 'nightmare-nest': ['nestNames','甲地，乙地'],
    'claim-mail': ['mailSubject','测试附件'], 'use-daily-echo-box': ['boxName','测试声骸箱'] };
  for (const task of legacyWutheringTasks.slice(1)) {
    await addTask(page, task.id);
    if (caption[task.id]) {
      const [key, text] = caption[task.id];
      await expect(save).toBeDisabled();
      await page.getByTestId('field-' + key).fill(text);
    }
    if (task.id === 'claim-daily') {
      if (process.env.ONEMANAGER_SCREENSHOTS) {
        await page.getByTestId('field-claimGoals').scrollIntoViewIfNeeded();
        await page.screenshot({ path: join(data, 'daily-task.png'), animations: 'disabled' });
      }
      await page.getByTestId('field-claimGoals').uncheck();
      await page.getByTestId('field-claimMilestones').uncheck();
      await expect(save).toBeDisabled();
      await page.getByTestId('field-claimMilestones').check();
    }
    if (task.id === 'auto-combat') {
      await page.getByTestId('field-heavyAttackMs').fill('199');
      await expect(save).toBeDisabled();
      await page.getByTestId('field-heavyAttackMs').fill('450');
      const team = page.getByTestId('field-teamCharacters');
      await team.fill('通用，未知');
      await expect(save).toBeDisabled();
      await page.getByTestId('fill-team').click();
      await expect(team).toHaveValue('安可，维里奈，散华');
      await expect(page.getByTestId('field-healerSlot')).toHaveValue('2');
      await expect(page.getByTestId('field-rotateTeam')).not.toBeChecked();
      await expect(save).toBeEnabled();
      await team.fill('通用，通用，白芷');
      await page.getByTestId('field-rotateTeam').check();
      await page.getByTestId('field-healerSlot').fill('3');
      await page.getByTestId('field-healBelowPercent').fill('100');
      await expect(save).toBeDisabled();
      await page.getByTestId('field-healBelowPercent').fill('35');
    }
    if (['farm-echo', 'nightmare-nest'].includes(task.id)) {
      const approach = page.getByTestId('field-approachTarget');
      await expect(approach).not.toBeChecked();
      await approach.check();
      await expect(save).toBeDisabled();
      await page.getByTestId('fill-route').click();
      await expect(save).toBeEnabled();
      if (task.id === 'farm-echo') {
        await expect(page.getByTestId('field-boss')).toHaveValue('无冠者');
        await expect(page.getByTestId('field-travelMode')).toHaveValue('讨伐强敌');
        await page.getByTestId('field-bossLevel').fill('80');
        await expect(save).toBeDisabled();
        await page.getByTestId('field-bossLevel').fill('0');
      } else {
        await expect(page.getByTestId('field-nestNames')).toHaveValue('三王峰梦魇聚落');
      }
    }
    if (task.id === 'enhance-echoes') {
      await expect(page.getByTestId('field-discardRejected')).not.toBeChecked();
      await page.getByTestId('field-maxEchoes').fill('11');
      await expect(save).toBeDisabled();
      await page.getByTestId('field-maxEchoes').fill('2');
      await page.getByTestId('field-lockPassing').check();
    }
    if (task.id === 'tacet') {
      await expect(page.getByTestId('field-approachTarget')).not.toBeChecked();
      await page.getByTestId('field-approachTarget').check();
      await expect(page.getByTestId('field-guideIndex')).toBeVisible();
      await page.getByTestId('combat-options').click();
      await page.getByTestId('fill-team').click();
      await expect(page.getByTestId('combat-teamCharacters')).toHaveValue('安可，维里奈，散华');
      await page.getByTestId('combat-rotateTeam').check();
      await page.getByTestId('combat-teamCharacters').fill('通用，白芷，通用');
      await page.getByTestId('combat-heavyAttackMs').fill('1501');
      await expect(save).toBeDisabled();
      await page.getByTestId('combat-heavyAttackMs').fill('600');
      await page.getByTestId('field-waveplateLimit').fill('40');
      await expect(save).toBeDisabled();
      await page.getByTestId('field-waveplateLimit').fill('120');
    }
    if (task.id === 'multi-account-daily') {
      await expect(save).toBeDisabled();
      await page.getByTestId('add-card').click();
      const first = page.getByTestId('account-card').first();
      await first.getByTestId('login-hint').fill('138****1234');
      await first.getByTestId('uid-suffix').fill('123456');
      await first.getByTestId('use-shared').uncheck();
      await first.locator('summary').click();
      for (const blocked of ['multi-account-daily','claim-mail','claim-monthly-card','auto-login','merge-discarded-echoes']) {
        await expect(first.locator('option[value="' + blocked + '"]')).toHaveCount(0);
      }
      await first.getByTestId('task-add').click();
      await expect(first.getByTestId('task-row')).toHaveCount(1);
      await page.getByTestId('add-card').click();
      const next = page.getByTestId('account-card').nth(1);
      await next.getByTestId('login-hint').fill('139****5678');
      await next.getByTestId('uid-suffix').fill('123456');
      await expect(save).toBeDisabled();
      await next.getByTestId('uid-suffix').fill('654321');
      await expect(next.getByTestId('use-shared')).toBeChecked();
      if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({ path: join(data,'accounts.png') });
    }
    await expect(save, task.id).toBeEnabled();
  }
  await saveTable(page, name);
  await app.stop();
  const { page: reopened, stop: closeLegacy } = await launchLegacyDesktop(t, data);
  await openGame(reopened);
  await reopened.getByTestId('profile-option').filter({ hasText: name }).click();
  await expect(reopened.getByTestId('task-row')).toHaveCount(legacyWutheringTasks.length);
  await reopened.getByTestId('task-row').filter({ hasText: '自动战斗' }).getByTestId('task-select').click();
  await expect(reopened.getByTestId('field-heavyAttackMs')).toHaveValue('450');
  await expect(reopened.getByTestId('field-teamCharacters')).toHaveValue('通用，通用，白芷');
  await expect(reopened.getByTestId('field-healBelowPercent')).toHaveValue('35');
  await reopened.getByTestId('task-row').filter({ hasText: '刷取 4C 声骸' }).getByTestId('task-select').click();
  await expect(reopened.getByTestId('field-approachTarget')).toBeChecked();
  await expect(reopened.getByTestId('field-boss')).toHaveValue('无冠者');
  await reopened.getByTestId('task-row').filter({ hasText: '无音区' }).getByTestId('task-select').click();
  await expect(reopened.getByTestId('field-approachTarget')).toBeChecked();
  await reopened.getByTestId('combat-options').click();
  await expect(reopened.getByTestId('combat-rotateTeam')).toBeChecked();
  await expect(reopened.getByTestId('combat-heavyAttackMs')).toHaveValue('600');
  await reopened.getByTestId('task-row').filter({ hasText: '领取日常奖励' }).getByTestId('task-select').click();
  await expect(reopened.getByTestId('field-claimGoals')).not.toBeChecked();
  await expect(reopened.getByTestId('field-claimMilestones')).toBeChecked();
  await newSchedule(reopened,name);
  await expect(reopened.getByTestId('schedule-enabled')).not.toBeChecked();
  await reopened.getByTestId('save-group').click();
  await saved(reopened);
  await dashboard(reopened);
  await reopened.getByTestId('run-group').click();
  const plan = reopened.getByRole('dialog');
  await expect(plan.getByTestId('confirmed-task')).toHaveCount(legacyWutheringTasks.length);
  await expect(plan).toContainText('UID 尾号 654321');
  await expect(plan).toContainText('波片总上限');
  await expect(plan).not.toContainText('138****');
  await expect(reopened.getByTestId('run-status')).toHaveCount(0);
  await closeLegacy();
  const receipt = JSON.parse(await readFile(join(data,'repository','installed','wuthering-waves.json'), 'utf8'));
  await writeFile(join(data,'repository','packages',receipt.id,receipt.sha256,receipt.uiSha256+'.js'), 'broken');
  const {page: recovery} = await launchLegacyDesktop(t, data);
  await dashboard(recovery);
  await recovery.getByTestId('run-group').click();
  const generic = recovery.getByRole('dialog');
  await expect(generic.getByTestId('confirmed-task')).toHaveCount(legacyWutheringTasks.length);
  await expect(generic).not.toContainText('138****');
  await expect(generic).not.toContainText('loginHint');
});

// Explicit opt-in only. This path cannot select a different plugin or spend resources.
if (process.env.ONEMANAGER_ACCEPT_DAILY === 'claim-daily') {
  test('鸣潮已达成日常奖励实机验收', { timeout: 90_000 }, async t => {
    const local = join(root, '.local');
    await mkdir(local, { recursive: true });
    const data = await mkdtemp(join(local, 'accept-daily-'));
    const first = await launchLegacyDesktop(t, data);
    await createTable(first.page, '每日领奖');
    await addTask(first.page, 'claim-daily');
    await saveTable(first.page, '每日领奖');
    const page = await openUpgradedTable(t, data, first, '每日领奖');
    await page.getByTestId('task-select').last().click();
    await expect(page.getByTestId('field-claimGoals')).toBeChecked();
    await expect(page.getByTestId('field-claimMilestones')).toBeChecked();
    await newSchedule(page,'每日领奖');
    await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
    await page.getByTestId('save-group').click();
    await saved(page);
    await dashboard(page);
    await page.getByTestId('run-group').click();
    const plan = page.getByRole('dialog');
    await expect(plan.getByTestId('confirmed-task').locator('strong')).toHaveText(['检查后台画面','领取日常奖励']);
    await plan.getByTestId('confirm-live').click();
    await expect(page.getByTestId('run-status')).toBeVisible();
    await expect(page.getByTestId('run-group')).toBeVisible({ timeout: 60000 });
    await page.getByTestId('run-status').click();
    await expect(page.getByTestId('attempt-row')).toHaveCount(1);
    if (await page.getByText('原始记录').count()) await page.getByText('原始记录').click();
    const result = page.getByTestId('attempt-message');
    console.log(await result.innerText());
    await expect(page.getByTestId('attempt-row')).toContainText('成功');
    await expect(result).toContainText(/活跃度 \d+ · 本次已核实领取 \d+ 次 · (已达成的 \d 档奖励均已领取|尚未达到首档奖励)/);
    if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({ path: join(data, 'daily-result.png'), animations: 'disabled' });
  });
}

registerLuaPackTests({ root, expect, desktopData, launchDesktop, addTask, saveTable });
registerZenlessTests({ expect, desktopData, launchDesktop, saveGamePath, addTask, saveTable });
registerWutheringDesktopTests({
  root, expect, desktopData, launchDesktop, launchLegacyDesktop, openUpgradedTable, installWuthering, openGame, saveGamePath,
  addTask, saveTable, newSchedule, saved, dashboard,
});
