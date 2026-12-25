# Windows 独立 wgpu 回放

正式桌面验证见[原生窗口](native-window.md)。本工具只读[离线场景包](../../crates/render-scene/README.md)，不连接游戏服务端。

## 构建与隔离启动

在仓库根目录设置 `$env:EXA_SCENE`、独立核验的清单指纹 `$fp` 和完整显卡名称 `$env:EXA_R10_ADAPTER`。使用[设备检查](gpu-guard.md)记录运行前后状态。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$env:CARGO_TARGET_DIR = "$PWD\target"
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features window
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
$run = "target/wgpu-$([guid]::NewGuid())"
& ./target/debug/examples/replay_pair.exe $env:EXA_SCENE $fp $run wgpu window-check target/debug/exa-render-wgpu.exe
```

输出目录必须位于工作树的 `target/` 下且尚不存在。每轮创建独立的非交互桌面、Job 和用户目录。启动器要求可见窗口属于启动进程，超时终止整个 Job。离屏 `capture` 模式要求没有可见窗口。

- `window-check` 检查窗口和回读，`window` 用于无回读呈现。仅 `window` 支持四遍基准 `--bench` 与进程资源采样 `--sample`，放在输出目录与 `wgpu` 之间。单表面地形缓冲试验可紧接输出目录加 `--packed-terrain`。
- 核对退出码、`run.json` 和模式目录下的 `launch.json`、`out/result.json`。启动器检查包指纹、几何摘要、适配器、布局、批次与回调计数。采样时另查 `resources.json` 的进程身份、覆盖区间和缺口。采样不可用会导致该轮失败。
