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

在仓库根目录串行运行[检查和测试](../../justfile)，包含正式桌面特性和真实 TLS 回环。普通测试不需要物理显卡。可将各命令输出用 `*> "$work/名称.log"` 分开保存。

```powershell
just check
just test
just scripts-test
just test-multiplayer
foreach ($pkg in 'exa-client-session','exa-ui','exa-renderer') {
    cargo +stable build --locked --jobs 2 -p $pkg --all-features
    cargo +stable tree --locked -p $pkg --all-features --target all -e normal,build --prefix none
}
cargo +stable build --locked --jobs 2 -p exa-desktop --features desktop --bin exa
cargo +stable tree --locked -p exa-desktop --features desktop -e normal,build
cargo +stable tree --locked -p exa-server -e normal,build
cargo +stable test --locked --jobs 2 -p exa-local-server --test singleplayer
```

检查每组 `test result`，重复项不累加。[依赖规则](../../AGENTS.md#依赖检查)要求三个客户端分包即使开启全部特性也不引入 `exa-server` 或 `exa-local-server`，桌面经 `exa-local-server` 引入同一权威服，独立服不依赖窗口或 GPU。核对[单人](../../crates/local-server/tests/singleplayer.rs)的取消、锁档、保存与重开，以及[多人](../../crates/client-session/tests/multiplayer/transport.rs)的证书与旧协议拒绝。[形式化检查](../../verification/README.md) `just verus`、`just vest` 分别记账。

[发布工作流](../../.github/workflows/release.yml)检查原生构建、工作区测试、脚本、发布包及独立服启动保存。[验证工作流](../../.github/workflows/verus.yml)检查分层、分包构建、单人回环、Verus、Vest 和多人 QUIC 回归。GPU 回读与实窗仍需专项验收。

## CPU 分项

地形选择由工作区测试覆盖，森林生成吞吐单独测量。分开记录 dev 和 release 的输入、日志与统计，各项耗时独立报告。

- **服务端森林生成与调度**　运行 `cargo +stable test --locked --jobs 2 -p exa-server --lib network::distant::r10::forest -- --exact --ignored --nocapture --test-threads=1`（按需加 `--release`），检查 `R10_CPU_PASS` 及本树 `target/r10-d2c1-<UUID>` 输出目录。
- **近远景交接**　运行 `cargo +stable test --locked --jobs 2 -p exa-client-runtime --lib terrain::coverage::` 检查覆盖、上传和旧网格退役。实际安装和绘制通过 [MCP](local-mcp.md) 及原生渲染器回读验证。

## 实窗与回读

Linux 在独立 Xvfb 上按[本地 MCP 说明](local-mcp.md)串行运行 `just mcp-test smoke` 和 `just mcp-test multi`。Windows 使用[隔离启动器](native-window.md)在非输入桌面运行六条场景。硬件 Vulkan 回读见[原生渲染器](../../crates/renderer/README.md)，发布包走[独立包验收](native-package.md)。
