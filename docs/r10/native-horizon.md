# R10 M10a 联机远景与离屏深度

[测试入口](../../native-renderer/src/gpu/horizon.rs)通过虚拟控制器启动独立的本机单人沙盒，接收真实 QUIC 地形流，调用生产网格调度、上传和绘制。使用默认种子、新身份、72° 垂直视场角和 1280×800 目标。测试通知控制器两次菜单呈现，通过聊天命令接口发出飞行和传送请求。没有运行菜单或文本输入界面。

## 复跑

在仓库根目录的独立 PowerShell 会话中串行执行。先按[设备检查](terrain-buffer-benchmark.md#口径与复跑)载入其中的 `Test-ReplayState` 函数定义。确认无其他构建、游戏或图形任务，系统可用内存至少 4 GiB，本树所在盘可用至少 6 GiB。先完成预编译，再开新目录独占 GPU 和本机回环。

```powershell
$ErrorActionPreference = 'Stop'
$env:CARGO_TARGET_DIR = (Resolve-Path -LiteralPath target).Path
$env:RUSTC_WRAPPER = ''
$env:CARGO_NET_OFFLINE = 'true'
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
$test = 'gpu::horizon::streamed_horizon'
$cmd = '+stable','test','--offline','--locked','--jobs','2','-p','exa-native-renderer','--release','--all-features','--lib',$test
cargo @cmd --no-run
if ($LASTEXITCODE) { throw 'Build failed' }
$d = (New-Item -ItemType Directory -Path (Join-Path $env:CARGO_TARGET_DIR ('m10a-' + [guid]::NewGuid()))).FullName
$env:EXA_M10A_DIR = $env:TEMP = $env:TMP = $d
$since = (Get-Item $d).CreationTime.AddMinutes(-1)
Test-ReplayState pre
try {
    cargo @cmd -- --ignored --exact --test-threads=1 --nocapture > "$d/stdout.log" 2> "$d/stderr.log"
    if ($LASTEXITCODE -or !(Select-String -Path "$d/stdout.log" -SimpleMatch 'test result: ok. 1 passed; 0 failed; 0 ignored;')) {
        throw 'Expected one successful trial'
    }
} finally {
    Test-ReplayState post
}
```

运行期间另按测试程序路径和 PID 采样本地 UDP。退出后核对进程、端点及两把空锁，确认可同时独占打开 `horizon/world.bin.lock` 和 `horizon/client.uuid.lock`。显卡、驱动、进程、系统事件或隔离异常即停。失败保留整目录，另轮使用新目录。不要复用世界、身份或证书。

## 判据

- [覆盖复算](../../native-renderer/src/gpu/horizon/coverage.rs)从中心列按欧氏除法构造 9×9 个边长 512 m 的根。遍历可见票据，包括空网格。排除父子重叠、近区与远景重叠、重复段及侵入 9×9 列保护圈的粗网格。达到保护圈且无回退段时，核对 49 列各八段、根内列面积及完整根数。森林全覆盖另需 581 个目标全部收到并上传，过期数为零，队列排空。
- `frames.jsonl` 记录有覆盖报告的更新。每次至多尝试两次上传，最多安装一件远景，检查原始缓存、票据、后台任务、顶点和回退上限。等待时按约 8 ms 间隔更新，有安装便提交，只有指定机位绘图。
- [配对回读](../../native-renderer/src/gpu/horizon/images.rs)固定相机及同一批驻留数据，测试专用开关只跳过远景绘制。核实体、水面、实拍材质调用与视锥剔除数。`views.txt` 依次列出名称、实体调用、水面调用、剔除数、视锥内远景表面数、眼位和角度。每张 PNG 配 4,096,000 字节小端 f32 反向深度。
- 逐像素要求两次深度均在 [0,1] 且加入远景后不减。仅取深度增加的像素，以像素中心相对画面中心的偏移除以焦距得到 u、v，向右、向上为正。轴距为 0.05 m 除以深度值，乘以 √(1+u²+v²) 得视线距离，乘以 hypot(u, cos(pitch)−v sin(pitch)) 得水平距离。水面不写深度。高空机位要求水平超过 1536 m 且视距不超过 2048 m 的像素、视距至少 2048 m 的像素各超过 100。
- [穿越](../../native-renderer/src/gpu/horizon/motion.rs)首击仅捕获，以虚拟 A 和左 Ctrl 西移 60 次，逐次回读。随后传送到荒漠，再连续切换森林、荒漠、森林，间隔至少 620 ms，每次要求坐标和远景代次实际变化。两次停服都核对清空和解锁。重开保留身份，必须换来源、落地并退出飞行。

## 2026-12-22 实测

RX 7900 XTX，Vulkan，驱动 32.0.31036.5004，Release。证据在本树 `target/m10a-horizon-1797895027609`。首轮 `04-run` 错把会话内飞行高度当作重开位置，等待超时。按[重开基线](r6-baseline.md)修正为落地并添加反例。`06-run` 单项通过，用时 55.90 秒。以下是各阶段达到各自条件时的快照，未等满的阶段不能计作全覆盖。

| 阶段 | 等待秒 | 完整根 / 81 | 覆盖列 / 82,944 | 上传 / 目标 | 过期 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 森林 | 20.196 | 81 | 82,944 | 581 / 581 | 0 |
| 西移松键后 | 0.962 | 80 | 82,941 | 558 / 581 | 77 |
| 荒漠 | 3.509 | 68 | 73,537 | 333 / 581 | 150 |
| 连续传送结束后 | 2.874 | 70 | 73,711 | 572 / 581 | 30 |
| 重开落地 | 3.037 | 0 | 81 | 66 / 581 | 106 |

各行均达到近区 392 段和保护圈 81 列。森林驻留统计为 652 节点、2,385,912 顶点。西移约 49.56 m，流代次从 2 到 6，途中近区最少 193 段为当前版本，最少覆盖 82,923 列。60 次采样跨度约 16.58 秒，包含同步读回和 PNG 写盘，客户端每步传入时差封顶 0.1 秒。此处不衡量交互帧率。

| 机位 | RGB 改变 | 深度增加 | 其中视距 ≥128 m | 外带 | 视距 ≥2048 m | 最远视距 m |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 森林眼高 54.58 | 287,818 | 287,818 | 137,220 | 0 | 0 | 1,250.03 |
| 森林上空 163 | 503,245 | 503,245 | 503,245 | 12,616 | 4,172 | 2,987.18 |
| 荒漠眼高 89.58 | 184,649 | 184,649 | 127,602 | 987 | 235 | 2,543.92 |
| 重开后复用森林机位 | 48,784 | 48,784 | 0 | 0 | 0 | 102.37 |

外带指上文的 1536 m 水平和 2048 m 视距组合。高空为诊断相机。重开时角色落地 Y≈43.002，实际眼高 44.582 另存 `landing.png`。69 对文件名、尺寸及深度长度已核，两轮森林和高空主图及深度各自哈希一致。实看高空天际线有薄片状轮廓，远近树冠与材质切换明显。仍需核实几何接缝、植被、全局光照、天气及连续实窗表现。像素距离、根覆盖与旧脚本的视锥内顶点数是三种不同指标。

进程采样 405 次，两次会话结束后无残留端点或进程，双锁释放。UDP 仅核本地采样。格式及严格 Clippy 通过，默认库 57 项通过、2 项忽略，全特性全目标 84 项通过、16 项忽略，另跑覆盖测试 11 项通过。完整 346 件清单 `evidence.csv` 的 SHA256 为 `26209DD5036640FCF4000463DF2F12FC910D66D384803203F0A26402C7571188`。

## 增量交接复验

M10b 在相同视图内只重算受影响的 512 m 根。对照[覆盖与交接矩阵](test-matrix.md)，[显示缓存测试](../../render-replay/tests/coverage.rs)覆盖父子到达组合、满槽替换、原始数据淘汰、等量卸载、回退容量及期限。[局部与全量对照](../../render-replay/src/coverage/selection/incremental.rs)从相同的旧活动集合重算每步选择，检查负坐标、跨四根编辑、折返及第四子到达时的切换。仍需扫描驻留表，对外接口保留完整快照。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-render-replay --release --test coverage streamed_forest_publishes_each_ticket_once_without_losing_area -- --exact --test-threads=1 --nocapture
```

上面的 CPU 样例逐次增加森林的 581 块，穿插 392 个近段，统计 `sync` 和 `complete` 调用累计时间，排除快照克隆、网格构建和绘制。旧版一次为 67.30、48.83 ms，改后两次为 15.99、24.04 ms 和 15.48、23.78 ms。时间只作观察，不作通过条件。

重跑上文离屏路线，56.88 秒通过。森林首次根齐 21.525 秒，全部收敛 21.529 秒，森林阶段 `Renderer::update` 的 p95 从 650 变为 449 µs，两轮各一次超过 2 ms。完整覆盖等待时间增加，异步到包、驻留数量与更新次数均有差异，未做稳定加速推断。森林、高空、重开对照组和落地机位的 PNG、深度逐件哈希与 M10a 相同。荒漠仅近区图一致，两次完整根均为 68 个，但覆盖列从 73,537 到 73,545，远景表面从 63 到 65，开启远景的颜色和深度有差异。西移帧按各自实时时序检查。

本树 `target/m10b-incremental-1797895795955` 包含 CPU 日志、`05-run` 和逐图摘要，184 项 `evidence.csv` 的 SHA256 为 `53576005ACCD7FA01E626DEBF14A6A0FA0AAA4D1AF170E1E6A920351DE53313B`。格式、严格 Clippy、回放库及其集成测试 25 项、客户端地形 15 项、渲染库 84 项、配对启动器 122 项通过。GPU 专项以外未运行忽略项。
