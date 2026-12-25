# R10-D2b1 · Godot 固定日照正式画质回放

> 本文记录旧版 Godot 工程实验，复跑命令适用于当时的源码树。当前桌面入口和验证步骤见[原生回归](acceptance.md#原生回归)。

在 [B3 驱动](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_replay.gd) 上单独运行 R6 的正式画质设置，复用 [D2a](common-quality-benchmark.md) 的 B2 v1 几何、逻辑时刻和逐批交接。本步验收宿主、正确性和一次四遍试跑。没有多轮统计、联机性能结论或优化收益。

## Windows 复跑

在已导入且有对应扩展 DLL 的工作树根目录使用 PowerShell 7。独占构建和图形时段。仅由 [replay_pair](wgpu-window.md) 创建独立非输入桌面，禁止直接启动游戏及切换桌面。每次只给一个 Godot 三元组。沿用启动环境白名单、虚拟输入、各模式 user 目录的 EXA_SAVE_PATH、EXA_IDENTITY_PATH、EXA_CERT_PATH、EXA_SETTINGS_PATH、窗口 PID、Job 排空、退出和超时检查。隔离失败立即停止。若换用同路线[新包](../../crates/render-scene/README.md)，同时替换目录和外部记录的完整指纹，勿从待验文件自选摘要。两端各自复核清单与几何，启动器先执行 Package::open_expected。

```powershell
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$env:CARGO_TARGET_DIR="$PWD\target"
$env:RUSTC_WRAPPER=''
$env:EXA_R10_ADAPTER='AMD Radeon RX 7900 XTX'
$b='target/r10-b2-7fd24d1c/run1'
$fp='ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$d=(New-Item -ItemType Directory "target/r10-d2b1-$([guid]::NewGuid())").FullName
$pair='target/release/examples/replay_pair.exe'
$cmp='target/release/examples/compare.exe'
$con=$env:GODOT_BIN.Replace('.exe','_console.exe')
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
foreach($name in 'compare','bench_report'){
    cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features compare --example $name
}
& $pair $b $fp "$d/q1" --godot-quality godot capture $con
& $cmp $b $fp "$d/q1/capture/out" --godot-quality capture "$d/q1-review"
& $pair $b $fp "$d/quality" --godot-quality godot no-readback $con
& $pair $b $fp "$d/sampled" --godot-quality --bench --sample godot no-readback $con
& $cmp $b $fp "$d/quality/no-readback/out" --godot-quality no-readback "$d/quality-review"
```

- 要求 run.json 和 launch.json 均 passed、paired 为 false（run）、profile 为 `r6-daylight-v1`。核对 out/result.json、逐批 profile、实际 graphics、引擎和控制台日志。单端 audit/comparison.json 的 mode 带 `quality-` 前缀，thresholds 为空值。离线 compare 以 `--godot-quality` 代替 wgpu 目录，只复核完整审核，保留原目录结构、run、launch 和日志。核验可信本地记录的一致性，无法防止整套伪造。
- capture 按 B2 选帧，逐图核对文件集合、尺寸、sRGB、非纯色和解码，人工看图。公共档像素阈值不适用。no-readback 同样逐批重算覆盖、交接、姿态、可见性和清理。只有 capture 取图。无回读路径仅使用 ArrayMesh 元数据、引擎计数和 CPU 回执，不请求图像、网格缓冲或强制 GPU 同步。
- `--bench` 仅限 no-readback，可省略 `--sample`。启动实参在模式后为 `--godot-quality --bench-v1`，复用[四遍时序](replay-benchmark.md)。run、launch、result 和可选 [resources v2](process-sampling.md) 均标 `benchmark=r10-d2b-v1`。启动器的 [verify_with](../../crates/render-wgpu/examples/replay_pair/bench.rs) 在退出后查四遍的回执、选择、三角形、姿态、时序、材质数、阴影、空绘、锚点及清理。轻量行不做全驻留遍历。后续 [D2b2 单端实测](godot-quality-benchmark.md) 以 [bench_report --godot-quality](bench-report.md) 复核同档基线、计时和资源归属。

## 画质边界

[画质节点](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_replay_quality.gd) 独立于 world 的相机和网格，退出时显式释放。Windows Vulkan Forward+、1280×800、纵向 72°、0.05–2048 m、比例 1、MSAA 4×（枚举 2）、TAA 和屏幕 AA 关、VSync 和限帧为 0。用 [WorldLighting](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/world_lighting.gd) 初始化太阳、天空与环境，按高档阴影及 [distant_view](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/distant_view.gd) 已启用远景的分层雾固定。实读参数见 graphics.daylight，包括 4096 阴影贴图、100 m 四分区、ACES、曝光 1、SSAO、SSR、四级 0.35 m SDFGI。近区、工业和键步长 1 远景静态 GI 并投影，其他远景禁用两者。逐节点检查，步长取键值，保留原可见与回退选择。

- [读取器](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_replay_data.gd) 在加载时把 B2 线性颜色转回 sRGB，按正式 ARRAY_COLOR 上传，保留原 CW 索引、法线、UV 与 UV2.x。按 [TerrainFace](../../crates/client/src/presentation.rs) 的衰减规则从每角 (1−occlusion)/0.18 恢复 0–3，经 B2 角序 0、1、2、3 打包至每顶点 UV2.y 低八位。B2 缺 [正式桥接](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot-extension/src/terrain.rs) 的方块标签和倒角，沿用未标记 alpha=255，倒角位 0，无法恢复依赖标签的近景自然材质变化或边缘倒角。内建顶点色有量化。公共档仍用 CUSTOM0。
- 按 [main.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/main.gd) 绑定原 voxel、水着色器、四组三张贴图和 granular_normal，校验路径、RID 和绑定。水走透明深度着色，保留 TIME，天气参数取初始化值。工业按包内名称、线性底色转 sRGB、金属度和粗糙度建立逐像素受光 StandardMaterial3D，缺少完整设备表面细节、仪表和动态状态。重复引用表面仍按资源逐份上传，同一工业 ID 的实例共享网格。
- 逻辑按包内 30 Hz 轨迹，每批一绘，不按墙钟配速。每遍开始前及结束后相机归位、空场关闭 GI 绘制一帧，相邻遍共用该帧。每批检查 SDFGI 开启，遍内保留历史，未等待探针收敛。此重置仅验证开关与帧序，未证明驱动缓存、探针或其他时间历史完全清零。天空和材质跨遍复用，水的时间不重置。正式客户端会按脚下位置、近区完整性及队列处理 _gi_pending 和临时补光，B2 无完整运行状态，故固定开启，不补灯、不补帧。没有额外植被实例、天气循环、动态实体、UI、联机生成或传输。加载转换、瞬态暗部和缺失工作都不能解释为正式客户端收益。

## 本机记录 · 2026-12-21

起点 `c98c8ac0`，Godot 4.7.2 Mono，Vulkan 1.4.349，AMD Radeon RX 7900 XTX。输入见上，几何 SHA-256 为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。证据根为 `target/r10-d2b1-c98c8ac0-81af`，仅本地留存。q1 先用初版 pair 采图，强化离线启动记录及阴影核验后重建三个 release 示例，用 q1-review 重验同一实录。所有五次实窗均在不同隔离桌面上，启动及窗口退出均 0、无超时、无残留 PID，stdout 和 engine 通过严格日志核验。

| 目录 | 启动 / 窗口 PID | 结果 |
| --- | --- | --- |
| q1/capture | 39400 / 20360 | 288 批，22 张 PNG，q1-review 通过 |
| quality/no-readback | 7676 / 6216 | 288 批，零 PNG，quality-review 通过 |
| sampled/no-readback | 12244 / 16736 | 4 × 288 批，零回读，原始阶段和采样可用 |
| public/no-readback | 39120 / 32140 | 公共档与 C2b 和 D2a 的 window 均通过 |
| public-cap/capture | 38880 / 17140 | 22 张图逐文件 SHA-256 与 B3、C2b single、D2a capG 均相同 |

复核时将太阳节点的分配移至读包成功后的 setup，避免加载失败时留下尚未挂入树的节点。修改后另用同一无回读命令运行并离线审核，证据在 `target/r10-d2b1-review-c98c8ac0-1df3/{check,audit}`。PID 35904 / 28760 均正常退出，288 批，阴影 59,423 次调用，剩余 ID 和对象均为 0。读包提前失败的清理路径只做了代码复核。

完整审核及每遍均 133 步、5,489 个上传回执（空 2,535）、5,920,014 个上传三角形、实体表面 2,948、水 593、工业 38、工业实例 24。释放 5,002，close 487，剩余 ID 和对象均 0。logic.txt 记录与 D2a plain Godot 的逐行核对。完整行对照全部逻辑字段，轻量行对照共有的逐批状态。可见视口计数逐批相同，每遍 46,537 次调用、57,089,494 图元。可见统计只反映该通道，无法体现材质、GI 或后处理开销。两次正式档完整审核另录阴影 59,423 次调用、139,737,564 图元。四分区可重复投影同一几何，航拍机位也可没有近距投影。

检查 q1 的 22 张图（总览 view.png）。森林根从 0、8、39、70、79 到 81，初段和重连的地平线空缺符合部分覆盖，不能当完整远景。002 航拍有云层和分层雾，003 起飞可见树间蓝色水面，125 雪山有明暗台阶。126 洞穴与 127 城堡较暗，石材纹理和室内木梁仍可见。128 工业机位呈现金属高光、蓝橙管线及罐体，边缘裁切和悬空布局沿用采集机位。129–131 木块依次移除，露出石面，132 重连回近区。截图无法证明所有逻辑实例都进入视锥或每个水面像素正确。

sampled/no-readback/resources.json 的 v2 early_process 和 window_process 均为 PID 16736、创建 FILETIME 134422734275385091，Job 已排空。258 个样本，发现窗口前 4 个，254 个速率样本，GPU 缺失索引 0、1、257，预热 2，无 invalid，whole_process_coverage=false。此处只做启动器基本核验，未作多轮阶段对时。该文件 SHA-256 为 `ab6af4459b3fc9bd19f47f069fbeb4534f61ada694de18f8a29702ff36b4dee0`，对应 out/batches.jsonl 为 `cbbdaa3e8acf4b43e4ee27d00fdb3b287d02bd8a3c88665c0a6daa839886715b`。

### 公共回归与负测

以下命令接上节变量，复核历史数据时保留原绝对输入路径。old-review 首次用相对路径，报告路径文字不同。d2a-final 使用原路径后，八组的 report.json、batches.jsonl、baseline/draws.json、baseline/comparison.json 与 D2a final 四份 SHA-256 全同。

```powershell
$old=(Get-Item 'target/r10-d2a-8c1f0d4e-0927').FullName
$c='target/r10-c2b-f2cb229e-a7df'
& $pair $b $fp "$d/public" godot no-readback $con
& $pair $b $fp "$d/public-cap" godot capture $con
$p="$d/public/no-readback/out"
& $cmp $b $fp $p "$c/final/window/out" window "$d/public-c"
& $cmp $b $fp $p "$c/check/window-check/out" window-check "$d/public-check"
& $cmp $b $fp "$c/reverse/no-readback/out" "$c/reverse/window-check/out" window-check "$d/c-reverse"
& $cmp $b $fp $p "$old/plain/window/out" window "$d/public-d"
& $cmp $b $fp "$d/public-cap/capture/out" "$old/capW/capture/out" capture "$d/public-images"
& $cmp $b $fp "$old/capG/capture/out" "$old/capW/capture/out" capture "$d/d-images"
$roots='01-NG','02-SW','03-NW','04-SG','05-SG','06-NW','07-SW','08-NG' | ForEach-Object {"$old/$_"}
& target/release/examples/bench_report.exe $b $fp "$old/plain" "$d/d2a-final" @roots
foreach($name in 'report.json','batches.jsonl','baseline/draws.json','baseline/comparison.json'){
    if((Get-FileHash "$d/d2a-final/$name").Hash -ne (Get-FileHash "$old/final/$name").Hash){throw $name}
}
```

另按 [C1b](replay-comparison.md) 对原 B3/B4 运行两种 --b4-log 审核，见 b-capture 和 b-no-readback。negative/ 保留 13 个失败用例的输出，含错误指纹、单 wgpu、同次配对、重复选项、capture 计时、两档互冒、公共 bench_report 误用及副本伪造 SDFGI、ACES、阴影、水材质或贴图数量，均退出 1。

```powershell
cargo +stable fmt --check
cargo +stable test --locked --jobs 2 -p exa-render-wgpu
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --all-targets
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --all-features --all-targets
cargo +stable clippy --locked --jobs 2 -p exa-render-wgpu --all-targets -- -D warnings
cargo +stable clippy --locked --jobs 2 -p exa-render-wgpu --all-features --all-targets -- -D warnings
cargo +stable clippy --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair -- -D warnings
cargo +stable clippy --locked --jobs 2 -p exa-render-wgpu --features compare --example compare --example bench_report -- -D warnings
foreach($p in 'exa-server','exa-godot','exa-client'){ cargo +stable tree --locked -p $p --prefix none }
cargo +stable tree --locked -p exa-render-wgpu --features pair --prefix none
cargo +stable tree --locked --workspace --prefix none
cargo +stable tree --locked --workspace --features exa-render-wgpu/gpu -i wgpu
git diff --check
```

默认 6 测试，全特性各目标合计 86，均通过。正式服务端、Godot 桥和客户端无实验包或 wgpu，pair 和默认工作区未引入 wgpu，显式 GPU 反向依赖只有 exa-render-wgpu。
