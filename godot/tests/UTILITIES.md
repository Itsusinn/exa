# 生存供电与供水验收

下面先回归原工业设备，再分别检查接线、服务端回执、操作面板和沙盒测试动力。用 Windows 桌面上的 PowerShell 7.6，在仓库根目录按顺序执行。按[工具链与链接器](../../AGENTS.md#工具链与链接器)准备 Rust stable、Cargo script 所需的 nightly、just 和 Godot 4.7.2。`GODOT_BIN` 设为主程序绝对路径，不用 `_console.exe`。Mono 版需能找到 .NET。客户端和服务端都用本树版本，当前协议 36、世界 v29、工业 v8。

## 隔离与启动

先确认本树没有构建任务、运行中的编辑器或游戏占用扩展。全程串行，保留失败现场。禁止使用真实存档和身份。单人建站、桥接、双端及沙盒各用自己的起点、运行目录和用户目录，即使目录前缀相同也不能互换编号。只用虚拟输入、Dummy 音频及随机回环端口，不移动、锁定或隐藏桌面鼠标，不改系统音量。

沿用[随身制作的导入与隐藏父窗口方法](CRAFTING.md#导入与无头回归)。下方函数只在本窗口定义，按各脚本的终态和尺寸调整。图形项在隐藏的父窗口内实际运行 Vulkan Forward+，等待期间处理窗口消息。发生设备丢失立即停止后续图形测试。

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = "$PWD\target"
$env:CARGO_BUILD_JOBS = '2'
$env:RUSTC_WRAPPER = ''
if (!$env:CARGO_HOME) { $env:CARGO_HOME = "$HOME\.cargo" }
if (!$env:RUSTUP_HOME) { $env:RUSTUP_HOME = "$HOME\.rustup" }
if ($env:DOTNET_ROOT) { $env:PATH = "$env:DOTNET_ROOT;$env:PATH" }
$g = (Get-Item -LiteralPath $env:GODOT_BIN).FullName
$run = (New-Item -ItemType Directory "target/utilities-$([guid]::NewGuid())").FullName
Add-Type -AssemblyName System.Windows.Forms

function Invoke-UtilityCheck($program, $arguments, $marker, [int]$v5 = 1,
        [string]$size = '1280x800', [switch]$graphics, [hashtable]$extra = @{}) {
    $id = [guid]::NewGuid().ToString()
    $parent = if ($extra.EXA_SANDBOX_SOURCE) { "$PWD/target/r6-f3-validation" } else { $run }
    $dir = (New-Item -ItemType Directory "$parent/$id").FullName
    $vars = @{ EXA_BIND = '127.0.0.1:0'; EXA_V5 = "$v5"; EXA_V7 = '1'; EXA_AUDIT_SIZE = $size }
    foreach ($key in 'HOME','USERPROFILE','APPDATA','LOCALAPPDATA','TEMP','TMP',
            'DOTNET_CLI_HOME','XDG_CACHE_HOME','XDG_CONFIG_HOME','XDG_DATA_HOME') {
        $vars[$key] = $dir
    }
    foreach ($key in 'SAVE','CERT','IDENTITY','SETTINGS','COLUMN_DESIGN') {
        $vars["EXA_" + $key + "_PATH"] = "$dir/$key.bin"
    }
    $vars += $extra
    if ($extra.EXA_SANDBOX_SOURCE) { $vars.EXA_SANDBOX_RUN = $id }
    $form = $null
    try {
        if ($program -eq $g) {
            $arguments = "--path godot --audio-driver Dummy $arguments"
            if ($graphics) {
                $w, $h = [int[]]($size -split 'x')
                $form = [Windows.Forms.Form]::new()
                $form.ShowInTaskbar = $false
                $form.ClientSize = [Drawing.Size]::new($w, $h)
                $wid = $form.Handle.ToInt64().ToString()
                $vars.EXA_AUDIT_PARENT = $wid
                $arguments = "--windowed --wid $wid --position 0,0 --resolution $size --rendering-method forward_plus --rendering-driver vulkan --max-fps 60 $arguments"
            } else { $arguments = "--headless $arguments" }
        }
        $opts = @{
            FilePath = $program
            ArgumentList = $arguments
            Environment = $vars
            WindowStyle = 'Hidden'
            PassThru = $true
            RedirectStandardOutput = "$dir/stdout.log"
            RedirectStandardError = "$dir/stderr.log"
        }
        Write-Host "$dir  $program $arguments"
        "$program $arguments" | Set-Content "$dir/command.txt"
        $vars | ConvertTo-Json | Set-Content "$dir/environment.json"
        Get-Date -Format o | Set-Content "$dir/times.txt"
        $p = Start-Process @opts
        $limit = [DateTime]::UtcNow.AddMinutes(25)
        while (!$p.WaitForExit(10)) {
            if ($form) { [Windows.Forms.Application]::DoEvents() }
            if ([DateTime]::UtcNow -gt $limit) {
                $p.Kill($true)
                $p.WaitForExit()
                throw "Timeout in $dir"
            }
        }
        $p.WaitForExit()
        Get-Date -Format o | Add-Content "$dir/times.txt"
        $p.ExitCode | Set-Content "$dir/exit.txt"
        Get-Content "$dir/stdout.log" -Tail 10 | Out-Host
        Get-Content "$dir/stderr.log" -Tail 10 | Out-Host
        if ($p.ExitCode -or (Select-String "$dir/std*.log" -Pattern 'ERROR:|RESULT=FAIL|panicked at|DEVICE_LOST|device lost|leaked at exit')) {
            throw "Check failed in $dir"
        }
        if ($marker -and @(Select-String "$dir/stdout.log" -Pattern $marker).Count -ne 1) { throw "Verify final state in $dir" }
        if ($graphics -and !(Select-String "$dir/stdout.log" -Pattern 'Forward\+')) { throw "Check renderer in $dir" }
        $dir
    } finally {
        if ($form) { $form.Dispose() }
    }
}
```

每次调用都会打印日志目录。在该目录的 `command.txt`、`environment.json`、`times.txt`、`stdout.log`、`stderr.log` 和 `exit.txt` 中核对命令、环境、时间、输出和退出码。要求退出码 0、唯一成功终态及非零测试数。检查警告和异常，单独记录导入时可选的 `godot_mcp` 插件缺失。若已有同一提交的已核验构建，可从哈希检查开始。两份调试 DLL 必须一致，配方可能重建扩展，运行后再核对一次。

```powershell
Invoke-UtilityCheck just build ''
$bins = 'target/debug/exa-server.exe','target/debug/exa_godot.dll','godot/bin/debug/exa_godot.dll'
Get-FileHash $bins
Invoke-UtilityCheck $g '--editor --import --quit' 'DONE.*loading_editor_layout'
```

## 工业配方与设备显示

[配方](../../justfile)调用[项目启动器](../../scripts/godot.rs)。下列十项都是无头模式。去掉 `godot-`，把连字符改为下划线，即为 `res://tests/` 下的脚本名。成功行使用相同名称的大写形式，例如 `GODOT_COLUMN_LOOP_RESULT=PASS`。

```powershell
foreach ($case in 'industry','industry-models','industry-flow','industry-thermal',
        'industry-units','industry-route','industry-design','distillation','column','column-loop') {
    $name = $case.Replace('-','_').ToUpperInvariant()
    $dir = Invoke-UtilityCheck just "godot-$case" "^GODOT_$($name)_RESULT=PASS$"
    if ($case -notin 'industry','industry-models','distillation') {
        if (!(Select-String "$dir/stdout.log" -Pattern 'test result: ok\. 1 passed; 0 failed; 0 ignored')) {
            throw "Check recipe fixture in $dir"
        }
    }
}
Get-FileHash $bins
```

建拆、模型和稳态蒸馏直接运行。另七项先各跑一条 Rust 用例提供夹具，分别验证泵阀、换热、过程单元、铺管、参数化罐和总成、三口塔外接、回流总成。蒸馏设计与管路检查不证明动态分离。`industry-models` 已运行 V5 的 `industry_models.gd`，这里只补 V4。`industry_models_v5.gd` 内部成对比较两档，沿用父脚本终态。

```powershell
$markers = @{
    industry_models = '^GODOT_INDUSTRY_MODELS_RESULT=PASS$'
    industry_models_v5 = '^GODOT_INDUSTRY_MODELS_RESULT=PASS$'
    industry_dashboard_v5 = '^GODOT_INDUSTRY_DASHBOARD_RESULT=PASS$'
    industry_instruments = '^INSTRUMENT_CHECKS=[1-9]\d*$'
    industry_preview = '^GODOT_INDUSTRY_PREVIEW_RESULT=PASS$'
    industry_wiring = '^GODOT_INDUSTRY_WIRING_RESULT=PASS$'
}
foreach ($v in 1,0) {
    foreach ($test in $markers.Keys) {
        if ($v -eq 1 -and $test -eq 'industry_models') { continue }
        Invoke-UtilityCheck $g "--script res://tests/$test.gd" $markers[$test] $v
    }
}
$shots = (New-Item -ItemType Directory "$run/wiring").FullName
Invoke-UtilityCheck $g '--script res://tests/industry_wiring.gd' $markers.industry_wiring -graphics -extra @{ EXA_WIRING_SHOTS = $shots }
```

每次换档都启动新进程，`EXA_V5=0` 为 V4。核对 `BLENDER_MODELS_CHECKED=912`，成对比较另有 `V5_MODEL_TRIANGLES`。仪表盘覆盖 16 类，仪表脚本以 `INSTRUMENT_CHECKS` 和 `quit(int(failed))` 判定，V4 检查无仪表。接线应有 12 次几何修订。目视对比 `connected.png`、`removed.png` 和 `preview.png`，再看 `generator.png`、`junction.png`、`intake.png`、`purifier.png`，确认拆除清线、幽灵位置和泵表避让。此处是显示夹具，线段不能证明已供电。

## 桥接、预览和操作面板

[夹具入口](../../client/tests/multiplayer/utility/fixture.rs)每次新建 `target/r6-d2-validation/quic/<UUID>/`，内有 `world.bin`、`alice.uuid` 和专用标记。每次调用下方函数都会先执行一次默认忽略的 `utility::utility_bridge_fixture`，要求精确命中一项。只把该次输出的 `UTILITY_FIXTURE` 传给紧接着的一个 Godot 子进程。脚本写入 `started` 后这份档即已用过，失败也要重建。不要删除标记或从双人目录借用 UUID。

```powershell
function Invoke-UtilityScene($test, [int]$v5 = 1, $size = '1280x800', [switch]$graphics) {
    $cmd = 'test -p exa-client --test multiplayer --jobs 2 utility::utility_bridge_fixture -- --ignored --exact --nocapture'
    $prep = Invoke-UtilityCheck cargo $cmd '^test result: ok\. 1 passed; 0 failed; 0 ignored'
    $tokens = @(Select-String "$prep/stdout.log" -Pattern '^UTILITY_FIXTURE=([0-9a-f-]{36})$')
    if ($tokens.Count -ne 1) { throw "Expected exactly one fixture in $prep" }
    $token = $tokens[0].Matches[0].Groups[1].Value
    $extra = @{ EXA_UTILITY_FIXTURE = $token }
    if ($test -eq 'utility_bridge') { $extra.EXA_UTILITY_EXPIRY = '1' }
    $marker = "GODOT_$($test.ToUpperInvariant())_RESULT=PASS$"
    $dir = Invoke-UtilityCheck $g "--script res://tests/$test.gd" $marker $v5 $size -graphics:$graphics -extra $extra
    if ($test -eq 'utility_bridge' -and !(Select-String "$dir/stdout.log" -Pattern '^PASS 60 second expiry$')) {
        throw "Expiration not verified in $dir"
    }
    if ($test -in 'utility_ui','utility_bridge') {
        $receipts = @(Select-String "$dir/stdout.log" -Pattern '^RECEIPT ')
        if ($receipts.Count -ne 8 -or ($receipts.Line -notmatch '"state": "finished".*"success": true')) {
            throw "Check receipts in $dir"
        }
        $receipts.Line
    }
}
Invoke-UtilityScene utility_preview
Invoke-UtilityScene utility_preview -graphics
Invoke-UtilityScene utility_preview -size 800x500 -graphics
Invoke-UtilityScene utility_bridge
foreach ($mode in $false,$true) {
    Invoke-UtilityScene utility_ui -graphics:$mode
    Invoke-UtilityScene utility_ui -size 800x500 -graphics:$mode
    Invoke-UtilityScene utility_ui -v5 0 -size 800x500 -graphics:$mode
}
```

三项终态分别是 `GODOT_UTILITY_PREVIEW_RESULT=PASS`、`GODOT_UTILITY_BRIDGE_RESULT=PASS` 和 `GODOT_UTILITY_UI_RESULT=PASS`，同一行前面有检查数。每次运行都用真实嵌入式服务端，经回环 QUIC 和受信证书连接。整组应得到十个不同的夹具 UUID。当前版本的检查数如下，计数用于发现漏跑，仍须核对日志和图像。

| 入口与尺寸 | 无头检查数 | Forward+ 检查数 |
| --- | ---: | ---: |
| 预览 V5 | 156 | 1280×800、800×500 各 130 |
| 桥接含过期 | 118 | 无图形步骤 |
| 面板 V5，1280×800、800×500 | 各 197 | 各 212 |
| 面板 V4，800×500 | 175 | 188 |

- [预览](utility_preview.gd)用虚拟输入改变电缆候选格。在 `target/r6-e2c-validation/<UUID>/` 对照 `cable.png` 与 `adjacent.png` 的近区提示，检查准星、状态和快捷栏无遮挡。`matrix-intake.png` 与 `matrix-purifier.png` 是界面样本。近区未知接线仍由服务端判定，此项不提交建造。
- [桥接](utility_bridge.gd)用原木，`EXA_UTILITY_EXPIRY=1` 时等待真实 60 秒，须见 `PASS 60 second expiry`。检查原水变化撤销旧计划、过期后拒绝确认、重连后旧票失效、新票排空和保存回读。重连可重置请求号，按每次登录核对本人请求号和设备。
- [操作面板](utility_ui.gd)选择第 12 格的煤矿石，逐条核对八次 `RECEIPT`。装一件燃料、开净水器、开发电机、领 3 份、关净水器、关发电机、弃余燃料、排空原水。缺电时不生产，通电后从 3.25 L 制成 6 份，耗 1800000 mJ，余 0.25 L。重开后背包和机内各 3 份、罐空、余燃料为零。取水机画面使用单独的显示样本。

在 `target/r6-e2b-validation/shots/<UUID>/` 按实际像素查看各档截图。V5 两档的 `world-tank.png` 由独立相机近拍同一台世界设备，两行应完整显示 `0.25 L / 7.125 m³` 和 `液量 0.004%`。在 `drain-review.png` 核对 V5 仪表的百分比，在 `drain-details.png` 核对翻页后的明细，两处液量均为 `0.25 / 7125.1 L`。V4 小窗直接检查详情，不要求世界仪表。

损失提示应包含约 0.25 L、13.877 mol、20900 J 和不产出饮用水。检查取消默认获焦、两按钮完整可见。V5 还要对照 `drain-expanded.png` 和 `REVIEW` 行，保持详情展开、翻页、取消再预检，确认区须重新可见。原位重复点击不能误提交，Esc 撤票，原水和请求号不变。重新预检后明确点击确认才可排空。

## 沙盒测试动力

先重新运行 [industry 集成测试](../../client/tests/industry.rs)。从本次指针取 `EXA_SANDBOX_SOURCE`，仅传目录 UUID。三次启动各自分配全新 `EXA_SANDBOX_RUN`，其用户目录必须在 `target/r6-f3-validation/<运行 UUID>/` 内。启动前不可预建 `play/`。保持指针不变，期间不要再跑生成流动夹具的配方。整组重跑时重新生成源档。

```powershell
$flow = "$PWD\target\industry-flow-quic"
$old = if (Test-Path $flow) { Get-ChildItem $flow -Directory -Name }
$industry = Invoke-UtilityCheck cargo '+stable test -p exa-client --test industry --jobs 2 -- --nocapture --test-threads=1' '^test result: ok\. 5 passed; 0 failed; 0 ignored'
$pointer = (Get-Content 'target/industry-flow-fixture-path.txt' -Raw).Trim()
$manifest = [IO.Path]::GetFullPath(($pointer -replace '^\\\\\?\\',''))
$emitted = @(Select-String "$industry/stdout.log" -Pattern 'INDUSTRY_FLOW_FIXTURE=(.+)$')
if ($emitted.Count -ne 1 -or
        [IO.Path]::GetFullPath(($emitted[0].Matches[0].Groups[1].Value -replace '^\\\\\?\\','')) -cne $manifest) {
    throw 'Pointer does not match the current industry output'
}
$source = Split-Path (Split-Path $manifest) -Leaf
if ($source -notmatch '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' -or $source -in $old -or
        $manifest -ne "$flow\$source\world3d.bin" -or !(Test-Path $manifest -PathType Leaf)) {
    throw "Check the sandbox fixture in $manifest"
}
Format-Hex -LiteralPath $manifest -Count 64
$cmd = '--script res://tests/utility_sandbox.gd'
$marker = '^GODOT_UTILITY_SANDBOX_RESULT=PASS$'
$extra = @{ EXA_SANDBOX_SOURCE = $source }
Invoke-UtilityCheck $g $cmd $marker -extra $extra
Invoke-UtilityCheck $g $cmd $marker -v5 0 -extra $extra
Invoke-UtilityCheck $g $cmd $marker -graphics -extra $extra
Get-FileHash $bins
```

核对本次 `world3d.bin` 的前八字节为 `DNG3D001`，偏移 8 起为 `dc 00 10 1d`（16 项、v29）。固定种子 12345 的夹具在偏移 22 有 `d9 24`，随后 24–59 是 36 字节世代 UUID。五个目录 `world3d.chunks`、`.players`、`.entities`、`.industry`、`.frontier` 各有本代 `<UUID>.rkyv`。其中 chunks 还含原点周围四个区域文件，区域可以沿用旧代，由 Rust 按索引复核。

[沙盒脚本](utility_sandbox.gd)通过[共享夹具检查](crafting_ui.gd)校验紧凑头、同代引用、工业代号之后的 `sandbox` 模式和第五档。只接受无身份、无锁的本次 10 件源档，逐文件核对 SHA256，只在新 `play/` 中运行。每轮核对 10 条 `SANDBOX_COPY`，其中恰有一条为本代 frontier。查看 `SOURCE`、`SAVE`、`USER`、`CHAT`、`KIT`、`STAGE`、`UUID` 和 `play/shots/`。`SANDBOX_CHECKS` 与 `SAMPLES` 均应为正，帧采样数不能当成独立网络快照数。核对以下行为。

1. 六台设备没有电线，初始两罐合计 7000 L。`/industry kit` 补给生效，`/industry drain 1` 排空左罐，`/industry fill 1 3000 293.15` 回填。以排注后的合计量核对后续守恒。
2. 阀开 50% 时启泵，左罐液位低于右罐，仍左减右增。保持开泵关阀应零流量，开至 25% 恢复输送，停泵后再次稳定。
3. 正常停服后同身份重开，核对新会话、原 UUID、背包、选中格和六台设备事实。复开泵恢复输送，最终停泵并正常退出。

这些检查只覆盖源码工程的指定入口。重复生成的夹具和配方内部复跑的 Rust 测试按名称去重。无头结果不能验证画面，隐藏窗口也未覆盖真人键鼠、焦点切换、硬件听感或导出包。沙盒逆液位运行只验证测试动力，不验证生存电网扣费。

## 单人建站、运行与停服核账

沿用本页开头的环境和 `Invoke-UtilityCheck`。以下函数仅在当前 PowerShell 窗口生效，不用默认存档。先核实没有遗留的 `EXA_UTILITY_*` 或 `EXA_PARTS_*` 环境变量。用不同的正十进制编号串起三份档。起点由 Rust 写入，建站和运行各自只复制上一步正常停服后的整个 `survival/`。检查源、目标路径和全部文件的 SHA256、长度与件数。原样保留空锁文件，禁止链接和复用目录。

```powershell
if ((Get-ChildItem Env:EXA_UTILITY_*) -or (Get-ChildItem Env:EXA_PARTS_*)) { throw 'Use a session without leftover variables' }
$one = '^test result: ok\. 1 passed; 0 failed; 0 ignored'
$server = '+stable test -p exa-server --lib --jobs 2 voxel::utility_graphics::'
$client = 'test -p exa-client --test multiplayer --jobs 2 utility::peer::'
$tail = ' -- --ignored --exact --nocapture'

function Assert-LocalPath($path) {
    $item = Get-Item -LiteralPath $path -Force
    if ($item.LinkType -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Link detected at $path"
    }
}

function Get-StationFiles($path, [switch]$times) {
    Assert-LocalPath $path
    Get-ChildItem -LiteralPath $path -Force -Recurse | Sort-Object FullName | ForEach-Object {
        Assert-LocalPath $_.FullName
        if ($times) { $_.Refresh() }
        $stamp = if ($times) { " $($_.LastWriteTimeUtc.Ticks)" }
        if (!$_.PSIsContainer) {
            "$((Get-FileHash -LiteralPath $_.FullName).Hash) $($_.Length) $($_.FullName)$stamp"
        } elseif ($times) { "DIR $($_.FullName)$stamp" }
    }
}

function New-StationCopy($from, $to, $count) {
    Assert-LocalPath "$PWD/target"
    Assert-LocalPath (Split-Path $from)
    Assert-LocalPath $from
    $src = (Get-Item "$from/survival").FullName
    $initial = @(Get-StationFiles $src)
    if ($initial.Count -ne $count) { throw "Unexpected source file count in $src" }
    $stage = switch ($to) {
        'f1a' { 'r6-f1a' }
        'f1b' { 'r6-f1b' }
        'e1a' { 'r7-e1a' }
        default { throw "Unknown stage $to" }
    }
    $base = "$PWD/target/$stage-validation"
    if (!(Test-Path $base)) { New-Item $base -ItemType Directory | Out-Null }
    Assert-LocalPath $base
    $n = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
    $dest = (New-Item "$base/run-$n" -ItemType Directory).FullName
    Copy-Item -LiteralPath $src -Destination $dest -Recurse -Force
    $copy = @(Get-StationFiles "$dest/survival")
    $mapped = $copy | ForEach-Object { $_.Replace("$dest\survival", $src) }
    if ($copy.Count -ne $count -or (Compare-Object $initial $mapped -CaseSensitive) -or
            (Compare-Object $initial (Get-StationFiles $src) -CaseSensitive)) { throw "Copy failed at $dest" }
    if (@($copy | Where-Object { $_.Contains('world3d.frontier') }).Count -ne 1) { throw 'Expected one frontier archive' }
    $copy | Set-Content "$dest/copied.log" -Encoding utf8NoBOM
    $n | Set-Content "$dest/verified.txt"
    Write-Host "$count files verified $dest"
    $dest
}

function Start-StationCheck($dest, $test) {
    $extra = @{ EXA_UTILITY_RUN = (Get-Content "$dest/verified.txt") }
    $marker = "^GODOT_UTILITY_$($test.ToUpperInvariant())_RESULT=PASS$"
    Invoke-UtilityCheck $g "--script res://tests/utility_$test.gd" $marker -graphics -extra $extra
}
```

1. [起点](../../server/src/voxel/utility_graphics.rs)应有唯一 `UTILITY_START=PASS`、空站、未选职业、零经验。槽 9–14（从 0 计）预置原木 4、石头 4、铁矿石 12、铜矿石 4、回收的工具箱 1、煤矿石 1。核对打印的存档与身份路径。
2. [建站](utility_construction.gd)从背包打开制作页，制作三批木板和一把石锤，拆工具箱，制作两罐、管、阀、两批电缆、泵、发电机、取水机和净水器。查 15 条 `PASS: completed`、15 条 `authorized preview` 和 `LEDGER` 修订 1–30，最后 15 次为放置。看工具箱、预览、管线、接线与重开截图。重开同一把石锤耐久 13/40，余管 7、电缆 17、原木和煤各 1，经验数组为 6、0、24。
3. [运行](utility_operation.gd)先用原木和煤，检查空载不耗、取水、闭阀与开阀、泵送、净水。对照断缆、停产、复接和恢复后的仪表、管线与余额。核对 9 条设备回执（`RECEIPT`）和 3 条生存回执（`NEEDS`），批领 11 份后依次验证 U 饮用、H 直饮、K 应急补给与同一身份重开。产量受时序影响，按本次时间线核账。

建站和制作页各取独立的 F0 副本。F0 的 8 件包括 `1.uuid`、`world3d.bin`、五个同代档和一个 `r-0-0-*.rkyv` 区域。建站停服后，四区域加上两个空锁 `1.uuid.lock` 和 `world3d.bin.lock`，共 13 件。运行前核对 `copied.log` 恰有 13 行，其中一行对应建站停服时的 `world3d.frontier/<UUID>.rkyv`。运行再次保存后世代可以改变，保留复制时的原始日志。

以下各段逐段执行。两个脚本都按编号重设五类路径，独占创建 `started/`，其父目录保留 `copied.log` 和 `verified.txt`。两个图形段的终态分别为 `GODOT_UTILITY_CONSTRUCTION_RESULT=PASS` 和 `GODOT_UTILITY_OPERATION_RESULT=PASS`。两段均须看到两次 `transport drained and authority stopped` 和最终 `STOPPED`，核对世界哈希再进入下一段。截图与 `started/` 同级。失败时保留现场，从最近成功的上游另建副本。

```powershell
$n = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$start = Invoke-UtilityCheck cargo ($server + 'utility_start' + $tail + ' --test-threads=1') $one -extra @{ EXA_UTILITY_RUN = $n }
$f0 = "$PWD/target/r6-f0-validation/run-$n"
$f1a = New-StationCopy $f0 f1a 8
$built = Start-StationCheck $f1a construction
Get-FileHash "$f1a/survival/world3d.bin"
```

```powershell
$f1b = New-StationCopy $f1a f1b 13
$operated = Start-StationCheck $f1b operation
Get-StationFiles "$f1b/survival" | Tee-Object "$run/stopped.log"
Get-Content "$f1b/started/timeline.jsonl" -Tail 1 | ConvertFrom-Json | Select-Object label,produced,stock,fuel_mj
```

[只读审计](../../server/src/voxel/utility_graphics/audit.rs)使用运行档编号。保持服务端关闭，不删除锁、不另启原档。比较包括时间线在内的全目录清单和写入时间。另需试开时，仅使用已校验的全新副本。

```powershell
$before = Get-StationFiles $f1b -times
$audit = Invoke-UtilityCheck cargo ($server + 'audit::stopped_station' + $tail) $one -extra @{
    EXA_UTILITY_RUN = (Get-Content "$f1b/verified.txt")
}
if (Compare-Object $before (Get-StationFiles $f1b -times) -CaseSensitive) { throw 'Files changed during the audit' }
Get-Content "$audit/stdout.log"
```

核对 `F1C_AUDIT=PASS`、13 文件不变和 3 个内存反例被拒。按时间线核对角色、锤子身份、各槽、设备连接和七项账。装入的燃料能量扣除弃置量与泵、取水机、净水器耗能后，应等于燃料余额，生产减领取等于机内份数。取水量等于两罐余量加每份 0.5 L 的净水用量。检查 `valid_for`、泵功取整余差、物质的量及能量残差。U 消耗一份，H 不入包，K 补回一份，所以背包最终仍有 11 份。

### 制作页单独备料

每轮用上面的 `utility_start` 另建新鲜 F0，沿用 `$f0` 变量。只复制这次生成的 8 件，禁止借用建站后的档。无头时去掉 `-graphics`，两档图形分别指定 `-size 800x500` 和 `-size 1280x800`。

```powershell
$parts = New-StationCopy $f0 e1a 8
$ui = Invoke-UtilityCheck $g '--script res://tests/crafting_ui.gd' '^GODOT_CRAFTING_UI_RESULT=PASS$' `
    -graphics -size 800x500 -extra @{ EXA_PARTS_RUN = (Get-Content "$parts/verified.txt") }
Select-String "$ui/stdout.log" -Pattern '^PART_JOB |^AXLE_STACK '
```

核对 11 个请求和 11 次背包修订。第 6、7 笔各 120 步，轮轴同栈从 1 到 2，铁矿石从 8 到 6，木板从 6 到 5，锤耐久从 35 到 33，机械经验从 6 到 8。最终检查同身份重开后背包一致，机械经验 16。不要设置 `EXA_PARTS_GATE`，该分支仅验证经验不足。

## 独立服双端争用

沿用上节的变量和函数。[准备与核账](../../client/tests/multiplayer/utility/peer.rs)和[双端图形入口](../../client/tests/multiplayer/utility/peer/graphics.rs)各自创建或读取 `target/r6-d2-validation/quic/<UUID>/`。先独立运行准备入口，核对 `UTILITY_PEER_ROOT`、`utility-peer.txt`、不同身份、两人各有煤 2、原木分别 2 和 3、罐内 3.25 L、开关关闭、零燃料与零生产。保持这份档未使用。

```powershell
$prep = Invoke-UtilityCheck cargo ($client + 'prepare_peer' + $tail) $one
Get-Content "$prep/stdout.log"
```

图形入口每次自建新档，不传起点。依照[启动器](../../tests/support/peer_launch.rs)使用两个不同的隐藏父窗口，保持消息处理。[客户端](utility_peer.gd)通过 boot 屏障后同期冷登录，禁止错峰、额外轮询和补发。观察前台保持在游戏之外。仅在两个客户端和独立服都正常退出、重开通过后，用图形入口打印的 UUID 单独复核。

```powershell
function Invoke-StationPair {
    $dir = (New-Item "$run/$([guid]::NewGuid())" -ItemType Directory).FullName
    $vars = @{ EXA_BIND = '127.0.0.1:0'; EXA_V5 = '1'; EXA_V7 = '1' }
    foreach ($key in 'HOME','USERPROFILE','APPDATA','LOCALAPPDATA','TEMP','TMP',
            'DOTNET_CLI_HOME','XDG_CACHE_HOME','XDG_CONFIG_HOME','XDG_DATA_HOME') {
        $vars[$key] = $dir
    }
    foreach ($key in 'SAVE','CERT','IDENTITY','SETTINGS','COLUMN_DESIGN') {
        $vars["EXA_" + $key + "_PATH"] = "$dir/$key.bin"
    }
    $forms = @()
    try {
        foreach ($i in 1,2) {
            $f = [Windows.Forms.Form]::new()
            $forms += $f
            $f.ShowInTaskbar = $false
            $f.ClientSize = [Drawing.Size]::new(1280,800)
            $vars["EXA_UTILITY_WID_$i"] = $f.Handle.ToInt64().ToString()
        }
        $cmd = $client + 'graphics::utility_graphics' + $tail
        Write-Host "$dir cargo $cmd"
        "cargo $cmd" | Set-Content "$dir/command.txt"
        $vars | ConvertTo-Json | Set-Content "$dir/environment.json"
        Get-Date -Format o | Set-Content "$dir/times.txt"
        $p = Start-Process cargo -ArgumentList $cmd -Environment $vars -WindowStyle Hidden -PassThru `
            -RedirectStandardOutput "$dir/stdout.log" -RedirectStandardError "$dir/stderr.log"
        while (!$p.WaitForExit(10)) { [Windows.Forms.Application]::DoEvents() }
        $p.WaitForExit()
        Get-Date -Format o | Add-Content "$dir/times.txt"
        $p.ExitCode | Set-Content "$dir/exit.txt"
        Get-Content "$dir/stdout.log","$dir/stderr.log" | Out-Host
        $ids = @(Select-String "$dir/stdout.log" -Pattern '^UTILITY_PEER=([0-9a-f-]{36})$')
        if ($p.ExitCode -or $ids.Count -ne 1 -or
                @(Select-String "$dir/stdout.log" -Pattern $one).Count -ne 1 -or
                @(Select-String "$dir/stdout.log" -Pattern '^UTILITY_PEER_AUDIT=PASS$').Count -ne 1) {
            throw "Two-client test failed in $dir"
        }
        $ids[0].Matches[0].Groups[1].Value
    } finally {
        foreach ($f in $forms) { $f.Dispose() }
    }
}

function Confirm-StationPair($id) {
    $path = "$PWD/target/r6-d2-validation/quic/$id"
    $before = Get-StationFiles $path -times
    $checked = Invoke-UtilityCheck cargo ($client + 'verify_peer' + $tail) $one -extra @{ EXA_UTILITY_PEER = $id }
    if (Compare-Object $before (Get-StationFiles $path -times) -CaseSensitive) { throw "Check changes in $path" }
    $result = @(Select-String "$checked/stdout.log" -Pattern "^UTILITY_PEER_VERIFIED=$id ")
    if ($result.Count -ne 1) { throw "Check shutdown results in $path" }
    $result.Line
}
$first = Invoke-StationPair
Confirm-StationPair $first
```

逐轮核对，确认第一组通过后再用第二个新档重复。两份证据分开保留。

```powershell
$second = Invoke-StationPair
if ($second -eq $first) { throw 'Duplicate UUID' }
Confirm-StationPair $second
Get-FileHash $bins
```

- 按 `UTILITY_EVIDENCE` 定位每组目录。核对 `live` 和 `reopen` 两轮的新证书和回环端口、各三个进程的 `EXIT` 均为 0。看各自的 `*-server.console`，每轮两个 QUIC 连接、两人登录和正常断开，收到关停信号后保存。查找队列满、异常发送、意外断流、设备丢失和泄漏。每个客户端的 `.log` 须有 `renderer=forward_plus`、唯一 `UTILITY_PEER_RESULT=PASS`。查看 `LOGIN` 时间和 `screens-<阶段>-<角色>/` 中的原图。
- 在 `live` 对照两人的 `RECEIPT`、`load-result.png` 和 `collect-result.png`。每次争用须针对同一设备同一修订，一人成功，另一人收到“设备已变化，请重试。”核对本人、请求号、界面反馈，冲突后仍能操作。Alice 共 6 次请求（含四次开关），Bob 共 2 次。重开请求归零，检查原 UUID、背包、关闭状态和无旧回执。
- 装入一件原木后缺电时不生产，供电后罐内原水从 3.25 L 降至 0.25 L，产出 6 份，耗 1800000 mJ，余 238200000 mJ。只扣装料胜方一份木料，领取胜方得 3 份，机内余 3 份。图形入口须见 `UTILITY_PEER_AUDIT=PASS`。将独立核账 `UTILITY_PEER_VERIFIED` 的 UUID 与 `UTILITY_PEER` 比较，胜方须和 `DISK live`、`DISK reopen` 一致。此处预置设备和原水，实际双罐取水由上节验证。

## R5 双人旧档回放

R6 七个默认忽略入口包括上面的桥接夹具、单人起点和停服核账、双端准备、图形争用和停服核账，以及[旧档回放](../../server/src/voxel/survival/utility_tests.rs)。旧档须来自 R5 双人制作图形测试停服后的 v27 世界。先核验隔离副本 `target/r6-c1-validation/r5-copy/` 内的 `world3d.bin` 及同名 `.chunks`、`.players`、`.entities`、`.industry` 四个完整目录与来源清单逐文件一致。保留已有副本，不使用新版本档或真实玩家档代替。入口再复制到临时目录，验证升级、备份、重开和回退。没有该样本时应记录未验。

```powershell
$legacy = 'test -p exa-server --lib --jobs 2 voxel::survival::utility_tests::replay_r5_graphics_v27_checkpoint'
Invoke-UtilityCheck cargo ($legacy + $tail) $one
```
