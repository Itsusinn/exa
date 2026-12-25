# R10 分层验收

先跑原生回归。只查代码可停在第一层，有可信包可直接离线复核，从干净检出做图形对照需依次完成 A2 → A3 → B2 → 正确性 → 计时。各层单独报告通过、失败和未验。[测试矩阵](test-matrix.md)保留 R6 全部入口。Godot 已从当前工作区移除。涉及 Godot、GDExtension 或旧 DLL 的步骤只用于对应历史提交，参见[历史工程](https://github.com/Itsusinn/exa/tree/7f50a64565e4eb1e37f6711d0c091ae287373601/godot)。本页回放只覆盖既有路线，不能替代原生客户端对 R7 玩法、交互、预测与纠正的等价验收。

## 环境与隔离

在仓库根目录用 Windows x64、PowerShell 7.4+、MSVC、[Rust stable](../../rust-toolchain.toml)（含 rustfmt、Clippy）和 just。Cargo script 另需 nightly、rustfmt、Clippy。首次可用 `cargo +stable fetch --locked` 准备工作区依赖，脚本依赖另备，缓存齐后才设 `CARGO_NET_OFFLINE=true`。每阶段用无外部 EXA/CDDA 覆盖的新终端，记录提交、版本、命令、退出码及输出目录。复用上一阶段的**绝对输入路径**，输出只用本树 target 下的新目录，保留原件和失败日志，不提交。大型构建、测试和图形任务串行。

```powershell
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$env:CARGO_TARGET_DIR="$PWD\target"
$env:RUSTC_WRAPPER=''
$env:CARGO_BUILD_JOBS='2'
$env:RUST_TEST_THREADS='1'
$work=(New-Item -ItemType Directory "target/r10-check-$([guid]::NewGuid())").FullName
$env:TMP=$env:TEMP=(New-Item -ItemType Directory "$work/tmp").FullName
$env:EXA_BIND='127.0.0.1:0'
$env:EXA_SAVE_PATH="$work/world3d.bin"
$env:EXA_CERT_PATH="$work/server.cert.der"
$env:EXA_IDENTITY_PATH="$work/client.uuid"
$env:EXA_SETTINGS_PATH="$work/settings.cfg"
```

正测有非零退出、日志报错、超时、文件缺失、指纹或断言不符即失败。负测须命中预期拒绝原因。缺硬件、夹具或有效样本记未验，过滤至零项也不能算通过。下文引用旧命令时替换本机路径、适配器、驱动版本、包、摘要和全部关联实录，保留原检查。预期非零的反例在独立进程捕获退出码，例如 [C1a](gpu-probes.md#复跑) 的 bad-adapter 循环按原段执行，关闭该进程的 `$PSNativeCommandUseErrorActionPreference` 以便检查拒绝日志。

## 原生回归

在仓库根目录串行运行[检查和测试](../../justfile)，包含正式桌面特性和真实 TLS 回环。普通测试不需要物理显卡。四个实验包的全特性测试另跑。可将各命令输出用 `*> "$work/名称.log"` 分开保存。

```powershell
just check
just test
just scripts-test
just test-multiplayer
foreach ($pkg in 'exa-client','exa-native-ui','exa-native-renderer') {
    cargo +stable build --locked --jobs 2 -p $pkg --all-features
    cargo +stable tree --locked -p $pkg --all-features --target all -e normal,build --prefix none
}
cargo +stable build --locked --jobs 2 -p exa-desktop --features desktop --bin exa
cargo +stable tree --locked -p exa-desktop --features desktop -e normal,build
cargo +stable tree --locked -p exa-server -e normal,build
cargo +stable test --locked --jobs 2 -p exa-local-server --test singleplayer
$render=@('-p','exa-render-replay','-p','exa-render-capture','-p','exa-render-scene','-p','exa-render-wgpu')
cargo +stable clippy --locked --jobs 2 @render --all-targets --all-features -- -D warnings
cargo +stable test --locked --jobs 2 @render --all-targets --all-features -- --test-threads=1
```

检查每组 `test result`，重复项不累加。[依赖规则](../../AGENTS.md#依赖检查)要求三个分包即使开启全部特性也不引入 `exa-server` 或 `exa-local-server`，桌面应经 `exa-local-server` 引入同一权威服。独立服不依赖窗口或 GPU。核对[单人](../../crates/local-server/tests/singleplayer.rs)的取消、锁档、保存与重开，以及[多人](../../crates/client/tests/multiplayer.rs)的证书与旧协议拒绝。[形式化检查](../../verification/README.md) `just verus`、`just vest` 分别记账。

[发布工作流](../../.github/workflows/release.yml)检查原生构建、工作区测试、脚本、发布包及独立服启动保存。[验证工作流](../../.github/workflows/verus.yml)检查分层、分包构建、单人回环、Verus、Vest 和选定原生测试。整套 R10 特性、采集、GPU 和实窗仍需专项验收。

## 获取同一组输入

**版本与证据。** 生产登录为协议 37，世界存档 v29。新录制只写 A2 索引与轨迹 v3/37，历史 v1/35、v2/36 只读，可做离线验证和固定流诊断回环。A3 画廊为 v1。A2 v1/35、v2/36 编译为 B2 v1，A2 v3/37 编译为 B2 v2。公共档基准记录 `r10-d1b-v1` 对应[汇总](../../crates/render-wgpu/examples/bench_report.rs) `r10-d1c2-v1`，Godot 固定日照 `r10-d2b-v1` 对应 `r10-d2b2-v1`，[长程报告](../../crates/render-wgpu/examples/replay_pair/live_report.rs)为 `r10-long-report-v1`，进程采样 `resources.json` 为 v2。各版本独立。

[R7 联验记录](../../crates/render-capture/README.md#r7-联验记录与限制)仅确认新采集、验证和回环等相应项目。该沙盒未发地面分页，旧裸快照也无 R7 世界包装。分页发布、车辆、社区和追踪回执另查生产链路。本轮离线复核见下方 R7 时钟专项。

**复核 R6 固定原件。** Git 不带这些目录。有固定 B2 时只需 `$b`、`$fp` 和下方「两条路径汇合」。另有源件时可按 [A2 原组 ID](../../crates/render-capture/README.md#cpu-与-ipv4-回环分项)补 verify、loopback 和下方 A3 验证。缺件可另建新组，不能用它补齐旧组证据。

```powershell
$a2="$PWD/target/r10-a2-5fc83064-cea0-4037-b849-6b9690cc9416"
$a3="$PWD/target/r10-a3-efcbd127-aed3-40e6-8ca2-169211736bca/run1"
$b="$PWD/target/r10-b2-7fd24d1c/run1"
$fp='ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
```

**新建 A2。** 执行[完整采集](../../crates/render-capture/README.md#复跑)的 PowerShell 段，核对 `$a2`、`$id` 和采集程序摘要。采集使用种子 12345 的内存世界、临时 UUID、动态 IPv4 回环端口、本轮证书和真实 TLS/QUIC。保留 `messages.rmp`、`index.json`、`capture.json` 和打印的 snapshot.id。`pilot` 不满足完整门槛。检查 133 步、森林 392 段、81 根、581 目标、两次跨列编辑及重连。飞行等非门控步骤据实报告缺口。

**R7 时钟专项。** 使用 [B2 版本表](../../crates/render-scene/README.md#在干净工作树建立新基线)选择对应读者。v3 实录的首个已发布帧、客户端日历和权威日历可以不同。只读原件时跳过采集，先用本树构建的采集器核对三件和已知标识，再导出配套画廊。

```powershell
Get-FileHash "$a2/capture.json","$a2/index.json","$a2/messages.rmp"
target/debug/exa-render-capture.exe verify $a2
```

**旧版工程新建 A3。** 准备 Godot 4.7.2 Mono Windows x64，`GODOT_BIN` 指向 `Godot_v4.7.2-stable_mono_win64.exe` 绝对路径，旁边须有同版 `_console.exe`。`DOTNET_ROOT` 指向含 SDK 8 的目录，放在 PATH 前。先关闭占用本树 DLL 的实例，按[当时的构建配方](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/justfile)运行 `just build`，核对 `Get-FileHash target/debug/exa_godot.dll,godot/bin/debug/exa_godot.dll` 一致。已有固定包要跑 Godot 也需构建并无头导入。

另开终端，重新指定 `$a2`、GODOT_BIN、DOTNET_ROOT。按 [A3 隔离导入与导出](../../crates/render-capture/README.md#复跑与验收)第一段执行，先导入再运行 `r10_gallery.gd`。核对导入日志、两份 V5 开启的 gallery.json 同哈希、各自摘要和 V5 关闭对照。回到原生终端，逐份把 `$a3` 设为输出目录的绝对路径，验证六种网格、材质及采集绑定。编译 B2 前将 `$a3` 和 `EXA_GALLERY` 都切回 V5 开启的 run1。

```powershell
$env:EXA_CAPTURE=(Resolve-Path $a2).Path
$env:EXA_GALLERY=(Resolve-Path $a3).Path
cargo +stable run --locked --jobs 2 -p exa-render-capture --example gallery -- $a2 $a3
cargo +stable test --locked --jobs 2 -p exa-render-capture --lib gallery::tests::accepts_r6_export -- --exact --ignored --test-threads=1
```

**新建 B2。** [场景编译](../../crates/render-scene/README.md#在干净工作树建立新基线)使用同一次 A2 和 A3。对相同输入编译两份，比较清单及几何，独立保存第一份的完整小写 SHA-256，再用它验第二份。`cpu.json` 单列耗时。新采集的到达次序、时钟、批号和指纹都可能变化，固定包的 288 批只适用于该组。

```powershell
cargo +stable build --locked --jobs 2 -p exa-render-scene --features compiler
foreach($i in 1,2){
    & target/debug/exa-render-scene.exe compile $a2 $a3 "$work/b2-$i"
}
$b="$work/b2-2"
$fp=(Get-FileHash "$work/b2-1/scene.json").Hash.ToLowerInvariant()
$fp > "$work/expected.txt"
Get-FileHash "$work/b2-*/scene.json","$work/b2-*/geometry.bin"
```

**两条路径汇合。** 后续始终用同一个 `$b` 和外部约定的 `$fp`。其他手册中 `$package/$sha` 或 `$p/$h` 也对应这两项。不得从待查目录自选期望值。核对几何、引用、覆盖、交接、会话与清理。离线读包只证明计划和数据通过检查。

```powershell
cargo +stable run --locked --jobs 2 -p exa-render-scene -- verify $b $fp
$env:EXA_SCENE=(Resolve-Path $b).Path
cargo +stable test --locked --jobs 2 -p exa-render-scene --lib tests::actual_handoffs_and_corrupt_references -- --exact --ignored --test-threads=1
```

**无头读包。** 先完成上面的 Rust 核验。另开终端按 [A3 隔离步骤](../../crates/render-capture/README.md#复跑与验收)设置新用户目录、存档、身份、证书、设置、PATH、`$godot` 和 `$common`，其中 `$common` 含 `--headless --audio-driver Dummy --path` 及 Godot 工程路径。沿用经过核验的绝对路径 `$b` 和外部指纹 `$fp`，每组使用新目录。检查普通及画质模式各一行、退出码 0 和引擎无错误。

```powershell
& $godot @common --log-file "$d/reader.log" --script "$PWD/render-scene/tests/reader.gd" -- $b $fp
if ($LASTEXITCODE -or (Select-String 'ERROR:' "$d/reader.log")) { throw 'reader' }
```

**M1e 离线记录（2026-12-21）**　本树 `target/r10-m1e-8c59fda81554` 保留输入摘要、命令与结果。A2 只读副本在 `target/r10-migration-5f33eebc/r7-v37-a2`，核对 [R7 完整 ID](../../crates/render-capture/README.md#r7-联验记录与限制) 后验证 133 步。两次无头默认 V5 画廊摘要均为 `b2b9e38f5eae809c47dff61498dba46a66e0b833c1d50f3008b9457c0be0bd80`。旧编译器在首样本 110、110、111 复现 `invalid clock at 0`。新版保留三项事实。第 1 步回放为 111、111，实际已发布帧与客户端日历均为 6703。

- `run1`、`run2` 的 B2 v2 清单均为 `77b03fb7c1e774b551a5be5dbf3a66aa5d4101c4261583a7e9313ed05fe7678d`，几何均为 `5a4fbe35d023fcf7ffaa43398a51795e79a9a1ec88512f4f1bd2eea414b86995`。286 批，5451 个上传 ID，含 2506 个空结果，释放 4964 个、关闭 487 个。见 `clocks.csv`、`recomputed.log` 和 `verify-new.log`。
- R6 固定包读取通过，原组三件和配套画廊重编为 `r6`，清单、几何和摘要文件与固定包一致。两组互换画廊或外部指纹均拒绝。两组实物交接测试通过。A2 v2/36 只跑版本夹具，未取得对应整组重编证据。
- Godot 4.7.2 Mono 无头读取两版，两种数据解码均通过，见 `new2.log`、`old2.log`。首次 `new.log` 的版本判断误拒已修正。wgpu 使用相同的 [Rust 读包入口](../../crates/render-wgpu/src/main.rs)。使用更新后的 Godot 脚本并重新构建 Rust 宿主，旧读者拒绝新清单。只验数据和编译，未启动图形宿主、GPU、联机或服务端，未验证像素、性能或完整 R7 玩法。

## 图形正确性

需要真实 Vulkan 独显或集显、匹配驱动、Windows 图形会话和可创建的独立非输入桌面。`EXA_R10_ADAPTER` 填实际适配器全名，两端一致。记录设备、驱动、操作系统、程序与 DLL 哈希、画质及缓存条件。图形运行前后按 [E1b 现场检查](terrain-buffer-benchmark.md#口径与复跑)核对控制器、残留进程和系统事件，替换脚本中的历史驱动值。**设备丢失、复位或隔离异常立即停下全部图形尝试，保留目录、日志、事件及最后完整行。** 不自动重试。所有 R10 实窗只用 [replay_pair](wgpu-window.md#构建与隔离启动) 的独立桌面和 Job，虚拟输入、独立用户目录与身份、证书、存档、设置，Godot 用 Dummy。禁止直接开窗、切换桌面或操作用户键鼠。

1. **离屏。** 按 [C1a](gpu-probes.md#复跑)单独构建 `gpu`，逐次隔离执行 `exa-render-wgpu.exe PACKAGE SHA NEW_OUTPUT probe`、`capture`、`no-readback`。错误适配器必须拒绝。正测检查 exit.txt、stdout.log、out/result.json 的 passed、设备、完成批数、零残留和 batches.jsonl。probe 必须实际回读颜色、反向深度、可见 ID，对照 [CPU 投影与遮挡判据](gpu-probes.md#证据和判定)及 probes.jsonl，检查编辑、父子替换、接缝和画廊实例。capture 取样颜色，无回读轮不产图。无设备或仅完成编译时 GPU 未验。
2. **实窗和颜色。** 以下沿用 [E1a 构建](terrain-buffers.md#可复跑命令)的 release 工具，同一终端设置 `GODOT_BIN`、`EXA_R10_ADAPTER` 和 `$b/$fp`。只运行普通档可停在此处。需要同时做离屏、窗口和两布局全套时直接用该文前两段及共用 Godot capture，逐布局执行，勿覆盖本节目录。

```powershell
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features window
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features compare --example compare --example bench_report
$app='target/release/exa-render-wgpu.exe'
$pair='target/release/examples/replay_pair.exe'
$cmp='target/release/examples/compare.exe'
$rep='target/release/examples/bench_report.exe'
$con=$env:GODOT_BIN.Replace('.exe','_console.exe')
$d=(New-Item -ItemType Directory "$work/windows").FullName
& $pair $b $fp "$d/plain" godot no-readback $con wgpu window $app
& $pair $b $fp "$d/check" wgpu window-check $app godot no-readback $con
& $pair $b $fp "$d/g" godot capture $con
& $pair $b $fp "$d/w" wgpu capture $app
& $cmp $b $fp "$d/g/capture/out" "$d/w/capture/out" capture "$d/images"
```

核对 run.json、各模式 launch.json、窗口 PID、退出码、日志、out 和 audit。成对时 audit/comparison.json 必须 passed 且 paired。两端检查同包、同相机、逐批可见集合与清理，保留各自绘制计数。`window-check` 另验 wgpu 实窗 1280×800 → 960×640 → 1280×800，核对尺寸事件、交换链、投影、回读和复原图一致。**Godot 此处固定 1280×800**，其 DPI、窗口缩放、失焦和最小化仍属正式宿主验收。wgpu capture 是离屏颜色。`images/comparison.json` 和差图按[每帧四项阈值](replay-comparison.md#固定颜色判据)一起判定。对照 probe 时用 Godot capture 与 probe 的 out，对照离屏 no-readback 时用 Godot 同模式，参数顺序见[离线比较](replay-comparison.md#在仓库根目录复跑)。保留 out 的上级日志和退出码。

## 无回读计时与复算

先通过同包、同布局普通 plain 审计，再分开跑无采样及带采样的独立进程。沿用上节变量，示例只演示流程。完整轮次、先后顺序和复核见[公共档](common-quality-benchmark.md#新测一套)与[两布局配对](terrain-buffer-benchmark.md#口径与复跑)。

```powershell
& $pair $b $fp "$d/n" --bench godot no-readback $con wgpu window $app
& $pair $b $fp "$d/s" --bench --sample wgpu window $app godot no-readback $con
foreach($out in 'verified','recheck'){
    & $rep $b $fp "$d/plain" "$d/$out" "$d/n" "$d/s"
}
foreach($f in 'report.json','batches.jsonl','baseline/comparison.json','baseline/draws.json'){
    if((Get-FileHash "$d/verified/$f").Hash -ne (Get-FileHash "$d/recheck/$f").Hash){throw $f}
}
```

- `terrain_layout=split` 为默认。`packed` 的 `--packed-terrain` 在离屏模式后、pair 的新目录后且在 --bench 前、compare 的输出目录后、bench_report 的包路径前。每种布局独立新建 plain、计时和报告，核对实际写入次数、字节、驻留和释放。旧无标记只按旧分面计数同组复核，错标、混组或将开关传给 Godot 均不接受。
- 按计划顺序传入同组原始目录，要求 [report.json](bench-report.md#输出与统计) 为 `r10-d1c2-v1`、passed，核对每遍工作与普通轮、四遍边界及重连。本机 E1b 必须按[采样审核失败与补跑](terrain-buffer-benchmark.md#采样审核失败与补跑)用 04-SG-r2、05-SG-r1 替换两对，保留原输入的绝对路径和次序，复算写入新目录。
- 首遍和后三遍分开，Godot 后绘与 wgpu 呈现调用返回均为主机时点，不能换算为 GPU 帧时或屏幕显示。采样需 PDH 等可用，检查 [resources.json v2](process-sampling.md#判读顺序)、进程身份、对时与覆盖空窗，未采到不能填零。采图、探针和缩放诊断不计入基准。公共档没有正式 GI、天气、UI 等成本，缺画面内容不能算收益。

## Godot 单端与正式世界

| 顺序与入口 | 通过条件、证据和边界 |
| --- | --- |
| [固定日照](godot-quality-replay.md#画质边界) → [单端基准](godot-quality-benchmark.md#复跑与证据) | 按前文同包、同设备，先 `replay_pair B SHA NEW --godot-quality godot capture CONSOLE`，再用 no-readback 建单端基线，加 --bench 和可选 --sample 计时。按[单端复算](bench-report.md#godot-固定日照单端)用 `bench_report --godot-quality`。核对 `r6-daylight-v1`、paired=false、材质、阴影、MSAA4、SDFGI、图像及清理。无对应 wgpu 画质组，缺标签、倒角、额外植被、实体和动态天气，未等 GI 收敛。 |
| [正式短程](godot-live.md#在-windows-复跑) → [长程](godot-live-long.md#复跑) | 先构建 debug live_world 和 replay_pair，每次新 32 位十六进制 ID。`replay_pair --live B SHA ID [--long] capture` 与 `no-readback --sample` 分跑，长程无回读还可不采样。只取路线，在全新正式单人沙盒实际传送、飞行、采掘、重开。检查 `target/r10-live-ID` 的 launch.json、route.json、out/result.json、audit.json、before/after 核账、两靶清空、木板 0→2、身份与时钟，长程另查森林覆盖和飞行恢复。部分覆盖单列。 |
| [长程报告](godot-live-report.md#复核方式) | 按实际顺序给 `replay_pair --live-report B SHA NEW_ID S0=ID N1=ID N2=ID S1=ID` 传四个独立成功长程无回读目录的 ID，S 采样、N 不采样。用新 ID 复算，核对 `target/r10-live-report-NEW_ID` 下 report.json 与采样 JSONL 摘要。成本包括同进程权威服与记录器。离线复核沿用当时停服核账，不能补做实玩。 |

## CPU 分项

按需单跑，分别记录 dev 和 release。保留输入标识、原始行与统计，不能把独立实验的耗时相加减解释为端到端成本。

- [服务端生成与调度](server-cpu.md#复跑)只精确选 `network::distant::r10::forest`，检查 R10_CPU_PASS。把打印目录设为 EXA_R10_RUN 后用 stats::report 复算。[compare_a2](../../crates/server/src/network/distant/r10.rs) 固定核对 R6 原组三件的原始摘要和 snapshot.id。新采集**不设 EXA_R10_A2**，报告 a2=null，缺少该项跨记录对照。
- [编解码与回环](loopback.md#复跑)用 `exa-render-capture.exe loopback A2 SNAPSHOT_ID` 复放固定流，另跑 `diagnose` 后 verify 新实录。核对完整标识、帧和应用结果，保留实际到达与等待。
- [网格和交接](mesh-cpu.md#复跑与复算)用同组 A2、A3 和 B2 的两项外部摘要，重复 compile/verify，核对 cpu.json 和 index.json 边界。按原段导出 jobs.txt，设置 EXA_MESSAGES、EXA_JOBS 后精确运行 `distant::r10::replay_build`，逐项核对键、步幅和顶点。未交付结果、轮询和写盘单列。
  [测试读取器](../../tests/support/r10_input.rs)默认只接受 R6 固定原组的 `messages.rmp`。其他受支持的录制须另有可信消息文件摘要和同组 jobs。v2/36 只设 `EXA_R10_V36_SHA256`，v3/37 只设 `EXA_R10_V37_SHA256`，填消息文件本身的 64 位小写 SHA-256，不能填 snapshot.id、采集器或场景指纹。两变量同时存在会拒绝。测试读取器对跨会话 ClockSync 也检查非递减，不能据此推断生产连接共享时钟下界。
