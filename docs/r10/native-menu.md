# Windows 原生菜单实窗验收

`acceptance --native-menu <新标识>` 在独立非输入桌面启动无参数的验收版客户端，用进程内虚拟事件操作菜单，依次查看首页河谷、单人世界说明、多人表单、设置和缩小后的首页，最后点击“退出游戏”。全程不启动世界、不联网，不使用系统键鼠、输入法、剪贴板或音频设备。

进入世界核对生存面板、聊天回显与重开请用[单人生存实窗验收](native-world.md)，设备建造、仪表读数和设计导入见[工业沙盒验收](native-industry.md)。

## 复跑

1. 在本树根目录用 PowerShell 7.4+，独占 Cargo 和图形时段。按[原生实窗复跑](native-window.md#复跑)执行第一段构建命令，生成新的 32 位小写十六进制 `$id` 和构建记录。启动器核对哈希、构建特性和 `exa-native-menu-v1` 标记，仅菜单模式对子进程设置 `EXA_R10_NATIVE_MENU=1`。
2. 在同一会话按[现场检查](gpu-guard.md)定义 `$since` 和 `function Test-ExaGraphicsState`，然后执行下段。每轮使用独立用户目录、非输入桌面和 Job（控制器限时 90 秒，Job 限时 240 秒）。设备丢失、重置或隔离异常立即停测并保留现场。

```powershell
Test-ExaGraphicsState 'before'
try {
    "target/debug/examples/acceptance.exe --native-menu $id" > "$d/command.txt"
    & target/debug/examples/acceptance.exe --native-menu $id *> "$d/launch.log"
    if ($LASTEXITCODE) { throw 'Check launch.log, stdout.log and the report for this run' }
} finally {
    Test-ExaGraphicsState 'after'
}
Get-Content "$run/native-menu.json"
```

3. 人工核对 `home.png`、`river.png`、`single.png`、`multiplayer.png`、`settings.png`（1280×800）和 `small.png`（961×601）中的中文、聚焦框和内容，再用以下命令只读复核同一轮报告和原图（要求 4 个大窗正例通过、12 个错页互换全部拒绝）：

```powershell
$env:EXA_R10_MENU_ID = $id
cargo +stable test --locked --jobs 2 -p exa-desktop --features acceptance --example acceptance review_captured_pages -- --ignored --nocapture
if ($LASTEXITCODE) { throw 'Window capture or cross-page review failed' }
```

## 判读

- 先看 `native-menu.json` 的 `passed`、窗口 PID、两份退出码和超时标记，再核对 `audit` 与 `sha256`。启动器要求窗口归属同一 PID 和 Job，并等待 Job 清空。
- [事件审核](../../crates/native-desktop/examples/acceptance/desktop/menu/route.rs)逐行检查 `out/events.jsonl`：每个 `virtual` 在 `after_present` 对应的呈现后投递，下一帧消费；一次合成预编辑、一次提交并附带重复字符回显，实际布局须变成完整测试名且不重复；设置从自动改为 100% 且仅保存一次；缩放请求后须见实际尺寸变化；最后触发 `RequestExit`。每帧要求自由光标、零世界绘制、未连接、未开服。
- 逐字节检查 `user/settings.cfg` 的首次保存格式与默认值。隔离用户目录除驱动着色器缓存外拒绝重解析点、身份、证书、世界、设计和其他文件。
- [像素审核](../../crates/native-desktop/examples/acceptance/desktop/menu/images.rs)检查不透明 sRGB RGBA8、尺寸、控件色带，以及首页两帧间隔至少一秒时河面与草木的动态像素变化（塔身对照区保持不变）。

## 菜单文字裁剪与证书重试回归

- **文字裁剪**：[菜单布局](../../crates/native-ui/src/menu/layout.rs)在五种尺寸/DPI 组合、四档界面缩放、三个子页下核对标题和首行竖向范围（含 640×400 小窗单人页字号收缩与按钮点击），运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib menu:: -- --test-threads=1`。
- **证书失败与重试**：[菜单](../../crates/native-ui/src/menu.rs)将文件缺失、DER 解析失败和握手证书不匹配转为中文提示，不降低 TLS 校验。配置空闲硬件 `EXA_R10_ADAPTER`、全新 `EXA_MENU_GPU_DIR` 及本轮独立服地址 `EXA_MENU_ADDRESS`（先生成另一台独立服的 `other.der`，再启动使用 `current.der` 的目标独立服），可运行离屏复核：

```bash
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --lib --features offscreen offscreen::menu::certificate_retry -- --ignored --exact --test-threads=1 --nocapture
```

[测试](../../crates/native-desktop/src/offscreen/menu.rs)依次验证缺文件、无效 DER、异服证书三次拒绝与中文警告回读，再切换为本轮证书完成唯一一次登录，核对三次失败时的旧作用域请求全部被拒、断线回首页退出后身份锁释放且未创建本地世界。
