# R10 分层验收

先跑原生回归。CPU、GPU、窗口和打包验证分开记录。实测范围与待补缺项见[测试矩阵](test-matrix.md)。

## 环境与隔离

在仓库根目录用 Windows x64、PowerShell 7.4+、MSVC、[Rust stable](../../rust-toolchain.toml)（含 rustfmt、Clippy）和 `just`。Cargo script 另需 nightly、rustfmt、Clippy。首次可用 `cargo +stable fetch --locked` 准备工作区依赖，脚本依赖另备，缓存齐后才设 `CARGO_NET_OFFLINE=true`。每阶段用无额外 `EXA_*` 环境变量覆盖的新终端，记录提交、版本、命令、退出码及输出目录。输出只用本树 `target` 下的新目录，保留原件和失败日志，不提交。大型构建、测试和图形任务串行。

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

正测有非零退出、日志报错、超时、文件缺失、指纹或断言不符即失败。负测须命中预期拒绝原因（在独立子进程中捕获非零退出码并校验拒绝日志）。缺硬件、夹具或有效样本记未验，过滤至零项不能算通过。每次复跑需记录本机路径、适配器、驱动版本、包与摘要。

## 原生回归

在仓库根目录串行运行[检查和测试](../../justfile)，包含正式桌面特性和真实 TLS 回环。普通测试不需要物理显卡。地形显示与四个回放采集包的全特性测试另跑。可将各命令输出用 `*> "$work/名称.log"` 分开保存。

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
$render=@('-p','exa-terrain-display','-p','exa-render-replay','-p','exa-render-capture','-p','exa-render-scene','-p','exa-render-wgpu')
cargo +stable clippy --locked --jobs 2 @render --all-targets --all-features -- -D warnings
cargo +stable test --locked --jobs 2 @render --all-targets --all-features -- --test-threads=1
```

检查每组 `test result`，重复项不累加。[依赖规则](../../AGENTS.md#依赖检查)要求三个客户端分包即使开启全部特性也不引入 `exa-server` 或 `exa-local-server`，桌面经 `exa-local-server` 引入同一权威服，独立服不依赖窗口或 GPU。核对[单人](../../crates/local-server/tests/singleplayer.rs)的取消、锁档、保存与重开，以及[多人](../../crates/client/tests/multiplayer/transport.rs)的证书与旧协议拒绝。[形式化检查](../../verification/README.md) `just verus`、`just vest` 分别记账。

[发布工作流](../../.github/workflows/release.yml)检查原生构建、工作区测试、脚本、发布包及独立服启动保存。[验证工作流](../../.github/workflows/verus.yml)检查分层、分包构建、单人回环、Verus、Vest 和多人 QUIC 回归。采集、GPU 回读与实窗仍需专项验收。

## CPU 分项

按需单跑，分别记录 dev 和 release。保留输入标识、原始行与统计，不能把独立实验的耗时相加减解释为端到端成本。

- **服务端森林生成与调度**：精确运行 `cargo +stable test --locked --jobs 2 -p exa-server --lib network::distant::r10::forest -- --exact --ignored --nocapture --test-threads=1`（按需加 `--release`），检查 `R10_CPU_PASS` 及本树 `target/r10-d2c1-<UUID>` 输出目录。
- **消息编解码与回环**：按[场景采集说明](../../crates/render-capture/README.md#cpu-与-ipv4-回环分项)运行 `exa-render-capture loopback <A2目录> <SNAPSHOT_ID>` 复放固定流，或运行 `diagnose` 重新采集并用 `verify` 校验。
- **离线网格与交接**：按[场景包说明](../../crates/render-scene/README.md#用配套输入重建基线)执行 `compile` / `verify`，核对 `cpu.json` 与清单边界。导出任务表后，设置 `EXA_MESSAGES`、`EXA_JOBS` 与绑定 `messages.rmp` 64 位小写 SHA-256 的 `EXA_R10_V37_SHA256`，精确运行 `cargo +stable test --locked --jobs 2 -p exa-client --lib distant::r10::replay_build -- --exact --ignored --nocapture --test-threads=1` 逐项核对键、步幅和顶点。
