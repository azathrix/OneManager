import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { access, mkdir, mkdtemp } from 'node:fs/promises';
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
  return { page, stop };
}

async function expectGameOrder(page, ids) {
  const rows = page.getByTestId('game-row');
  await expect.poll(() => rows.evaluateAll((elements) =>
    elements.map((element) => element.dataset.gameId),
  )).toEqual(ids);
}

test('桌面任务组支持排序、重试、查看历史、重启保留及取消演练', {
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
  page.on('pageerror', error => t.diagnostic(error.message));
  const capture = async name => {
    if (process.env.ONEMANAGER_SCREENSHOTS) {
      await page.screenshot({ path: join(dataDirectory, name + '.png'), animations: 'disabled' });
    }
  };

  await expect(page.getByTestId('group-title')).toHaveText('晨间日常');
  await expect(page.getByTestId('group-clock')).toContainText('06:00');
  await expect(page.getByTestId('group-retries')).toContainText('2');
  await expect(page.getByTestId('group-enabled')).toHaveAttribute('aria-checked', 'true');
  await expectGameOrder(page, [
    'wuthering-waves', 'zenless-zone-zero', 'azur-promilia', 'neverness-to-everness', 'endfield',
  ]);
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
  await page.getByTestId('group-enabled').click();
  await expect(page.getByTestId('group-enabled')).toHaveAttribute('aria-checked', 'false');

  const groupName = '桌面测试组';
  // 将新组排在一小时后，避免定时任务干扰本次手动演练。
  const groupTime = new Date(Date.now() + 3_600_000).toTimeString().slice(0, 5);
  await page.getByTestId('new-group').click();
  const dialog = page.locator('dialog[open]');
  await expect(dialog).toBeVisible();
  await dialog.getByTestId('group-name').fill(groupName);
  await dialog.getByTestId('group-time').fill(groupTime);
  await dialog.getByTestId('retry-value').selectOption('1');
  await dialog.getByTestId('pick-wuthering-waves').click();
  await dialog.getByTestId('pick-zenless-zone-zero').click();
  await capture('editor');
  await dialog.getByTestId('save-group').click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId('group-title')).toHaveText(groupName);
  await expectGameOrder(page, ['wuthering-waves', 'zenless-zone-zero']);

  const sortedIds = ['zenless-zone-zero', 'wuthering-waves'];
  const zenlessRow = page.getByTestId('game-row').and(page.locator('[data-game-id="zenless-zone-zero"]'));
  await zenlessRow.getByTestId('move-up').click();
  await expectGameOrder(page, sortedIds);
  await zenlessRow.getByTestId('outcome').selectOption('fail');
  await page.getByTestId('run-group').click();
  await expect(page.getByTestId('run-status')).toContainText('失败', { timeout: 25_000 });

  await page.getByTestId('history-nav').click();
  await expect(page.getByTestId('attempt-row')).toHaveText([/绝区零/, /绝区零/, /鸣潮/]);
  await capture('history');

  await first.stop();
  const restarted = await launchDesktop(t, dataDirectory);
  const reopened = restarted.page;
  await reopened.getByTestId('history-nav').click();
  await expect(reopened.getByTestId('attempt-row')).toHaveText([/绝区零/, /绝区零/, /鸣潮/]);
  await reopened.getByTestId('groups-nav').click();
  await reopened.getByTestId('group-link').filter({ hasText: groupName }).click();
  await expect(reopened.getByTestId('group-title')).toHaveText(groupName);
  await expect(reopened.getByTestId('group-clock')).toContainText(groupTime);
  await expect(reopened.getByTestId('group-retries')).toContainText('1');
  await expectGameOrder(reopened, sortedIds);
  await expect(reopened.getByTestId('game-row').first().getByTestId('outcome')).toHaveValue('fail');

  await reopened.getByTestId('run-group').click();
  await reopened.getByTestId('cancel-run').click();
  await expect(reopened.getByTestId('run-status')).toContainText('取消');

  await reopened.getByTestId('group-link').filter({ hasText: '晨间日常' }).click();
  const morningGames = reopened.getByTestId('game-row');
  await morningGames.nth(0).locator('[draggable=true]').dragTo(morningGames.nth(1));
  await expect(morningGames.nth(0)).toHaveAttribute('data-game-id', 'zenless-zone-zero');
  await reopened.getByTestId('run-group').click();
  await expect(reopened.getByTestId('run-status')).toContainText('演练中');
  await reopened.getByTestId('group-link').filter({ hasText: groupName }).click();
  await reopened.getByTestId('run-status').click();
  await expect(reopened.getByRole('button', { expanded: true })).toContainText(groupName);
  await reopened.getByTestId('group-link').filter({ hasText: '晨间日常' }).click();
  await reopened.getByTestId('cancel-run').click();
  await reopened.getByTestId('group-link').filter({ hasText: groupName }).click();

  await reopened.getByRole('button', { name: '编辑分组' }).click();
  await reopened.getByRole('button', { name: '删除分组' }).click();
  await reopened.getByRole('button', { name: '确认删除' }).click();
  await expect(reopened.getByTestId('group-link')).toHaveCount(1);
  await expect(reopened.getByTestId('group-title')).toHaveText('晨间日常');
});

test('按本地时钟自动启动，并在同一分钟内保持唯一', {
  skip: process.platform !== 'win32' && '需要 Windows WebView2',
  timeout: 100_000,
}, async (t) => {
  const local = join(root, '.local');
  await mkdir(local, { recursive: true });
  const data = await mkdtemp(join(local, 'desktop-clock-'));
  const { page } = await launchDesktop(t, data);
  await page.getByTestId('group-enabled').click();
  await expect(page.getByTestId('group-enabled')).toHaveAttribute('aria-checked', 'false');
  await page.getByTestId('new-group').click();
  await page.getByTestId('group-name').fill('定时验证');
  await page.getByTestId('pick-wuthering-waves').click();
  await page.getByTestId('pick-endfield').click();
  // 等待真实的本地分钟边界，全程不改动系统时间。
  const due = (Math.floor((Date.now() + 3000) / 60000) + 1) * 60000;
  await page.getByTestId('group-time').fill(new Date(due).toTimeString().slice(0, 5));
  await page.getByTestId('save-group').click();
  await expect(page.getByTestId('group-title')).toHaveText('定时验证');
  await expect(page.getByTestId('run-status')).toHaveCount(0);
  await expect(page.getByTestId('run-status')).toContainText('成功', { timeout: 75_000 });
  expect(Date.now()).toBeGreaterThanOrEqual(due);
  await page.getByTestId('history-nav').click();
  await expect(page.getByTestId('attempt-row')).toHaveText([/鸣潮/, /终末地/]);
  await expect(page.getByRole('button').filter({ hasText: '定时验证' }).filter({ hasText: '定时演练' })).toHaveCount(1);
});
