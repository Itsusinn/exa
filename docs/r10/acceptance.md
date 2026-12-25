# R10 分层验收

先跑原生回归。CPU、GPU、窗口和打包验证分开记录。实测范围与缺项见[测试矩阵](test-matrix.md)。

## 环境与隔离

在仓库根目录用 Windows x64、PowerShell 7.4+、MSVC、[Rust stable](../../rust-toolchain.toml)（含 rustfmt、Clippy）和 just。Cargo script 另需 nightly、rustfmt、Clippy。首次可用 `cargo +stable fetch --locked` 准备工作区依赖，脚本依赖另备，缓存齐后才设 `CARGO_NET_OFFLINE=true`。每阶段用无额外 EXA 环境变量覆盖的新终端，记录提交、版本、命令、退出码及输出目录。复用已核验的输入路径，输出只用本树 target 下的新目录，保留原件和失败日志，不提交。大型构建、测试和图形任务串行。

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

正测有非零退出、日志报错、超时、文件缺失、指纹或断言不符即失败。负测须命中预期拒绝原因。缺硬件、夹具或有效样本记未验，过滤至零项也不能算通过。每次复跑需记录本机路径、适配器、驱动版本、包、摘要和关联实录。预期非零的反例在独立进程捕获退出码，例如 [C1a](gpu-probes.md#复跑) 的 bad-adapter 循环按原段执行，关闭该进程的 `$PSNativeCommandUseErrorActionPreference` 以便检查拒绝日志。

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

## CPU 分项

按需单跑，分别记录 dev 和 release。保留输入标识、原始行与统计，不能把独立实验的耗时相加减解释为端到端成本。

- [服务端生成与调度](server-cpu.md#复跑)只精确选 `network::distant::r10::forest`，检查 R10_CPU_PASS。把打印目录设为 EXA_R10_RUN 后用 stats::report 复算。[compare_a2](../../crates/server/src/network/distant/r10.rs) 固定核对 R6 原组三件的原始摘要和 snapshot.id。新采集**不设 EXA_R10_A2**，报告 a2=null，缺少该项跨记录对照。
- [编解码与回环](loopback.md#复跑)用 `exa-render-capture.exe loopback A2 SNAPSHOT_ID` 复放固定流，另跑 `diagnose` 后 verify 新实录。核对完整标识、帧和应用结果，保留实际到达与等待。
- [网格和交接](mesh-cpu.md#复跑与复算)用同组 A2、A3 和 B2 的两项外部摘要，重复 compile/verify，核对 cpu.json 和 index.json 边界。按原段导出 jobs.txt，设置 EXA_MESSAGES、EXA_JOBS 后精确运行 `distant::r10::replay_build`，逐项核对键、步幅和顶点。未交付结果、轮询和写盘单列。
  [测试读取器](../../tests/support/r10_input.rs)默认只接受 R6 固定原组的 `messages.rmp`。其他受支持的录制须另有可信消息文件摘要和同组 jobs。v2/36 只设 `EXA_R10_V36_SHA256`，v3/37 只设 `EXA_R10_V37_SHA256`，填消息文件本身的 64 位小写 SHA-256，不能填 snapshot.id、采集器或场景指纹。两变量同时存在会拒绝。测试读取器对跨会话 ClockSync 也检查非递减，不能据此推断生产连接共享时钟下界。
