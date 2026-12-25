# R10-C1a 离屏深度和可见标识

本轮检查 [B4](../../crates/render-wgpu/README.md) 的实际 Vulkan 绘制。固定包上所有非边缘深度与标识断言通过。**完整森林仍有一个孤立背景像素**，详见下文。实验程序无窗口，无 Godot 或独立服进程。未做跨引擎容差验收、实窗呈现、性能基准或其他显卡复测。

## 复跑

在工作树根目录用独立 PowerShell 7 进程，独占 Cargo 和 GPU，保留已有证据。先按 [B2](../../crates/render-scene/README.md) 准备只读包。干净树重建同一路线时更换目录和独立约定的完整清单指纹。几何摘要由清单绑定，固定组为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。先 `Package::open_expected` 再枚举适配器，指定名称时只接受完全一致的 Vulkan 独显或集显。无合格硬件则返回非零，GPU 未验证。任何异常、中断或设备错误都应停止，不能复用该轮结果。

```powershell
$ErrorActionPreference = 'Stop'
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD/target"
$root = (New-Item -ItemType Directory "target/r10-c1a-$([guid]::NewGuid())").FullName
$package = 'target/r10-b2-7fd24d1c/run1'
$sha = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
cargo +stable fmt -p exa-render-wgpu -- --check
if ($LASTEXITCODE) { throw 'fmt' }
cargo +stable test --locked --jobs 2 -p exa-render-wgpu
if ($LASTEXITCODE) { throw 'test' }
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --all-features
if ($LASTEXITCODE) { throw 'gpu tests' }
cargo +stable clippy --locked --jobs 2 -p exa-render-wgpu --all-targets --all-features -- -D warnings
if ($LASTEXITCODE) { throw 'clippy' }
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features gpu --config 'profile.dev.package.exa-render-wgpu.opt-level=3'
if ($LASTEXITCODE) { throw 'build' }
foreach ($name in 'bad-adapter','probe','capture','no-readback') {
    $run = "$root/$name"
    $d = (New-Item -ItemType Directory "$run/user").FullName
    $env:APPDATA=$env:LOCALAPPDATA=$env:USERPROFILE=$env:HOME=$env:TEMP=$env:TMP=$d
    $env:EXA_SAVE_PATH="$d/world3d.bin"
    $env:EXA_IDENTITY_PATH="$d/client.uuid"
    $env:EXA_CERT_PATH="$d/cert.der"
    $env:EXA_SETTINGS_PATH="$d/settings.cfg"
    $env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
    $mode = $name
    if ($name -eq 'bad-adapter') {
        $env:EXA_R10_ADAPTER += ' INVALID'
        $mode = 'probe'
    }
    & target/debug/exa-render-wgpu.exe $package $sha "$run/out" $mode *> "$run/stdout.log"
    $code = $LASTEXITCODE
    $code > "$run/exit.txt"
    if ($name -eq 'bad-adapter') {
        if (!$code -or !(Select-String "$run/stdout.log" -Pattern 'GPU unverified')) { throw $name }
        continue
    }
    if ($code) { throw $name }
    $r = Get-Content -Raw "$run/out/result.json" | ConvertFrom-Json
    if (!$r.passed -or $r.graphics.adapter -cne $env:EXA_R10_ADAPTER -or
        $r.gpu_completed -ne $r.batches -or $r.remaining_ids -or $r.remaining_objects) { throw $name }
}
```

单独验收时只运行循环里的 `probe`。默认特性保持关闭。上述构建只调高本包 dev 编译优化级别，以便逐像素运行 CPU 参考。使用相同的依赖和 GPU 管线状态。B4 capture 仍仅采样颜色，no-readback 的附件均无 COPY_SRC，无诊断绑定、整数附件、复制、映射或图像输出。

## 证据和判定

- [批次循环](../../crates/render-wgpu/src/main.rs) 对原始批次复用上传、发布、核账、相机、选择顺序及绘制。仅 probe 给每个非空网格增加标识 uniform，和 B4 共用顶点入口、[着色](../../crates/render-wgpu/src/replay.wgsl)、CW 剔除和反向 Z 测试。单 pass 追加 R32Uint，值为 `1 + 4 * resource_id + instance_index`，行号从 0 起。标识 0 保留给背景。原批次的网格字节统计仍排除诊断资源。
- [逐批检查](../../crates/render-wgpu/src/probes.rs) 先映射同一次提交复制出的三平面。每像素核对不透明、深度有限且在 [0,1]、背景深度为零且 RGB 为 151/185/208。前景深度必须大于零，按包中本批选中的非空 ID、session 和有效实例行建立白名单。地形只准第 0 行。精确落在远裁面的前景也会触发零深度拒绝。本包未出现此情形。
- `result.json` 含设备、包、几何、回调和汇总。`batches.jsonl` 保留 B4 全部字段及每个原批次的 GPU 完成时间。`probes.jsonl` 按指纹和 (session,tick,batch,fixed) 记录相机、覆盖等级、标签像素直方图、完成映射和可选 CPU 核验。fixed 为真时使用 targets 相机和当前批次的真实选择，额外提交的完成由等待映射和设备排空确认，单列 fixed_completed_by_map。cells.points 为 [x,y,标签,反投影世界坐标,预期仍有该格]，标签 0 对应远裁面坐标，无几何命中。raw 指向采样和固定编辑帧，依次为 RGBA8 sRGB、f32 反向深度、u32 标识，均小端、左上起、无行填充，各 1280×800×4 字节。原批次间不保留全量附件，只保留前一森林标识面、汇总日志和 B4 采样颜色。
- [独立 CPU 参考](../../crates/render-wgpu/src/reference.rs) 从原包位置和索引按行加平移，以 f64 从 yaw、pitch 和 FOV 建视轴和焦距，近裁面切三角形，投影至像素中心，按有向面积剔除，重心插值轴深倒数 q，取最近和第二近的不同标识。比较时用 `t = near * far / (near + depth * (far - near))` 还原 GPU 轴深。每个内部像素必须命中相同标签，深度误差不超过 `0.00025 + 0.00001*t + 0.025*|∇q|*t²` 米。三项分别给 f32 世界坐标相减、投影相对误差、亚像素偏移在斜面上的一阶放大留空间。超过轴深千分之一的容差不用于验收。距可能遮住前景的投影边线 1/8 像素内、远裁面 1 cm 内和前后误差区间相交的样本单列 uncertain。这是工程容差，未证明跨硬件误差上界。
- 每个 B3 采样点都须有内部命中。前后不同标签且相差超过 10 cm 计遮挡。负坐标异级、近远接缝要求两个相邻像素命中足迹共边的不同块，世界点相距至多 1 m，排除远处轮廓。必须实际观测到这些样本、画廊实例、[父子替换](../../crates/render-wgpu/src/handoff.rs)和航拍远景。CPU 还统计每个工业行深度测试前的投影碎片数，以及最终可见行，后者须与 GPU 完全一致。
- 森林全批计算被撤下父块的完整子面积，另计同级或更粗接手。相同机位有换手的批次对照上一标识面，记录直接父子像素、前景转背景和其中能在裁面内到达水平 ±2048 m 范围内 y=0 的射线。满覆盖 CPU 或 GPU 任何这种地面方向背景都失败。部分加载时记录该终点列是否缺失，无法仅据此判定整条射线路径。另从边框四连通填充背景，报告孤立背景及首例，不把树叶空隙或天际线变化直接判作地表穿孔。未覆盖天空方向上所有几何裂缝、完全遮住的接缝或运动闪烁。

## 2026-12-21 本机结果

起点 `a98e870de1a2f6fd720d43fd3a6ef08d369a6536`，证据根目录 `target/r10-c1a-a98e870d-9ae4/`。以 probe/out、capture/out、no-readback/out 为准。pilot 和 second 是增补诊断前的试跑。Windows Vulkan AMD Radeon RX 7900 XTX，AMD proprietary driver 26.7.1 (LLPC)。bad-adapter 退出 1，日志显示 GPU unverified，无成功报告。默认 6 项、全特性 11 项通过，格式和严格 Clippy 通过。

- 三轮各 133 步、288 批、288 次完成回调，close 后零残留。对照 `target/r10-b4-10b8b307-ef58/final/{capture,no-readback}/out`，逐行去掉 `*_us` 后其余批次字段全同。probe 和 capture 分别与旧 capture 的 22 张同名 PNG 比 SHA-256，全部一致。probe 额外保留 26 份三平面，no-readback 只有两个 JSON 日志文件。见 comparison.log 和 hashes.txt。
- 原 288 批和追加 4 帧都检查整幅读回。CPU 投影覆盖其中 55 帧，包含所有 B3 采样、森林全部批次、重连首末和固定编辑。内部命中 32,477,289、内部背景 21,420,554，标识或深度失败 0。另有 2,422,157 个不确定样本，其中标识差异 873。遮挡样本 30,236,598。飞行跨列的 5、43、81、119 均有内部命中，119 近段只有 336。山地、洞穴、城堡各 961,963、1,019,071、1,009,583 个内部命中。画廊 24 行均有投影，22 行可见。资源 4309 的行 0、3 分别有 8,208、1,076 个 CPU 投影片元，均被挡住，GPU 也无对应像素。
- 森林与航拍末批各 81 根、581/581 目标、82,944 列，无 fallback，根网格包含眼位水平 ±2048 m 方形。实际选中的 180 个远块步幅翻倍，2、4、8、16、32 m 档分别有 62、4、24、35、55 块粗化。两帧 CPU 和 GPU 地面方向背景均为 0。森林内部最远水平约 1,239.92 m，航拍约 2,553.92 m。远裁面限制轴深，斜向距离可更大。仅航拍有 9,168 个经核对的内部像素满足水平 >1536 m 且三维 ≤2048 m。例如 (630,400) 标识 2385，GPU 与 CPU 轴深分别约 2037.44324 和 2037.44334 m，水平 2036.575 m，三维 2037.747 m。
- 森林末批有 458 对负坐标异级接缝和 483 对近远接缝，航拍异级 484 对。森林 (38,199) 的标识 3049 遮住 3009，CPU 轴深 282.456 和 300.086 m，GPU 取前者。森林及航拍最大内部轴深差约 0.01451 和 0.10287 m。两帧不确定像素分别有 24 和 15 个标识差异。
- 森林 82 次细化，另 9 次同级或更粗接手。累计 244,961 像素直接从父变为子。有换手的相邻批次共 6,009 像素转为背景，其中 417 个地面方向全部发生在部分加载的 0.13，终点列均未齐。首例 (1061,288) 原标签 1577，原父 394 由 411、412、419、420 完整接手，射线落到 y=0 时 X/Z 约 (776.65, −647.12)。其余变化不满足地面判据，包含天际线变化，未断言全部无缝。
- **完整森林 (159,221) 是实测孤立清屏点**。八邻居标签均为 3049，CPU 射线命中资源 762，原点 (−384,−512)，步幅 8→16 m。命中点约 (−334.89729,72.00068,−384)，位于表面 611 的投影边缘。顶点起始 1132 的长边在 y=72、z=−384 跨 x=−352 到 −320，1148 和 1152 的两条短边在 −336 分开，形成 T 形连接。见 island.txt 与 001-17-forest.bin。该点没有通过内部像素判据，射线也不满足地面判据。B2 的两侧几何坐标相接，不能据此确认存在世界空间开缝或确定光栅误差原因。未修改共同几何。满覆盖航拍没有孤立背景。
- 复核 [B3](godot-replay.md)、[B4](../../crates/render-wgpu/README.md) 和本轮 probe 的 `001-17-forest.png`，按左上角为 (0,0) 读取。三张图的 (159,221) 都是背景色 `#97b9d0`，八邻居都是 `#406534`。仅 wgpu probe 另有深度和标识证据。该缺口不会出现在两端 RGB 差分图上，需保留独立的几何核验。
- 编辑以 129 机位追加同选择复绘。两上格前面采样 (517,427)、(721,427)，两下格见 cells。129–132 两段 ID 分别为 4467/4523、4714/4723、4815/4832、5159/5215。上格从两处 z≈9 到只剩右格，再到两处均看见后方，重连后两处为背景。下格一直由当批新段接手，z≈9。131 的前两批按 B2 仍有上批选择，批 2 切换后未回流。132 首批旧会话 1,394 个 ID 全部释放，原始视点已降低，固定机位诊断单独记录。
