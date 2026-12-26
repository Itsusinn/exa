# Windows 原生客户端实窗验收

`acceptance --native-window <新标识>` 在独立非输入桌面运行一次[原生客户端](../../crates/native-desktop/README.md)的离线漫游。玩家当前桌面上看不到窗口，不会开服、连接网络、操作桌面鼠标或注入系统按键。用输出目录中的两张 PNG 和事件记录查看结果。验收版仅接受隔离启动，不用于日常游玩或发布。

设置页画质变更由 [CPU 菜单测试](../../crates/native-desktop/src/ui/tests/quality.rs)复跑。当前实窗入口共六项：本页离线漫游、[无参数菜单](native-menu.md)、[单人生存 UI](native-world.md)、[工业沙盒](native-industry.md)、[双窗口地面拾取](native-drops.md)和[远景交接](native-horizon.md)。

启动器通过 [MCP](local-mcp.md#windows-隔离与成品验收) 发送 `initialize`、`notifications/initialized` 和 `exa_acceptance`。专用客户端核对桌面、目录和场景。启动器在 `stdout.log` 中校验初始化与场景回执，并在进程退出后独立复核证据。

## 复跑

在本树根目录使用 PowerShell 7.4+，独占 Cargo 与图形测试时段，设置核实过的硬件显卡全名（如 `AMD Radeon RX 7900 XTX`）。遇设备丢失、驱动重置、桌面或隔离异常时立即停测并保留现场，不自动重试。

先构建启动器和专用 `window-check` 客户端，用 Cargo 的单条二进制产物记录及文件 SHA-256 绑定本次标识：

```powershell
$ErrorActionPreference = 'Stop'
$env:RUSTC_WRAPPER = ''
$env:CARGO_NET_OFFLINE = 'true'
if (!(Test-Path target)) { $null = New-Item -ItemType Directory -Path target }
if ((Get-Item target).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Redirected target directory rejected' }
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
$id = [guid]::NewGuid().ToString('N')
$run = Join-Path $env:CARGO_TARGET_DIR "r10-native-$id"
if ((Test-Path $run) -or (Test-Path "$run.build.json")) { throw 'Use a new run ID' }
$d = (New-Item -ItemType Directory -Path "$run.logs").FullName
$env:TEMP = $env:TMP = $d
cargo +stable build --locked --jobs 2 -p exa-desktop --features acceptance --example acceptance
if ($LASTEXITCODE) { throw 'Launcher build failed' }
cargo +stable build --locked --jobs 2 -p exa-desktop --features window-check --bin exa --config profile.dev.package.exa-desktop.incremental=false --message-format=json-render-diagnostics > "$d/rebuild.jsonl" 2> "$d/rebuild.log"
if ($LASTEXITCODE) { throw 'Check rebuild.log' }
$records = Get-Content "$d/rebuild.jsonl" | ConvertFrom-Json
$items = @($records | Where-Object {
    $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'exa' -and $_.executable
})
if ($items.Count -ne 1 -or !$records[-1].success) { throw 'Invalid build record' }
$a = $items[0]
$exe = Join-Path $env:CARGO_TARGET_DIR 'debug\exa.exe'
if ($a.manifest_path -cne (Resolve-Path crates/native-desktop/Cargo.toml).Path -or
    $a.executable -cne $exe -or $a.features -cnotcontains 'window-check' -or
    $a.features -cnotcontains 'mcp' -or $a.features -cnotcontains 'desktop' -or
    $a.profile.test) { throw 'Build mismatch' }
$sha = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLowerInvariant()
@{artifact=$a;sha256=$sha} | ConvertTo-Json -Depth 10 |
    Out-File "$run.build.json" -Encoding utf8NoBOM -NoClobber
```

在同一会话中，按[逐轮现场检查](gpu-guard.md)定义 `$since` 与 `function Test-ExaGraphicsState`，每轮使用新标识并保留失败目录：

```powershell
Test-ExaGraphicsState 'before'
try {
    "target/debug/examples/acceptance.exe --native-window $id" > "$d/command.txt"
    & target/debug/examples/acceptance.exe --native-window $id *> "$d/launch.log"
    if ($LASTEXITCODE) { throw 'Acceptance failed. Check launch.log and the run directory' }
} finally {
    Test-ExaGraphicsState 'after'
}
Get-Content "$run/native-window.json"
```

## 如何判读

- 只接受 32 位小写十六进制标识。启动器固定调用本树 `target/debug/exa.exe --demo`，核对构建记录、验收事件标记和哈希，持有只读文件句柄至进程结束。每次运行新建 `target/r10-native-<标识>`、用户目录、非输入桌面和专属 Job。控制器预算 90 秒，Job 上限 240 秒。
- 检查 `native-window.json` 的 `passed`、窗口 PID、两份退出码和 `audit`。启动器要求在新桌面看见本 Job 中同 PID 的窗口并等到 Job 清空。复核 `stdout.log`、`exit.txt`、`out/events.jsonl` 和 `out/result.json`。虚拟焦点与系统事件分列：首击仅捕获，转向和 W 改变视角与位置；失焦时不发 W 抬起，恢复焦点不自动捕获，再次点击后至少 180 毫秒保持水平静止。
- `out/before.png`（1280×800）和 `out/after.png`（961×601）来自实际表面纹理回读，逐张要求 sRGB RGBA8、不透明、非纯色、16 列 128 段就绪且有实体地形绘制；最近邻对齐到 961×601 后，任一 RGB 通道差超过 16 的像素须多于 1%。此路线只覆盖程序内虚拟输入与请求缩放，不替代物理键鼠、系统切窗、跨屏 DPI 或帧率验收。
