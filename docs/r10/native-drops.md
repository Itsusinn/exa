# 双窗口地面物品验收

[启动器](../../crates/render-wgpu/examples/replay_pair/desktop/drops.rs)只运行本树的两个专用客户端和一个独立生存服。每个窗口使用不同的非输入桌面、Windows Job、用户目录和测试身份。服务端仅绑定 IPv4 回环。客户端核对证书，使用虚拟输入，不动桌面鼠标。[桌面驱动](../../crates/native-desktop/src/check/drops.rs)在两端都完成上一帧取证后才允许拾取者按 G。观察者只转向。双方断线清空地面缓存，回到首页后重连同一服务端。

## 复跑

限 Windows、AMD Radeon RX 7900 XTX、驱动 32.0.31036.5004。按[原生实窗](native-window.md)先做环境检查并执行构建启动器及专用客户端的首个 PowerShell 块，保留同一会话中的变量。按[逐轮守卫](gpu-guard.md)定义 `Test-ReplayState`，跳过其他回放命令。独占本树 Cargo、回环和 GPU。空闲物理内存至少 4 GiB、磁盘至少 6 GiB。任一步失败或出现驱动事件就停止，保留现场。下一轮从新标识和新夹具开始。

第一次使用 1026，第二次另开新轮只把数量改成 100000。服务端构建也须固定二进制路径、Cargo 回执及散列。每次只生成一次[测试世界](../../crates/server/src/voxel/personal/tests/workshop/drops.rs)，不得复用 CPU 回环档。

```powershell
$server = Join-Path $env:CARGO_TARGET_DIR 'debug\exa-server.exe'
$pair = Join-Path $env:CARGO_TARGET_DIR 'debug\examples\replay_pair.exe'
cargo +stable build --offline --locked --jobs 2 -p exa-server --bin exa-server --message-format=json-render-diagnostics > "$d/server.jsonl" 2> "$d/server.log"
if ($LASTEXITCODE) { throw 'Server build failed' }
$reports = Get-Content "$d/server.jsonl" | ConvertFrom-Json
$art = @($reports | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'exa-server' -and $_.executable })
if ($art.Count -ne 1 -or !$reports[-1].success -or $art[0].executable -cne $server -or $art[0].profile.test) { throw 'Server artifact mismatch' }
@{artifact=$art[0];sha256=(Get-FileHash $server).Hash.ToLowerInvariant()} |
    ConvertTo-Json -Depth 10 | Out-File "$run.server.json" -Encoding utf8NoBOM -NoClobber
$env:EXA_PICKUP_COUNT = '1026'
$env:EXA_PICKUP_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$world = Join-Path $env:CARGO_TARGET_DIR "m9t-world-$env:EXA_PICKUP_RUN"
if (Test-Path $world) { throw 'Fixture exists' }
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::drops::prepare_drops -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Fixture creation failed' }
Get-FileHash -LiteralPath $exe,$server,$pair,"$run.build.json","$run.server.json" | Export-Csv "$d/built.csv" -NoClobber
```

确认精确测试恰过一项。启动器检查 25 列、四个区域、同代索引、两个独立身份和完整目录，再独占创建 `windows` 标记。启动前复核构建散列，运行中按本树进程路径记录 PID、时间及本地端点，结束后核退出码和残留。

```powershell
foreach ($item in Import-Csv "$d/built.csv") {
    if ((Get-FileHash -LiteralPath $item.Path).Hash -cne $item.Hash) { throw 'Build changed' }
}
Test-ReplayState before
$p = $null
$seen = @{}
try {
    $p = Start-Process -FilePath $pair -ArgumentList '--native-drops',$id,$env:EXA_PICKUP_RUN -WindowStyle Hidden -PassThru -RedirectStandardOutput "$d/launch.log" -RedirectStandardError "$d/launch.err"
    $null = $p.Handle
    while (!$p.WaitForExit(65)) {
        foreach ($child in Get-Process exa,exa-server -ErrorAction SilentlyContinue) {
            if ($child.Path -in $exe,$server) { $seen[$child.Id] = $child.ProcessName }
        }
        $ports = @(netstat.exe -ano | Where-Object { $_ -match '\s(\d+)\s*$' -and $seen.ContainsKey([int]$Matches[1]) })
        "$(Get-Date -Format o) $($ports -join ' | ')" >> "$d/ports.txt"
        if ($LASTEXITCODE -or $seen.Count -gt 3 -or ($ports | Where-Object { $_ -notmatch '^\s*UDP\s+(127\.0\.0\.1|0\.0\.0\.0):[0-9]+\s+\*:\*\s+[0-9]+\s*$' })) { throw 'Unexpected process or endpoint' }
    }
    $p.WaitForExit()
    if ($p.ExitCode) { throw 'Window run failed' }
} finally {
    if ($p -and !$p.HasExited) { $p.Kill(); $p.WaitForExit() }
    Test-ReplayState after
}
$r = Get-Content "$run/native-drops.json" -Raw | ConvertFrom-Json
if (!$r.passed -or $seen.Count -ne 3 -or $seen[[int]$r.server_pid] -ne 'exa-server') { throw 'Invalid report' }
foreach ($role in 'alice','bob') {
    if ($seen[[int]$r.$role.pid] -ne 'exa' -or $r.$role.pid -ne $r.$role.window_pid) { throw 'Invalid window owner' }
}
if (netstat.exe -ano | Where-Object { $_ -match '\s(\d+)\s*$' -and $seen.ContainsKey([int]$Matches[1]) }) { throw 'Endpoints still present' }
```

仅在成功退出且守卫通过后，以本轮编号执行[实录复核](../../crates/render-wgpu/examples/replay_pair/desktop/drops/review.rs)和服务端停服读档。每条恰好一项。对比前后全目录文件集合、长度、修改时间和 SHA-256。两端 `out` 下逐张核画面、HUD、对方可见时的角色和重连后的物品。每份事件记录每行最多 8192 字节，文件最多 64 MiB。

```powershell
$env:EXA_R10_DROPS_ID = $id
cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::drops::review::review_captured_drops -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Window review failed' }
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::drops::stopped_drops -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Stopped world mismatch' }
```

## 初版实测

桌面驱动 `452d330`、启动与复核 `7aed0a8`。每轮证据在本树 `target/r10-native-<标识>`、同名 `.logs/evidence.csv` 及两个构建回执。板卡、进程、系统事件和清理守卫均通过，采到服务端回环和两组客户端通配 UDP，退出无残留。两轮均验证世界及两份身份锁释放，停服读档前后各 22 项不变。

| 标识及测试世界 | 双端结果 |
| --- | --- |
| `ace0862ab6064bb985da75377adfea39`，`1797893813874` | 738、752 帧。第 153 拍两端均移除绷带，释放一批，零行写入。第 216 拍再移除石块，重建 1024 个独立实例，GPU 合并为三次绘制。重连再写 1024 行。拾取者绷带 2 到 3、第四格石块 1，观察者不变。 |
| `110874c4703d4bb9892f2ca2e44a1ec4`，`1797893876097` | 779、857 帧。初次十万行写入 2000000 字节，第 168 拍减一件，两端各仅写一行 20 字节，仍为四次绘制。重连再写 99999 行。停服逐件核对名称、位置、编号和两份背包。 |

首轮因回执路径斜线不一致在启动前停止，第二轮将初始化尺寸通知当成了输入帧，旧失败结果保留。审核区分系统通知和 1280×800 实际呈现，退出中的帧只接受断线、零实例和无输入。离线日志在 `target/m9u-drops-1797893415225`、`target/m9v-pair-1797893415225`。额外[像素测试](../../crates/render-wgpu/examples/replay_pair/desktop/drops/pixels.rs)在取证后补充，先复现把绷带灰影当石块的问题，再按石块投影区复核。18 张原图均人工核对。近景阶段内 16 组有向替图均拒绝。全景和重连同机位仅查物品分布及同帧摘要，不能靠物品颜色区分会话。

边界场景全景右墙可见短亮线。十万件按四层密排，重叠处形成连续色带，逐件核对来自发布列表及停服归档。此处没有逐像素证明每件可见，也没有测物理显示器、显存释放量、弱网、持续拾取或稳定帧率。

## 保护圈与洞口

当前配置 `exa-native-drops-v2` 保留首次进入时的总览，重连转向后等[保护圈](../../crates/native-desktop/src/check/drops/ring.rs)齐备才预约下一帧回读，回读时重新核对。旧版实录使用上面的初版提交复核。两端玩家都在列 (1, 1)，固定场景没有地形编辑。独立审核比对近区 49 列加外围 32 位掩码中的可见列数、当前修订列数和覆盖级别，核对 (5, 0) 的实际顶点数与掩码第 27 位。1026 件场景重连图还要求洞口投影区没有天空色。只对这两个固定视角和这处洞口作像素判断。

`13321c5dd0524062bc66265e8356e619`、世界 `1797894585659` 实测 916、936 帧。临时地形探针及逐帧对照见 `target/m9w-wall-1797894331389`。拾取者的像素 (887, 358) 朝向洞口，沿线第一块石头在 (80, 12, 2)，近区止于 x=79。第 398 帧保护圈 59/81，目标列未显示，右墙取样区有 34 个天空色像素。下一帧目标列才出现。观察者第 429 帧保护圈 67/81，目标列已显示，亮点为零。重连两端取证时均为 81/81，该列 4896 个顶点，亮点为零。实录与停服检查各通过一次，22 项未变。这是加载间隙的复现，未验证 2 公里完整远景，也不能解释离线漫游里的墙沿。

[上传调度](../../crates/native-client/src/terrain.rs)改为有待补外圈时让已就绪的远景使用第二个位置，首个近区上传和 2 ms 软预算不变。负坐标角落的[反例](../../crates/native-client/src/terrain/tests/guard.rs)在改前连续上传了两个近段，改后首次交接和被拒后的重试均通过。离线记录在 `target/m9x-guard-1797894737318`。沿用 v2 驱动，两组实窗使用同一套程序，实录及停服检查各一次，每轮 22 项不变，退出后无残留端点。

| 新一轮及测试世界 | 首次进入和重连 |
| --- | --- |
| `cb24f002e3114fd4bcfa173e48a294e4`，`1797894856296` | 791、793 帧。目标列第 240、231 帧可见。保护圈与 392 段近区同时齐备，首次为第 372、371 帧，重连为第 773、782 帧。两端总览和重连图的洞口天空色像素均为零。 |
| `767d3ca48b574c0d85baa148b2709f61`，`1797894904907` | 801、859 帧。十万件场景首次第 398、409 帧，重连第 786、839 帧同时达到近区和保护圈就绪，停服读回 99999 件。 |

1026 件场景首轮近区齐备从 3903、3876 ms 变为 3936、3933 ms，时间从各自窗口验收开始计。各一轮，包含启动和网络波动。远景数据迟到或主线程预算用尽时仍可能看到缺口。

## M12f 光照调整后的双窗口复验

[实录像素检查](../../crates/render-wgpu/examples/replay_pair/desktop/drops/pixels.rs)分别识别受光后趋于中性的石块和阴影中的蓝灰色石块，同时检查投影区内的面积上下限。绷带要求白色包裹和青色带子同时出现。拾取者的检查框避开晃动的撬棍尖，旁观者从 y=456 起检查石块，避开绷带底面的阴影。合成测试覆盖两种误判和整片纯色。采样框针对本夹具的固定机位和 1280×800 分辨率。

| 窗口及测试世界 | 实录与停服结果 |
| --- | --- |
| `271701f63e3c41de8e47b37b272871f8`，`1797914228439` | 687、711 帧，初始 100000 件，双方第 269 拍均见 99999 件，重连及停服后数量一致。复核前后 80 项未变。 |
| `20c6ad199ccc45f28b5359dfb7f6f14a`，`1797914274914` | 756、779 帧，初始 1026 件，双方第 158、217 拍分别见 1025、1024 件，重连及停服后 1024 件。复核前后 84 项未变。 |

两轮 RX 7900 XTX Vulkan 均使用新档、独立服和两端虚拟输入。各运行一次实录检查与停服检查，核对双方背包，逐张查看 8、10 幅图，退出后未见残留端点。相邻 `.logs/verified-sha256.csv` 分别有 74、78 项，摘要为 `1EEB9CE3A37B35A8EA95887544EFFB112BADA66B01763943BDDE6C79D8F4D529` 和 `7F0A05F0EBF1C926CF35A2E7A5FCD00CE8658885445764B5756FA971BF839A8D`。时间数据包含等待网络同步和截图，不能用于推算常规游玩帧率。

此前三次小场景实录检查分别漏认亮面、暗面及误认撬棍尖，第一次大场景检查误认绷带底面，均保留失败。中间通过的小场景 `75d432d9e8984a8fb30b66f28ed52c59` 未覆盖最后一次采样框修正。离线记录在 `target/m12e-rescue-1797913295449`。

## 十万件连续拾取的单人回环

[服务端夹具和审计](../../crates/server/src/voxel/live/tests/continuous.rs)在同一个出生点放置十万件同类补给。[原生客户端](../../crates/native-renderer/src/ground/tests/continuous.rs)通过本机 TLS/QUIC 进入沙盒。虚拟左键取得控制，每次按放 G 后等到地面和背包同时确认才继续，直到一组 64 件。超过 16 件近身候选时省略视觉反馈，拾取仍然有效。

从仓库根执行。使用本树独立构建目录，禁用编译缓存包装器，逐条运行，每条必须恰好一项通过才能继续。每轮设置全新的正十进制 i64，测试档在 `target/r10-continuous-<编号>`。若失败保留现场，两端均从新编号开始。

```bash
export EXA_PICKUP_RUN=$(date +%s%N)
cargo +stable test --offline --locked --jobs 2 --release -p exa-server --lib voxel::live::tests::continuous::seed -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 --release -p exa-native-renderer --lib ground::tests::continuous::virtual_pickups -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 --release -p exa-server --lib voxel::live::tests::continuous::audit -- --ignored --exact --nocapture --test-threads=1
```

Linux 首轮 `target/linux-r10/live-1798096483787421018` 在进入阶段误要求地面数据始终为空。世界快照可早于附近地形就绪。改为逐帧要求底层收到零件或完整基线，地形未就绪时渲染投影保持为空。复跑见 `target/linux-r10/live-1798096646472135691`。首次投影 389 ms，依次移除 ID 1 至 64，每次一条批次补丁，背包修订从 0 升至 64。两次回首页重开来源均改变，身份不变，修订归零，逐项核对 99,936 行与手持补给。退出后同时取得两个文件锁，生产加载器独立核完全部剩余地面行及唯一玩家的背包。

| 64 次拾取 | P50 | P95 | 最大 |
| --- | ---: | ---: | ---: |
| 虚拟按键到收到并投影本次变更 | 33.157 ms | 33.526 ms | 35.796 ms |
| 收到变更当帧的 CPU 投影和补丁查询 | 1.01 µs | 1.38 µs | 1.83 µs |

按最近秩取分位数。输入到投影含本机服务端调度、网络与约 2 ms 间隔的客户端轮询。投影单项排除了协议接收、输入和事后逐行验证。此轮未启动图形设备。

### 异构散落物与同版对照

另取新编号，把上面三条测试的末段分别换成 `seed_mixed`、`virtual_pickups_mixed`、`audit_mixed`。十万件中每隔 1,561 行取一件放到出生点，最多 64 件。其余在四个高度分布。四种可拾取物品轮换，两种旧名共用一个未知外观，合计五批。拾取前独立查出批次槽位及尾行，收到更新时要求只改这一批，核对补位与长度。每次按键都核背包各槽，最终补给、绷带、石块和木板各 16 件。逐行核对 ID、名称、位置、外观与顺序，重开两次，停服后再从存档核账。预先定位预期槽位的时间不计入按键延迟。

| Linux Release 复测目录，位于 `target/linux-r10` | 输入到投影 P50 / P95 / 最大，ms | CPU 投影 P50 / P95 / 最大，µs |
| --- | --- | --- |
| 同位 `live-1798097061622969452` | 33.213 / 35.277 / 35.345 | 1.03 / 1.43 / 2.50 |
| 异构 `live-1798096938023280573` | 33.161 / 35.163 / 35.307 | 2.48 / 3.93 / 6.22 |

两组各跑一次，六项精确测试均通过。每次按键都等上一次确认，未测积压输入、多人争用、实窗帧间隔、GPU 或成品性能。

## 双客户端连续争用

另取新编号，按[单人回环](#十万件连续拾取的单人回环)的条件依次执行三条命令。两名[虚拟输入客户端](../../crates/native-renderer/src/ground/tests/continuous/pair.rs)同进程、独立身份，各自通过验证证书的 QUIC 连接进入本机沙盒。双方看见彼此且地形完整后才开始。首次只有 Alice 按 G，中间 31 轮每人各按一次，末轮两端都只有同一个候选物。每轮核对本人输入序号、待确认队列、两端地面删行补位和私有背包，再按实际收货人记录 64 个所有者。允许两个删除分帧到达。重启服务后反序登录，核对新证书、新连接来源、原身份和背包。两次关闭都同时试取世界和两个身份锁。

```bash
export EXA_PICKUP_RUN=$(date +%s%N)
cargo +stable test --offline --locked --jobs 2 --release -p exa-server --lib voxel::live::tests::continuous::seed_mixed -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 --release -p exa-native-renderer --lib ground::tests::continuous::pair::two_clients -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 --release -p exa-server --lib voxel::live::tests::continuous::audit_pair -- --ignored --exact --nocapture --test-threads=1
```

Linux 首轮 `live-1798101463605313916` 三项通过，审计外层比对失败。挂载盘上五个目录报告的大小改变，文件内容、长度和修改时间均未变。保留原清单。复测按目录路径、类型、修改时间和文件路径、类型、长度、修改时间、SHA256 分别比对。审计前后清单见 `target/linux-r10/live-1798101619834321791/{before,after}`，完全一致。该轮三项各一过，独立读档逐行核完 99,936 件及两人各槽。Alice 获得 33 件，Bob 获得 31 件。胜者不固定。

| 33 轮，最近秩 | P50 | P95 | 最大 |
| --- | ---: | ---: | ---: |
| 首个按键至双方收到地面更新且全部输入获确认 | 33.469 ms | 35.445 ms | 35.709 ms |
| Alice 的 CPU 投影与补丁查询 | 4.53 µs | 7.77 µs | 8.97 µs |
| Bob 的 CPU 投影与补丁查询 | 4.07 µs | 6.73 µs | 8.70 µs |

两端各收 64 条补丁，其中 31 帧各两条。整轮计时含客户端轮询、查找预期槽位和补丁核对，排除事后归属推断。CPU 投影只计收到移除当帧的更新和查询。单次本机结果不覆盖独立进程、双窗口、弱网或 GPU 性能。

## 拾取输入积压

用全新编号按[单人回环](#十万件连续拾取的单人回环)执行，三个测试依次为 `voxel::live::tests::continuous::seed_mixed`、`ground::tests::continuous::burst::queued_pickups` 和 `voxel::live::tests::continuous::audit_mixed`。[积压路线](../../crates/native-renderer/src/ground/tests/continuous/burst.rs)连续按放 G，每次推进一次模拟步长，不等待上一次确认。16 个待确认输入占满窗口时，检查拒绝提示、预测身体和整条待确认队列。拒绝后暂停客户端轮询 120 ms，让服务端继续按 30 Hz 执行。每次恢复时核对确认序号、未确认后缀、背包修订与数量，按补丁独立更新五批实例。全部确认后再送一个无动作输入，核对没有重发，随后重开两次并停服读档。

Linux Release `target/linux-r10/live-1798101849244563690` 三项各一过。77 次按键中 64 次入队、13 次因窗口已满被拒，29 次收到变更，单帧最多移除 4 件。入队按键到投影 P50 / P95 / 最大为 494.026 / 618.116 / 619.291 ms，含人为暂停和队列等待。CPU 投影及补丁查询为 2.52 / 15.70 / 20.30 µs。拒绝次数随调度变化。测试要求确实触发满队列拒绝与单帧多条补丁，未模拟网络丢包。

同版异构逐次、同位逐次和双客户端分别见 `live-1798101860402882021`、`live-1798101865471979362`、`live-1798101870542127774`。四组共十二项精确测试，停服复读前后四套清单比对均通过。

### 地面查询改动后的连续拾取复核

Linux Release `5e1051f2` 按上述流程重跑。每组均从 10 万件开始，停服后核对 99,936 行和背包归属。12 项精确测试全部通过，四次只读审计前后的路径、类型、修改时间、文件长度和 SHA256 一致。编号对应 `target/r10-continuous-<编号>`。

| 场景 | 编号 | 观察结果 |
| --- | --- | --- |
| 两客户端争用 | `1798293594027280629` | 双方各收 64 条补丁，31 帧各两条，33 轮确认耗时中位数 33.67 毫秒。重开核对两个角色和三把锁 |
| 输入积压 | `1798293681925927489` | 64 次入队，13 次被拒。29 次更新，单帧至多移除 4 件，入队至发布中位数 496.49 毫秒 |
| 同位逐次 | `1798293686305400157` | 64 次按键，输入至发布中位数 33.52 毫秒，存入一组 |
| 异构逐次 | `1798293690621268520` | 64 次按键，输入至发布中位数 33.32 毫秒，存入四组 |

这些回环用虚拟输入和 CPU 投影，未测实窗或 GPU 帧时。[查询对照](test-matrix.md#地面物品局部查询复核)单独记录索引的维护成本。

## 独立服与两个客户端进程

使用上文相同的离线构建、独占回环与编号要求。先构建独立服，核对 Cargo 回执中的程序来自本树同一个 Release 目录，记录 SHA256。使用全新编号，按顺序执行，每个精确测试须且仅须一项通过。不要设置由测试内部使用的 `EXA_PICKUP_PARTICIPANT`。

```bash
cargo +stable build --release --offline --locked --jobs 2 -p exa-server --bin exa-server --message-format=json-render-diagnostics
export EXA_PICKUP_RUN=$(date +%s%N)
cargo +stable test --offline --locked --jobs 2 --release -p exa-server --lib voxel::live::tests::continuous::seed_mixed -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 --release -p exa-native-renderer --lib ground::tests::continuous::pair::split::independent_clients -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 --release -p exa-server --lib voxel::live::tests::continuous::audit_pair -- --ignored --exact --nocapture --test-threads=1
```

[测试入口](../../crates/native-renderer/src/ground/tests/continuous/pair/split.rs)启动两个独立测试进程，各自创建原生控制器，以虚拟输入和独立身份连接同一回环服。只通过空文件标记同步轮次。8 轮要求两端先核对 Alice 拾取后的单条补丁和各自背包，再允许 Bob 按键。另 8 轮 Bob 按键后暂停轮询 90 ms。末轮都指向唯一候选物。各自保存 64 个归属标记，主测试拒绝漏领、重复和同轮两件均归一人。两次关闭服务端后检查退出、重新绑定原 UDP 端口和同时取得三把锁。两端重登须验证新证书、连接来源变化、原身份、背包和全部地面行。

Linux 首轮 `live-1798103138791041119` 两端均合帧 31 次。补充分帧要求后，`target/linux-r10/live-1798103282319077219` 的三项精确测试各一过。两端分别在 41 次变更中收到 64 条补丁，其中 23 次合帧。双方各领取 32 件，重启后两人连接号互换，物品归属仍正确。读档确认 99,936 行，文件清单不变。两端记录见 `target/r10-continuous-1798103282319077219/{alice,bob}.log`，独立服构建记录在 `target/linux-r10/split-build-n5Fpm9DC`，运行前后程序摘要一致。同进程双控制器回归见 `live-1798103296867044937`。这些测试没有开窗、提交 GPU 绘制或注入网络丢包。
