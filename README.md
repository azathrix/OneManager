# OneManager

Windows 本地任务组管理器。0.0.0 用模拟结果验证多款游戏的调度顺序，不连接游戏、不登录账号、不发送键鼠输入。

## 体验分组演练

首次启动带有一个「晨间日常」组，默认每天 06:00 依次演练鸣潮、绝区零、蓝色星原、异环、明日方舟：终末地。点组名旁的铅笔可修改名称、时间、重试次数或增减游戏。拖动序号或点行末箭头可以调整顺序。

1. 在编辑分组中把重试设为 1 次，保存后将第一款的模拟情形设为「持续失败」，第二款设为「正常完成」。
2. 点「开始演练」。第一款尝试两次，之后立即轮到第二款，无需给每款游戏安排时间。
3. 点击该组的结果或「运行记录」，查看每次尝试的时间、顺序和状态。改成「首次失败」可验证重试恢复。
4. 用「取消演练」中止当前组。其他组按原入队顺序继续。编辑正在执行的组只影响后续轮次。

## 时间与数据

- 使用 Windows 本地时间，在设定分钟内检查定时任务。应用需保持运行，允许最小化。关闭应用会中断正在运行或排队的演练，重开后可查看中断记录。
- 每组每个本地自然日最多触发一次定时演练。若到点时同组已在排队或运行，当次定时跳过。手动演练不受定时开关限制。
- 同一时刻只演练一款游戏。同分钟到点的组按创建顺序排队。重试次数为每款游戏首次尝试之外的次数，可设 0–5 次。
- 数据保存在 `%LOCALAPPDATA%\io.onemanager.desktop\groups.sqlite3`，运行记录页显示所有活动项和最近 30 条已结束记录。删除分组不删除历史。
- 暂未实现系统唤起、错过补跑、真实游戏插件或子会话控制。后续计划见 [开发路线](docs/roadmap.md)。

## 开发与验证

使用 Node.js、npm、Rust MSVC 工具链、Visual Studio C++ Build Tools 和 WebView2。项目内的依赖版本由 `package-lock.json` 和 `src-tauri/Cargo.lock` 锁定。

```powershell
npm ci
npm run desktop
```

`npm run desktop` 打开正常开发窗口。构建独立调试程序、执行不打扰桌面的检查可用以下命令。

```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked
npm run build:desktop
npm run test:desktop
```

调试程序位于 `src-tauri/target/debug/onemanager.exe`。桌面测试只对独立数据目录中的隐藏实例运行。测试使用 WebView2 本地调试通道，无需下载其他浏览器。定时用例等待下一次本地分钟切换，不修改系统时间。
