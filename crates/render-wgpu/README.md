# R10-B4 · wgpu 同场景离屏回放

实验程序只读 [B2 v1](../render-scene/README.md)，使用和 [Godot B3](../../docs/r10/godot-replay.md) 相同的轨迹、批次和公共画质。B4 离屏路径没有窗口、输入、音频、网络、存档或生产客户端入口。**离屏提交和 GPU 完成均不能证明窗口呈现。** 独立的 [C2a Windows 实窗回放](../../docs/r10/wgpu-window.md) 需显式开启 `window` 特性并在隔离桌面启动。涉及 Godot 的双宿主实验仅适用于旧版工程。[现行桌面入口](../native-desktop/README.md)使用原生渲染器。

Windows 使用 [C2b 双宿主复跑命令](../../docs/r10/wgpu-window.md#构建与隔离启动)。`--features pair --example replay_pair` 在独立非交互桌面串行启动指定宿主，并自动核验。仅重新审计实录可用 [CPU compare](../../docs/r10/replay-comparison.md) 的 `window` 和 `window-check`。这两个 example 各自单独构建时均不启用 wgpu。

无回读实窗可以在输出目录参数后加 `--sample`，详见 [D1a2 进程资源采样与对时](../../docs/r10/process-sampling.md)。启动器先预热查询，再从本轮 Job 尽早绑定实际宿主，独立复核可见窗口。v2 明列首窗前样本和 GPU 可观测区间，旧命令不采样。

[D2b3a 正式游戏双靶实测](../../docs/r10/godot-live.md) 使用独立的 `replay_pair --live` 语法。只从 B2 提取姿态和编辑目标，在全新单人世界经回环权威服采掘、保存、重开并核账。该入口没有离线配对或固定日照模式。

使用 [D1b 公共画质实窗基准](../../docs/r10/replay-benchmark.md) 的 release 命令可在同一进程连续重放四遍，单列加载、每批交接、绘制事件和关闭。启动器用 `--bench`，可另加 `--sample`。基准记录只用于采样，完整正确性审计仍用无 `--bench` 的命令。

[D1c2 离线审计](../../docs/r10/bench-report.md) 使用 `--features compare --example bench_report`。只读同包的普通实窗对照与一组或多组双宿主基准，重核工作量，输出逐批、逐场景和逐遍主机计时。带采样的基准自动核对 resources v2，分阶段列出 CPU、内存、逐引擎占用、显存和覆盖缺口。无需启动宿主或采样器。

另见 [C1a 真机深度与可见标识验收](../../docs/r10/gpu-probes.md)。独立的 `probe` 模式对所有原批次回读，并追加固定编辑机位。

[E1a 地形缓冲试验](../../docs/r10/terrain-buffers.md) 保留默认分面布局。显式 `--packed-terrain` 才将单个固体或水表面合并上传。离屏程序在模式后加开关，replay_pair 在新目录后、其他开关前加，compare 在新目录后加，bench_report 在包路径前加。同一报告只接收一种布局。

## 构建和核验

在根目录用 Windows PowerShell 7、Rust stable 和本树 target。各条命令串行执行，非零退出即停止。默认只构建 [CPU 库](src/lib.rs)。二进制要求显式开启 gpu，两个 test 命令均不需要显卡或场景包。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD\target"
cargo +stable fmt -p exa-render-wgpu -- --check
cargo +stable test --locked --jobs 2 -p exa-render-wgpu
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --all-features
cargo +stable clippy --locked --jobs 2 -p exa-render-wgpu --all-targets --all-features -- -D warnings
cargo +stable tree --locked -p exa-server --prefix none
cargo +stable tree --locked -p exa-desktop --features desktop -e normal,build --prefix none
cargo +stable tree --locked --workspace --prefix none
cargo +stable tree --locked -p exa-render-wgpu --features gpu --prefix none
cargo +stable tree --locked --workspace --features exa-render-wgpu/gpu -i wgpu
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features gpu
```

- 采用本机 stable 1.100.1 可编译的稳定 wgpu 31.0.1（包声明最低 Rust 1.87）。关闭默认特性，保留 std、Vulkan 和 WGSL。pollster 0.4.0 只驱动初始化，png 0.18.1 只编码截图。矩阵复用锁内 glam 0.33.12，字节转换复用 bytemuck 1.25.2。只用 exa-render-scene 默认库，无编译器、采集器或服务端依赖。无需 winit 或另一套异步运行时。
- 本次锁文件增加实验包和 65 个依赖包记录，含非 Windows 目标的解析记录。已有包版本未升级，两处 rustc-hash 引用补版本消歧。前三个 tree 输出中没有以 `wgpu ` 或 `wgpu-` 开头的行。最后一条反查只有 exa-render-wgpu 引用 wgpu。

## 真机复跑

只用可信包。四个参数依次是包目录、外部约定的完整小写清单 SHA-256、工作树 target 下不存在的新目录、模式。父目录须存在。程序先用 Package::open_expected 检查实际 JSON、摘要文件、几何哈希、几何布局、时钟、门控和轨迹，再创建设备。干净树先按 B2 说明重建同路线包，为两个宿主共同指定新的目录和指纹。禁止用被测包自行提供的值替代独立期望。固定包的 geometry.bin SHA-256 为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。

在独占图形时段的独立 PowerShell 进程中，完成上面的构建后运行下列命令。只接受 Vulkan 独显或集显。EXA_R10_ADAPTER 按完整名称精确匹配，未设置时取首个合格设备。对照运行必须显式固定型号。任意设备丢失、验证报错、缺少完成通知、回读失败或退出异常均作废。

```powershell
$ErrorActionPreference = 'Stop'
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
$package = 'target/r10-b2-7fd24d1c/run1'
$expected = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$root = (New-Item -ItemType Directory "target/r10-b4-$([guid]::NewGuid())").FullName
foreach ($name in 'wrong-sha','capture','no-readback') {
    $run = "$root/$name"
    $d = (New-Item -ItemType Directory "$run/user").FullName
    $env:APPDATA=$env:LOCALAPPDATA=$env:USERPROFILE=$env:HOME=$env:TEMP=$env:TMP=$d
    $env:EXA_SAVE_PATH="$d/world3d.bin"
    $env:EXA_IDENTITY_PATH="$d/client.uuid"
    $env:EXA_CERT_PATH="$d/cert.der"
    $env:EXA_SETTINGS_PATH="$d/settings.cfg"
    $mode = if ($name -eq 'capture') { 'capture' } else { 'no-readback' }
    $sha = if ($name -eq 'wrong-sha') { '0' * 64 } else { $expected }
    & target/debug/exa-render-wgpu.exe $package $sha "$run/out" $mode *> "$run/stdout.log"
    $code = $LASTEXITCODE
    $code > "$run/exit.txt"
    if ($name -eq 'wrong-sha') {
        if (!$code -or !(Select-String "$run/stdout.log" -Pattern 'unexpected scene fingerprint')) { throw $name }
        continue
    }
    if ($code) { throw $name }
    $r = Get-Content -Raw "$run/out/result.json" | ConvertFrom-Json
    if (!$r.passed -or $r.gpu_completed -ne $r.batches -or $r.remaining_ids -or $r.remaining_objects) { throw $name }
    if (@(Get-ChildItem "$run/out/*.png").Count -ne $r.captures) { throw $name }
}
```

## 画质和交接

- [相机](src/lib.rs) 右手系、Y 向上、零朝向 −Z，按每步 eye、yaw、pitch 计算 `P · Rx(-pitch) · Ry(yaw) · T(-eye)`。用 Y 向上、深度 [0,1] 的有限投影，交换近远参数实现反向 Z。1280×800，垂直 72°，0.05–2048 m，Depth32Float 清零、GreaterEqual、写深度。所有步含 cut 均直接替换姿态，无插值。30 Hz 是逻辑时钟，同一步内多批不推进，不做墙钟配速。
- [WGSL](src/replay.wgsl) 使用 CW 和背面剔除，水同样不透明。线性计算 `base * (0.35 + 0.65 * max(0, dot(normalize(world_normal), normalize(vec3(0.45,0.82,0.35)))))`。地形 RGBA32F，工业用 albedo_linear，模型仅平移，法线已在世界空间。背景 #97b9d0 转线性清屏，Rgba8UnormSrgb 硬件编码。无抗锯齿、缩放、贴图、GI、阴影、雾、动态灯、UI 或额外色调映射。Godot 内部法线打包、投影运算顺序和颜色舍入可能导致差异。
- [GPU 资源](src/gpu.rs) 按新逻辑 ID 逐表面取 Package::planes，重新建立位置、法线、UV、索引、地形颜色及 UV2 缓冲。工业每表面另有平移与颜色实例缓冲。空结果登记无绘制。每批临时资源核对长度、三角形、会话、epoch 和 Batch::accepts。单线程同步构造，没有跨回放的上传任务。Queue::write_buffer 先排队，在同一队列下一次 submit 内先传输后绘制。回执表示主机已接受资源，GPU 完成另计。
- [驻留表](src/scene.rs) 同批切换相机与完整选择，随后移除 release，未选中且未释放的缓冲继续保留。重连核对每个驻留项的 session。close 清选择后依次回收并断言空表，旧提交引用由 wgpu 保持至安全释放。逻辑覆盖从实际选择重算，排除 fallback，八个不同高度的近段才算整列，含空段。检查负坐标、重复、父子交叠、根面积、守卫和驻留远块。仅末批执行 gate，时效、已收及目标总数沿用 B2 计划，无法从画面反推。
- [批次循环](src/main.rs) 每批一次实绘提交，按选择顺序逐表面 draw_indexed，全量送入光栅管线，不做宿主视锥、遮挡或计算着色器剔除，不做池化或跨 ID 复用。每次 submit 成功后注册 on_submitted_work_done，末尾 Device::poll 等待排空并核对每批唯一回调。回调时间含驱动和轮询延迟。仅 capture 在采样批同命令编码器内复制颜色，提交后映射、等待、验非纯色，末尾写 PNG。森林未齐时根数改变、飞行末批中心改变及其他机位末批取图。no-readback 的颜色目标没有 COPY_SRC，无映射、像素或几何回读，只在整轮末尾等待排空。

## 报告和后续复用

`result.json` 含摘要、图形参数、设备和适配器 limits、交接总数、close 顺序和清理断言。load_us 包含完整读包验证，elapsed_ms 从启动到排空，含设备初始化及每批审计，排除末尾日志和 PNG 落盘。无窗口、垂直同步、帧率上限或交换链，未取 GPU 时间戳。

`batches.jsonl` 与 B3 按 (session, tick, batch) 对照。ID 全量保序。JSON 整数按值、相机浮点按 f32 比较。

| 字段 | 含义 |
| --- | --- |
| upload / visible / fallback / release / live | 实际上传回执、选择、计划回退子集、移除和驻留。live 和 edit_sections 为插入顺序 |
| meshes / objects / visible_objects / gallery_instances | 非空 ID 数、驻留实例、选择实例、工业实例 |
| buffers / buffer_bytes | 普通回放当批驻留网格的物理缓冲数量和逻辑字节，排除相机、探针标签、附件、暂存和驱动开销 |
| terrain_layout / upload_api_calls / upload_bytes | E1a 起记录 split 或 packed、当批几何和实例写入次数与字节数 |
| near_sections / guard / columns / roots / far_resources / edit_sections | 主机逻辑覆盖与编辑段，plan 单列 B2 计划 |
| upload_triangles / visible_triangles / gallery_triangles | 单份交接、含实例选择及其中工业的三角形 |
| submitted / draw_calls / primitives / draw_frame | 实际编码的非空 ID、调用、含实例三角形、从 1 起的提交序号。与 B3 引擎裁剪后的视口计数分开解释 |
| start_us → ready_us → published_us → checked_us | 启动后微秒，分别为批次开始、主机资源就绪、切换释放、审计结束 |
| pre_draw_us → encoded_us → submit_us → post_draw_us → end_us | 开始编码、绘制编码结束、开始提交、提交返回、可选回读结束 |
| gpu_done_us / png | GPU 完成回调的主机观测时刻，可晚于 end_us。仅采样批有图片名 |

[Offscreen](src/offscreen.rs) 管理附件和回读，[Renderer::draw](src/gpu.rs) 接受外部颜色与深度视图。C1a 在同一选择、绘制命令和 shader 上增加可选标识输出及深度复制。C2a 按窗口 sRGB 格式创建 Renderer，传入交换链视图和匹配尺寸的深度并在提交后呈现。B4 本身未检查像素深度、标识、接缝和过期。性能对照留给 D。

## 2026-12-21 本机证据

起点 `10b8b307798b6948917261ecbcad26f692e7d938`，Windows dev，Vulkan AMD Radeon RX 7900 XTX，AMD proprietary driver 26.7.1 (LLPC)。适配器 / 请求设备的 2D 边长上限为 16384 / 8192，顶点缓冲槽 16 / 8，单缓冲上限 2 GiB / 256 MiB。完整值在两轮 result.json。无 wgpu 验证或设备错误。

证据在 `target/r10-b4-10b8b307-ef58/final/`。两模式各有 stdout.log、exit.txt、out 和对照 B3 的 draws.csv。另有 wrong-sha、hashes.txt、comparison.log、依赖树、测试和 Clippy 日志。上级目录保留首次实跑，初版 edit_sections 按选择顺序输出，最终改为 B3 驻留顺序并重跑，两次 22 张 PNG 逐字节一致。

- 负测零指纹退出 1，未创建输出。两轮退出 0，均为 133 步、288 批、288 次 GPU 完成通知，5,489 次交接含 2,535 空，5,920,014 个上传三角形，批间释放 5,002，close 487，最终零残留。驻留网格峰值 9,132 个缓冲、243,450,936 字节。无回读轮零 PNG。两轮剔除时间和 png 后逐行相同。
- 对照 `target/r10-b3-4dbec3c6-64223f/{capture,no-readback}/out`，两轮逐批相机、时钟、ID、计划、逻辑覆盖、三角形和清理一致。B4 全量提交 167,363 次绘制、174,134,132 个三角形。B3 视口统计 46,537 次、57,089,494 个图元。两者统计边界和裁剪不同。
- tick 0 近区 392/392，森林根 0 → 8 → 39 → 70 → 79 → 81。森林与航拍末批均 82,944 列、581/581 目标、799 个选择 ID、741,432 个三角形。飞行在 5、43、81、119 跨列，允许部分覆盖。124 着陆，125–128 山地、洞穴、城堡和工业分别为 70、71、71、70 根。6 模型 38 表面共 24 实例，增加 129,280 个三角形。
- 129–131 上层棕色目标由两格减到一格再清空。两段三角形 16/16 → 10/18 → 10/10。132 首批移除旧会话 1,394 个 ID，末批恢复近区和守卫，完整根 0。新 ID 5159、5215 仍为 10/10，重连后的眼高变化使原目标不在画内。
- 同名 22 张 1280×800 PNG 逐像素比较 8 位 RGB。单图平均绝对通道差最大 0.05096（城堡），任一通道相差超过 2 的像素单图最多 59（工业），单通道极值 176（第一次采掘）。未见大范围绕序、遮挡、机位或颜色偏差，个别像素仍有明显差异。这里仅做基础核对，不据此判定精确可见性或深度一致。
