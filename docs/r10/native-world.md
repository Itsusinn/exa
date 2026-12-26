# Windows 原生单人生存实窗验收

从首页进入单人游戏，选择生存世界，检查生命和食水读数。首击只控制视角，按 9 选绷带，Tab 打开背包，依次查看身体、随身制作和行动记录。聊天框内输入“河谷w7”，应只收到一次本人的回显。返回主菜单，等待停服和保存，用同一身份再进同一世界：第 9 格仍选中，聊天与面板已关闭，光标自由。最后返回首页并退出。

`acceptance --native-world <新标识>` 在独立非输入桌面执行这条路线。此模式和[工业沙盒验收](native-industry.md)分别启动本机单人服，各用独立目录；另见[无参数菜单验收](native-menu.md)和[离线漫游](native-window.md)。所有模式均使用程序内虚拟输入，不移动系统鼠标，不使用系统剪贴板或音频设备。

## 复跑

1. Windows 上独占 Cargo、图形和本机回环时段。按[原生实窗复跑](native-window.md#复跑)第一段构建，保持当前会话的 `$id`、`$run`、`$d` 与构建凭据。每轮新建 32 位小写十六进制 ID，禁止覆盖旧证据。
2. 确认硬件显卡与驱动状态，按[现场检查](gpu-guard.md)定义 `$since` 和 `function Test-ExaGraphicsState`。遇设备丢失、重置、外部连接或隔离异常，立即停止并保留目录，禁止自动重试。
3. 仅通过配套启动器运行，按本树进程路径采样本地 UDP 端口并在退出后与窗口 PID 交叉核对：

```powershell
$launcher = Join-Path $env:CARGO_TARGET_DIR 'debug\examples\acceptance.exe'
Get-FileHash $exe,$launcher | Export-Csv "$d/hash.csv" -NoClobber
function Save-ExaResources($tag) {
    $os = Get-CimInstance Win32_OperatingSystem
    [pscustomobject]@{time=Get-Date -Format o; FreeKB=$os.FreePhysicalMemory; DiskFree=(Get-PSDrive C).Free} |
        ConvertTo-Json > "$d/$tag-resources.json"
}
Test-ExaGraphicsState 'before'
Save-ExaResources 'before'
$ownerId = 0
try {
    "$launcher --native-world $id" > "$d/command.txt"
    $jobProcess = Start-Process -FilePath $launcher -ArgumentList '--native-world',$id -WindowStyle Hidden -PassThru -RedirectStandardOutput "$d/launch.log" -RedirectStandardError "$d/launch.err"
    while (!$jobProcess.WaitForExit(35)) {
        if (!$ownerId) {
            $game = Get-Process -Name exa -ErrorAction SilentlyContinue | Where-Object Path -EQ $exe
            if (!$game) { continue }
            $ownerId = $game.Id
        }
        $ports = @(netstat.exe -ano | Where-Object { $_ -match "\s$ownerId\s*$" })
        "$([DateTime]::Now.ToString('o')) $ownerId $($ports -join ' | ')" >> "$d/ports.txt"
        if ($LASTEXITCODE -or $ports.Count -gt 2 -or ($ports | Where-Object {
            $_ -notmatch '^\s*UDP\s+(127\.0\.0\.1|0\.0\.0\.0):[0-9]+\s+\*:\*\s+[0-9]+\s*$'
        })) {
            if (!$jobProcess.HasExited) { $jobProcess.Kill() }
            $jobProcess.WaitForExit()
            throw 'Unexpected endpoint sample. Stop the run'
        }
    }
    $jobProcess.WaitForExit()
    if ($jobProcess.ExitCode) { throw 'Check launch.err, stdout.log and the failed stage' }
} finally {
    Test-ExaGraphicsState 'after'
    Save-ExaResources 'after'
}
$r = Get-Content "$run/native-world.json" -Raw | ConvertFrom-Json
if (!$r.passed -or !$ownerId -or $r.window_pid -ne $ownerId -or $r.pid -ne $ownerId) { throw 'Verify the PIDs and acceptance result' }
$left = @(netstat.exe -ano | Where-Object { $_ -match "\s$ownerId\s*$" })
"owner $ownerId after endpoints $($left.Count)" > "$d/release.txt"
if ($LASTEXITCODE -or $left.Count) { throw 'Endpoint release not confirmed' }
```

核对两次进入世界均采到单人服 `127.0.0.1:0` 与客户端 `0.0.0.0:0` 的临时 UDP 端口，退出后该 PID 无残留端点。

4. 人工查看 `hud.png`、`inventory.png`、`body.png`、`craft.png`、`chat.png`、`reopen.png` 六张截图，再用同一 ID 只读复核实录（6 张正图匹配、30 组错图与内存篡改反例全部拒绝）：

```powershell
$env:EXA_R10_WORLD_ID = $id
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features acceptance --example acceptance review_captured_world -- --ignored --nocapture
if ($LASTEXITCODE) { throw 'Survival capture review failed' }
```

## 审核依据

- [启动器](../../crates/native-desktop/examples/acceptance/desktop.rs)固定运行本树 `target/debug/exa.exe`，核对 `.build.json` 的产物路径、`desktop`、`mcp` 与 `window-check` 特性、SHA-256 及 `exa-native-world-v1` 标记，传入六个隔离目录、五个文件路径与 `EXA_R10_NATIVE_WORLD=1`。身份、世界和锁位于 `user/` 下，设置、设计及落盘证书文件不应生成。控制器限时 90 秒，Job 限时 240 秒。
- [逐帧审核](../../crates/native-desktop/examples/acceptance/desktop/world/route.rs)按固定路线消费 `out/events.jsonl`（上限 64 MiB、单行 8192 字节、至多 64 批虚拟输入），核对呈现号、输入前后控制权、实际字形点击坐标、焦点、捕获、连接、面板与退出。
- [权威记录](../../crates/native-desktop/examples/acceptance/desktop/world/authority.rs)按连接核对玩家、生命代、tick、ACK、选格、物品及地形修订；聊天框编辑期间按住 W 跨权威 tick，预测与权威水平位置须保持不变，且只收到一次本人测试消息回显。
- [落盘核对](../../crates/native-desktop/examples/acceptance/desktop/world/files.rs)退出后检查 v29 清单头、同批次五类归档文件头、UUID v4 格式，以及两次停服边界的身份一致、清单变化与世界锁/身份锁释放。
- [画面审核](../../crates/native-desktop/examples/acceptance/desktop/world/images.rs)要求六张图均为 1280×800 不透明非纯色 sRGB RGBA8，近区 49 列 392 段就绪、待处理为零且有实体地形与照片材质绘制，仍需人工逐图确认中文字形清晰无遮挡。
