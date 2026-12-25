# Windows 原生客户端实窗验收

核对程序回退、石墙、木板和草地的同机位变化，见[照片地表三模式复核](native-materials.md)。

`replay_pair --native-window 新标识` 在独立非输入桌面运行一次[原生客户端](../../crates/native-desktop/README.md)的离线漫游。玩家当前桌面上看不到窗口。它不会开服、连接网络、操作桌面鼠标或注入系统按键。用输出目录中的两张 PNG 和事件记录查看结果。验收版仅接受隔离启动，不用于日常游玩或发布。

[实窗切换画质](native-quality.md#实窗切换画质)在离线场景中核对设置及逐帧渲染结果。要检查无参数启动、中文输入、设置保存和按钮退出，请用[菜单实窗验收](native-menu.md)。本机单人服分别验收[生存与聊天](native-world.md)、[急救](native-life.md#单人急救实窗)、[死亡与继任](native-life.md)、[工业沙盒](native-industry.md)、[供水供电](native-utility.md)、[建站](native-station.md)和[投产](native-operation.md)。另有[远景实窗](native-horizon.md#远景实窗)，验收时单独优化本机服包。以上模式共用构建绑定与守卫，每轮按相应的编号规则使用新标识。另有[双窗口地面拾取](native-drops.md)，须新增独立服构建回执和一次性测试世界。

## 复跑

在本树根目录使用 PowerShell 7.4+，独占 Cargo 与图形测试时段。以下步骤针对 AMD Radeon RX 7900 XTX，Windows 驱动 32.0.31036.5004。此前一次 Godot 长程测试曾丢失 Vulkan 设备。遇设备丢失、驱动重置、桌面或隔离异常时立即停测并保留现场，不自动重试。

先构建启动器和专用客户端。用 Cargo 的单条二进制产物记录及文件 SHA-256 绑定本次标识。使用可信工作树与本机构建输出，构建记录用于防止误启普通版，不能认证外来文件。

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
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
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
if ($a.manifest_path -cne (Resolve-Path native-desktop/Cargo.toml).Path -or
    $a.executable -cne $exe -or $a.features -cnotcontains 'window-check' -or
    $a.profile.test) { throw 'Build mismatch' }
$sha = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLowerInvariant()
@{artifact=$a;sha256=$sha} | ConvertTo-Json -Depth 10 |
    Out-File "$run.build.json" -Encoding utf8NoBOM -NoClobber
```

在同一会话中，按[逐轮现场检查](terrain-buffer-benchmark.md)复制从 `$since=(Get-Item $d).CreationTime.AddMinutes(-1)` 到 `function Test-ReplayState` 定义结束的部分。仅使用该函数，不运行后面的回放。它会检查视频控制器、相关进程以及 System 和 Application 日志。每轮使用新标识，保留失败目录。

```powershell
Test-ReplayState 'before'
try {
    "target/debug/examples/replay_pair.exe --native-window $id" > "$d/command.txt"
    & target/debug/examples/replay_pair.exe --native-window $id *> "$d/launch.log"
    if ($LASTEXITCODE) { throw 'Acceptance failed. Check launch.log and the run directory' }
} finally {
    Test-ReplayState 'after'
}
Get-Content "$run/native-window.json"
```

## 如何判读

- 只接受一个 32 位十六进制标识。启动器固定使用本树 `target/debug/exa.exe --demo`，核对构建记录、验收事件标记和哈希，持有只读文件句柄至进程结束。它为每次运行新建 `target/r10-native-标识`、用户目录、桌面和专属 Job。子进程只获得 Windows 目录、隔离路径和本轮验收变量。客户端自行创建 `out`，使用空白设置和离线世界。控制器预算 90 秒，Job 上限 240 秒。
- 查 `native-window.json` 的 `passed`、窗口 PID、两份退出码和 `audit`。启动器要求在新桌面看见本 Job 中同 PID 的窗口并等到 Job 清空。复核 `stdout.log`、`exit.txt`、`out/events.jsonl` 和 `out/result.json`。虚拟焦点与系统事件分列。首击仅捕获，转向和 W 使视角和位置改变。失焦时不发 W 抬起，恢复焦点不自动捕获，再次点击后至少 180 毫秒保持水平静止。
- `out/before.png` 和 `out/after.png` 来自两次实际表面纹理回读。逐张要求 sRGB RGBA8、不透明、非纯色，16 列 128 段就绪且有实体地形绘制。按像素中心最近邻对齐到 961×601，任一 RGB 通道差超过 16 的像素须多于 1%。该阈值用于发现画面没有明显变化，无法单独证明移动或画质等价。此模式无需 B2、Godot 或采样，不能当作旧回放或 `compare` 输入。

## 2026-12-21 实测

挂载基线 `d0417d4`，Windows 10.0.26200，Vulkan 独显，AMD 26.7.1 (LLPC)，DPI 比例 1.25。单次 debug 离线运行，未控制缓存冷热。证据位于本树 `target/r10-native-82d18bcba9cf48809eb7a2d61a911f15` 和同名 `.build.json`，命令、构建记录、CPU 测试及前后检查在 `target/r10-m3d2-898a866eaf96482dbc89e025fb7d2bbf`。

启动和窗口 PID 均为 28504，退出码均为 0，控制器 Exited。记录 89 次呈现调用，第 65 和 89 帧回读 1280×800 和 961×601，系统尺寸事件也记录了新尺寸。水平移动 0.280 米，偏航从 0 到 0.24，俯仰从 −0.10 到 −0.13 弧度，失焦重获控制后静止 187 毫秒。182710 个像素超过差值阈值。原图可见墙面、木板与草地，转向后露出右侧台阶。前后检查未发现相关异常事件或进程残留。

仅验收程序内虚拟输入、应用请求缩放和主动关停。未验证真人键鼠、系统切窗与捕获、跨屏 DPI、最小化恢复、系统关闭按钮、物理扫描输出、音频、联网、存档、完整界面或发布包。呈现调用数不能推断逐帧 GPU 完成或稳定帧率。

同日挂载菜单验收后在 `694f5e4` 基线上复跑原模式，目录 `target/r10-native-78e6dc2c7bd448099de2b650003e25a9`。仍以 `--demo` 启动，PID 和窗口 PID 均为 31432，退出码均为 0。第 65、89 帧回读，水平移动 0.280 米，失焦重获控制后静止 182 毫秒，182710 个像素超过差值阈值。实图可见转向后右侧台阶。前后检查未见相关异常或残留。构建和现场记录在同名 `.build.json` 和 `.logs`。
