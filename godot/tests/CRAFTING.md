# 随身制作验收

在 Windows 桌面新开 PowerShell 7.6，从仓库根目录按顺序执行。先按[工具链与链接器](../../AGENTS.md#工具链与链接器)准备工具链，`GODOT_BIN` 指向 Godot 4.7.2 主程序的绝对路径，不用 `_console.exe`。Mono 版需要能找到 .NET。确认没有实例占用本树扩展后再构建。

只用虚拟输入和 Dummy 声音。图形项需要可运行 Vulkan Forward+ 的桌面，隐藏父窗口仍会实际绘制。每次复跑使用新目录，失败也保留现场。遇到设备丢失立即停止后续图形测试。以下示例只改变当前会话及其子进程的环境。

## 构建与原生检查

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = "$PWD\target"
$env:CARGO_BUILD_JOBS = '2'
$env:RUSTC_WRAPPER = ''
$env:EXA_V7 = '1'
if ($env:DOTNET_ROOT) { $env:PATH = "$env:DOTNET_ROOT;$env:PATH" }
$run = (New-Item -ItemType Directory -Path "target/crafting-$([guid]::NewGuid())").FullName
foreach ($key in 'SAVE','CERT','IDENTITY','SETTINGS','COLUMN_DESIGN') {
    Set-Item "Env:EXA_${key}_PATH" "$run/$key.bin"
}
just build
if ($LASTEXITCODE) { throw 'Build failed' }
Get-FileHash target/debug/exa-server.exe,target/debug/exa_godot.dll,godot/bin/debug/exa_godot.dll
cargo test -p exa-server --lib --jobs 2 voxel::crafting:: -- --test-threads=1
if ($LASTEXITCODE) { throw 'Server crafting test failed' }
cargo test -p exa-client --test multiplayer --jobs 2 crafting:: -- --test-threads=1
if ($LASTEXITCODE) { throw 'QUIC test failed' }
```

隔离用户目录可能使编译缓存包装器找不到缓存，示例在本窗口禁用它。核对两份 DLL 的 SHA-256 一致，两个测试集都实际运行了用例。全仓回归入口见[常用验证入口与形式化验证](../../AGENTS.md#常用验证入口与形式化验证)。下文两项城堡检查点测试和一项双端测试默认忽略，需要逐项运行。每条带 `--ignored --exact` 的命令都应看到 `1 passed; 0 failed; 0 ignored`。

## 导入与无头回归

下面的 PowerShell 函数只在本窗口使用。每次调用新建日志和用户目录。图形模式为每个客户端建一个独立的隐藏父窗口，只取句柄，不调用 Show。等待期间保持父窗口响应，超时只结束本次子进程树。

```powershell
Add-Type -AssemblyName System.Windows.Forms
function Invoke-CraftingCheck($name, $program, $arguments, [int]$windows = 0) {
    $dir = (New-Item -ItemType Directory -Path "$run/$name").FullName
    $vars = @{ RUSTC_WRAPPER = '' }
    foreach ($key in 'APPDATA','LOCALAPPDATA','TEMP','TMP','DOTNET_CLI_HOME') {
        $vars[$key] = $dir
    }
    if ($program -ne 'cargo') { $vars.HOME = $vars.USERPROFILE = $dir }
    foreach ($key in 'SAVE','CERT','IDENTITY','SETTINGS','COLUMN_DESIGN') {
        $vars["EXA_${key}_PATH"] = "$dir/$key.bin"
    }
    $forms = @()
    try {
        for ($i = 1; $i -le $windows; $i++) {
            $form = [System.Windows.Forms.Form]::new()
            $forms += $form
            $form.ShowInTaskbar = $false
            $form.ClientSize = [System.Drawing.Size]::new(1280,800)
            $wid = $form.Handle.ToInt64().ToString()
            if ($windows -eq 1) {
                $vars.EXA_AUDIT_PARENT = $wid
                $arguments = "--windowed --wid $wid --position 0,0 --resolution 1280x800 --rendering-method forward_plus --rendering-driver vulkan --max-fps 60 $arguments"
            } else {
                $vars["EXA_CRAFT_WID_$i"] = $wid
            }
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
        "$program $arguments" | Set-Content "$dir/command.txt"
        $p = Start-Process @opts
        $limit = [DateTime]::UtcNow.AddMinutes(18)
        while (!$p.WaitForExit(10)) {
            if ($windows) { [System.Windows.Forms.Application]::DoEvents() }
            if ([DateTime]::UtcNow -gt $limit) {
                $p.Kill($true)
                $p.WaitForExit()
                throw "Timeout in $dir"
            }
        }
        $p.WaitForExit()
        $p.ExitCode | Set-Content "$dir/exit.txt"
        Get-Content "$dir/stdout.log" -Tail 12
        Get-Content "$dir/stderr.log" -Tail 12
        $log = [string](Get-Content "$dir/stdout.log" -Raw)
        if ($p.ExitCode -or (Select-String -Path "$dir/std*.log" -Pattern 'ERROR:|RESULT=FAIL|panicked at|DEVICE_LOST')) {
            throw "Check failed in $dir"
        }
        $marker = switch ($name) {
            'import'  { 'DONE.*loading_editor_layout' }
            'prepare' { '^SALVAGE_START=PASS ' }
            'audit'   { '^SALVAGE_AUDIT=PASS$' }
            'pair'    { '^CRAFTING_PEER_AUDIT=PASS$' }
            'fresh'   { '^GODOT_CRAFTING_SURVIVAL_RESULT=PASS$' }
            'castle'  { '^GODOT_CRAFTING_SALVAGE_RESULT=PASS$' }
            default   { '^GODOT_' + $name.ToUpperInvariant() + '_RESULT=PASS$' }
        }
        if (@(Select-String -Path "$dir/stdout.log" -Pattern $marker).Count -ne 1) {
            throw "Verify final state in $dir"
        }
        if ($program -eq 'cargo' -and $log -notmatch 'test result: ok\. 1 passed; 0 failed; 0 ignored') {
            throw "Check test count in $dir"
        }
    } finally {
        foreach ($form in $forms) { $form.Dispose() }
    }
}
$g = $env:GODOT_BIN
$base = '--path godot --audio-driver Dummy'
Invoke-CraftingCheck import $g "$base --headless --editor --import --quit"
foreach ($test in 'crafting_bridge','crafting_ui','crafting_survival') {
    Invoke-CraftingCheck $test $g "$base --headless --script res://tests/$test.gd"
}
```

逐项核对 `$run` 下各目录的 `stdout.log`、`stderr.log` 和 `exit.txt`。导入应完成，若缺可选 MCP 插件，单独记录。桥接、制作页和生存流程的终态依次为 `GODOT_CRAFTING_BRIDGE_RESULT=PASS`、`GODOT_CRAFTING_UI_RESULT=PASS`、`GODOT_CRAFTING_SURVIVAL_RESULT=PASS`。每项只应有一次成功终态。遇到报错、异常警告、泄漏、失败或中途退出先排查。无头运行无法验证画面。

## 单人图形

```powershell
Invoke-CraftingCheck fresh $g "$base --script res://tests/crafting_survival.gd" 1
```

从默认生存出生点徒手采木石，无职业制板、造石刀和石锤，靠练习解锁货架。检查箱内材料不计入随身库存、非空保护、收回后按格拆一件和同身份重开。核对 Forward+、`GODOT_CRAFTING_SURVIVAL_RESULT=PASS` 和 `F1_RUN` 下的截图。

## 城堡搜刮与回读

```powershell
$env:EXA_SALVAGE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$rust = 'test -p exa-server --lib --jobs 2'
$exact = '-- --ignored --exact --nocapture'
Invoke-CraftingCheck prepare cargo "$rust voxel::salvage_tests::salvage_start $exact"
Invoke-CraftingCheck castle $g "$base --script res://tests/crafting_salvage.gd" 1
Invoke-CraftingCheck audit cargo "$rust voxel::salvage_tests::salvage_audit $exact"
Remove-Item Env:EXA_SALVAGE_RUN
```

三步共用同一正十进制编号，依次核对 `SALVAGE_START=PASS`、`GODOT_CRAFTING_SALVAGE_RESULT=PASS`、`SALVAGE_AUDIT=PASS`。每个检查点只能进入一次。失败重跑要换号，从准备开始。截图、库存及存档位于 `target/r5-f2-validation/run-<编号>/`。

检查点已清守卫，预置两人站位、石锤和第一人的石刀。两个身份依次进入同一单人世界，各自重开。检查拆床制绷带、取空工具箱再拆、选择机械师、取消常修无损耗和再次常修。停服后回读应见第一人绷带 3 件，第二人搜出的撬棍耐久 35 → 59，原撬棍仍为 60。

## 双端争抢与继任

```powershell
$env:EXA_CRAFT_FIRST = '1'
Invoke-CraftingCheck pair cargo "$rust voxel::crafting_peer_tests::crafting_graphics $exact" 2
```

启动器在 `CRAFTING_EVIDENCE` 指向的独立目录运行两轮。每轮启动本树独立生存服，动态分配回环端口，两个图形客户端分别挂到两个隐藏父窗口。每轮各端使用新用户目录，按角色复用各自 UUID。重开沿用世界，换用新证书，客户端验证本轮证书。两端退出后关闭服务端标准输入并等待存档完成。

检查点预置站位、物料、磨损工具、箱内唯一石块和一号的低生命及脱水进度，移除 NPC。`EXA_CRAFT_FIRST` 只指定谁先点箱子。以下条件都要满足。

- `live` 和 `reopen` 共六次启动及六次正常退出。检查两份服务端和四份客户端的 `.console`，四份客户端 `.log` 各有一次 `CRAFTING_PEER_RESULT=PASS` 和 `renderer=forward_plus`。查看 `screens-*` 内的引擎截图。
- 两份 `settled-*.json` 恰有一个 `won` 为真，只有获胜者制成石刀。一号制作途中断线，重连不扣料。随后制撬棍与小修各有多次采样，`OVERLAP guaranteed world ticks` 给出的共同区间非空。用两份 `active-*.json` 对照世界秒数和剩余步数。跨秒时也要按每人的多次采样约束完成时刻，不能仅比较两张进度截图。
- 一号脱水死亡并继任，二号保留角色与修理结果。两轮 `DISK` 与客户端记录吻合，只有一包未拾取遗物，七件工具身份互异。最后核对 `CRAFTING_PEER_AUDIT=PASS` 及 Rust 测试计数。

这些检查覆盖源码工程的指定场景，不覆盖实体键鼠、桌面焦点切换、硬件听感或导出包，也不构成形式化证明。
