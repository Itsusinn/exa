# R10-D2c2 · R6 消息编解码、回环与客户端应用

**固定 50,589,927 B 帧流的预编码回环接收中位为 dev 628.37 ms、release 241.70 ms。** 内存编码、解码、应用三项中位分别为 dev 2356.81 / 2156.01 / 398.39 ms，release 124.86 / 105.93 / 46.38 ms。两次实采从森林传送命令写完到接收端满足远景条件分别用时 217.773 / 20.715 s，到完成检查点核验分别为 217.815 / 20.719 s。固定流消除了生成与实时供给等待，实采保留两者，因此不能将两条路径相减求单项成本。

## 复跑

在 `Itsusinn/exa-r10-render` 的 `cdbcb3bf43d1488de91b6454112235b6f2af4781` 上开发，已含 R6 `272f2f876c93a743db2b90626e43be11a85e5a2f`。本机 Windows 11 专业工作站版 10.0.26200，Ryzen 9 7900X，12 核 24 线程，31.1 GiB 可见内存，stable 1.100.1 x86_64-pc-windows-msvc。仅 CPU。固定输入为 [A2](../../crates/render-capture/README.md) 的原始消息实录，未使用 B2 网格。

```powershell
$env:CARGO_TARGET_DIR = "$PWD/target"
$env:RUSTC_WRAPPER = ''
$env:CARGO_NET_OFFLINE = 'true'
$a2 = 'target/r10-a2-5fc83064-cea0-4037-b849-6b9690cc9416'
$id = 'sha256-257151665aa5d3076c70516f3b1a0d3074a8d52c2e56748961676517e8d9c0a8'
Get-FileHash "$a2/*"
cargo +stable build --locked --jobs 2 -p exa-render-capture
cargo +stable build --locked --jobs 2 -p exa-render-capture --release
foreach ($profile in 'debug','release') {
    foreach ($run in 1..3) {
        & "target/$profile/exa-render-capture.exe" loopback $a2 $id
        if ($LASTEXITCODE) { throw 'loopback failed' }
    }
}
foreach ($profile in 'debug','release') {
    $bin = "target/$profile/exa-render-capture.exe"
    $output = & $bin diagnose
    if ($LASTEXITCODE) { throw 'diagnose failed' }
    $output
    & $bin verify $output[0]
    if ($LASTEXITCODE) { throw 'verify failed' }
}
target/debug/exa-render-capture.exe verify $a2
cargo +stable fmt -p exa-render-capture -- --check
cargo +stable clippy --locked --jobs 2 -p exa-render-capture --all-targets --all-features -- -D warnings
cargo +stable test --locked --jobs 2 -p exa-render-capture -p exa-render-replay --all-targets --all-features -- --test-threads=1
cargo +stable tree --locked -p exa-server --edges normal
cargo +stable tree --locked -p exa-render-capture --edges normal
```

日志与 JSON 仅在进程成功退出时使用。原件三件的独立 SHA-256 与[服务端记录](server-cpu.md)相同。外部完整标识取自可信清单，拒绝前缀。换同路线实录时同时换目录与标识。新实录与固定实录各自独立核验，时钟、到达次序、发送量与修订可能变动。

## 固定流怎样计时

[实验代码](../../crates/render-capture/src/loopback.rs)按顺序写出 `loopback.json`。时间均为进程内 Instant 墙钟的纳秒表示，含抢占和计时开销，未测线程 CPU 周期。每轮新进程，首次与重复运行分列，没有清文件缓存或控制 CPU 睿频。下列区间有嵌套，不能全部相加。

1. `load_ns` 含 Dataset 读盘、摘要、轨迹与外部标识检查。`prepare_ns` 包住以下内存工作。每步独立计 `scene_ns`，用既有 Scene 逐步校验状态、编辑前后近远方块、库存修订、探索与覆盖。步骤 `end` 是累计消息数，允许零消息。对应 A2 的 end 是累计载荷字节。
2. 每个消息的 `source_ns` 从有界 A2 步差量读出一个对象。`encode_ns` 用生产相同的 rmp_serde::to_vec 和 exa_codec::frame::encode 重建帧，随后断言与对象原字节相同。`decode_ns` 在内存解前缀、复制一次载荷、校验长度并 from_slice，`apply_ns` 直接计 Receiver::apply。每步核对 State。它们与真实接收有不同的分配和缓存条件。
3. `server_ns` 创建一次服务端与证书。每个会话依次跑 raw 和 typed，各新建一条连接、一条服务端单向流。两种路径均用 [make_server_endpoint](../../crates/server/src/network/mod.rs)。生产 [connect_endpoint](../../crates/client/src/network_client.rs) 的 IPv4 客户端绑定通配地址，故两个诊断命令用[实验适配](../../crates/render-capture/src/diagnostic.rs)绑定 127.0.0.1:0，沿用 AWS-LC、TLS 1.3、单一证书根和 localhost 校验。固定流无登录或玩家身份，模拟的是服务端到客户端方向的完整有序字节，不执行实时调度、生成、客户端命令或原间隔等待。
4. `connect_ns` 至双端握手完成。`wall_ns` 从打开流前至接收完预期数据并确认 FIN。逐条两次 write_all，`raw_write_ns` 或 `typed_write_ns` 含可能的背压与调度，和接收重叠。raw 一次 read_exact 到预分配缓冲，计时外用 `raw_compare_ns` 检查全部前缀、内容、次序和长度。typed 内部逐条计生产 read_message（`read_ns`）、重编码比对（`compare_ns`）、应用（`received_apply_ns`），各步 `check_ns` 再核对状态与门槛。额外验证会使接收变慢。两遍都检查无尾字节，`join_ns` 是 FIN 后剩余的发送任务等待，含确认，`close_ns` 含关闭与两端 wait_idle。每条连接整体限 120 s，连接发起限 5 s，最后服务端 idle 限 10 s。
5. 对 messages 按 tick 或 kind 分组。载荷取 bytes 之和，帧字节再加每条 4 字节。帧 MiB/s = 帧字节 × 10⁹ ÷ 2²⁰ ÷ 同路径两次 wall_ns 之和。没有统计 UDP、QUIC、TLS 包头、ACK 和重传。吞吐不代表外网，握手、发送停顿和读等待均不能作为玩家 RTT。JSON 序列化和写文件由标准输出单列，不保证物理落盘。进程启动、结果目录和退出不计。

## 真实采集怎样计时

[diagnose](../../crates/render-capture/src/main.rs) 沿用 target_world、serve_endpoint、login、tour 与 finish。内存世界不配置保存路径。随机 UUID 只在本轮两次登录使用。保留 A2 三件，附加的 `live.json` 不参与摘要。带有界读门槛、2400 s 路线总超时、60 s 停服和 10 s 端点 idle 上限。超时不能抢占同步函数。

- `spans` 从建世界前计 start_ns，ns 为持续时间。tick 对应下一个检查点，末步之后的收尾用样本总数。connect 含客户端设置和握手，login_write 含开双向流。pace 是主动等待，command_write 是指令序列化和写出。各 wait 标签覆盖从进入等待到条件达成，内嵌同标签消息，不能再加逐条时间。checkpoint 包含状态、锁等待、按门槛核对权威近区与建立索引项。write_messages_index 含两件写出和索引编码，verify_write_capture 包含重建、Scene 核验与第三件写出。附加报告另计。
- `messages` 按读取顺序。read_ns 含等待服务端调度和生成、传输、生产解码与类别识别。record_ns 是另一次录制编码及限长，bytes 是本次录制增量。apply_ns 是 Receiver 应用。采集器在等待条件中直接读取，按步等待输入确认，另有日志、权威世界共用锁与检查开销。正式会话有独立读写、收件队列与宿主消费节奏。这里无宿主帧预算、网格或 GPU。离线 verify 的 CPU 网格仅用于正确性核验。
- 按 `live.json` 的 `spans` 复算时，每段结束取 `start_ns + ns`。以第 0 步第二个 `command_write` 结束为起点，分别截至第 1 步 `forest horizon` 和 `checkpoint` 的结束。两终点的间隔 dev 为 42.488 ms、release 为 4.098 ms，包含核对权威近区的成本。`index.json` 的 `elapsed_ms` 在创建索引项途中按毫秒截断。
- [D2c1](server-cpu.md) 单独测得无 QUIC 的森林冷交付 dev / release 中位 218.364 / 20.700 s，复用装配的重新交付约 9.70 s。该实验的调度、读取和世界状态不同。这里的重连只等近区，不以两个实验相减推算网络耗时，也不将任何一项折算为帧率或整机收益。

## 2026-12-21 本机实采

先跑一次 dev 全程，目录 `target/r10-a2-ba90288e-f34c-4d98-a5d9-d37fc5e4df7e`，标识 `sha256-438caf1f1b9e6457a2f0d2ac15013db2f19f473e0b37a8e1c0a65a512dd1590e`。共 12,992 条，录制 49,236,808 B，按相同编码加帧头为 49,288,776 B。第 0 步近区到齐时已有 105 个目标。第一条传送写完约 2.362 s，第 1 步在 220.135 s 收齐 81 根和 581 个目标，220.177 s 完成检查点核验。传送至收齐共 217.773 s，其中 forest horizon 等待循环占 215.783 s。第 2、3 步无消息，120 次飞行等待累计 3.906 s，落地仍齐全。第 130、131 步分别在 X=15 和 16 采掘，发出命令后等条件达成 405.731 / 141.019 ms。重连只要求近区，此时有 95 个目标，编辑仍在。正式[图形实测](godot-live-report.md)还需等上传、覆盖与 GI，不共用本步完成条件。

| 实采区间 | 条数 | 录制 B | 读等待含解码 ms | 录制 ms | 应用 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0 森林近区及之前 | 1,170 | 8,413,562 | 1,928.09 | 360.70 | 59.47 |
| 1 等完整远景 | 7,208 | 8,380,526 | 215,203.18 | 388.46 | 104.63 |
| 130 首击 | 75 | 425,829 | 383.87 | 19.35 | 2.42 |
| 131 次击 | 48 | 716,454 | 101.99 | 30.79 | 8.20 |
| 132 重连 | 589 | 4,498,854 | 1,398.39 | 192.70 | 28.96 |
| 全 133 步 | 12,992 | 49,236,808 | 230,747.27 | 2,154.43 | 474.09 |

全程逐消息读时间 p50 / p95 / p99 / 最大为 29.305 / 35.157 / 36.476 / 39.710 ms，最近秩。7,177 条 World3d 前的读取累计 210.850 s，其中包括等待下一次消息供给，不能归为 World3d 计算成本。最大一次应用为第 126 步 DistantView 的 9.470 ms。

建世界 627.75 ms，服务端设置 2.28 ms，首次及重连 connect 29.74 / 4.08 ms，两次登录写共 0.16 ms，9 次节流 5,263.27 ms，129 次命令写 4.23 ms，133 次检查点 582.02 ms。末步 240.113 s。两次客户端等关闭 134.44 / 89.18 ms，首次关闭后等待玩家移除 0.004 ms，停服 0.075 ms。写消息与索引 23.22 ms，核验与第三件 3,388.09 ms，写诊断含编码 35.86 ms。实采后把首次关闭说明从 done 恢复为 reconnect，保留已 idle 的连接句柄至路线作用域末，并将总超时和停服限时仅用于诊断，计时点未改。

### release 权威对照

最终代码另跑一次 `target/r10-a2-25151a16-62f8-4bc2-942b-b1efca424ba6`，标识 `sha256-72526ffa62f2830946a42dcad45ef3a69242c4a3d952b3d9a353621511c1817a`。6,967 条，录制 46,870,955 B，含前缀 46,898,823 B。出生世界 62.80 ms，首次及重连 connect 26.17 / 1.17 ms，指令写 0.94 ms，节流 5,258.56 ms。传送写完 1.684 s，近区索引记录 3.637 s，森林全量收齐 22.399 s，检查点核验完成 22.403 s，末步 43.370 s。全程 read / record / apply 为 37,680.78 / 129.48 / 70.97 ms，检查点 50.82 ms。逐条读取 p50 / p95 / p99 / 最大 0.016 / 33.591 / 34.605 / 37.216 ms。写前两件 17.83 ms，核验和第三件 160.50 ms，附加报告 1.38 ms。

两次实采与原件的 133 步名称、会话、编辑和覆盖要求逐步相同。森林时 dev 已探索列 92，比原件多 (4,4)，地形修订 779，release 与原件均为 91 列、修订 770。重连均为相同的 303 列。release 两次编辑等待 580.51 / 1,576.98 ms，次击期间读 174 条、2,801,380 B，dev 次击 48 条、716,454 B。两档各一轮，无法归因到单项，尤其不能从编辑耗时推断传输回归。两次实采和固定原件均通过 verify 133 步。

## 固定消息流实测

六个进程串行，每轮经过两次完整流传递，各为 13,764 条、载荷 50,534,871 B、帧 50,589,927 B。首会话 13,176 条、46,036,038 B 载荷，重连 588 条、4,498,833 B。两档各三轮均保留。D 是 dev，R 是 release。数字 1 为该档首轮，2、3 为重复进程。首轮前有构建或核验，不能视为系统冷缓存。下表时间均为 ms。

| 轮次 | load | prepare | 其中 Scene | 原始对象读取 | 编码 | 内存解码 | 内存应用 | 报告编码 / 写入 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| D1 | 45.43 | 11217.96 | 3338.07 | 2931.67 | 2356.86 | 2160.69 | 398.39 | 59.02 / 0.84 |
| D2 | 45.57 | 11199.96 | 3337.43 | 2923.48 | 2354.11 | 2156.01 | 396.63 | 56.33 / 0.84 |
| D3 | 45.57 | 11218.61 | 3349.48 | 2926.38 | 2356.81 | 2154.01 | 399.50 | 56.54 / 0.79 |
| R1 | 38.72 | 535.45 | 151.71 | 98.69 | 125.96 | 106.83 | 46.54 | 2.89 / 0.77 |
| R2 | 39.33 | 533.78 | 152.58 | 98.52 | 124.86 | 105.93 | 46.31 | 2.91 / 0.85 |
| R3 | 37.88 | 532.05 | 150.81 | 99.38 | 124.33 | 105.35 | 46.38 | 2.82 / 0.76 |

| 轮次 | raw 墙钟 | raw MiB/s | typed 墙钟 | typed MiB/s | 写累计 raw / typed | typed 读 | typed 比对 | typed 应用 | typed 步核验 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| D1 | 547.68 | 88.09 | 5057.55 | 9.54 | 532.75 / 4820.78 | 2277.28 | 2347.88 | 401.64 | 27.42 |
| D2 | 662.07 | 72.87 | 5030.85 | 9.59 | 649.86 / 4791.06 | 2252.30 | 2347.97 | 402.50 | 24.59 |
| D3 | 628.37 | 76.78 | 5001.24 | 9.65 | 619.07 / 4765.09 | 2247.95 | 2327.57 | 397.98 | 24.42 |
| R1 | 265.33 | 181.84 | 319.31 | 151.09 | 264.51 / 306.03 | 143.20 | 119.81 | 52.42 | 1.71 |
| R2 | 241.70 | 199.61 | 322.41 | 149.64 | 241.01 / 309.45 | 145.30 | 120.90 | 52.15 | 1.82 |
| R3 | 225.28 | 214.16 | 316.69 | 152.35 | 222.10 / 303.91 | 141.48 | 117.22 | 53.97 | 1.81 |

- 服务端创建 1.26–1.84 ms。每进程首条 raw 连接 dev 29.17–31.44 ms、release 26.25–26.86 ms，第二会话 raw 4.25–5.20 / 1.31–1.44 ms。typed 在 raw 后建链，两会话建链分别为 dev 4.21–4.31 / 4.32–6.64 ms，release 1.51–1.68 / 1.14–1.31 ms。连接各自关闭 79.16–82.05 ms。raw 两会话比对共 3.61–5.74 ms。R3 首会话 FIN 后还等发送任务 26.65 ms，其余各次均低于 0.1 ms。该异常保留在 join_ns，未计入接收吞吐。
- typed 写 p99 三轮范围 dev 15.976–16.149 ms、release 0.941–0.961 ms，最大 27.877 / 7.257 ms。dev 三轮应用最大均在第 128 步 DistantView，9.429–9.484 ms，release 均在第 132 步 Welcome3d，4.263–5.626 ms。发送接收重叠，无法把某条 write 的停顿归因到同一条消息。
- 以两档第 2 轮为例，1,733 条 DistantTile 共 34,984,480 B，编码 1676.07 / 85.54 ms，内存解码 1510.51 / 74.05 ms，内存应用 243.49 / 30.93 ms。3,146 条 Chunk3d 共 12,944,122 B，相应为 622.62 / 33.71、564.31 / 25.16、73.59 / 6.48 ms。仅 12 条 DistantView 共 216 B，内存应用 54.53 / 3.96 ms。消息字节不足以预测应用尖峰。

## 证据与复算

本树 `target/r10-d2c2-0aed80e1-f090-4710-8ac9-41447672581b/` 留有 debug1–3、release1–3、alternate、diagnose、diagnose-release、verify、reject 各日志、校验和、依赖树、测试与 Clippy 日志。以各日志首行定位原始 JSON。下面列出 target 内的固定流目录，文件均为 loopback.json。

| 轮次 | 目录 |
| --- | --- |
| D1 | r10-d2c2-3f548c98-138e-4edf-bea0-e9b4a97e6bf3 |
| D2 | r10-d2c2-af9432a7-b0c6-4be6-b62f-4e6206eef13b |
| D3 | r10-d2c2-e50f7219-56eb-48b8-9041-875f9af1ab01 |
| R1 | r10-d2c2-a6820dc5-7b89-44ca-975d-ada399da1fdd |
| R2 | r10-d2c2-55cfb440-c20d-4bde-8e04-0c98d77a6804 |
| R3 | r10-d2c2-1e1aac8c-b033-4d23-824a-39e8de9de13e |
| 同路线另一份实录 | r10-d2c2-2bfb8a62-52f1-411a-9bed-35f259e6799a |

另用 release 对 `target/r10-a2-f953a5d6-709e-42dd-bc04-f134b08d90f0` 与 `sha256-19636eb16fa4d7ab7f951c7b00306bb39df2d25b172420f08813a1efa782e44b` 跑 loopback。133 步、13,533 条、49,250,004 B 载荷通过，单独保留。复算逐步比较上述七轮的消息累计数、会话和对应 A2 累计字节，另核对两份 live.json 每步录制长度。可按如下方式直接读任一原始结果。

```powershell
$logs = 'target/r10-d2c2-0aed80e1-f090-4710-8ac9-41447672581b'
$dir = Get-Content "$logs/release2.log" -TotalCount 1
$r = Get-Content "$dir/loopback.json" -Raw | ConvertFrom-Json
$r.transfers
$r.messages | Group-Object kind | ForEach-Object {
    $m = $_.Group
    [pscustomobject]@{
        kind = $_.Name
        count = $m.Count
        payload = ($m | Measure-Object bytes -Sum).Sum
        encode_ms = ($m | Measure-Object encode_ns -Sum).Sum / 1e6
        apply_p99_ms = ($m.received_apply_ns | Sort-Object)[[math]::Ceiling(0.99 * $m.Count)-1] / 1e6
    }
}
```

固定原件改错标识末位，CLI 返回非零。单元测试覆盖拆分对象、空步、越界、前缀、截断、尾字节、错序和错证书。初次证书负例期望 UnknownIssuer，实际 TLS 拒绝原因为 BadSignature，改为断言对端证书无效并在同一服务端用正确证书成功连接、关闭。首次 capture 与 replay 测试合计 30 项通过，1 项依赖本地 Godot 导出的 gallery 测试按原标记忽略。依赖树确认独立服务端无实验包或 wgpu，捕获包无 wgpu。未改正式会话，未测正式会话消费、图形、外网或 WASM。

复核时使用既有 A3 导出物补跑，31 项全部通过，含错证书拒绝与画廊兼容性检查。日志在 `target/r10-d2c2-review-cdbcb3bf/tests.log`。没有重新启动 Godot。

```powershell
$env:EXA_CAPTURE = (Resolve-Path $a2).Path
$env:EXA_GALLERY = (Resolve-Path 'target/r10-a3-efcbd127-aed3-40e6-8ca2-169211736bca/run1').Path
cargo +stable test --locked --jobs 2 -p exa-render-capture -p exa-render-replay --all-targets --all-features -- --include-ignored --test-threads=1
```
