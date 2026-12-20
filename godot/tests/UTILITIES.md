# 生存供电与供水验收

下面先回归原工业设备，再分别检查接线、服务端回执、操作面板和沙盒测试动力。用 Windows 桌面上的 PowerShell 7.6，在仓库根目录按顺序执行。按[源码运行说明](../../README.md#从源码运行)准备 Rust stable、Cargo script 所需的 nightly、just 和 Godot 4.7.2。`GODOT_BIN` 设为主程序绝对路径，不用 `_console.exe`。Mono 版需能找到 .NET。客户端和服务端都用本树版本，当前协议 35、世界 v28、工业 v8。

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
                throw "超时 $dir"
            }
        }
        $p.WaitForExit()
        Get-Date -Format o | Add-Content "$dir/times.txt"
        $p.ExitCode | Set-Content "$dir/exit.txt"
        Get-Content "$dir/stdout.log" -Tail 10 | Out-Host
        Get-Content "$dir/stderr.log" -Tail 10 | Out-Host
        if ($p.ExitCode -or (Select-String "$dir/std*.log" -Pattern 'ERROR:|RESULT=FAIL|panicked at|DEVICE_LOST|device lost|leaked at exit')) {
            throw "检查失败 $dir"
        }
        if ($marker -and @(Select-String "$dir/stdout.log" -Pattern $marker).Count -ne 1) { throw "核对终态 $dir" }
        if ($graphics -and !(Select-String "$dir/stdout.log" -Pattern 'Forward\+')) { throw "核对渲染器 $dir" }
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
            throw "核对配方夹具 $dir"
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
    if ($tokens.Count -ne 1) { throw "缺少唯一夹具 $prep" }
    $token = $tokens[0].Matches[0].Groups[1].Value
    $extra = @{ EXA_UTILITY_FIXTURE = $token }
    if ($test -eq 'utility_bridge') { $extra.EXA_UTILITY_EXPIRY = '1' }
    $marker = "GODOT_$($test.ToUpperInvariant())_RESULT=PASS$"
    $dir = Invoke-UtilityCheck $g "--script res://tests/$test.gd" $marker $v5 $size -graphics:$graphics -extra $extra
    if ($test -eq 'utility_bridge' -and !(Select-String "$dir/stdout.log" -Pattern '^PASS 60 second expiry$')) {
        throw "未验证过期 $dir"
    }
    if ($test -in 'utility_ui','utility_bridge') {
        $receipts = @(Select-String "$dir/stdout.log" -Pattern '^RECEIPT ')
        if ($receipts.Count -ne 8 -or ($receipts.Line -notmatch '"state": "finished".*"success": true')) {
            throw "核对回执 $dir"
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
$industry = Invoke-UtilityCheck cargo 'test -p exa-client --test industry --jobs 2' '^test result: ok\. 5 passed; 0 failed; 0 ignored'
$pointer = (Get-Content 'target/industry-flow-fixture-path.txt' -Raw).Trim()
$manifest = [IO.Path]::GetFullPath(($pointer -replace '^\\\\\?\\',''))
$source = Split-Path (Split-Path $manifest) -Leaf
if ($source -notmatch '^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$' -or $source -in $old -or
        $manifest -ne "$flow\$source\world3d.bin" -or !(Test-Path $manifest -PathType Leaf)) {
    throw "核对本次沙盒夹具 $manifest"
}
$cmd = '--script res://tests/utility_sandbox.gd'
$marker = '^GODOT_UTILITY_SANDBOX_RESULT=PASS$'
$extra = @{ EXA_SANDBOX_SOURCE = $source }
Invoke-UtilityCheck $g $cmd $marker -extra $extra
Invoke-UtilityCheck $g $cmd $marker -v5 0 -extra $extra
Invoke-UtilityCheck $g $cmd $marker -graphics -extra $extra
Get-FileHash $bins
```

[沙盒脚本](utility_sandbox.gd)校验世界版本、模式、世代与四类边档，逐文件复制并校验哈希，只在新 `play/` 中运行。查看 `SOURCE`、`SAVE`、`USER`、`CHAT`、`KIT`、`STAGE`、`UUID` 和 `play/shots/`。`SANDBOX_CHECKS` 与 `SAMPLES` 均应为正，帧采样数不能当成独立网络快照数。核对以下行为。

1. 六台设备没有电线，初始两罐合计 7000 L。`/industry kit` 补给生效，`/industry drain 1` 排空左罐，`/industry fill 1 3000 293.15` 回填。以排注后的合计量核对后续守恒。
2. 阀开 50% 时启泵，左罐液位低于右罐，仍左减右增。保持开泵关阀应零流量，开至 25% 恢复输送，停泵后再次稳定。
3. 正常停服后同身份重开，核对新会话、原 UUID、背包、选中格和六台设备事实。复开泵恢复输送，最终停泵并正常退出。

这些检查只覆盖源码工程的指定入口。重复生成的夹具和配方内部复跑的 Rust 测试按名称去重。无头结果不能验证画面，隐藏窗口也未覆盖真人键鼠、焦点切换、硬件听感或导出包。沙盒逆液位运行只验证测试动力，不验证生存电网扣费。
