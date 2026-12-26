# 联机远景、流送与地形回读验收

[离屏远景入口](../../crates/native-renderer/src/gpu/horizon.rs)通过虚拟控制器启动独立的本机单人沙盒，接收真实 QUIC 地形流，调用生产网格调度、上传和绘制（默认种子 12345、新身份、72° 垂直视场角、1280×800 目标）。

## 复跑

在仓库根目录的独立 PowerShell 会话中串行执行，先按[设备检查](gpu-guard.md#口径与复跑)载入 `Test-ExaGraphicsState`，确认无其他构建或图形任务（可用内存至少 4 GiB、磁盘至少 6 GiB）：

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = (Resolve-Path -LiteralPath target).Path
$env:RUSTC_WRAPPER = ''
$env:CARGO_NET_OFFLINE = 'true'
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
$test = 'gpu::horizon::streamed_horizon'
$cmd = '+stable','test','--offline','--locked','--jobs','2','-p','exa-native-renderer','--release','--all-features','--lib',$test
cargo @cmd --no-run
if ($LASTEXITCODE) { throw 'Build failed' }
$d = (New-Item -ItemType Directory -Path (Join-Path $env:CARGO_TARGET_DIR ('m10a-' + [guid]::NewGuid()))).FullName
$env:EXA_M10A_DIR = $env:TEMP = $env:TMP = $d
$since = (Get-Item $d).CreationTime.AddMinutes(-1)
Test-ExaGraphicsState pre
try {
    cargo @cmd -- --ignored --exact --test-threads=1 --nocapture > "$d/stdout.log" 2> "$d/stderr.log"
    if ($LASTEXITCODE -or !(Select-String -Path "$d/stdout.log" -SimpleMatch 'test result: ok. 1 passed; 0 failed; 0 ignored;')) {
        throw 'Expected one successful trial'
    }
} finally {
    Test-ExaGraphicsState post
}
```

运行期间按进程路径和 PID 采样本地 UDP，退出后核对无残留端点，并确认 `horizon/world.bin.lock` 与 `horizon/client.uuid.lock` 可同时独占打开。失败保留整目录，不复用世界、身份或证书。

## 判据

- [覆盖复算](../../crates/native-renderer/src/terrain/coverage.rs)从中心列构造 9×9 个边长 512 m 的根，排除父子重叠、近远重叠、重复段及侵入 9×9 列保护圈的粗网格。森林全覆盖要求 81 根、82,944 列、581 个目标全部收到并上传，过期数为零且队列排空。
- [配对回读](../../crates/native-renderer/src/gpu/horizon/images.rs)固定相机与驻留数据对比开关远景的颜色与反向深度：逐像素深度均在 `[0, 1]` 且开启远景后不减；高空诊断机位要求水平超过 1536 m 且视距不超过 2048 m 的像素、视距至少 2048 m 的像素各超过 100。
- [穿越与重开](../../crates/native-renderer/src/gpu/horizon/motion.rs)首击捕获后西移跨列 60 次，随后传送荒漠并连续往返森林与荒漠，核对坐标和远景代次变化；两次停服均核对资源清空与解锁，重开须更换来源、落地并退出飞行。

## 增量交接复验

相同视图内仅重算受影响的 512 m 根。[显示缓存测试](../../crates/terrain-display/tests/coverage.rs)与[局部全量对照](../../crates/terrain-display/src/coverage/selection/incremental.rs)覆盖父子到达组合、满槽替换、原始数据淘汰、跨四根编辑、折返及回退期限。可单独复跑森林流送交接：

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-terrain-display --release --test coverage streamed_forest_publishes_each_ticket_once_without_losing_area -- --exact --test-threads=1 --nocapture
```

## 地形大气对照

[地形着色器](../../crates/native-renderer/src/gpu/terrain.wgsl)与[实拍材质](../../crates/native-renderer/src/gpu/material/light.wgsl)在线性空间按视线距离叠加分层远景大气（起点 52 m 至 1950 m 平滑阶跃，幂 0.58，最大不透明度 0.68，混合 74% 视线天空与 26% 日间雾色），离线漫游不启用；高空下半幅由[独立参考](../../crates/native-renderer/src/gpu/horizon/images/haze.rs)核对起点以内 RGB 不变与远距离混合精度。

## 远景实窗

[专用驱动](../../crates/native-desktop/src/check/horizon.rs)（`exa-native-horizon-v4`）仅在 `window-check` 下编译，沿用[单人生存实窗](native-world.md#复跑)的隔离目录、构建绑定、非输入桌面、虚拟输入、前后守卫与 UDP 端点核对：

1. 构建 `exa` 时显式加 `--offline` 与 `--config profile.dev.package.exa-server.opt-level=3`（仅加速本机权威服生成，不用于估算 Release 帧率）。
2. 将启动命令和报告名中的 `native-world` 替换为 `native-horizon`（独占变量 `EXA_R10_NATIVE_HORIZON=1`，内层限时 210 秒，外层 Job 限时 240 秒）。
3. 路线从首页进入单人沙盒，保护圈就绪后首击捕获，聊天输入 `/fly on`、`/tp -191.5 53 0.5`，西移跨列后依次传送荒漠 `/tp 192.5 88 16.5` 并连续往返，停服重开后验证飞行清除与落地，依次回读 `forest.png`、`west.png`、`desert.png`、`return.png`、`landing.png`。
4. [启动器审核](../../crates/native-desktop/examples/acceptance/desktop/horizon.rs)核对：五图均有近区 392 段、81 列精细保护圈、零回退段、实际远景与近景植被绘制（上传队列排空），首图满足 81 根 82,944 列满覆盖；[近区体素间接光](../../crates/native-renderer/README.md#近区体素间接光)在目的地 392 段齐备后完成 36 帧渐入且四层阴影最外层含地形与植被投影；每个世界帧均编码屏幕空间接触遮蔽与反射，首页/进入/停止帧不执行；两次停服后 v29 清单、五类归档头、身份字节与双锁正常。

实窗和后守卫通过后，在同一会话运行只读复核（5 图 RGBA 摘要匹配，拒绝 20 组错配及事件/光照篡改反例）：

```powershell
$env:EXA_R10_HORIZON_ID = $id
try {
    cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features acceptance --example acceptance launch::desktop::horizon::tests::review_captured_horizon -- --ignored --exact --test-threads=1 --nocapture
    if ($LASTEXITCODE) { throw 'Horizon evidence review failed' }
} finally {
    Remove-Item Env:EXA_R10_HORIZON_ID
}
```

## 远景缓存重建与停服复读

以下流送与停服审计均使用全新正十进制 `EXA_TERRAIN_RUN`、本树构建目录和独占回环，首条通过并确认双锁释放后再用同号运行审计：

- **缓存重建**：依次运行 `exa-native-renderer`（`--release`）的 [terrain::recovery::streamed_rebuild](../../crates/native-renderer/src/terrain/recovery.rs) 与 `exa-server` 的 [voxel::live::tests::horizon::audit_rebuilt_world](../../crates/server/src/voxel/live/tests/horizon.rs)（均加 `--offline --locked --jobs 2 -- --ignored --exact --nocapture --test-threads=1`）。验证森林 81 根满覆盖后两次清空驻留缓冲、注入首笔非空上传失败后同会话恢复、停服重登顶点与植被锚点一致，且磁盘仅保存出生点与森林共 98 列 784 段（未写入远景预览）。
- **自然出生与补给**：将上述两条测试名换为 [terrain::recovery::spawn::natural_spawn](../../crates/native-renderer/src/terrain/recovery/spawn.rs) 与 `voxel::live::tests::horizon::audit_natural_spawn`，核对步行跳跃拾取、`/spawn` 返回、重登 392 段近景一致及 63 列 504 段存档复读。
- **生态与洞穴流送**：换为 [terrain::recovery::ecology::biome_streaming](../../crates/native-renderer/src/terrain/recovery/ecology.rs) 与 `voxel::live::tests::horizon::audit_biomes`，核对草原、森林、针叶林、荒漠、湿地、雪地、冻湖与洞穴八站 392 段打包顶点、水冰分界、植被锚点及 357 列 2,856 段停服复读。
- **村庄与城堡**：换为 [terrain::recovery::structures::settlements](../../crates/native-renderer/src/terrain/recovery/structures.rs) 与 `voxel::live::tests::horizon::audit_settlements`，核对正负坐标四处聚落开箱、拆墙、快移取物、工具身份耐久及 331 列 2,648 段、27 个容器的停服复读。
- **负坐标步行跨区**：依次运行 `exa-client --test multiplayer prepare_negative_streaming`、[terrain::recovery::streaming::negative_streaming](../../crates/native-renderer/src/terrain/recovery/streaming.rs) 与 `voxel::live::tests::horizon::audit_negative_streaming`，核对步行跨越负列时两边各 56 段换入换出、缓存上限 392 段及 105 列 840 段独立读档。

## Linux 联网地形回读与方块编辑

在无窗口显示环境变量（`unset DISPLAY WAYLAND_DISPLAY`）且独占真实 Vulkan 硬件（通过 `EXA_R10_ADAPTER` 精确指定硬件全名，拒绝软件回退）时，可运行以下两套离屏深度核验：

```bash
export EXA_M3C_DIR=$(mktemp -d "$PWD/target/demo-XXXXXXXX")
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --features gpu --test offscreen live_demo -- --exact --ignored --test-threads=1 --nocapture

export EXA_SITE_DIR=$(mktemp -d "$PWD/target/survey-XXXXXXXX")
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --features gpu --lib gpu::horizon::sites::survey_views -- --exact --ignored --test-threads=1 --nocapture
```

[survey_views](../../crates/native-renderer/src/gpu/horizon/sites.rs) 在出生点、四处聚落、八处生态及重开洞穴回读 1280×800 照片材质与反向深度（64×40 射线与已知不透明方块深度误差小于 `0.000002`），并在东城堡验证 81 根 82,944 列满覆盖前后的远景深度增量。

**方块编辑与遮蔽**：新建空目录 `EXA_SITE_DIR="$PWD/target/r10-terrain-$EXA_TERRAIN_RUN"`，依次运行 [gpu::horizon::editing::edit_and_reopen](../../crates/native-renderer/src/gpu/horizon/editing.rs) 与 `voxel::live::tests::horizon::audit_editing`，核对采掘、放回、再采掘及重开后的中央 160×160 反向深度逐位匹配、GPU 缓冲局部替换、天气露天采样变化、背包打开时的右键放置拦截及停服 49 列 392 段存档复读。
