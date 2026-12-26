# 双窗口地面物品验收

[启动器](../../crates/native-desktop/examples/acceptance/desktop/drops.rs)只运行本树的两个专用客户端和一个独立生存服。每个窗口使用不同的非输入桌面、Windows Job、用户目录和测试身份。服务端仅绑定 IPv4 回环，客户端核对证书，使用虚拟输入，不动桌面鼠标。[桌面驱动](../../crates/native-desktop/src/check/drops.rs)在两端都完成上一帧取证后才允许拾取者按 G，观察者只转向；双方断线清空地面缓存，回到首页后重连同一服务端。

## 复跑

在 Windows 上按[原生实窗](native-window.md#复跑)先做环境检查并构建启动器与专用客户端，保留同一会话中的变量；按[逐轮守卫](gpu-guard.md)定义 `Test-ExaGraphicsState`。独占本树 Cargo、回环和 GPU（空闲物理内存至少 4 GiB、磁盘至少 6 GiB）。任一步失败或出现驱动事件立即停止并保留现场，下一轮从新标识和新夹具开始。

第一轮使用 `1026`，第二轮另开新轮改为 `100000`。服务端构建同样绑定二进制路径、Cargo 回执及散列，每次只生成一次[测试世界](../../crates/server/src/voxel/personal/tests/workshop/drops.rs)，不得复用 CPU 回环档：

```powershell
$server = Join-Path $env:CARGO_TARGET_DIR 'debug\exa-server.exe'
$launcher = Join-Path $env:CARGO_TARGET_DIR 'debug\examples\acceptance.exe'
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
Get-FileHash -LiteralPath $exe,$server,$launcher,"$run.build.json","$run.server.json" | Export-Csv "$d/built.csv" -NoClobber
```

启动器检查 25 列、四个区域、同代索引、两个独立身份和完整目录后独占创建 `windows` 标记。启动前复核构建散列，运行中按进程路径记录 PID 与本地 UDP 端点，结束后核对退出码和无残留端点：

```powershell
foreach ($item in Import-Csv "$d/built.csv") {
    if ((Get-FileHash -LiteralPath $item.Path).Hash -cne $item.Hash) { throw 'Build changed' }
}
Test-ExaGraphicsState before
$p = $null
$seen = @{}
try {
    $p = Start-Process -FilePath $launcher -ArgumentList '--native-drops',$id,$env:EXA_PICKUP_RUN -WindowStyle Hidden -PassThru -RedirectStandardOutput "$d/launch.log" -RedirectStandardError "$d/launch.err"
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
    Test-ExaGraphicsState after
}
$r = Get-Content "$run/native-drops.json" -Raw | ConvertFrom-Json
if (!$r.passed -or $seen.Count -ne 3 -or $seen[[int]$r.server_pid] -ne 'exa-server') { throw 'Invalid report' }
foreach ($role in 'alice','bob') {
    if ($seen[[int]$r.$role.pid] -ne 'exa' -or $r.$role.pid -ne $r.$role.window_pid) { throw 'Invalid window owner' }
}
if (netstat.exe -ano | Where-Object { $_ -match '\s(\d+)\s*$' -and $seen.ContainsKey([int]$Matches[1]) }) { throw 'Endpoints still present' }
```

成功退出且守卫通过后，以本轮编号执行[实录复核](../../crates/native-desktop/examples/acceptance/desktop/drops/review.rs)和服务端停服读档，并逐张人工检查两端 `out/` 下的近景、全景与重连截图：

```powershell
$env:EXA_R10_DROPS_ID = $id
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features acceptance --example acceptance launch::desktop::drops::review::review_captured_drops -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Window review failed' }
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::drops::stopped_drops -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Stopped world mismatch' }
```

1,026 件场景验证两次拾取后从四批减为三批并切回 1,024 个独立实例（GPU 仍按三种外观合并绘制）；十万件场景验证首次写入 2,000,000 字节、拾取一件仅单行补位写入 20 字节及重连后 99,999 行恢复。[像素审核](../../crates/native-desktop/examples/acceptance/desktop/drops/pixels.rs)按固定 1280×800 采样框核对受光与阴影石块、绷带包裹与青色织带及替图拒绝。

## 保护圈与洞口

`exa-native-drops-v2` 在重连转向后等待[保护圈](../../crates/native-desktop/src/check/drops/ring.rs)（近区 49 列加外围 32 列共 81 列）齐备才预约下一帧回读，回读帧再次核对可见列数、当前修订列数、覆盖级别与目标列 `(5, 0)` 顶点数，1,026 件场景重连图还要求洞口投影区无天空色像素。[上传调度](../../crates/native-client/src/terrain.rs)在存在待补外圈时将每帧第二个上传槽留给已就绪的远景结果，首个近区上传和 2 ms 软预算保持不变。

## 十万件连续拾取与并发回环

以下 CPU 投影与本机 TLS/QUIC 回环均在仓库根目录串行执行，使用本树独立构建目录、空 `RUSTC_WRAPPER` 和全新正十进制 `EXA_PICKUP_RUN`，每步须恰好通过一项，失败保留 `target/r10-continuous-<编号>` 并换新号：

- **单人连续拾取**：依次运行 `exa-server` 的 `voxel::live::tests::continuous::seed`、`exa-native-renderer` 的 `ground::tests::continuous::virtual_pickups` 与 `exa-server` 的 `voxel::live::tests::continuous::audit`（均加 `--release --offline --locked --jobs 2 -- --ignored --exact --nocapture --test-threads=1`），核对连续 64 次拾取补丁、两次重开与停服 99,936 行读档。把末段分别换为 `seed_mixed`、`virtual_pickups_mixed`、`audit_mixed` 可验证四高度异构物品与未知旧名五批补位。
- **同进程双客户端争用**：依次运行 `seed_mixed`、[ground::tests::continuous::pair::two_clients](../../crates/native-renderer/src/ground/tests/continuous/pair.rs) 与 `audit_pair`，核对 33 轮 64 件争用、删行补位、重启服务后反序登录及三把锁释放。
- **拾取输入积压**：依次运行 `seed_mixed`、[ground::tests::continuous::burst::queued_pickups](../../crates/native-renderer/src/ground/tests/continuous/burst.rs) 与 `audit_mixed`，核对 16 条待确认输入满窗拒绝、暂停轮询后单帧多条补丁合并应用及重开一致性。
- **独立服与双客户端进程**：先用 `--release --offline --locked --jobs 2` 构建 `exa-server`，再依次运行 `seed_mixed`、[ground::tests::continuous::pair::split::independent_clients](../../crates/native-renderer/src/ground/tests/continuous/pair/split.rs) 与 `audit_pair`（勿手动设置 `EXA_PICKUP_PARTICIPANT`），核对两个独立客户端进程的分帧与合帧补丁、重启后连接号互换及物品归属。
