# Windows 原生单人生存实窗验收

核对首帧等待和六次回读时的实际地形绘制，见[照片地表三模式复核](native-materials.md)。

从首页进入单人游戏，选择生存世界，检查生命和食水读数。首击只控制视角，按 9 选绷带，Tab 打开背包，依次查看身体、随身制作和行动记录。聊天框内输入“河谷w7”，应只收到一次本人的回显。返回主菜单，等待停服和保存，用同一身份再进同一世界。第 9 格应仍选中，聊天与面板已关闭，光标自由。最后返回首页并退出。

`replay_pair --native-world 新标识` 在独立非输入桌面走这条路线。此模式和[工业沙盒验收](native-industry.md)分别启动本机单人服，各用独立目录。另见[无参数菜单验收](native-menu.md)和[离线漫游](native-window.md)。四种模式都使用程序内虚拟输入，不移动系统鼠标，不使用系统剪贴板或音频设备。

## 复跑

1. Windows 上独占 Cargo、图形和本机回环时段。使用可信工作树、PowerShell 7.4+ 和已有本地缓存。按[原生实窗复跑](native-window.md#复跑)第一段构建，保持当前会话的 `$id`、`$run`、`$d` 与构建凭据。每轮新建 32 位小写十六进制 ID，禁止覆盖旧证据。启用离线模式，构建用 stable、`--locked --jobs 2` 串行执行。需要强制重编启动器时，可在其 build 命令追加 `--config profile.dev.package.exa-render-wgpu.incremental=false`。
2. 确认显卡为 AMD Radeon RX 7900 XTX，驱动 32.0.31036.5004。按[现场检查](terrain-buffer-benchmark.md)复制从 `$since=(Get-Item $d).CreationTime.AddMinutes(-1)` 到 `function Test-ReplayState` 定义末尾的部分，只定义守卫。此前长程曾发生设备丢失。发现设备丢失、重置、外部连接、桌面或隔离异常，立即停止图形验收并保留目录，禁止自动重试。
3. 仅启动配套启动器。下段按本树进程路径筛选采样，结束时与启动器从 Job 实窗取得的 PID 交叉核对。保留日志和未通过的轮次。不要直接运行 exa。

```powershell
$pair = Join-Path $env:CARGO_TARGET_DIR 'debug\examples\replay_pair.exe'
Get-FileHash $exe,$pair | Export-Csv "$d/hash.csv" -NoClobber
function Save-ExaResources($tag) {
    $os = Get-CimInstance Win32_OperatingSystem
    [pscustomobject]@{time=Get-Date -Format o; FreeKB=$os.FreePhysicalMemory; DiskFree=(Get-PSDrive C).Free} |
        ConvertTo-Json > "$d/$tag-resources.json"
}
Test-ReplayState 'before'
Save-ExaResources 'before'
$ownerId = 0
try {
    "$pair --native-world $id" > "$d/command.txt"
    $jobProcess = Start-Process -FilePath $pair -ArgumentList '--native-world',$id -WindowStyle Hidden -PassThru -RedirectStandardOutput "$d/launch.log" -RedirectStandardError "$d/launch.err"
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
    Test-ReplayState 'after'
    Save-ExaResources 'after'
}
$r = Get-Content "$run/native-world.json" -Raw | ConvertFrom-Json
if (!$r.passed -or !$ownerId -or $r.window_pid -ne $ownerId -or $r.pid -ne $ownerId) { throw 'Verify the PIDs and acceptance result' }
$left = @(netstat.exe -ano | Where-Object { $_ -match "\s$ownerId\s*$" })
"owner $ownerId after endpoints $($left.Count)" > "$d/release.txt"
if ($LASTEXITCODE -or $left.Count) { throw 'Endpoint release not confirmed' }
Get-Content "$d/ports.txt" | ForEach-Object { $_.Substring(34) } | Group-Object -NoElement
```

核对两次进入都采到回环和通配 UDP 端口，退出后本 PID 无端点。采样未命中要单独标明。对端依据是[单人服](../../crates/local-server/src/lib.rs)绑定 `127.0.0.1:0`，通过 [Ready](../../crates/client/src/session/connection.rs) 把地址与内存证书交给 [QUIC 客户端](../../crates/client/src/network_client.rs)。后者绑定 `0.0.0.0:0`，仅连接这个回环地址，沿用 TLS 1.3 和证书验证。本地 UDP 表不能证明远端地址、每包去向或采样间隙内的行为。

4. 查看六张 PNG，核对下面列出的画面和文字。用同一 ID 只读复核实录，额外反例全部在内存中执行。此命令只运行这一项实录测试，不开窗、不开服、不写原件。

```powershell
$env:EXA_R10_WORLD_ID = $id
cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair review_captured_world -- --ignored --nocapture
if ($LASTEXITCODE) { throw 'Survival capture review failed' }
```

## 审核依据

- [启动器](../../crates/render-wgpu/examples/replay_pair/desktop.rs)固定本树 `target/debug/exa.exe`，核对本轮独立 `.build.json` 的产物路径、desktop 和 window-check 特性、SHA-256、验收入口与 `exa-native-world-v1` 标记，持有只读句柄直至 Job 退出。子进程无参数，仅传 Windows 根目录、六个隔离目录变量、五个文件路径及本轮显卡、桌面、输出和 `EXA_R10_NATIVE_WORLD=1`。每轮独立用户目录，身份、世界和锁在 `user/` 下，设置、设计及证书文件不应生成。控制器限时 90 秒，Job 限时 240 秒。只信任本机自建产物，构建记录不认证外来二进制。
- [逐帧审核](../../crates/render-wgpu/examples/replay_pair/desktop/world/route.rs)按固定路线消费 `out/events.jsonl`，总量不超过 64 MiB，单行至多 8192 字节，至多 64 批虚拟输入。核对呈现号、时序、输入前后控制权、按钮坐标、焦点、捕获、派发、连接、面板、退出及 `out/result.json`。系统事件单列。点击根据上帧实际字形中心定位，视角点击取画面中心；此处只核对虚拟事件及生产状态的变化。
- [权威记录](../../crates/render-wgpu/examples/replay_pair/desktop/world/authority.rs)按连接核对玩家、生命代、tick、ACK、选格、物品及地形修订。按住 W 跨权威 tick，输入 7，预测和权威水平位置都须保持不变。驱动只接受服务端日志中本人的完整测试行，审核端另核对发送时序、回显数量、回合稳定及可见次数。连续帧中同一条消息只计一次。未抓包或独立读取服务端聊天队列。
- [落盘核对](../../crates/render-wgpu/examples/replay_pair/desktop/world/files.rs)退出后直接检查 v29 文件头、清单大小、五次相同的归档批次标记及对应五类文件头、UUID v4 格式、身份锁与世界锁可独占。固定文件名、有界读取、拒绝重解析点。驱动在两次停服边界另核对身份字节一致、清单变化和锁释放。相同角色恢复依据生产重开路径、新连接、相同生命代以及第 9 格恢复推断。没有独立完整解码清单、角色或区块，也没有把 UUID、归档批次、证书内容写入审核报告。
- [画面审核](../../crates/render-wgpu/examples/replay_pair/desktop/world/images.rs)要求 1280×800 不透明非纯色 sRGB RGBA8，近区 49 列 392 段、待处理为零且有实体地形绘制。按当前主题检查 HUD 的选格描边、地形色彩、生命与食水文字区域，背包格阵列、双列部位、制作选中行和详情底色、聊天记录与编辑框区域。像素判据不能识字，需逐图查看。PNG 哈希和各图的呈现号在 `native-world.json`。

## 2026-12-21 实测

首轮基线 `51d2953b`，ID `97c57bf4fdc949b085c44dfe616adc1b`。第 474 帧后投递“河”，第 475 帧仍显示空框提示，驱动以 Composing 失败。控制器清理到 Exited，进程退出 1。启动器先检查退出码，提前返回，未写窗口 PID 与窗口退出码。原件及四张图保留，详见 `target/r10-m6b3-6bae2a09e503412d9a6ecfd06930acb9/first-failure.md` 与 `fail-hashes.csv`。空框提示的生产修复和 CPU 复现见 `target/r10-m6b2-ime-5f4da24d4300/report.md`。

修复后基线 `33bc9953`，Windows debug，RX 7900 XTX 独显，Vulkan、AMD 26.7.1 (LLPC)、FIFO、DPI 1.25，默认设置，未控制缓存冷热。三轮使用同一新构建，客户端 SHA-256 为 `5c58184477c86807407fbcb345f8d2d959e3e1eda1f05b4d48a1d2c1d12776c9`，启动器为 `422fde56cb024b1aa2faaab3487d8183dde89bb80cf7ca908f05d5fa7de02a31`。证据在本树 `target/r10-native-标识/` 及同名 `.logs/` 和 `.build.json`。构建与测试日志在 `target/r10-m6b3-79a95a8232764edf9948c295597af725/`。

单人生存 ID `2c93134c4dfb4422a5d7efea46b4418c`，启动及窗口 PID 均为 19444，39 批输入，1041 次呈现，12537 毫秒。220 次快照中先后见回环与通配端口 60433／60434、59100／59101，两次之间和结束后该 PID 无端点。相邻采样最大间隔 68.19 毫秒，进程发现前和最后一次采样后也有空窗。

| 文件 | 呈现号 | 逐图所见 | SHA-256 |
| --- | ---: | --- | --- |
| hud.png | 447 | 林地、水边、生命食水、自由视角提示，第 1 格撬棍 | `cc6af8594a4e2db42d66fe53847dcc36c57b4dcbf475c9721730d2d1e507b88b` |
| inventory.png | 457 | 背包 27 空位，第 9 格绷带两件，右侧有重量和体积 | `ebd3d0f9bf475f19fe33b428d880be9d92ddbe514cec7ba6fe5f36ea16f5a769` |
| body.png | 461 | 六部位双列，损伤均为零，体温 36.80°C | `e456282cf310746de94ed0c88180b29e947d19d8eef720b92db9b26e7e1d24ce` |
| craft.png | 468 | 选中绷带配方，布料 0/2，未带石刀，制作不可用 | `180db9f62a43474a3814afa6dd871ef854416b4b241b6cf76d908f826ac0ca9a` |
| chat.png | 483 | 仅一条 `Player 1: 河谷w7`，编辑框已清空 | `493549b8564c5fe0760d989c912b9d30405bd2c3f2d3fb956d164073ae724f22` |
| reopen.png | 1024 | 同一水边，第 9 格仍选中，光标自由提示，无旧面板 | `5691742ff9db48615300b325afeb255d18e88a7d4411e77299bed0cef35eb0d0` |

第 475、476 帧分别检出“河”和“河谷”，第 480 帧发出，回显回合 162，第 482 帧起可见。两次从暂停返回，第 515、1038 帧确认停服，清单分别 615、617 字节。会话世代 2→5、连接来源 1→2，重开后无旧回显。实录复核日志 `04-real.log` 中六个正图匹配通过，30 个错图组合全部拒绝。另拒绝错来源、重复回显、丢失提交批次、错误坐标与控制权、误移动或选格、伪重开、同步伪造结束记录、错误 PID 和模式混用。

菜单回归 ID `ae2a2502b2ef4e70ad0cde9dab9540a7`，PID 4044，151 次呈现，中文名“林川”只出现一次，设置保存 100%。多人表单的隔离证书路径只显示前段。漫游回归 ID `5c940e8283864cbe830c6c0ed4c048e9`，PID 35580，第 65、89 帧回读，转向后出现右侧台阶，水平位移约 0.280 米，重获控制后静止 183 毫秒。三轮均核对启动和窗口 PID 一致、两份退出码为零、Job 清空，前后未发现相关设备异常或残留进程。

本轮仅验证上述路线。未实际制作、治疗、测试多人争用、真人输入、系统 IME、声音听感或物理扫描输出。单人六次回读的完整远景根覆盖均为 0/81。近区就绪不能说明远景完整，呈现调用次数与包含回读写盘的时长也不能推出稳定帧率。
