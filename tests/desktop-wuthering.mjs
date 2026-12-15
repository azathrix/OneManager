import { test } from 'node:test'
import { join } from 'node:path'

export function registerWutheringDesktopTests({
  expect, desktopData, launchDesktop, launchLegacyDesktop, openUpgradedTable, installWuthering, openGame, saveGamePath, addTask, saveTable,
}) {
  test('鸣潮从旧版升级后保留原表，精简副本不改变原表与顺序', {timeout: 65_000, skip: process.platform !== 'win32'}, async t => {
    const data = await desktopData('desktop-wuthering-upgrade')
    const first = await launchLegacyDesktop(t, data)
    let page = first.page
    const id = key => page.getByTestId(key)
    await installWuthering(page)
    await id('game-settings-tab').click()
    await id('connect-only').check()
    await saveGamePath(page, join(data, 'invalid.exe'))
    await id('game-tasks-tab').click()
    await id('profile-presets').click()
    await id('preset-daily').click()
    await id('preset-copy').click()
    await expect(id('task-row')).toHaveCount(3)
    await saveTable(page, '日常')
    const original = await id('profile-option').getAttribute('data-profile-id')
    page = await openUpgradedTable(t, data, first, '日常')
    await expect(id('task-row')).toHaveCount(3)
    await id('simplify-profile').click()
    await id('profile-confirm').click()
    await expect(id('task-row')).toHaveCount(1)
    await expect(id('task-row')).toHaveAttribute('data-task-type','claim-daily')
    await saveTable(page, '日常 · 精简')
    await id('profile-option').first().click()
    await expect(id('profile-option').first()).toHaveAttribute('data-profile-id',original)
    await expect(id('task-row')).toHaveCount(3)
  })

  test('鸣潮插件独立页面保存队伍与战斗轴，功能任务引用同步且重启后保留', { timeout: 100_000, skip: process.platform !== 'win32' && '需要 Windows WebView2' }, async t => {
    const data = await desktopData('desktop-wuthering-new')
    const first = await launchDesktop(t, data)
    let page = first.page
    const id = name => page.getByTestId(name)
    const tab = name => id('game-' + name + '-tab').click()
    const capture = async name => {
      if (!process.env.ONEMANAGER_SCREENSHOTS) return
      await page.locator('main').evaluate(el => el.scrollTop = 0)
      await page.screenshot({ path: join(data, name + '.png'), animations: 'disabled' })
    }
    const save = async () => {
      await id('workspace-save').click()
      await expect(id('workspace-save')).toBeDisabled()
      await expect(page.locator('.workspace').getByText('插件配置已保存')).toBeVisible()
    }
    await installWuthering(page)
    await expect(page.locator('.detail-tabs button')).toHaveCount(6)
    await tab('settings')
    await saveGamePath(page, join(data, 'invalid.exe'))
    await tab('combat')
    await id('strategy-select').nth(1).click()
    await expect(id('rotation-step')).toHaveCount(5)
    await id('rotation-ms').first().fill('790')
    await id('rotation-add').click()
    await expect(id('rotation-step')).toHaveCount(6)
    await save()
    await capture('combat')
    await tab('teams')
    await id('team-add').click()
    await id('team-name').fill('海墟下半队')
    await id('team-character-1').selectOption('散华')
    await id('team-strategy').selectOption('example-rotation')
    await save()
    await capture('teams')
    await tab('options')
    await id('default-interval').fill('850')
    await id('default-team').selectOption('example-team')
    await save()
    await capture('options')
    await tab('resident')
    await id('resident-autoCombat').check()
    await id('resident-team').selectOption({ label: '海墟下半队' })
    await expect(id('resident-start')).toBeDisabled()
    await save()
    await capture('resident')
    await id('resident-start').click()
    await expect(page.getByRole('dialog')).toContainText('自动战斗')
    await page.getByRole('dialog').getByRole('button', {name:'返回'}).click()
    await tab('tasks')
    await id('profile-presets').click()
    await id('preset-daily-rewards').click()
    await expect(id('preset-copy')).toBeDisabled()
    await id('preset-review').check()
    await id('preset-copy').click()
    await expect(id('task-row')).toHaveCount(3)
    await expect(id('field-sampleIntervalMs')).toHaveValue('850')
    expect(await id('task-row').evaluateAll(rows => rows.map(row => row.dataset.taskType))).toEqual(
      ['claim-daily', 'claim-all-mail', 'claim-battle-pass'])
    await saveTable(page, '日常与福利')
    await capture('tasks')
    await id('profile-new').click()
    await id('profile-name').fill('双队挑战')
    await id('task-picker-open').click()
    await expect(id('task-picker')).not.toContainText(/检查后台画面|返回大世界任务|持续辅助|待实机|实机状态/)
    await expect(id('task-picker-card')).toHaveCount(17)
    await id('task-picker-close').click()
    await addTask(page, 'simulation')
    await expect(id('task-team-combat')).toHaveValue('example-team')
    await id('task-copy').click()
    await expect(id('task-team-combat')).toHaveValue('example-team')
    await id('task-remove').last().click()
    await expect(id('task-row')).toHaveCount(1)
    await id('task-remove').click()
    await expect(id('task-row')).toHaveCount(0)
    await addTask(page, 'whimpering-wastes')
    await expect(id('profile-save')).toBeDisabled()
    await id('task-team-firstCombat').selectOption('example-team')
    await expect(id('profile-save')).toBeDisabled()
    await id('task-team-secondCombat').selectOption({ label: '海墟下半队' })
    await saveTable(page, '双队挑战')
    await capture('wastes')
    await tab('combat')
    await id('strategy-select').nth(1).click()
    await id('rotation-ms').first().fill('910')
    await save()
    await first.stop()
    page = (await launchDesktop(t, data)).page
    await openGame(page)
    await tab('resident')
    await expect(id('resident-autoCombat')).toBeChecked()
    await expect(id('resident-team').locator('option:checked')).toHaveText('海墟下半队')
    await tab('tasks')
    await id('profile-option').filter({hasText:'双队挑战'}).click()
    await expect(id('task-team-secondCombat').locator('option:checked')).toHaveText('海墟下半队')
    await id('run-profile').click()
    const confirm = page.getByRole('dialog', { name:'确认单表运行' })
    await expect(confirm).toContainText('下半场')
    await expect(confirm).toContainText('910ms')
    await expect(confirm).not.toContainText(/teamBindings|flowVersion|example-team|790ms/)
    await confirm.getByRole('button', { name:'返回' }).click()

    // Submit every functional type to the current plugin validator. No run is confirmed.
    await id('profile-new').click()
    await id('profile-name').fill('全部功能校验')
    const captions = {
      'farm-echo': ['boss', '测试首领'], 'nightmare-nest': ['nestNames', '甲地，乙地'],
      'claim-mail': ['mailSubject', '测试附件'], 'use-daily-echo-box': ['boxName', '测试声骸箱'],
    }
    const types = await id('task-type-to-add').locator('option').evaluateAll(options => options.map(o => o.value))
    expect(types).toEqual(['claim-daily', 'tacet', 'forgery', 'simulation', 'cultivation', 'nightmare-nest',
      'farm-echo', 'weekly-garden', 'whimpering-wastes', 'claim-mail', 'claim-all-mail', 'claim-monthly-card',
      'claim-battle-pass', 'use-daily-echo-box', 'merge-discarded-echoes', 'enhance-echoes', 'reconstruct-echo-primary'])
    for (const type of types) {
      await addTask(page, type)
      if (captions[type]) {
        const [key, value] = captions[type]
        await id('field-' + key).fill(value)
      }
      if (type === 'whimpering-wastes') {
        await id('task-team-firstCombat').selectOption('example-team')
        await id('task-team-secondCombat').selectOption({ label:'海墟下半队' })
      }
      await expect(id('profile-save'), type).toBeEnabled()
    }
    await saveTable(page, '全部功能校验')
    await id('run-profile').click()
    await expect(id('confirmed-task')).toHaveCount(17)
    await page.getByRole('dialog').getByRole('button', { name:'返回' }).click()
    await expect(id('run-status')).toHaveCount(0)
  })
}
