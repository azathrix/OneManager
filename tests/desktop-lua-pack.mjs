import { createHash } from 'node:crypto';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { test } from 'node:test';
import { buildZip, packLuaPlugin } from '../scripts/build-registry.mjs';

export function registerLuaPackTests({ root, expect, desktopData, launchDesktop, addTask, saveTable }) {
  const demoSource = join(root, 'examples-lua', 'sandbox-demo');
  const wutheringSource = join(root, 'plugins-lua', 'wuthering-waves');

  async function writeLuaRegistry(registryDir, entries) {
    await mkdir(registryDir, { recursive: true });
    await writeFile(
      join(registryDir, 'index.json'),
      JSON.stringify({ protocol: 2, plugins: entries }, null, 2),
    );
  }

  async function installAndOpenSandbox(page) {
    await page.getByTestId('plugins-nav').click();
    const card = page.getByTestId('plugin-sandbox-demo');
    await expect(card).toHaveAccessibleName('安装插件 通用示例插件', { timeout: 15_000 });
    await card.click();
    await expect(card).toHaveAccessibleName('进入 通用示例插件', { timeout: 15_000 });
    await card.click();
    await expect(page.getByRole('heading', { name: '通用示例插件' })).toBeVisible();
  }

  test('Lua 插件包安装、Schema 表单与设置持久化、实时监视与暂停恢复', {
    skip: process.platform !== 'win32' && '需要 Windows WebView2',
    timeout: 90_000,
  }, async (t) => {
    const data = await desktopData('desktop-lua-pack');
    const registryDir = join(data, 'lua-registry');
    const packed = packLuaPlugin(demoSource, registryDir);
    await writeLuaRegistry(registryDir, [packed.entry]);

    const first = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    let page = first.page;
    const id = key => page.getByTestId(key);

    await installAndOpenSandbox(page);
    await expect(id('game-tasks-tab')).toBeVisible();
    await expect(id('game-settings-tab')).toBeVisible();
    await expect(id('game-plugin-settings-tab')).toBeVisible();

    // 1. 使用预设生成草稿，验证 Schema 表单编辑与保存
    await id('profile-presets').click();
    await expect(id('preset-quick-verify')).toBeVisible();
    await id('preset-copy').click();
    await expect(id('profile-name')).toHaveValue('快速验收');
    await expect(id('task-row')).toHaveCount(2);
    await id('task-row').first().getByTestId('task-select').click();
    await id('field-loops').fill('8');
    await id('field-stepDelayMs').fill('250');
    await saveTable(page, '快速验收');

    // 2. 游戏设置：切换采集/输入后端并保存，验证常驻入口可见
    await id('game-settings-tab').click();
    await expect(id('plugin-version')).toHaveText('v0.4.0');
    await expect(id('resident-entry')).toBeVisible();
    await expect(id('resident-start-demo-resident')).toBeVisible();
    await id('field-captureBackend').selectOption('print_window');
    await id('field-inputBackend').selectOption('window_message');
    await id('game-settings-save').click();
    await expect(id('game-settings').getByText('游戏设置已保存')).toBeVisible();

    // 3. 插件设置：编辑整型、布尔和热键字段并保存
    await id('game-plugin-settings-tab').click();
    await id('field-sampleIntervalMs').fill('350');
    await id('field-verboseLog').uncheck();
    await id('field-actionKey').click();
    await id('field-actionKey').press('KeyR');
    await expect(id('field-actionKey')).toHaveValue('R');
    await id('plugin-settings-save').click();
    await expect(id('plugin-settings').getByText('插件设置已保存')).toBeVisible();

    await first.stop();

    // 4. 重启后验证任务参数、采集/输入后端与插件设置均保留
    const second = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    page = second.page;
    await id('plugins-nav').click();
    await id('plugin-sandbox-demo').click();
    await expect(id('profile-option')).toHaveText(['快速验收']);
    await id('task-row').first().getByTestId('task-select').click();
    await expect(id('field-loops')).toHaveValue('8');
    await expect(id('field-stepDelayMs')).toHaveValue('250');

    await id('game-settings-tab').click();
    await expect(id('field-captureBackend')).toHaveValue('print_window');
    await expect(id('field-inputBackend')).toHaveValue('window_message');
    // 切回虚拟后端以便在无游戏窗口环境下执行计数与输入守卫
    await id('field-captureBackend').selectOption('virtual');
    await id('field-inputBackend').selectOption('virtual');
    await id('game-settings-save').click();
    await expect(id('game-settings').getByText('游戏设置已保存')).toBeVisible();

    await id('game-plugin-settings-tab').click();
    await expect(id('field-sampleIntervalMs')).toHaveValue('350');
    await expect(id('field-verboseLog')).not.toBeChecked();
    await expect(id('field-actionKey')).toHaveValue('R');
    // 重新开启详细日志以便在实时监视中检查日志流
    await id('field-verboseLog').check();
    await id('plugin-settings-save').click();
    await expect(id('plugin-settings').getByText('插件设置已保存')).toBeVisible();

    // 5. 运行任务表，展开实时监视看到变量与日志，测试暂停/恢复并核对运行报告
    await id('game-tasks-tab').click();
    await id('run-profile').click();
    await id('confirm-live').click();

    await expect(id('live-monitor')).toBeVisible({ timeout: 10_000 });
    await id('live-monitor').locator('summary').click();
    await expect(id('live-vars')).toContainText('当前计数', { timeout: 10_000 });
    await expect(id('live-vars')).toContainText('累计运行');

    // 验证独立「运行日志」标签页实时显示日志流
    await id('open-logs-tab').click();
    await expect(id('logs-view')).toBeVisible();
    await expect(id('live-logs')).toContainText('计数进度', { timeout: 10_000 });
    await id('dashboard-nav').click();

    await id('live-pause').click();
    await expect(id('live-paused')).toBeVisible({ timeout: 5_000 });
    await expect(id('live-pause')).toContainText('恢复运行');
    await id('live-pause').click();
    await expect(id('live-paused')).toHaveCount(0, { timeout: 5_000 });

    // 运行结束后运行日志标签页保留完整日志，控制台暂停按钮隐藏，点击清空监视后关闭。
    await expect(id('live-pause')).toHaveCount(0, { timeout: 25_000 });
    await expect(id('live-clear')).toBeVisible({ timeout: 5_000 });
    await id('logs-nav').click();
    await expect(id('live-logs')).toContainText('计数进度');
    await id('dashboard-nav').click();
    await id('live-clear').click();
    await expect(id('live-monitor')).toHaveCount(0, { timeout: 5_000 });
    await expect(id('run-status').first()).toContainText('已完成', { timeout: 10_000 });
    await id('run-status').first().click();
    await expect(id('attempt-row').first()).toContainText('成功');
    await expect(id('attempt-message').first()).toContainText('计数完成 8/8');
  });

  test('Lua 插件包输入守卫取消响应与未知风险不可重放', {
    skip: process.platform !== 'win32' && '需要 Windows WebView2',
    timeout: 90_000,
  }, async (t) => {
    const data = await desktopData('desktop-lua-guard');
    const registryDir = join(data, 'lua-registry');
    const packed = packLuaPlugin(demoSource, registryDir);
    await writeLuaRegistry(registryDir, [packed.entry]);

    const { page } = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    const id = key => page.getByTestId(key);

    await installAndOpenSandbox(page);

    // 1. 长按输入守卫取消测试
    await id('profile-new').click();
    await id('profile-name').fill('长按取消测试');
    await addTask(page, 'demo-input-guard');
    await id('field-durationMs').fill('8000');
    await saveTable(page, '长按取消测试');

    await id('run-profile').click();
    await id('confirm-live').click();
    await expect(id('cancel-run')).toBeVisible({ timeout: 10_000 });
    await id('logs-nav').click();
    await expect(id('live-logs')).toContainText('开始长按按键', { timeout: 10_000 });
    await id('dashboard-nav').click();
    await id('cancel-run').click();
    await expect(id('live-monitor')).toHaveCount(0, { timeout: 10_000 });
    await expect(id('run-status').first()).toContainText('已取消', { timeout: 10_000 });

    // 2. 未知风险标记测试（retryable 强制为 false）
    await id('plugins-nav').click();
    await id('profile-new').click();
    await id('profile-name').fill('未知风险测试');
    await addTask(page, 'demo-unknown-risk');
    await id('field-reason').fill('不可逆步骤中断验证');
    await saveTable(page, '未知风险测试');

    await id('run-profile').click();
    await id('confirm-live').click();
    await expect(id('run-status').first()).toContainText('失败', { timeout: 15_000 });
    await id('run-status').first().click();
    await expect(id('attempt-message').first()).toContainText('不可逆步骤中断验证');
  });

  test('旧 taskId 升级触发归档确认，清空旧表与调度引用并保留历史与路径', {
    skip: process.platform !== 'win32' && '需要 Windows WebView2',
    timeout: 90_000,
  }, async (t) => {
    const data = await desktopData('desktop-lua-archive');
    const registryDir = join(data, 'lua-registry');
    const legacy = packLuaPlugin(demoSource, registryDir, {
      manifestOverrides: {
        version: '0.3.0',
        taskId: 'legacy-task',
        releaseNotes: '0.3.0 旧任务表格式',
      },
    });
    await writeLuaRegistry(registryDir, [legacy.entry]);
    // 使用 notify 策略以便在重启后显式点击「更新插件」触发归档确认弹窗。
    await mkdir(join(data, 'repository'), { recursive: true });
    await writeFile(
      join(data, 'repository', 'settings.json'),
      JSON.stringify({ sources: ['azathrix/OneManager'], proxy: '', updatePolicy: 'notify' }),
    );

    const first = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    let page = first.page;
    const id = key => page.getByTestId(key);

    await installAndOpenSandbox(page);
    const savedPath = join(data, 'custom-virtual-client.exe');
    await id('game-settings-tab').click();
    await expect(id('plugin-version')).toHaveText('v0.3.0');
    await id('field-gamePath').fill(savedPath);
    await id('game-settings-save').click();
    await expect(id('game-settings').getByText('游戏设置已保存')).toBeVisible();

    await id('game-tasks-tab').click();
    await id('profile-new').click();
    await id('profile-name').fill('旧版任务表');
    await addTask(page, 'demo-counter');
    await id('field-loops').fill('1');
    await id('field-stepDelayMs').fill('50');
    await saveTable(page, '旧版任务表');

    // 创建调度组引用旧版任务表，并运行一次生成 runs 历史
    await id('groups-nav').click();
    await id('new-schedule').click();
    await id('group-name').fill('旧版调度组');
    await id('add-schedule-game').click();
    await id('pick-sandbox-demo').click();
    await id('group-profile').selectOption({ label: '旧版任务表' });
    await id('save-group').click();
    await expect(id('save-group')).toBeDisabled();

    await id('dashboard-nav').click();
    await id('run-group').click();
    await id('confirm-live').click();
    await expect(id('run-status').first()).toContainText('已完成', { timeout: 15_000 });
    await first.stop();

    // 将仓库升级为 v0.4.0（taskId: "lua-flow"）
    const upgraded = packLuaPlugin(demoSource, registryDir);
    await writeLuaRegistry(registryDir, [upgraded.entry]);

    const second = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    page = second.page;
    await id('plugins-nav').click();
    await id('plugin-sandbox-demo').click();
    await expect(page.getByRole('button', { name: '更新插件', exact: true })).toBeVisible({ timeout: 15_000 });
    await page.getByRole('button', { name: '更新插件', exact: true }).click();

    // 归档确认弹窗列出旧任务表与受影响的调度组
    const archiveDialog = id('archive-confirm');
    await expect(archiveDialog).toBeVisible({ timeout: 10_000 });
    await expect(id('archive-profiles')).toContainText('旧版任务表');
    await expect(id('archive-groups')).toContainText('旧版调度组');
    await id('archive-confirm-accept').click();
    await expect(archiveDialog).toBeHidden({ timeout: 15_000 });

    // 验证升级成功、旧表清空、路径保留
    await expect(id('profile-option')).toHaveCount(0, { timeout: 15_000 });
    await id('game-settings-tab').click();
    await expect(id('plugin-version')).toHaveText('v0.4.0');
    await expect(id('field-gamePath')).toHaveValue(savedPath);

    // 验证原 runs 历史完好保留
    await id('dashboard-nav').click();
    await expect(id('run-status')).toHaveCount(1);
    await expect(id('run-status').first()).toContainText('已完成');

    // 验证调度组对旧表的引用已清空
    await id('groups-nav').click();
    await expect(id('game-row')).toHaveCount(0);

    // 验证 archived_plugin_data 已记录归档内容
    const archived = await page.evaluate(() =>
      window.__TAURI_INTERNALS__.invoke('archived_plugin_data', { gameId: 'sandbox-demo' }),
    );
    expect(archived.length).toBe(1);
    expect(archived[0].gameId).toBe('sandbox-demo');
    expect(archived[0].oldTaskId).toBe('legacy-task');
    expect(archived[0].profilesJson).toContain('旧版任务表');
    expect(archived[0].groupRefsJson).toContain('旧版调度组');
  });

  test('开发者采集与调试工作台：加载静态图、裁剪模板、实时匹配预览与导出 features.json', {
    skip: process.platform !== 'win32' && '需要 Windows WebView2',
    timeout: 90_000,
  }, async (t) => {
    const data = await desktopData('desktop-dev-workbench');
    const registryDir = join(data, 'lua-registry');
    await writeLuaRegistry(registryDir, []);

    const session = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    const page = session.page;
    const id = key => page.getByTestId(key);

    // 默认隐藏调试工具入口
    await expect(id('nav-devtools')).toHaveCount(0);

    // 在设置页开启开发者工具
    await id('settings-nav').click();
    await expect(id('dev-tools-toggle')).toBeVisible({ timeout: 10_000 });
    await id('dev-tools-toggle').check();
    await expect(id('nav-devtools')).toBeVisible();
    await id('nav-devtools').click();
    await expect(id('dev-workbench')).toBeVisible();

    // 生成一张 160x90 带明显彩色图案的离线测试 PNG 写入隔离目录
    const samplePngPath = join(data, 'sample-scene.png');
    const pngBase64 = await page.evaluate(() => {
      const c = document.createElement('canvas');
      c.width = 160;
      c.height = 90;
      const ctx = c.getContext('2d');
      ctx.fillStyle = '#182230';
      ctx.fillRect(0, 0, 160, 90);
      ctx.fillStyle = '#f59e0b';
      ctx.fillRect(40, 20, 32, 24);
      ctx.fillStyle = '#10b981';
      ctx.fillRect(48, 26, 16, 12);
      return c.toDataURL('image/png').split(',')[1];
    });
    await writeFile(samplePngPath, Buffer.from(pngBase64, 'base64'));

    // 通过 dev_load_image 加载静态图
    await id('dev-image-path').fill(samplePngPath);
    await id('dev-load-image').click();
    await expect(id('dev-canvas-size')).toContainText('160', { timeout: 10_000 });

    // 设置归一化选区覆盖图案 (40..72 / 160 = 0.25..0.45, 20..44 / 90 ≈ 0.2222..0.4889)
    await id('dev-rect-x').fill('0.25');
    await id('dev-rect-y').fill('0.2222');
    await id('dev-rect-w').fill('0.2');
    await id('dev-rect-h').fill('0.2667');

    // 将当前选区裁为测试模板并运行纯 Rust 模板匹配
    await id('dev-crop-template').click();
    await id('dev-preview-match').click();
    await expect(id('dev-match-result')).toContainText(/100\.00%|99\.\d+%/, { timeout: 10_000 });

    // 导出特征到隔离插件目录并核对 features.json 与模板 PNG
    const packDir = join(data, 'exported-pack');
    await mkdir(packDir, { recursive: true });
    await id('dev-pack-dir').fill(packDir);
    await id('dev-feature-name').fill('sample_target');
    await id('dev-export-feature').click();
    await expect(id('dev-export-result')).toContainText('features.json', { timeout: 10_000 });

    const featuresJson = JSON.parse(await readFile(join(packDir, 'assets', 'features.json'), 'utf8'));
    expect(featuresJson.features.sample_target.template).toBe('templates/sample_target.png');
    const exportedTemplate = await readFile(join(packDir, 'assets', 'templates', 'sample_target.png'));
    expect(exportedTemplate.length).toBeGreaterThan(50);
  });

  test('Lua 插件运行依赖下载、SHA-256 校验共享与工作台 OCR 预览', {
    skip: process.platform !== 'win32' && '需要 Windows WebView2',
    timeout: 90_000,
  }, async (t) => {
    const data = await desktopData('desktop-lua-runtimes');
    const registryDir = join(data, 'lua-registry');
    await mkdir(join(registryDir, 'runtimes'), { recursive: true });

    const dictZip = buildZip([
      { name: 'dict.txt', data: 'OneManager\n测试字典\n' },
    ]);
    const dictSha = createHash('sha256').update(dictZip).digest('hex');
    await writeFile(join(registryDir, 'runtimes', 'demo-dict.zip'), dictZip);

    const packed = packLuaPlugin(demoSource, registryDir, {
      manifestOverrides: {
        dependencies: [{
          id: 'demo-dict',
          kind: 'data',
          version: '0.1.0',
          sha256: dictSha,
          sizeBytes: dictZip.length,
          repoPath: 'runtimes/demo-dict.zip',
          required: true,
        }],
      },
    });
    await writeLuaRegistry(registryDir, [packed.entry]);

    const { page } = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    const id = key => page.getByTestId(key);

    // 1. 安装带运行依赖的 Lua 插件并进入游戏设置，校验初始「未安装」状态
    await installAndOpenSandbox(page);
    await id('game-settings-tab').click();
    await expect(id('plugin-dependencies')).toBeVisible({ timeout: 10_000 });
    await expect(id('dep-row-demo-dict')).toContainText('未安装', { timeout: 10_000 });
    await expect(id('dep-download-all')).toBeVisible();

    // 2. 点击下载缺失依赖，验证 SHA-256 校验通过后变为「已就绪」
    await id('dep-download-all').click();
    await expect(id('dep-row-demo-dict')).toContainText('已就绪', { timeout: 15_000 });
    await expect(id('dep-download-all')).toHaveCount(0);

    // 3. 进入设置页检查「运行环境与共享依赖」卡片已列出该共享依赖
    await id('settings-nav').click();
    await expect(id('env-report')).toBeVisible({ timeout: 10_000 });
    await expect(id('env-report')).toContainText('demo-dict', { timeout: 10_000 });
    await expect(id('env-report')).toContainText(dictSha.slice(0, 12));

    // 4. 开启开发者工作台，加载静态图并运行 OCR 预览，验证返回后端与耗时
    await id('dev-tools-toggle').check();
    await id('nav-devtools').click();
    await expect(id('dev-workbench')).toBeVisible();

    const samplePngPath = join(data, 'ocr-sample.png');
    const pngBase64 = await page.evaluate(() => {
      const c = document.createElement('canvas');
      c.width = 240;
      c.height = 80;
      const ctx = c.getContext('2d');
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(0, 0, 240, 80);
      ctx.fillStyle = '#111111';
      ctx.font = 'bold 36px sans-serif';
      ctx.textBaseline = 'middle';
      ctx.fillText('12345', 40, 42);
      return c.toDataURL('image/png').split(',')[1];
    });
    await writeFile(samplePngPath, Buffer.from(pngBase64, 'base64'));

    await id('dev-image-path').fill(samplePngPath);
    await id('dev-load-image').click();
    await expect(id('dev-canvas-size')).toContainText('240', { timeout: 10_000 });

    await id('dev-preview-ocr').click();
    await expect(id('dev-ocr-result')).toBeVisible({ timeout: 15_000 });
    await expect(id('dev-ocr-result')).toContainText(/windows-ocr|onnx-ppocr/);
    await expect(id('dev-ocr-result')).toContainText(/耗时\s*\d+\s*ms/);
  });

  test('鸣潮 Lua 插件包（0.4.0）安装、预设显示与旧 daily-checks 任务表归档升级', {
    skip: process.platform !== 'win32' && '需要 Windows WebView2',
    timeout: 90_000,
  }, async (t) => {
    const data = await desktopData('desktop-wuthering-lua');
    const registryDir = join(data, 'lua-registry');
    const legacy = packLuaPlugin(wutheringSource, registryDir, {
      manifestOverrides: {
        version: '0.3.41',
        taskId: 'daily-checks',
        releaseNotes: '0.3.41 旧 daily-checks 格式',
      },
    });
    await writeLuaRegistry(registryDir, [legacy.entry]);
    await mkdir(join(data, 'repository'), { recursive: true });
    await writeFile(
      join(data, 'repository', 'settings.json'),
      JSON.stringify({ sources: ['azathrix/OneManager'], proxy: '', updatePolicy: 'notify' }),
    );

    const first = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    let page = first.page;
    const id = key => page.getByTestId(key);

    // 1. 安装旧版 daily-checks 鸣潮包，保存客户端路径、旧任务表与调度组引用
    await id('plugins-nav').click();
    const card = id('plugin-wuthering-waves');
    await expect(card).toHaveAccessibleName('安装插件 鸣潮', { timeout: 15_000 });
    await card.click();
    await expect(card).toHaveAccessibleName('进入 鸣潮', { timeout: 15_000 });
    await card.click();
    await expect(page.getByRole('heading', { name: '鸣潮' })).toBeVisible();

    const savedPath = join(data, 'Wuthering Waves.exe');
    await id('game-settings-tab').click();
    await expect(id('plugin-version')).toHaveText('v0.3.41');
    await id('field-gamePath').fill(savedPath);
    await id('game-settings-save').click();
    await expect(id('game-settings').getByText('游戏设置已保存')).toBeVisible();

    await id('game-tasks-tab').click();
    await id('profile-new').click();
    await id('profile-name').fill('旧鸣潮日常');
    await addTask(page, 'claim-daily');
    await saveTable(page, '旧鸣潮日常');

    await id('groups-nav').click();
    await id('new-schedule').click();
    await id('group-name').fill('旧鸣潮调度组');
    await id('add-schedule-game').click();
    await id('pick-wuthering-waves').click();
    await id('group-profile').selectOption({ label: '旧鸣潮日常' });
    await id('save-group').click();
    await expect(id('save-group')).toBeDisabled();
    await id('dashboard-nav').click();
    await expect(id('group-title')).toHaveText('旧鸣潮调度组', { timeout: 10_000 });
    await first.stop();

    // 2. 仓库升级为真实鸣潮 Lua 插件包（0.4.0，taskId: "lua-flow"）
    const upgraded = packLuaPlugin(wutheringSource, registryDir);
    await writeLuaRegistry(registryDir, [upgraded.entry]);

    const second = await launchDesktop(t, data, { repositoryDirectory: registryDir });
    page = second.page;
    await id('plugins-nav').click();
    await id('plugin-wuthering-waves').click();
    await expect(page.getByRole('button', { name: '更新插件', exact: true })).toBeVisible({ timeout: 15_000 });
    await page.getByRole('button', { name: '更新插件', exact: true }).click();

    // 3. 触发旧表归档确认弹窗，确认后升级成功
    const archiveDialog = id('archive-confirm');
    await expect(archiveDialog).toBeVisible({ timeout: 10_000 });
    await expect(id('archive-profiles')).toContainText('旧鸣潮日常');
    await expect(id('archive-groups')).toContainText('旧鸣潮调度组');
    await id('archive-confirm-accept').click();
    await expect(archiveDialog).toBeHidden({ timeout: 15_000 });

    await expect(id('profile-option')).toHaveCount(0, { timeout: 15_000 });

    // 4. 验证详情页预设展示：「日常领奖」「培养刷取日常」
    await id('profile-presets').click();
    await expect(id('preset-daily-claim')).toBeVisible();
    await expect(id('preset-cultivation-auto')).toBeVisible();
    await id('preset-daily-claim').click();
    await id('preset-copy').click();
    await expect(id('profile-name')).toHaveValue('日常领奖');
    await expect(id('task-row')).toHaveCount(1);

    // 5. 验证游戏设置页：当前插件版本、路径保留及采集/输入方式可选
    const wutheringManifest = JSON.parse(await readFile(join(wutheringSource, 'manifest.json'), 'utf8'));
    await id('game-settings-tab').click();
    await expect(id('plugin-version')).toHaveText('v' + wutheringManifest.version);
    await expect(id('field-gamePath')).toHaveValue(savedPath);
    await expect(id('field-captureBackend')).toHaveValue('');
    await expect(id('field-captureBackend')).toContainText('WGC');
    await expect(id('field-inputBackend')).toHaveValue('');
    await expect(id('field-inputBackend')).toContainText('后台窗口消息');
    await id('field-captureBackend').selectOption('print_window');
    await id('field-inputBackend').selectOption('foreground_send_input');
    await id('game-settings-save').click();
    await expect(id('game-settings').getByText('游戏设置已保存')).toBeVisible();

    // 6. 验证归档数据记录了旧 daily-checks 任务表与调度引用
    const archived = await page.evaluate(() =>
      window.__TAURI_INTERNALS__.invoke('archived_plugin_data', { gameId: 'wuthering-waves' }),
    );
    expect(archived.length).toBe(1);
    expect(archived[0].gameId).toBe('wuthering-waves');
    expect(archived[0].oldTaskId).toBe('daily-checks');
    expect(archived[0].profilesJson).toContain('旧鸣潮日常');
    expect(archived[0].groupRefsJson).toContain('旧鸣潮调度组');
  });
}
