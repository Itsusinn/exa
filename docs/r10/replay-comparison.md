# R10-C1b / C2b 离线回放对照

[compare](../../crates/render-wgpu/examples/compare.rs) 只读已完成的 [B2 场景包](../../crates/render-scene/README.md)、[B3 窗口回放](godot-replay.md) 和 [B4 离屏回放](../../crates/render-wgpu/README.md)或 [C2a 实窗回放](wgpu-window.md)。只开启 `compare` 时新增的可选依赖只有现有 png，不加载 Godot、wgpu、窗口或服务器。默认特性、正式客户端和独立服不变。本工具核对同一份逻辑负载与采样颜色，不给出性能结论。

## 在仓库根目录复跑

Windows PowerShell 7，stable，以下依次运行。原始证据和对照产物都留在被忽略的 target 下，不提交或分发。在新工作树先按上面三份说明生成同一 R6 路线的包和两端回放，替换路径及独立记录的清单指纹。不要从待测目录自行选择指纹。批次数、ID、时钟和采样清单随包重建。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD\target"
$b = 'target/r10-b2-7fd24d1c/run1'
$fp = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$g = 'target/r10-b3-4dbec3c6-64223f'
$w = 'target/r10-c1a-a98e870d-9ae4'
$o = 'target/r10-b4-10b8b307-ef58/final'
$r = "target/r10-c1b-$([guid]::NewGuid())"
New-Item -ItemType Directory $r -ErrorAction Stop | Out-Null
$env:EXA_SAVE_PATH = "$PWD\$r\world3d.bin"
$env:EXA_IDENTITY_PATH = "$PWD\$r\client.uuid"
$env:EXA_CERT_PATH = "$PWD\$r\cert.der"
$env:EXA_SETTINGS_PATH = "$PWD\$r\settings.cfg"
foreach ($mode in 'capture','no-readback') {
    cargo +stable run --locked --jobs 2 -p exa-render-wgpu --features compare --example compare -- $b $fp "$g/$mode/out" "$w/$mode/out" $mode "$r/$mode"
    if ($LASTEXITCODE) { throw $mode }
    cargo +stable run --locked --jobs 2 -p exa-render-wgpu --features compare --example compare -- $b $fp "$g/$mode/out" "$o/$mode/out" $mode "$r/b4-$mode" --b4-log "$o/$mode/stdout.log"
    if ($LASTEXITCODE) { throw "B4 $mode" }
}
cargo +stable run --locked --jobs 2 -p exa-render-wgpu --features compare --example compare -- $b $fp "$g/capture/out" "$w/probe/out" probe "$r/probe"
if ($LASTEXITCODE) { throw 'probe' }
```

参数顺序为包目录、外部 SHA-256、Godot out、wgpu out、模式、全新输出目录。父目录需已存在且位于本树 target 中，输出不得在三个输入目录内。仅使用可信本地文件。B4 原轮早于设备选择功能，缺少 expected 和 device_type。只在显式追加 `--b4-log` 和对应 stdout.log 时接受这种旧格式，按原轮日志核对实际设备全名、独显类型、PCI 字段、驱动、Vulkan 和完成总数。旧轮没有可复核的预选名称。当前格式仍要求这两个字段，expected 非空时必须匹配设备全名。先调 `Package::open_expected` 核验清单、几何、引用、完整轨迹与版本，再建输出。包错误只在标准错误报告。此后以进程成功且 `comparison.json` 的 passed 为真作为通过条件。格式、证据或批次错误在首处停止，像素超限仍计算全部可读帧并保留差图。每次复跑使用新目录。

## C2b 窗口证据

运行 [Windows 复跑与历史实录命令](wgpu-window.md#构建与隔离启动)。`compare PACKAGE SHA256 GODOT_OUT WGPU_OUT window|window-check NEW_OUTPUT` 强制 Godot 使用 no-readback，不接受 --b4-log。将 EXA_R10_ADAPTER 设为指定设备全名时，同时核对两端报告。当前 wgpu 必须给出匹配的 expected。各 out 上级须保留 exit.txt 和 stdout.log，Godot 另需 engine.log，wgpu 另需含桌面名的 launch.log。原 B3 和 C2a 无 launch.json，只有新启动器验证实际桌面可见窗口和独立子进程退出。重新审计时若有 launch.json，也检查两份退出码、PID、超时、桌面、设备、模式和启动指纹。原始日志和报告属于可信本地记录，无法由离线工具证明产生过程或防止整套伪造。

[窗口审计](../../crates/render-wgpu/examples/compare/window.rs)在下述逐批核对之外，要求实际 Vulkan 表面为能力表中首选的 8 位 sRGB 格式、Opaque、Auto、单队列、请求最大帧延迟 2、Immediate、无主动帧率限制，与 B3 关闭 VSync 和限帧对齐。逐批核对初始配置、序号、尺寸、代次、获取、上传、提交、呈现调用与返回的先后，独立核验 GPU 完成和排空。拒绝重试、Suboptimal、跳批、额外重配、意外回读标记、激活或未有序销毁。原批次的 captures 为零，双方无 PNG。window 仅允许 RENDER_ATTACHMENT。无法从记录推知驱动排队深度、物理扫描或显示丢帧。

window-check 允许交换链另有 COPY_SRC。仅在原批次全部排空后验三帧，复核末批姿态、选择、投递、WM_SIZE 计数、配置顺序、提交、映射与写盘边界。按原尺寸、960×640、恢复原尺寸检查三个固定格式文件名与不透明 sRGB RGBA8 图像。复用 [CPU 投影](../../crates/render-wgpu/src/reference.rs)从包重新光栅化，核对每张图的确定前景和背景、三类像素计数及恢复前后像素一致性。不审计边缘内的精确颜色、ID 或深度，不生成 Godot 缩放截图。诊断在 comparison.json 的 window.diagnostics，frames 只列跨端截图对照。window.normal_present_returns 只计应用呈现调用正常返回，scanout 和 display_drops 保持 null。

## 核验范围

- [解析和设置](../../crates/render-wgpu/examples/compare/records.rs)拒绝重复 JSON 键、缺失必需字段、空行、错序、多余或截断的记录。按值核对有序数组、整数和显式 null，包括 B3 用双精度表示的整数。姿态、FOV 和裁面按 f32 对齐。两端清单和几何指纹、模式、成功和零残留必须一致。核对设备全名、Vulkan、视口、缩放和单采样。B3 为 Windows Forward+，关闭 MSAA、屏幕 AA、TAA、垂直同步和帧率限制。离屏 wgpu 为硬件设备、反向深度 Depth32Float、Rgba8UnormSrgb、无呈现。B3 只报告适配器名称和 API，不能独立辨别两块同名显卡或验证驱动二进制相同。
- [逐批重建](../../crates/render-wgpu/examples/compare/audit.rs)从 B2 每步取 session、tick、batch、末批、机位、cut、逻辑中心、两种 epoch、sim_tick、logical_ms、门控、编辑与完整计划。clock_tick 在 B2 等于 sim_tick。authority_tick、clock_sync 和 terrain_revision 由读包校验，两宿主没有另记这些字段。按有序上传和释放维护驻留 ID，逐项比对两端 upload、visible、fallback、release、live 和 close，重连首批不得残留旧会话。按几何面和工业平移重算非空网格、对象、画廊实例、上传与可见三角形、wgpu 缓冲数和字节、非空 submitted 顺序及逐面调用。用 [Cut](../../crates/render-wgpu/src/lib.rs) 排除画廊与回退，重算近段、编辑段、完整列、根、guard 和末批门控。空段也计逻辑覆盖。该步骤复用 B4 的覆盖算法，以 B2 计划和 B3 独立报告交叉核验。
- 两端分别检查绘制帧连续、批内时序、相邻批不倒退。wgpu 还核对编码、提交、完成回调、回读等待和末尾排空。异步完成可晚于普通批的 end_us。B3 的 elapsed_ms 从脚本启动起算，行时间从引擎启动起算。B3 的 post_draw 不证明 GPU 完成或物理显示。每批 `draws.json` 和汇总分列视口统计、全量投递，前者受 Godot 剔除和合批影响。
- capture 从重建后的根数与中心调用 [Samples](../../crates/render-wgpu/src/lib.rs)，对应 [B3](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_replay.gd) 的森林非零未齐根数变化、飞行末批中心变化、其余末批。逐行只许出现该批预期的文件名，目录只许预期的非空普通文件。no-readback 仅允许 result.json 和 batches.jsonl，无 png 字段，wgpu captures 为零。该检查不能直接观测进程内部是否读回。
- probe 是 B3 capture 对 [C1a](gpu-probes.md) 的补充复核。检查原批与固定编辑机位的探针行、标签直方图总数与合法 ID、CPU 核对记录和映射摘要，核对三平面文件名、长度和采样 RGBA 与 PNG 一致。未重新光栅化 CPU 参考或重新验证全部深度。旧报告没有每张图的独立可信摘要，无法鉴别两端同时换成内容相同的伪造图、等像素帧互换或落在容差内的改动。

## 固定颜色判据

[逐像素比较](../../crates/render-wgpu/examples/compare/images.rs)要求包指定尺寸，Godot 为带 sRGB 标记的 RGB8，wgpu 为带 sRGB 标记且完全不透明的 RGBA8。拒绝动画、纯色、截断和格式错误。在左上原点、零起点的同一坐标比较 RGB 编码值，不做配准、缩放、线性化或边缘豁免。

| 每帧指标 | 通过上限 | 用途 |
| --- | ---: | --- |
| 通道绝对差最大值大于 2 的像素占比 | 0.1% | 两端量化各留一个编码级，另容许少量边缘覆盖变化 |
| RGB 全通道平均绝对差 MAE | 0.5 | 检出整幅偏色，即使每像素变化较小 |
| 超差像素的最大八连通分量 | 32 像素 | 检出连续轮廓或明显块状错位 |
| 任意滑动 16×16 窗内超差数 | 32 像素 | 检出局部密集但彼此断开的异常 |

四项必须同时成立。投影视图运算顺序、光栅边缘归属、深度和输出舍入可能造成零散大差值。这些工程阈值在首次实跑前统一设置，未按帧调整，也未证明跨 GPU 的误差上界。记录最大差值及首个位置、通道序号（RGB 为 0、1、2）、两侧颜色、超差数和比例、连通分量首点、滑窗峰值右下角，以及精确清屏色 #97b9d0 掩码异或数。颜色掩码可能误认同色几何，单个极值和掩码异或另列观察。`diff-*.png` 用灰度放大 24 倍表示容差内差值，红到黄表示超差，青色优先标出背景分类改变。满覆盖森林和航拍还从边界四连通消去外部背景，分别计剩余像素、交集和前八个例子的八邻域，避免共同异常被零差值遮住。

## 复跑负例与检查

在上面的全新目录中仅操作副本。错图例保留原名和日志，将森林图换成同轮航拍图。新包请从该轮清单选择对应文件。

```powershell
$bad = "$r/wrong-image-input"
Copy-Item "$w/capture/out" $bad -Recurse -ErrorAction Stop
Copy-Item "$w/capture/out/002-00-aerial.png" "$bad/001-17-forest.png" -ErrorAction Stop
cargo +stable run --locked --jobs 2 -p exa-render-wgpu --features compare --example compare -- $b $fp "$g/capture/out" $bad capture "$r/wrong-image"
if ($LASTEXITCODE -ne 1) { throw 'wrong image should fail' }
$missing = "$r/missing-input"
New-Item -ItemType Directory $missing -ErrorAction Stop | Out-Null
Get-ChildItem "$w/capture/out" | Where-Object Name -ne '001-17-forest.png' | Copy-Item -Destination $missing
cargo +stable run --locked --jobs 2 -p exa-render-wgpu --features compare --example compare -- $b $fp "$g/capture/out" $missing capture "$r/missing"
if ($LASTEXITCODE -ne 1) { throw 'missing image should fail' }
cargo +stable run --locked --jobs 2 -p exa-render-wgpu --features compare --example compare -- $b ('0'*64) "$g/capture/out" "$w/capture/out" capture "$r/wrong-sha"
if ($LASTEXITCODE -ne 1) { throw 'bad package should fail' }

cargo +stable fmt -p exa-render-wgpu --check
cargo +stable test --locked --jobs 2 -p exa-render-wgpu
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --all-features --all-targets
cargo +stable clippy --locked --jobs 2 -p exa-render-wgpu --all-targets --all-features -- -D warnings
cargo +stable tree --locked -p exa-render-wgpu --features compare -e normal
git diff --check
```

## 本机记录

2026-12-21，起点 `a421be07c7922b587fe288b3ab15e7276eb2ae14`，包的几何 SHA-256 为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。原始两端记录的设备均为 AMD Radeon RX 7900 XTX。离线产物根为 `target/r10-c1b-a421be07-4b9f/`。主对照读 capture 和 no-readback，另读 probe、b4-capture、b4-no-readback-log。每组见 comparison.json、draws.json 和有回读时的差图。pilot 为初跑，b4-no-readback 是未提供旧版设备证据时的拒绝记录。

- 133 步，288 批，从会话 1 的 0.0 到会话 2 的 132.15。5,489 个上传 ID 含 2,535 个空网格，上传 5,920,014 个三角形，批内释放 5,002 个，close 再释放 487 个，剩余 ID 和对象均为零。Godot capture 绘制帧 152–439，无回读 145–432。wgpu 两轮都是 1–288，288 次完成回调。两端无回读目录都只含两个日志。
- Godot 视口共 46,537 次调用、57,089,494 个图元。wgpu 共 167,363 次调用、174,134,132 个投递三角形。两者不能当作相同的 GPU 工作量或相同的计时区间。
- 22 对 1280×800 图均在固定判据内，22,528,000 个像素中有 230 个超差，背景掩码异或 52 个。城堡 MAE 最大，约 0.050955。画廊超差数最大，59 个，约 0.00576%。最大通道差为 176，在 130.1 的 (414,212)，Godot 为清屏色，wgpu 为 (66,46,32)。航拍有 36 个超差，其中 32 个背景分类不同，最大连通分量 13，滑窗峰值 14。请保留这些局部差异继续排查，不能由通过判据推断逐像素一致。
- 森林 1.17 和航拍 2.0 均有 81 根、82,944 列。森林两端各一个孤立背景像素，交集为 (159,221)，八邻居均为 #406534。航拍两端均为零。探针轮的同位置也为 #97b9d0。[C1a 几何复核](gpu-probes.md)记录 CPU 射线在资源 762 的 T 形连接附近命中，属于投影边缘不确定样本。该共同现象未解决，不能据此断言世界几何开缝，也未更改共享几何。
- 三次有回读的帧数、超差总数和背景异或总数一致，两次无回读都为零帧，汇总见 summary.json。wrong-sha.log 记录指纹错误。missing 缺森林图。wrong-image 仅森林帧失败，730,659 个超差像素，MAE 约 53.92，全部 22 张差图保留。stale 在无回读副本中用首批首个 ID 替换末批首个驻留 ID，报会话 2 第 132.15 批预期 5002 却收到 0。no-close 从副本删除 close 后报缺字段。五个负例均退出 1。
- 默认测试 6 项，全特性全部目标 18 项（含 7 项对照工具测试），格式及严格 Clippy 通过。见 default.log、all.log、clippy.log、tree.log。检查没有启动 GPU 或重跑宿主。此处没有验收窗口呈现、帧率、卡顿、其他设备、整条路线的逐帧颜色或正式画质。后续窗口轮可复用批次与像素核验，但需单列交换链格式、呈现和丢帧凭据，当前离屏判据会拒绝 presentation 为真的报告。性能分析应保留无回读轮与各自的计时边界。
