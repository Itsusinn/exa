# exa 原生菜单

## 进入世界

首页用 ↑ ↓ 或 Tab 选择，Enter 确认。单人沙盒和生存默认分别存档，指定存档路径后沿用已有世界的模式。多人页填写服务器地址、名称和对应的 DER 证书。连接期间可以取消。游戏中按 Esc 打开菜单，世界继续运行。返回游戏后再左击画面开始控制视角。

设置中点选或按 ← → 切换选项。单独修改阴影、粒子、全局光照或抗锯齿会切到自定义。换用其他预设后仍能切回先前的自定义画质。拖动滑块或点数字输入视野、灵敏度和世界音量。世界静音与界面音效独立。用 PgUp / PgDn 翻页，Esc 逐层返回。偏好由宿主应用，显示选项的实际效果需相应渲染模块支持。

## 桌面接入

本包只生成 CPU 界面。使用同一份 egui 0.37.0 上下文，由桌面接管平台输入、剪贴板、IME、绘制和控制器副作用。

1. 用 `theme::fonts::install_windows` 初始化一次。优先读取 Windows 已安装的微软雅黑 UI，依次尝试微软雅黑、Noto Sans SC、思源黑体、等线和宋体。缺少粗体时标题沿用常规字重。没有可用的中文字体时，请在启动器显示返回的目录和安装提示。禁止把系统字体复制进资源或发行包。egui 与 epaint 使用 MIT 或 Apache-2.0 许可，未启用内嵌默认字体。标志按项目原有 [exa.svg](../godot/materials/exa.svg) 坐标绘制。
2. 将 `Controller::open` 使用的启动参数和返回的设置值交给 `Menu::new`。同步会话后、分派事件前调用 `Menu::sync`。按顺序处理失焦、释放键和控制器的每个 Effects。菜单可见时把输入交给 egui，并让 `Controller::event` 知道事件已消费。游戏中由控制器发出 `Open(Pause)` 后调用 `Menu::pause` 并立即 `set_ui`，不再转发这次 Esc。
3. 用 `theme::pixels_per_point` 根据界面偏好、物理尺寸与系统 DPI 倍率计算有效倍率。将其写入当前 viewport 的 `native_pixels_per_point`，客户区和绝对指针坐标都除以该倍率。跳过最小化的窗口。每次显示帧调用一次 `Menu::run`，或用 `run_with` 在同一帧内绘制游戏界面。多遍布局回调里不派发命令。
4. 处理返回的 `ui` 时仅对 Some 调用 `Controller::set_ui`。关闭菜单的最后一批输入仍标记为 `consumed`，不能用它捕获鼠标。将 `cue` 交给现有 Mixer。接收 `full` 的平台输出和视口请求，按实际 `pixels_per_point` 细分形状，绘制前上传纹理，绘制后释放纹理。背景和菜单实际完成呈现后才回报 `Controller::menu_presented`，交由控制器判断两帧门槛。
5. 每帧最多消费一次 `action`。Start 调用 `Controller::start(&startup, startup.launch.mode)`，失败用 `Menu::error` 返回首页。Disconnect 和 RequestExit 分别调用 `disconnect` 和 `request_exit`，继续 tick 至首页或 Exited。Settings 调用 `apply_settings`，同步桌面偏好并更新原 `SettingsFile.values`。串行保存后用 `Menu::saved` 反馈结果，失败可重试。文件读写与控制器均由宿主管理。

## 验证边界

`cargo +stable test --locked --jobs 2 -p exa-native-ui` 用隔离目录和虚拟输入驱动生产控制器与 egui 控件。连接测试在控制器推迟启动期间取消，不连接网络。暂停测试仅使用内存中的离线模型。无系统中文字体的 CI 仅在测试中允许 egui 使用缺字框，仍检查交互、控件边界和缺字诊断。

在安装了微软雅黑 UI 常规与粗体的 Windows 上，另运行 `cargo +stable test --locked --jobs 2 -p exa-native-ui windows_yahei_glyphs_and_regular_fallback -- --ignored`。此项要求两个真实字体集合，检查字面、中文、拉丁字符、数字、方向符号及无粗体回退。普通 CI 结果不能代替字形验收。CPU 布局、字形和三角化检查不覆盖实窗、硬件输入、图形后端、实际听感或 TLS 连接。
