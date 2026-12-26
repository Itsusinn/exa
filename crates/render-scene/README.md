# R10-B2 公共场景包 v1 / v2

[编译器](src/compiler/mod.rs)在离线 Rust 进程里运行 [A2 Scene、A3 Gallery](../render-capture/README.md)、[Playback](../render-replay/README.md) 和 [Display](../terrain-display/README.md)，生成供 `exa-render-wgpu` 离线回放读取的场景包。默认库与 `verify` 只用 `serde`、`serde_json`、`ring` 和 `anyhow`；正式桌面端、独立服务端、协议和存档均不依赖本包。

**编译和核验不执行 GPU 上传或显示呈现。** 宿主仍须独立核验真实 GPU 资源、可见集合、帧提交、显示输出与退出清理。

## 核验已有场景包

用 `Package::open_expected(dir, expected)` 读取已核验的目录，`expected` 为独立保存的 64 位小写十六进制 `scene.json` SHA-256：

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD\target"
cargo +stable run --locked --jobs 2 -p exa-render-scene -- verify <场景包目录> <清单SHA256>
```

不指定指纹的 `verify DIR` 和 `Package::open(dir)` 核对包内摘要、格式、完整几何、引用、门控和轨迹；指定外部指纹额外校验目标基线身份。

## 用配套输入重建基线

先按[场景采集说明](../render-capture/README.md)用 `capture` 获取完整 133 步录像（第 1、2 步均为 `full`，不可用 `pilot`）。[时钟校验](src/schedule/clocks.rs)区分两条 30 Hz 回放时钟与采样事实 `authority_tick`，v2 清单为 v3/37 实录保存 `source`（`a2_version`、`protocol`、`collector_sha256`、`sim_tick`、`clock_tick`）及每步最后发布的 `frame_tick`（为正且不小于该步 `clock_sync`）。来源、起点或帧戳缺失、显式 null、错版和未知版本均拒绝。

将 `EXA_CAPTURE` 设为已核验的 A2 绝对路径，`EXA_GALLERY` 设为配套的可信 A3 画廊目录，输出必须是本树 `target` 下的全新目录：

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD\target"
$a2 = (Resolve-Path $env:EXA_CAPTURE).Path
$a3 = (Resolve-Path $env:EXA_GALLERY).Path
$root = "target/r10-b2-$([guid]::NewGuid())"
New-Item -ItemType Directory $root | Out-Null
cargo +stable build --locked --jobs 2 -p exa-render-scene --features compiler
if ($LASTEXITCODE) { throw 'build' }
foreach ($run in 'run1','run2') {
    target/debug/exa-render-scene.exe compile $a2 $a3 "$root/$run" *> "$root/$run.log"
    if ($LASTEXITCODE) { throw $run }
}
$expected = (Get-FileHash "$root/run1/scene.json").Hash.ToLowerInvariant()
target/debug/exa-render-scene.exe verify "$root/run2" $expected
if ($LASTEXITCODE) { throw 'repeat mismatch' }
$env:EXA_SCENE = (Resolve-Path "$root/run1").Path
cargo +stable run --locked --jobs 2 -p exa-render-scene -- verify $env:EXA_SCENE $expected
cargo +stable run --locked --jobs 2 -p exa-render-scene --example read -- $env:EXA_SCENE
cargo +stable test --locked --jobs 2 -p exa-render-scene --all-features -- --include-ignored --test-threads=1 --nocapture
cargo +stable clippy --locked --jobs 2 -p exa-render-scene --all-targets --all-features -- -D warnings
cargo +stable fmt -p exa-render-scene -- --check
```

普通 `cargo +stable test --locked --jobs 2 -p exa-render-scene --all-features` 不需要外部录像；加 `--include-ignored` 会读取 `EXA_SCENE` 检查完整父子换手，并在内存中测试时钟平移、溢出、缺失门控、旧 epoch、重连遗留和退出泄漏。

## 轨迹、分批与计时报告

- **坐标与相机**：[清单结构](src/lib.rs)使用 UTF-8 JSON，下标从 0 开始，`u64` 时钟、修订与序号用规范十进制字符串。分辨率 1280×800，右手米制 Y 向上，零朝向看 −Z，竖直 FOV 72°，近远裁面 0.05 / 2048 米。每步调用一次 `advance`，`cut` 清空插值，不从相机反推权威中心。
- **网格与分批**：每步同步脏段、完整段和原始瓦片双修订，近段按 `pending_near` 调用生产 `terrain_chunk`，远景从单槽 `Mesher` 排空 `take_distant` 并保留 `effective_stride`，重连调用 `reset`。按 `Display` 准入稳定排序（近段优先，远景由 32 米到 1 米），每批最多 32 个资源，`complete` 后只取一次可见集合。画廊在第 128 步末批额外交接六个网格，第 129 步首批回收。
- **`cpu.json` 分段计时**：`load_us`、`decode_us`、`near_us`、`distant_us`、`plan_pack_us`、`total_us`、`through_write_us` 记录微秒级阶段耗时，另提供 `_ns` 纳秒细分与按收集顺序排列的 `jobs` 记录（含未形成新资源 ID 的重复或过期结果；远景 `delivery` 含与后台线程并行的轮询及休眠）。报告不参与工作负载指纹。

## 读取场景包

1. 固定文件名 `scene.json`（≤16 MiB）、`scene.sha256`（原始 JSON 的 64 位小写十六进制 SHA-256，无换行）和 `geometry.bin`（≤1536 MiB）。`Package::surface_bytes(sid)` 与 `planes(sid)` 在验证通过后借出只读切片。
2. 表面内无填充、小端 `f32`，索引为从本表面顶点 0 起的 `u32`（地形每面 `56n + 4k` 字节、世界坐标；工业每面 `32n + 4k` 字节、局部坐标加设备平移）。wgpu 使用 `TriangleList`、`Cw`。
3. 地形按 sRGB 转换一次，水体按图案 0 与水色分面；工业保留线性 `albedo_linear`、材质名、金属度与粗糙度。
4. 每批按 `upload` 中的新资源 ID 准备对象（空网格也须登记回执），可用 `Batch::accepts` 核对本批回执；全部有效回执齐备后统一切换相机与 `visible`，再按 `release` 移除并在 GPU 引用结束后销毁。退出时先清可见集合再执行 `close`。
