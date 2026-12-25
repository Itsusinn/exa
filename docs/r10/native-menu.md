# Windows 原生菜单实窗验收

核对首页是否能在世界材质安装前显示，见[照片地表三模式复核](native-materials.md)。

`replay_pair --native-menu 新标识` 在独立非输入桌面启动无参数的验收版客户端。它用进程内虚拟事件操作实际菜单，依次查看首页河谷、单人世界说明、多人表单、设置和缩小后的首页，最后点击“退出游戏”。全程不启动世界、不联网，不使用系统键鼠、输入法、剪贴板或音频设备。玩家当前桌面不会出现游戏窗口。

要实际进入世界并核对生存面板、服务端聊天回显与同档重开，请用[单人生存实窗验收](native-world.md)。工业设备建造、仪表读数和设计导入见[工业沙盒验收](native-industry.md)。

## 复跑

1. 在本树根目录用 PowerShell 7.4+，独占 Cargo 和图形时段。按[原生实窗复跑](native-window.md#复跑)执行第一段构建命令，使用本地缓存，生成新的 32 位小写十六进制 `$id` 和本轮构建记录。核对 AMD Radeon RX 7900 XTX 和驱动 32.0.31036.5004。只用本树可信工作区，实际运行固定为 `target/debug/exa.exe`。启动器核对哈希、构建特性和两种验收标记，菜单另需 `exa-native-menu-v1`。只有菜单模式对子进程设置 `EXA_R10_NATIVE_MENU=1`。
2. 在同一会话按[现场检查](terrain-buffer-benchmark.md)复制从 `$since=(Get-Item $d).CreationTime.AddMinutes(-1)` 到 `function Test-ReplayState` 定义结束的部分。仅定义函数，然后执行下段。每轮使用独立用户目录、非输入桌面和 Job。控制器限时 90 秒，Job 限时 240 秒。设备丢失、重置、桌面或隔离异常立即停测并保留现场，禁止自动重试。前置检查失败不算实跑。

```powershell
Test-ReplayState 'before'
try {
    "target/debug/examples/replay_pair.exe --native-menu $id" > "$d/command.txt"
    & target/debug/examples/replay_pair.exe --native-menu $id *> "$d/launch.log"
    if ($LASTEXITCODE) { throw 'Check launch.log, stdout.log and the report for this run' }
} finally {
    Test-ReplayState 'after'
}
Get-Content "$run/native-menu.json"
```

3. 核对六张原图中的中文、聚焦框和实际内容。另用以下命令只读复核同一轮报告和原图。在内存中将四个大窗页面分别按四种页面审核，要求 4 个正例通过、12 个错页全部拒绝。此测试不启动客户端，也不会改写运行目录或将失败改判为实窗通过。

```powershell
$env:EXA_R10_MENU_ID = $id
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair review_captured_pages -- --ignored --nocapture
if ($LASTEXITCODE) { throw 'Window capture or cross-page review failed' }
```

## 判读

- 先看 `native-menu.json` 的 `passed`、窗口 PID、两份退出码和超时标记，再核对 `audit` 与 `sha256`。仅有客户端 `out/result.json` 成功不足以通过。启动器要求窗口归属同一 PID 和 Job，等待 Job 清空。原[漫游验收](native-window.md)仍使用 `--native-window`、`--demo` 和独立的 `native-window.json`。
- [事件审核](../../crates/render-wgpu/examples/replay_pair/desktop/menu/route.rs)逐行检查 `out/events.jsonl`。系统尺寸与焦点单列。每个 `virtual` 在 `after_present` 对应的呈现后投递，下一帧消费。入口 `page/focus/scale_percent` 衔接上帧派发后的 `after_*`。一次合成预编辑、一次提交并附带重复字符回显，实际布局须从预编辑变成完整测试名且不重复。设置只允许一次保存，从自动改为 100%。缩放请求后须见实际尺寸变化和系统事件。最后一对按下、释放触发 `RequestExit`。每帧要求自由光标、零世界绘制、未连接、未开服。
- 逐字节检查 `user/settings.cfg` 的首次保存格式与默认值。隔离用户目录只另允许 AMD 驱动在 `.cache/AMD/DxcCache` 和 `.cache/AMD/VkCache` 下的十六进制与点号命名的 `.parc` 缓存，拒绝重解析点、身份、证书、世界、设计和其他文件。
- [像素审核](../../crates/render-wgpu/examples/replay_pair/desktop/menu/images.rs)检查不透明 sRGB RGBA8、尺寸、罐壁明暗和带文字的控件色带。首页需四行按钮，单人页需三行按钮与两段说明，多人页需三个有内容的输入框及连接、返回，设置页需至少七行选项与右侧读数。首页两帧景观时间相隔至少一秒，河面、草木区域各须超过 100 个像素有 RGB 通道差大于 3，塔身对照区应无此变化。判据针对当前主题、布局与测试环境，不能代替中文可读性检查。

## 2026-12-21 实测

基线 `694f5e4`，Windows debug，Vulkan 独显，AMD 26.7.1 (LLPC)，DPI 1.25。以下标识均对应本树 `target/r10-native-标识/`，同名 `.build.json` 绑定构建记录，`.logs/` 保存构建、命令和前后检查。三轮验收版 SHA-256 均为 `c1c78776efe88b662b8d8ee34688777d22cf62a32f4848a8f822ad4326508877`。

- 首轮 `0615b6039b954a25b937393ec3c9a649` 运行并退出，审核因未识别隔离用户目录中的 AMD 缓存失败。离线检查还发现首帧前有临时系统尺寸，首页浅色标志被误认成悬停按钮。限定缓存路径与文件类型、区分首帧前系统事件并检查浅色按钮中段后，原件离线复核通过，保留首次失败报告。
- 新轮 `10c6c7d47b904610b900d9ce03c3665f` 通过。PID 和窗口 PID 均为 29324，退出码均为 0。19 批虚拟输入，150 次呈现，8879 毫秒。第 95 帧保存，第 150 帧由按钮退出。首页间隔约 1.078 秒，河面变化 6737 像素，草木 17571，塔身 0。下表前五张为 1280×800，最后一张为 961×601。
- 漫游回归 `78e6dc2c7bd448099de2b650003e25a9` 通过。三轮前后均未发现相关异常事件或进程残留。CPU 与复核日志在 `target/r10-m5e2-f89d9708be8240d2bd9565bea0541e73/`。默认 6 项、全特性全目标 120 项通过，后者略过 5 项实录测试，其中菜单交叉复核已单独运行，见 `13-menu-swap.log`。首页替换单人页及其余 11 种错页均被拒绝。

| 回读文件 | 呈现序号 | SHA-256 |
| --- | ---: | --- |
| home.png | 27 | `8ed8749e7525a84df3e1d1171444d3c0eb931f8f5e4885e87e070b1a6ccd7742` |
| river.png | 29 | `e6c4b3eb6e6a23777a7dd88d2ce1649f7ee16effed948a0a1fe0cece0c74f42a` |
| single.png | 55 | `b6437d59260d6093a2916ace70686ae34bc2e93886fa1eb2a6f7ff091305bc2b` |
| multiplayer.png | 89 | `eabb4620f9bc4e91acf82a8d4bf0f0d824e9c2f31384a65c6f2d2d3bbb97ee21` |
| settings.png | 121 | `ef82abc59a52c287ae88c170f876fb10c8f0531da4613b14b43461713dcdee0b` |
| small.png | 148 | `e3377a8062141ba03a5dc3d7b10971b0a7927c84c022ee63c88cf4e3362e5f50` |

原图可读中文标题、按钮、单人说明和设置值。多人名称只显示一次“林川”，隔离证书路径超过单行输入框宽度，截图仅见前段。小窗首页焦点仍在“设置”，虚拟指针悬停“退出游戏”。未测真人键鼠、系统 IME、剪贴板、音频、网络、进入世界、跨屏 DPI、发布包或物理扫描输出。呈现序号不等同于逐帧 GPU 完成，含回读和写盘的用时不作为帧率依据。

## 菜单文字裁剪回归

[菜单布局](../../crates/native-ui/src/menu/layout.rs)给贴边标题和说明留出取整余量。单人页的可用高度低于 160 逻辑点时，标题字号从 30 调至 24，取消标题后的 6 点附加间距，以便同时显示换行说明和首个焦点按钮。[实窗驱动](../../crates/native-desktop/src/check/menu/route.rs)在单人、多人和设置页等待读回及读回当帧都要求对应标题的原始浮点字框完整。

在本树设置可用的系统字体目录后，运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib menu:: -- --test-threads=1`。[标题测试](../../crates/native-ui/src/menu/tests.rs)在五种尺寸和 DPI 组合、四档界面缩放、三个子页下同时核对标题和首行竖向范围，分别使用系统字体及无字体布局。640×400、2 倍 DPI 另核自定义和默认存档说明、标题间距及沙盒按钮点击。无字体分支只验布局。

Linux 证据位于 `target/linux-r10`。修前 `menu-title-LCUiqroQ` 的设置标题在 1.25 倍时上缘越界 0.012497 逻辑点，`menu-title-924hPF1f` 的小窗单人标题因滚动越界 8 点，`menu-title-gt4soDpG` 的存档说明左缘越界 0.1 点。修后 `menu-title-cCHJqd3l` 菜单 12 项及全特性 UI 106 项通过，后者忽略 9 项。临时记录 `menu-probe-Rh4aWZzk` 和 `menu-probe-RQtC0dyY` 的 464 个控件矩形中，仅小窗单人页自动和 125% 两档各三个按钮位置改变。Windows GNU 交叉检查见 `menu-check-KM6Za5Cx`，仍需按上文重跑 Windows 实窗。

## 独立服证书失败和菜单重试

[菜单](../../crates/native-ui/src/menu.rs)和窗口标题将已知的文件读取、DER 解析和握手证书校验错误转换为中文提示。会话仍保留原诊断，未改变 TLS 校验、信任来源或协议。匹配依赖当前错误文本，其他错误保留原提示。证书路径在多人设置中仍可编辑。

用 [Vulkan 离屏配置](native-station.md#linux-仪表离屏复核)和本树空目录 `EXA_MENU_GPU_DIR`。先用 `cargo +stable build --offline --locked --jobs 2 -p exa-server --bin exa-server` 构建独立服。串行开启两次，设 `EXA_GAME_MODE=sandbox`、`EXA_SHUTDOWN_ON_STDIN_CLOSE=1`，各用新回环端口 `EXA_BIND`、独立子目录和其中的 `EXA_SAVE_PATH`，两次 `EXA_CERT_PATH` 分别指向测试根下的 `other.der`、`current.der`。首服就绪后关闭标准输入并确认保存退出。第二次就绪后将 `EXA_MENU_ADDRESS` 设为该服回环地址与端口，运行下列命令。结束后同样关闭标准输入，核对保存、正常退出及两份日志。

```bash
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --lib --features offscreen offscreen::menu::certificate_retry -- --ignored --exact --test-threads=1 --nocapture
```

[测试](../../crates/native-desktop/src/offscreen/menu.rs)按 egui 实际文字中心虚拟按下、松开，逐次打开多人页并连接。使用同一控制器、同一身份与同一信任文件路径，检查失败后无已发布世界、待执行输入或会话来源。先缺文件，再放入无效 DER，随后使用另一台服的证书，最后换成本轮证书。仅允许一次成功登录。成功后用三次失败时的作用域分别提交过期请求，全部须拒绝。断线后回首页点击退出，验证身份锁释放和客户端没有新建本地世界。

在 `target/linux-r10/vulkan-1798139600045534310` 复现缺证书诊断包含本机路径、占七行、退出按钮不可见。修后 `vulkan-1798139742456533961` 九幅 1280×800 离屏回读，三种中文警告区域分别有 1125、915、1104 个橙色像素，首页四个按钮文字完整。独立服仅一次预期的 BadSignature 握手拒绝，一次登录、一次断开并保存。另有 `menu-check-1798139735638055748` 在三组尺寸与 DPI、四档缩放下检查提示和多人按钮字框及重试点击。首版 `menu-check-1798139669687005253` 误把按钮按像素对齐后的外边界当作文字裁剪范围，已改核两个文字原始字框与实际点击结果。

此处未创建系统窗口。实窗标题、系统 DPI、剪贴板和成品包仍需 Windows 验证。证书路径由启动参数提供，重试时测试在隔离目录更换文件，没有自动接受服务器提供的新证书。
