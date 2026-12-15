import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { access, mkdir, mkdtemp, readFile } from 'node:fs/promises';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { test } from 'node:test';
import { setTimeout as delay } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { expect as playwrightExpect } from 'playwright/test';

const root = fileURLToPath(new URL('../', import.meta.url));
const executable = join(root, 'src-tauri', 'target', 'debug', 'onemanager.exe');
const expect = playwrightExpect.configure({ timeout: 5_000 });
const windowTasks = ['probe-window', 'inspect-daily', 'review-rewards'];
const wuthering = JSON.parse(await readFile(new URL('../src-tauri/src/plugins/wuthering.json', import.meta.url), 'utf8'));

async function findLocalPort() {
  const server = createServer().listen(0, '127.0.0.1');
  await once(server, 'listening');
  const { port } = server.address();
  await new Promise((resolve, reject) => {
    server.close((error) => (error ? reject(error) : resolve()));
  });
  return port;
}

async function launchDesktop(t, dataDirectory) {
  const webviewDirectory = await mkdtemp(join(dataDirectory, 'webview-'));
  const port = await findLocalPort();
  const child = spawn(executable, [], {
    cwd: root,
    windowsHide: true,
    stdio: 'ignore',
    env: {
      ...process.env,
      ONEMANAGER_DEV_DATA_DIR: dataDirectory,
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

async function expectGameOrder(page, ids) {
  const rows = page.getByTestId('game-row');
  await expect.poll(() => rows.evaluateAll((elements) =>
    elements.map((element) => element.dataset.gameId),
  )).toEqual(ids);
}

async function createTable(page, name) {
  await page.getByTestId('plugins-nav').click();
  await page.getByTestId('profile-new').click();
  await page.getByTestId('profile-name').fill(name);
  await expect.poll(() => page.getByTestId('task-type-to-add').locator('option').evaluateAll(options =>
    options.map(option => [option.value, option.closest('optgroup')?.label]),
  )).toEqual(wuthering.tasks.map(task => [task.id, task.category]));
  await expect(page.getByTestId('task-row')).toHaveCount(1);
  await expect(page.getByTestId('task-row')).toHaveAttribute('data-task-type', 'probe-window');
}

async function addTask(page, type) {
  await page.getByTestId('task-type-to-add').selectOption(type);
  await page.getByTestId('task-add').click();
}

async function saveTable(page, name) {
  await page.getByTestId('profile-save').click();
  await expect(page.getByTestId('profile-option').filter({ hasText: name })).toHaveAttribute('aria-current', 'true');
  await expect(page.getByTestId('create-live')).toBeEnabled();
}

test('真实插件只在确认后执行，任务表独立保存并按星期切换', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 60_000,
}, async (t) => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-plugin-'));
  const app = await launchDesktop(t, data);
  const { page } = app;
  const capture = async name => {
    if (process.env.ONEMANAGER_SCREENSHOTS) {
      await page.screenshot({ path: join(data, name + '.png'), animations: 'disabled' });
    }
  };
  const standard = '日常巡检';
  const weekend = '周六特别安排';
  const rows = page.getByTestId('task-row');
  await createTable(page, standard);
  await expect(page.getByTestId('field-requireDailyPage')).not.toBeChecked();
  const invalidPath = join(data, 'invalid.exe');
  await page.getByTestId('field-gamePath').fill(invalidPath);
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
  await rows.nth(2).getByTestId('task-move-up').click();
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
  await page.getByTestId('create-live').click();
  await expect(page.getByTestId('retry-value')).toHaveValue('0');
  await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
  const nowDay = new Date().getDay() || 7;
  await page.getByTestId('override-6').selectOption({ label: weekend });
  await page.getByTestId('group-profile').selectOption({ label: weekend });
  await page.getByTestId('group-profile').selectOption({ label: standard });
  await expect(page.getByTestId('override-6').locator('option:checked')).toHaveText(weekend);
  await expect(page.getByTestId('override-7')).toHaveValue('');
  await page.getByTestId('group-time').fill(new Date(Date.now() + 3600_000).toTimeString().slice(0, 5));
  await capture('live-editor');
  await page.getByTestId('save-group').click();
  await expect(page.getByTestId('group-title')).toHaveText('鸣潮任务');
  for (let day = 1; day <= 7; day++) {
    await expect(page.getByTestId('day-' + day)).toContainText(day === 6 ? weekend : standard);
  }
  await capture('live-group');
  await page.getByTestId('group-enabled').click();
  const schedule = page.getByRole('dialog', { name: '确认启用真实定时' });
  await expect(schedule).toContainText(weekend);
  await expect(schedule).toContainText(standard);
  await expect(schedule.getByTestId('confirmed-task')).toHaveCount(4);
  await expect(schedule.getByTestId('confirmed-task').filter({ hasText: '检查日常活跃度' })).toContainText('110');
  await expect(schedule).toContainText(invalidPath);
  await expect(schedule.getByTestId('execution-risk')).toContainText('消耗游戏资源');
  await schedule.getByRole('button', { name: '返回' }).click();
  await expect(page.getByTestId('group-enabled')).toHaveAttribute('aria-checked','false');
  await page.getByTestId('group-enabled').click();
  await page.getByTestId('confirm-schedule').click();
  await expect(page.getByTestId('group-enabled')).toHaveAttribute('aria-checked','true');

  await page.getByTestId('plugins-nav').click();
  await page.getByTestId('profile-option').filter({ hasText: weekend }).click();
  await expect(page.getByTestId('profile-delete')).toBeDisabled();
  await rows.nth(1).getByTestId('task-select').click();
  await page.getByTestId('field-minimumScore').fill('120');
  await page.getByTestId('profile-save').click();
  await page.getByTestId('profile-confirm').click();
  await expect(page.getByTestId('profile-confirm')).toHaveCount(0);
  await page.getByTestId('groups-nav').click();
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
  await expect(page.getByTestId('live-message')).toContainText('Wuthering Waves.exe');
  await expect(page.getByTestId('queue-result')).toContainText('失败');
  await page.getByTestId('group-enabled').click();
  await expect(page.getByTestId('group-enabled')).toHaveAttribute('aria-checked','false');
  await page.getByRole('button', { name: '编辑分组', exact: true }).click();
  await page.getByTestId('override-' + nowDay).selectOption(nowDay === 6 ? '' : { label: weekend });
  await page.getByTestId('save-group').click();
  await expect(page.getByTestId('queue-result')).toHaveText('未执行');
  await expect(page.getByTestId('live-message')).toContainText(actual);
  await page.getByTestId('run-status').click();
  await expect(page.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  await capture('live-history');
  await app.stop();

  const { page: restarted } = await launchDesktop(t, data);
  await restarted.getByTestId('plugins-nav').click();
  await expect(restarted.getByTestId('profile-option')).toHaveCount(2);
  await restarted.getByTestId('profile-option').filter({ hasText: weekend }).click();
  await restarted.getByTestId('task-row').nth(1).getByTestId('task-select').click();
  await expect(restarted.getByTestId('field-minimumScore')).toHaveValue('120');
  await restarted.getByTestId('history-nav').click();
  await expect(restarted.getByTestId('attempt-row')).toContainText(actual);
});

// 只读实机验收需显式选择任务。
const windowAcceptanceTask = process.env.ONEMANAGER_ACCEPT_WINDOW;
if (windowTasks.includes(windowAcceptanceTask)) {
  test('鸣潮后台窗口实机验收', { timeout: 90_000 }, async (t) => {
    const local = join(root, '.local');
    await mkdir(local, { recursive: true });
    const data = await mkdtemp(join(local, 'accept-window-'));
    const { page } = await launchDesktop(t, data);
    await createTable(page, '只读验收');
    await expect(page.getByTestId('field-gamePath')).toHaveValue(/Wuthering Waves\.exe$/i);
    if (windowAcceptanceTask !== 'probe-window') {
      await addTask(page, windowAcceptanceTask);
    }
    await saveTable(page, '只读验收');
    await page.getByTestId('create-live').click();
    await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
    await page.getByTestId('save-group').click();
    await expect(page.getByTestId('group-title')).toHaveText('鸣潮任务');
    await page.getByTestId('run-group').click();
    await page.getByTestId('confirm-live').click();
    const status = page.getByTestId('run-status');
    await expect(status).toBeVisible();
    await expect(page.getByTestId('run-group')).toBeVisible({ timeout: 60000 });
    await status.click();
    await expect(page.getByTestId('attempt-row')).toHaveCount(1);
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
  const first = await launchDesktop(t, dataDirectory);
  const page = first.page;
  const capture = async name => {
    if (process.env.ONEMANAGER_SCREENSHOTS) {
      await page.screenshot({ path: join(dataDirectory, name + '.png'), animations: 'disabled' });
    }
  };

  await expect(page.getByTestId('plugin-catalog')).toBeVisible();
  await expect(page.getByTestId('group-link')).toHaveCount(0);
  await expect(page.getByTestId('profile-option')).toHaveCount(0);
  await page.getByTestId('groups-nav').click();
  await expect(page.getByRole('heading', { name: '还没有任务组' })).toBeVisible();
  await page.getByTestId('create-table-cta').click();
  await expect(page.getByTestId('profile-new')).toBeVisible();
  const table = '错误路径检查';
  await createTable(page, table);
  await page.getByTestId('field-gamePath').fill(join(dataDirectory, 'invalid.exe'));
  await saveTable(page, table);
  await page.getByTestId('create-live').click();
  await expect(page.getByTestId('group-time')).toHaveValue('06:00');
  await expect(page.getByTestId('retry-value')).toHaveValue('0');
  await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
  await page.getByTestId('save-group').click();
  await expect(page.getByTestId('group-title')).toHaveText('鸣潮任务');
  await expect(page.getByTestId('group-clock')).toContainText('06:00');
  await expect(page.getByTestId('group-enabled')).toHaveAttribute('aria-checked', 'false');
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
  await page.getByTestId('new-live-group').click();
  const dialog = page.locator('dialog[open]');
  await expect(dialog).toBeVisible();
  await dialog.getByTestId('group-name').fill(groupName);
  await dialog.getByTestId('group-time').fill(groupTime);
  await dialog.getByTestId('retry-value').selectOption('1');
  await capture('editor');
  await dialog.getByTestId('save-group').click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId('group-title')).toHaveText(groupName);
  await expectGameOrder(page, ['wuthering-waves']);
  await expect(page.getByTestId('queue-task')).toContainText(table);
  await page.getByTestId('run-group').click();
  await page.getByRole('dialog', { name: '确认真实运行' }).getByRole('button', { name: '返回' }).click();
  await expect(page.getByTestId('run-status')).toHaveCount(0);
  await page.getByTestId('run-group').click();
  await page.getByTestId('confirm-live').click();
  await expect(page.getByTestId('run-status')).toContainText('失败', { timeout: 25_000 });

  await page.getByTestId('history-nav').click();
  await expect(page.getByTestId('attempt-row')).toHaveText([/鸣潮.*首次执行.*失败/s]);
  await expect(page.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  await capture('history');

  await first.stop();
  const restarted = await launchDesktop(t, dataDirectory);
  const reopened = restarted.page;
  await reopened.getByTestId('history-nav').click();
  await expect(reopened.getByTestId('attempt-row')).toHaveText([/鸣潮.*首次执行.*失败/s]);
  await expect(reopened.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  await reopened.getByTestId('groups-nav').click();
  await reopened.getByTestId('group-link').filter({ hasText: groupName }).click();
  await expect(reopened.getByTestId('group-title')).toHaveText(groupName);
  await expect(reopened.getByTestId('group-clock')).toContainText(groupTime);
  await expect(reopened.getByTestId('group-retries')).toContainText('1');
  await expectGameOrder(reopened, ['wuthering-waves']);
  await expect(reopened.getByTestId('queue-task')).toContainText(table);
  await reopened.getByRole('button', { name: '编辑分组' }).click();
  await reopened.getByRole('button', { name: '删除分组' }).click();
  await reopened.getByRole('button', { name: '确认删除' }).click();
  await expect(reopened.getByTestId('group-link')).toHaveCount(1);
  await expect(reopened.getByTestId('group-title')).toHaveText('鸣潮任务');
  await reopened.getByTestId('history-nav').click();
  await expect(reopened.getByTestId('attempt-row')).toHaveText([/鸣潮.*首次执行.*失败/s]);
});

test('多游戏任务组可按按钮和拖拽排序，并可取消运行和定位历史', {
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
    id: `profile-${plugin.gameId}`, name: `${plugin.name}检查`, gameId: plugin.gameId, taskId: task.id, config: {},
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
    })),
  };
  // 当前正式目录仅包含鸣潮。仅在此隔离测试页面返回多游戏与进行中的 IPC 快照。
  await page.addInitScript(({ catalog, snapshot }) => {
    const fetchOriginal = window.fetch.bind(window);
    const calls = [];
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
        case 'plugin_catalog':
          value = catalog;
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
            attempts: [{ gameId: group.items[0].gameId, number: 1, status: 'running', startedAt: createdAt, finishedAt: null }],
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

  await expect(page.getByTestId('group-title')).toHaveText(group.name);
  await expectGameOrder(page, ['wuthering-waves', 'zenless-zone-zero']);
  await page.getByTestId('game-row').nth(1).getByTestId('move-up').click();
  const sorted = ['zenless-zone-zero', 'wuthering-waves'];
  await expectGameOrder(page, sorted);
  await page.getByTestId('run-status').click();
  await expect(page.getByTestId('attempt-row')).toHaveText([/绝区零.*首次执行.*失败/s, /绝区零.*重试 1.*失败/s, /鸣潮.*成功/s]);
  await page.getByTestId('groups-nav').click();
  await page.getByTestId('run-group').click();
  await page.getByTestId('confirm-live').click();
  await expect(page.getByTestId('run-status')).toContainText('执行中');
  await page.getByTestId('cancel-run').click();
  await expect(page.getByTestId('run-status')).toContainText('取消');

  await page.getByTestId('group-link').filter({ hasText: nextGroup.name }).click();
  const rows = page.getByTestId('game-row');
  await rows.nth(0).locator('[draggable=true]').dragTo(rows.nth(1));
  await expectGameOrder(page, sorted);
  await page.getByTestId('run-group').click();
  await page.getByTestId('confirm-live').click();
  await expect(page.getByTestId('run-status')).toContainText('执行中');
  await page.getByTestId('group-link').filter({ hasText: group.name }).click();
  await page.getByTestId('run-status').click();
  await expect(page.getByRole('button', { expanded: true })).toContainText(group.name);
  await expect(page.getByRole('button', { expanded: false }).filter({ hasText: nextGroup.name })).toBeVisible();
  await page.getByTestId('group-link').filter({ hasText: nextGroup.name }).click();
  await page.getByTestId('cancel-run').click();
  await expect(page.getByTestId('run-status')).toContainText('取消');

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
  const { page } = await launchDesktop(t, data);
  const table = '定时路径检查';
  const invalidPath = join(data, 'invalid.exe');
  await createTable(page, table);
  await page.getByTestId('field-gamePath').fill(invalidPath);
  await saveTable(page, table);
  await page.getByTestId('create-live').click();
  await page.getByTestId('group-name').fill('定时验证');
  // 等待真实的本地分钟边界，全程不改动系统时间。
  const due = (Math.floor((Date.now() + 10_000) / 60_000) + 1) * 60_000;
  await page.getByTestId('group-time').fill(new Date(due).toTimeString().slice(0, 5));
  await page.getByTestId('schedule-enabled').check();
  await page.getByTestId('save-group').click();
  const confirmation = page.getByRole('dialog', { name: '确认启用真实定时' });
  await expect(confirmation).toContainText(table);
  await expect(confirmation).toContainText(invalidPath);
  await confirmation.getByTestId('confirm-schedule').click();
  await expect(page.getByTestId('group-title')).toHaveText('定时验证');
  await expect(page.getByTestId('group-enabled')).toHaveAttribute('aria-checked', 'true');
  await expect(page.getByTestId('run-status')).toHaveCount(0);
  await expect(page.getByTestId('run-status')).toContainText('失败', { timeout: 75_000 });
  expect(Date.now()).toBeGreaterThanOrEqual(due);
  await page.getByTestId('history-nav').click();
  await expect(page.getByTestId('attempt-row')).toHaveText([/鸣潮.*失败/s]);
  await expect(page.getByTestId('attempt-message')).toContainText('Wuthering Waves.exe');
  const scheduledRuns = page.getByRole('button').filter({ hasText: '定时验证' }).filter({ hasText: '定时真实运行' });
  await expect(scheduledRuns).toHaveCount(1);
  await delay(1_500);
  await expect(scheduledRuns).toHaveCount(1);
});

test('鸣潮常规任务参数可保存，账号卡独立且运行前可核对', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 75_000,
}, async t => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-tasks-'));
  const app = await launchDesktop(t, data);
  const page = app.page;
  const name = '插件配置验证';
  await createTable(page, name);
  await page.getByTestId('field-gamePath').fill('invalid.exe');
  const save = page.getByTestId('profile-save');
  const caption = { 'farm-echo': ['boss','测试首领'], 'nightmare-nest': ['nestNames','甲地，乙地'],
    'claim-mail': ['mailSubject','测试附件'], 'use-daily-echo-box': ['boxName','测试声骸箱'] };
  for (const task of wuthering.tasks.slice(1)) {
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
    if (task.id === 'tacet') {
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
  const { page: reopened } = await launchDesktop(t, data);
  await reopened.getByTestId('plugins-nav').click();
  await reopened.getByTestId('profile-option').filter({ hasText: name }).click();
  await expect(reopened.getByTestId('task-row')).toHaveCount(wuthering.tasks.length);
  await reopened.getByTestId('task-row').filter({ hasText: '领取日常奖励' }).getByTestId('task-select').click();
  await expect(reopened.getByTestId('field-claimGoals')).not.toBeChecked();
  await expect(reopened.getByTestId('field-claimMilestones')).toBeChecked();
  await reopened.getByTestId('create-live').click();
  await expect(reopened.getByTestId('schedule-enabled')).not.toBeChecked();
  await reopened.getByTestId('save-group').click();
  await reopened.getByTestId('run-group').click();
  const plan = reopened.getByRole('dialog');
  await expect(plan.getByTestId('confirmed-task')).toHaveCount(wuthering.tasks.length);
  await expect(plan).toContainText('UID 尾号 654321');
  await expect(plan).toContainText('波片总上限');
  await expect(plan).not.toContainText('138****');
  await expect(reopened.getByTestId('run-status')).toHaveCount(0);
});

// Explicit opt-in only. This path cannot select a different plugin or spend resources.
if (process.env.ONEMANAGER_ACCEPT_DAILY === 'claim-daily') {
  test('鸣潮已达成日常奖励实机验收', { timeout: 90_000 }, async t => {
    const local = join(root, '.local');
    await mkdir(local, { recursive: true });
    const data = await mkdtemp(join(local, 'accept-daily-'));
    const { page } = await launchDesktop(t, data);
    await createTable(page, '每日领奖');
    await addTask(page, 'claim-daily');
    await expect(page.getByTestId('field-claimGoals')).toBeChecked();
    await expect(page.getByTestId('field-claimMilestones')).toBeChecked();
    await saveTable(page, '每日领奖');
    await page.getByTestId('create-live').click();
    await expect(page.getByTestId('schedule-enabled')).not.toBeChecked();
    await page.getByTestId('save-group').click();
    await page.getByTestId('run-group').click();
    const plan = page.getByRole('dialog');
    await expect(plan.getByTestId('confirmed-task').locator('strong')).toHaveText(['检查后台画面','领取日常奖励']);
    await plan.getByTestId('confirm-live').click();
    await expect(page.getByTestId('run-status')).toBeVisible();
    await expect(page.getByTestId('run-group')).toBeVisible({ timeout: 60000 });
    await page.getByTestId('run-status').click();
    await expect(page.getByTestId('attempt-row')).toHaveCount(1);
    const result = page.getByTestId('attempt-message');
    console.log(await result.innerText());
    await expect(page.getByTestId('attempt-row')).toContainText('成功');
    await expect(result).toContainText(/活跃度 \d+ · 本次已核实领取 \d+ 次 · (已达成的 \d 档奖励均已领取|尚未达到首档奖励)/);
    if (process.env.ONEMANAGER_SCREENSHOTS) await page.screenshot({ path: join(data, 'daily-result.png'), animations: 'disabled' });
  });
}
