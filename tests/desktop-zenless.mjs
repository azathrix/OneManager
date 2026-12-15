import { test } from 'node:test'
import { join } from 'node:path'

export function registerZenlessTests({ expect, desktopData, launchDesktop, saveGamePath, addTask, saveTable }) {
  test('绝区零快捷手册默认值保存后用于新增任务和预设，已有任务保持原参数', {
    timeout: 85_000, skip: process.platform !== 'win32' && '需要 Windows WebView2',
  }, async t => {
    const data = await desktopData('desktop-zenless-settings')
    const first = await launchDesktop(t, data)
    let page = first.page
    const id = name => page.getByTestId(name)
    const tab = name => id('game-' + name + '-tab').click()
    const openGame = async () => {
      await id('plugins-nav').click()
      await expect(id('plugin-zenless-zone-zero')).toHaveAccessibleName('进入 绝区零', { timeout: 15_000 })
      await id('plugin-zenless-zone-zero').click()
    }

    await id('plugins-nav').click()
    await expect(id('plugin-zenless-zone-zero')).toHaveAccessibleName('安装插件 绝区零')
    await id('plugin-zenless-zone-zero').click()
    await openGame()
    await tab('settings')
    await saveGamePath(page, join(data, 'invalid-zzz.exe'))
    await expect(id('zenless-default-interval')).toHaveValue('700')
    await expect(id('zenless-default-handbook')).not.toBeChecked()

    await tab('tasks')
    await id('profile-new').click()
    await id('profile-name').fill('原窗口检查')
    await addTask(page, 'check-window')
    await saveTable(page, '原窗口检查')

    await tab('settings')
    await id('zenless-default-interval').fill('299')
    await expect(id('zenless-settings-save')).toBeDisabled()
    await id('zenless-default-interval').fill('850')
    await id('zenless-default-handbook').check()
    await id('zenless-settings-save').click()
    await expect(id('game-settings').getByText('快捷手册设置已保存')).toBeVisible()

    await tab('tasks')
    await expect(id('field-sampleIntervalMs')).toHaveValue('700')
    await expect(id('field-requireHandbook')).not.toBeChecked()
    await id('profile-new').click()
    await id('profile-name').fill('新窗口检查')
    await id('task-picker-open').click()
    const checkWindow = id('task-picker-card').filter({ hasText: '检查后台画面' })
    await expect(checkWindow).toContainText('已打开的绝区零国服窗口')
    await checkWindow.getByTestId('task-picker-add').click()
    await expect(id('field-sampleIntervalMs')).toHaveValue('850')
    await expect(id('field-requireHandbook')).toBeChecked()
    await saveTable(page, '新窗口检查')

    await id('profile-presets').click()
    await id('preset-daily').click()
    await expect(id('preset-copy')).toBeDisabled()
    await id('preset-review').check()
    await id('preset-copy').click()
    await expect(id('task-row')).toHaveCount(3)
    await expect(id('field-requireHandbook')).toBeChecked()
    await id('task-select').last().click()
    await expect(id('field-sampleIntervalMs')).toHaveValue('850')
    await saveTable(page, '日常')

    await first.stop()
    page = (await launchDesktop(t, data)).page
    await openGame()
    await tab('settings')
    await expect(id('zenless-default-interval')).toHaveValue('850')
    await expect(id('zenless-default-handbook')).toBeChecked()
    if (process.env.ONEMANAGER_SCREENSHOTS) {
      await id('zenless-default-interval').scrollIntoViewIfNeeded()
      await page.screenshot({path: join(data, 'handbook.png'), animations: 'disabled'})
    }
    await tab('tasks')
    await id('profile-option').filter({ hasText: '新窗口检查' }).click()
    await id('run-profile').click()
    const confirmation = page.getByRole('dialog', { name: '确认单表运行' })
    await expect(confirmation).toContainText(/识别间隔（毫秒）\s*850/)
    await expect(confirmation).toContainText(/要求快捷手册\s*是/)
    await confirmation.getByRole('button', { name: '返回' }).click()
  })
}
