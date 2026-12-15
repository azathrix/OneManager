# 游戏后台输入兼容性

OneManager 0.3.15 由独立 Rust 插件进程采集后台窗口、识别文字和图标，并向已核验的游戏窗口发送定向按键和限时鼠标消息。插件继承当前 Windows 用户权限，窗口仍受进程完整性和渲染状态约束。对 Windows Shell 隐藏的窗口，需同时确认帧时间前进、客户区像素发生变化，且窗口未最小化。

## 本版待实机验证

- 鸣潮 0.3.15 与绝区零 0.1.2 首次安装默认启用按需启动，保留已有游戏设置。每轮每款游戏仅首张表可尝试启动，优先使用已打开的窗口。游戏启动抢占前台时，插件只在游戏仍占据前台且原窗口仍可用时尝试恢复原窗口一次。授权、更新或凭据提示由用户处理。
- 需分别验证两款游戏从冷启动、已有窗口和登录入口开始的自动进入流程。绝区零还需验证街区 F2、快捷手册标签、活跃度奖励回执和取消时的结果记录。下方历史记录仅覆盖当时的鸣潮窗口、客户端和权限组合。

## 鸣潮实机记录

- 0.3.5 在已打开的活跃度页连续核对活跃度 110 和五个勾选图标，判断已达成档位均已领取。这次检查只读取画面，缺少真实待领样本。

- 在本机 Windows 登录会话中，游戏位于另一个 `Win+Tab` 虚拟桌面，Windows Graphics Capture（WGC）能取得窗口画面。虚拟桌面是同一会话内的窗口分组。 [Microsoft：窗口捕获](https://learn.microsoft.com/en-us/windows/win32/api/windows.graphics.capture.interop/nf-windows-graphics-capture-interop-igraphicscaptureiteminterop-createforwindow) · [Microsoft：虚拟桌面](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nn-shobjidl_core-ivirtualdesktopmanager)
- 普通权限的 OneManager 为中完整性（`8192`），游戏为高完整性（`12288`）。首次通过 `PostMessage` 向游戏发送 `F2` 时返回 `0x80070005`（拒绝访问），与 Windows 的用户界面特权隔离（UIPI）规则一致。在这台电脑上普通权限可读画面，但向高权限游戏发送输入可能被拒绝。 [Microsoft：PostMessageW 与 UIPI](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-postmessagew)
- 经用户批准 UAC 提示后，提权测试程序用 `PostMessage` 向游戏窗口投递 `F2`，画面确认打开「索拉指南」。随后程序用 `SendMessageTimeout` 单击经两帧确认的「活跃度」标签，画面确认进入日常页。两次操作都走定向 Win32 窗口消息。实测到此结束，未执行领奖，也未验证最小化或其他游戏的输入。 [Microsoft：SendMessageTimeoutW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendmessagetimeoutw)
- Raw Input 枚举到 4 个键盘来源和 3 个鼠标来源。UI Automation 检查中未发现支持 `Invoke` 的目标按钮。ViGEmBus 已安装，本次未使用。 [Microsoft：Raw Input](https://learn.microsoft.com/en-us/windows/win32/inputdev/about-raw-input)

## Windows 子会话与远控

Windows 子会话是绑定到现有登录会话的本机回环远程桌面会话。现有公开资料中未找到能保证登录子会话时 UU 远程保持连接的开关。 [Microsoft：子会话](https://learn.microsoft.com/en-us/windows/win32/termserv/child-sessions)

已有记录显示，UU 远程在子会话登录时掉线，同期未发现主会话的 WTS 断开证据。排查期间还发生过异常重启。掉线和重启的原因均未确认，重复启动项只是待验证的假设。子会话及相关设置维持现状，后续仅规划可选开关。重复运行自启程序是微软列出的子会话限制之一，尚无证据确认它导致本机断线。[Microsoft 子会话限制](https://learn.microsoft.com/en-us/power-automate/desktop-flows/run-desktop-flows-pip)

## 输入方式与隔离边界

- **定向窗口消息**按窗口句柄投递，能否操作取决于目标对消息的处理和进程完整性。MaaFramework 当前文档将 `SendMessage`、`PostMessage` 列为不占用光标的后台选项，将 `Seize` 列为会占用光标的前台选项，将使用驱动的 `Interception` 列为不支持后台的选项。带 `WithCursorPos` 或 `WithWindowPos` 的变体会短暂移动光标或窗口。`AnchoredTouch` 提供模拟触控的点击与滑动，不能单独覆盖键盘与滚轮。 [MaaFramework：Control Methods](https://maafw.com/en/docs/2.4-ControlMethods/#win32-input)
- **虚拟键鼠**提供一个新的系统输入设备。Windows 的 Virtual HID Framework（VHF）要求内核态 HID 源驱动，驱动向系统提交设备报告。传统键盘输入仍由键盘焦点决定，传统鼠标输入通常由光标位置或鼠标捕获决定。Raw Input 可区分设备来源，后台接收及设备筛选取决于应用自身的注册与处理。新增虚拟或实体键鼠都无法自动将输入隔离到某个窗口。 [Microsoft：VHF](https://learn.microsoft.com/en-us/windows-hardware/drivers/hid/virtual-hid-framework--vhf-) · [键盘输入](https://learn.microsoft.com/en-us/windows/win32/inputdev/about-keyboard-input) · [鼠标输入](https://learn.microsoft.com/en-us/windows/win32/inputdev/about-mouse-input) · [Raw Input](https://learn.microsoft.com/en-us/windows/win32/inputdev/about-raw-input)
- **手柄**可以按游戏验证。需要确认界面操作是否齐全、游戏失焦后是否继续读手柄，以及是否影响同机其他应用。ViGEmBus 模拟 Xbox 360 和 DualShock 4 手柄，项目已停止更新。手柄是否在后台生效由游戏及输入 API 决定。例如，Windows 上的 GameInput 默认把输入交给有焦点的应用，后台接收需要游戏显式启用。 [ViGEmBus：模拟设备](https://github.com/nefarius/ViGEmBus#emulated-devices) · [ViGEm 停止维护声明](https://docs.nefarius.at/projects/ViGEm/End-of-Life/) · [Microsoft：GameInput 焦点行为](https://learn.microsoft.com/en-us/xbox/gdk/docs/features/common/input/porting/input-porting-xinput?view=gdk-2604#application-focus)
- **独立设备**可作为需要实体输入隔离时的备选，让游戏与自动化在独立设备上运行，前台输入留在工作设备。该方式需要额外设备，并需在目标设备上重新验证游戏和远控环境。
