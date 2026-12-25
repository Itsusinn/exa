# R10 M10a 联机远景与离屏深度

[测试入口](../../crates/native-renderer/src/gpu/horizon.rs)通过虚拟控制器启动独立的本机单人沙盒，接收真实 QUIC 地形流，调用生产网格调度、上传和绘制。使用默认种子、新身份、72° 垂直视场角和 1280×800 目标。测试通知控制器两次菜单呈现，通过聊天命令接口发出飞行和传送请求。没有运行菜单或文本输入界面。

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

- [覆盖复算](../../crates/native-renderer/src/terrain/coverage.rs)从中心列按欧氏除法构造 9×9 个边长 512 m 的根。遍历可见票据，包括空网格。排除父子重叠、近区与远景重叠、重复段及侵入 9×9 列保护圈的粗网格。达到保护圈且无回退段时，核对 49 列各八段、根内列面积及完整根数。森林全覆盖另需 581 个目标全部收到并上传，过期数为零，队列排空。
- `frames.jsonl` 记录有覆盖报告的更新。每次至多尝试两次上传，最多安装一件远景，检查原始缓存、票据、后台任务、顶点和回退上限。等待时按约 8 ms 间隔更新，有安装便提交，只有指定机位绘图。
- [配对回读](../../crates/native-renderer/src/gpu/horizon/images.rs)固定相机及同一批驻留数据，测试专用开关只跳过远景绘制。核实体、水面、实拍材质调用与视锥剔除数。`views.txt` 依次列出名称、实体调用、水面调用、剔除数、视锥内远景表面数、眼位和角度。每张 PNG 配 4,096,000 字节小端 f32 反向深度。
- 逐像素要求两次深度均在 [0,1] 且加入远景后不减。仅取深度增加的像素，以像素中心相对画面中心的偏移除以焦距得到 u、v，向右、向上为正。轴距为 0.05 m 除以深度值，乘以 √(1+u²+v²) 得视线距离，乘以 hypot(u, cos(pitch)−v sin(pitch)) 得水平距离。水面不写深度。高空机位要求水平超过 1536 m 且视距不超过 2048 m 的像素、视距至少 2048 m 的像素各超过 100。
- [穿越](../../crates/native-renderer/src/gpu/horizon/motion.rs)首击仅捕获，以虚拟 A 和左 Ctrl 西移 60 次，逐次回读。随后传送到荒漠，再连续切换森林、荒漠、森林，间隔至少 620 ms，每次要求坐标和远景代次实际变化。两次停服都核对清空和解锁。重开保留身份，必须换来源、落地并退出飞行。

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

M10b 在相同视图内只重算受影响的 512 m 根。对照[覆盖与交接矩阵](test-matrix.md)，[显示缓存测试](../../crates/render-replay/tests/coverage.rs)覆盖父子到达组合、满槽替换、原始数据淘汰、等量卸载、回退容量及期限。[局部与全量对照](../../crates/render-replay/src/coverage/selection/incremental.rs)从相同的旧活动集合重算每步选择，检查负坐标、跨四根编辑、折返及第四子到达时的切换。仍需扫描驻留表，对外接口保留完整快照。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-render-replay --release --test coverage streamed_forest_publishes_each_ticket_once_without_losing_area -- --exact --test-threads=1 --nocapture
```

上面的 CPU 样例逐次增加森林的 581 块，穿插 392 个近段，统计 `sync` 和 `complete` 调用累计时间，排除快照克隆、网格构建和绘制。旧版一次为 67.30、48.83 ms，改后两次为 15.99、24.04 ms 和 15.48、23.78 ms。时间只作观察，不作通过条件。

重跑上文离屏路线，56.88 秒通过。森林首次根齐 21.525 秒，全部收敛 21.529 秒，森林阶段 `Renderer::update` 的 p95 从 650 变为 449 µs，两轮各一次超过 2 ms。完整覆盖等待时间增加，异步到包、驻留数量与更新次数均有差异，未做稳定加速推断。森林、高空、重开对照组和落地机位的 PNG、深度逐件哈希与 M10a 相同。荒漠仅近区图一致，两次完整根均为 68 个，但覆盖列从 73,537 到 73,545，远景表面从 63 到 65，开启远景的颜色和深度有差异。西移帧按各自实时时序检查。

本树 `target/m10b-incremental-1797895795955` 包含 CPU 日志、`05-run` 和逐图摘要，184 项 `evidence.csv` 的 SHA256 为 `53576005ACCD7FA01E626DEBF14A6A0FA0AAA4D1AF170E1E6A920351DE53313B`。格式、严格 Clippy、回放库及其集成测试 25 项、客户端地形 15 项、渲染库 84 项、配对启动器 122 项通过。GPU 专项以外未运行忽略项。

## 地形大气对照

M10c 在[地形着色器](../../crates/native-renderer/src/gpu/terrain.wgsl)与[实拍材质](../../crates/native-renderer/src/gpu/material/light.wgsl)中接入 [R7 远景参数](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/world_lighting.gd)。线性颜色按视线距离混合，实体和水各按自身位置采样。两档均把从起点到 1950 m 的归一化距离限在 [0,1]，求平滑阶跃，再取幂并乘最大不透明度。

| 模式 | 起点 | 幂 | 最大不透明度 | 混合目标 |
| --- | ---: | ---: | ---: | --- |
| 默认分层 | 52 m | 0.58 | 0.68 | 74% 对应视线天空与 26% 日间雾色 |
| 关闭 V9 | 320 m | 2 | 1 | 对应视线天空 |

没有修改地形请求、深度、透明度或物理范围。沉浸效果仍受限于固定日光与现有天空。暂未在角色、设备、物品或离线漫游中加入此效果。默认分层下远处轮廓更淡，仍能辨认粗层树冠的薄片状边缘。这里没有验证局部体积雾、曝光、ACES、四倍多重采样或日夜动态天气。

仍用上文精确命令。森林、上空与荒漠各保留无雾及追加 `-layered`、`-standard` 的两套图，每套都含关闭远景绘制的 `-near` 图。西移、落地取默认分层，重开固定森林机位保留无雾。共 81 对 PNG 和深度。逐图对照使用**同一轮**的无雾基准以固定覆盖。对有实体深度的像素，预留 1 cm 边界检查起点以内 RGB 不变。高空下半幅按[独立参考](../../crates/native-renderer/src/gpu/horizon/images/haze.rs)从未饱和的无雾颜色反推线性值，用日间地平线色近似下视天空。每档、每个采样带至少 101 点，要求至少 90% 样本三通道绝对误差均小于 0.016。透明水面和太阳光晕可能产生差异。

| 机位 | 分层起点内不变 | 分层改变 | 标准起点内不变 | 标准改变 |
| --- | ---: | ---: | ---: | ---: |
| 森林 | 414,087 | 307,672 | 674,971 | 25,894 |
| 上空 | 0 | 503,245 | 195,432 | 166,330 |
| 荒漠 | 422,664 | 230,101 | 617,504 | 34,749 |

2026-12-22 同机 Release 实测 57.22 秒通过。森林 20.461 秒达到完整覆盖。两种设置在 600 至不足 1200 m 的 84,161 个样本和至少 1950 m 的 4,858 个样本均满足误差要求。12 组同机位有雾和无雾的深度逐字节一致。森林和上空的无雾 PNG 与深度仍同 M10a。两包严格 Clippy、格式、桌面普通 Release 检查通过，全目标全特性渲染库及集成测试 86 过 16 忽略，桌面 182 过 44 忽略。证据 `target/m10c-atmosphere-1797896094107` 中的 `02-run`，201 项 `evidence.csv` 的 SHA256 为 `B28753C9D18E9BF393D45602F476302C315D95D44FB09B23E04A4D8A58A0A598`。

按[实窗生存路线](native-world.md)另跑 Debug 单人测试 `61aa99c2ec79490babd493bd8ba5159c`，非输入桌面 1045 帧、39 批、15.376 秒，窗口进程与游戏进程相符，两次停服，端点已释放。人工核对六张回读，水边、背包、身体、制作、聊天及重开后第九格绷带可辨。该窗口路线只验证正常进入、交互和重开，未等待森林全覆盖。证据在本树 `target/r10-native-<ID>` 及相邻日志，45 项 `verified-sha256.csv` 清单 SHA256 为 `9FC69625CD64908E0CCD87D05E6DB15ADC4C3A16F248AEC9684DA135D0998052`。

## 远景实窗

[专用驱动](../../crates/native-desktop/src/check/horizon.rs)只在 `window-check` 下编译。沿用[单人生存实窗](native-world.md#复跑)的独占时段、隔离目录、构建绑定、非输入桌面、虚拟输入、前后资源和驱动守卫、窗口 PID 与 UDP 端点核对。每轮都要新建 ID。仅作以下改动。

1. [构建两项程序](native-window.md#复跑)时都显式用 `--offline`，并在构建 `exa` 的命令中增加 `--config profile.dev.package.exa-server.opt-level=3`。这只优化本机服包，属于混合优化的 Debug 验收构建。不要用它估算 Release 帧率。
2. 把单人生存实窗运行段中的 `native-world` 全部换成 `native-horizon`，包括参数和报告名。客户端只接受独占环境标记 `EXA_R10_NATIVE_HORIZON=1`，无位置参数。内层限时 210 秒，外层 Job 限时 240 秒。任一故障立即保留现场，不自动重跑。
3. [启动器](../../crates/render-wgpu/examples/replay_pair/desktop/horizon.rs)重读事件，检查输入顺序、菜单动作、聊天栏与命令、传送后的权威位置与远景世代、截图前后帧、五图 RGBA 摘要、两次停服以及重开身份。磁盘核对 v29 清单、同代五档头、玩家身份字节和最终双锁，未独立解码全部存档。

从首页选择单人沙盒，等首个精细保护圈就绪后首击捕获视角。通过聊天框输入 `/fly on`、`/tp -191.5 53 0.5`。按住 A 和左 Ctrl 向西跨列，释放后等待相机和权威位置一致。再到荒漠 `/tp 192.5 88 16.5`，接着在两处之间连续传送，依次到森林、荒漠和森林。原路返回菜单后以同一身份重开，飞行状态清除，落地高度约 43.002 m。每幅图都要有实际远景实体绘制、近区 392 段、81 列精细保护圈、零回退段。仅首张图须完整覆盖和清空待办。折返时向北偏西取景，以区别首次向北偏东的读数。

实窗和后守卫通过后，在同一会话用刚才的标识做只读复核。要求 5 张解码图逐一匹配原帧的 RGBA 摘要，拒绝 20 组错配。另在内存内逐项篡改覆盖、姿态、事件和停服证据。摘要只检查绑定关系，仍须逐图观察遮挡、细节和远景过渡。

```powershell
$env:EXA_R10_HORIZON_ID = $id
try {
    cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::horizon::tests::review_captured_horizon -- --ignored --exact --test-threads=1 --nocapture
    if ($LASTEXITCODE) { throw 'Horizon evidence review failed' }
} finally {
    Remove-Item Env:EXA_R10_HORIZON_ID
}
```

### 实窗记录

2026-12-22，同机 RX 7900 XTX Vulkan，1280×800，每点 1.25 像素，视野 72°。第 4 轮 `90d6fe7a47b74eb8a1509653fcf2a030`，6370 帧、75 批输入、61.558 秒。游戏和窗口 PID 同为 25480，启动器与游戏退出码均为零。两次停服，最终双锁可独占，前后守卫正常，按进程采样的 UDP 端点退出后归零。采样有间隙，不能证明远端地址。

| 截图 | 帧 | 远景世代 | 完整根 | 已覆盖列 | 已上传目标 / 所需 | 远景不透明绘制次数 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| forest.png | 4549 | 2 | 81 | 82,944 | 581 / 581 | 107 |
| west.png | 4656 | 3 | 79 | 82,934 | 551 / 581 | 99 |
| desert.png | 5195 | 4 | 68 | 73,546 | 322 / 581 | 63 |
| return.png | 5709 | 7 | 70 | 73,641 | 572 / 581 | 97 |
| landing.png | 6352 | 新会话 1 | 0 | 82 | 47 / 581 | 10 |

从森林传送发出帧到首次 81 根齐全并收敛为 35.034 秒（第 4548 帧）。记录的只是该次运行，含客户端更新和服务端异步生成。重开落地时只有近处树冠和保护圈，尚无完整根。前三张能辨认林地、跨列后的树冠、荒漠点的积雪与沙地交界。折返图朝西北能见山坡，重开飞行标签消失。远处仍有薄片状树冠，雪面亮部缺少层次。实窗保留 HUD 与手部，不含高空诊断、无雾对照或硬件扫描输出验证。几何距离、覆盖独立复算及同机位差分见上文。

前三轮原件按失败保留。第一轮在绘制消耗字形后才查命令，改在布局时收集。第二轮两张森林图同机位同像素，改为折返转向。第三轮审核少计两次暂停键，现分别验证时序。第四轮启动器通过后，最初的只读复核因 Windows 分隔符混用而失败，改用分级拼接后复核同一份实录，20 组错配和 9 项事件篡改均拒绝。此后驱动与审核只调整了错误消息和测试，该次记录属于 v1，按当时构建复核。

证据 `target/r10-native-<标识>` 及相邻日志、构建回执，44 项 `verified-sha256.csv` 摘要 `2F892BCAC04C3FC9F751473AB6B02B34720B680284D5492CCD4A489477719039`。三包格式、严格 Clippy 和桌面普通 Release 检查通过，桌面、渲染、启动器示例分组非忽略测试分别 182、86、125 项通过。离线与复核日志在 `target/m10d-window-1797896497808`，33 项 `evidence.csv` 摘要 `6DF420CDAA66F317EE6B0BBFB5881ADF945D299A0393BE46D2092A5C98A0BD66`。

## 实窗植被检查

本轮驱动和启动器使用 `exa-native-horizon-v2`。每帧额外记录 [植被实例](native-vegetation.md)的待上传批数、本帧上传数、驻留批数、实例总数、达到限制标志、绘制次数及提交实例数。菜单首页要求无驻留和等待，五张照片的预约及回读均须有实际绘制，且上传队列与本帧上传量为零。旧版实录缺这些字段。

`c53fe928c3db43b5b29ff5dda1206cea` 使用同一型号显卡、虚拟输入和本机单人沙盒。共 6404 帧、75 批输入、62.934 秒。全程上传 2996 批，单帧最高 6 批，待上传峰值 43 批，未触及总容量限制。两次停服，游戏与窗口 PID 均为 32772，启动器和游戏正常退出，双锁可独占，采样端点退出后清零。

| 图 | 帧 | 完整根 | 驻留批数 | 实例 | 绘制次数 | 提交实例 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| forest | 4587 | 81 | 223 | 5909 | 103 | 2756 |
| west | 4698 | 79 | 215 | 6495 | 109 | 3526 |
| desert | 5225 | 68 | 114 | 1326 | 54 | 614 |
| return | 5734 | 70 | 223 | 5909 | 107 | 3908 |
| landing | 6384 | 0 | 246 | 6651 | 126 | 4157 |

首次森林传送后约 35.39 秒达到 81 根。逐图观察可见跨列前后的树冠细叶、雪沙交界的松针与干草，折返恢复同量实例。重开后近处枝叶已出现，远山仍在加载。细小几何边缘有锯齿。复核拒绝 20 组摘要错配和 13 项事件改写，含伪造待上传、绘制、提交和上传数。此项不独立判别每个实例的像素，离屏深度对照见植被检查。

实录相邻日志 `verified-sha256.csv` 共 44 项，摘要 `69649780D54B97BADC9F22AF6ECD5B12349153404CEF221B02FD245A80673480`。桌面 182 项和启动器示例 125 项通过，复核及离线日志位于 `target/m10j-foliage-window-1797900285834`。

## 近区光照与远景切换

此前复跑使用 `exa-native-horizon-v3`，保留植被与地形审核，新增[光照状态复算](../../crates/render-wgpu/examples/replay_pair/desktop/horizon/lighting.rs)。以玩家预测位置、世代与来源核对[间接光](../../crates/native-renderer/README.md#近区体素间接光)的历史。载入等待期间不沿用异地历史，首次启用必须上传目的地全部 392 段。相邻帧移动不足 16 米且仍在同一世界时保留已启动的历史。预约和回读时必须完成 36 帧渐入、本帧零上传，四层阴影中最外层须有地形和植被投影。高档使用 4× MSAA 和每层 1536×1536 的阴影图。

`target/r10-native-2aad758a992648818d34b544b33f599f` 在 RX 7900 XTX Vulkan 上运行 65.517 秒，5506 帧、75 批、两次停服，游戏与窗口 PID 均为 15752。进程退出后无残留端点。每次重新启用的帧号为 323、895、4271、4790、5446，均上传 392 段。快速连续传送经过的未就绪地点无需启动光照。

| 图 | 呈现帧 | 连续光照帧 | 地形投影批次，由近到远 | 植被投影批次，由近到远 |
| --- | ---: | ---: | --- | --- |
| forest | 3691 | 2797 | 30 / 70 / 151 / 192 | 95 / 183 / 223 / 223 |
| west | 3795 | 2901 | 32 / 69 / 154 / 188 | 102 / 189 / 211 / 211 |
| desert | 4308 | 38 | 33 / 87 / 203 / 277 | 43 / 96 / 114 / 114 |
| return | 4827 | 38 | 30 / 70 / 151 / 192 | 95 / 183 / 223 / 223 |
| landing | 5484 | 39 | 35 / 80 / 156 / 185 | 115 / 211 / 246 / 246 |

逐图可见树冠下的阴影、雪沙交界的亮面、落地点叶片在方块上的投影。远处树冠轮廓仍较粗，重开图远山尚未就绪。回读无法验证显示器扫描或将最终像素单独归因于间接光。相邻日志的 44 项清单摘要为 `FB759F5C62CBB87FC17201DD079B5528C0FADE3BC881551D017CF1326A953B08`。只读审核拒绝 20 组错图和 18 项事件篡改。首次审核日志沿用旧数字 13，改用实际计数后复核同一实录，清单未变。桌面 182 项、启动器示例 126 项通过，证据见 `target/m10y-light-window-1797904663662`。

## 屏幕空间光照回归

当前驱动与启动器使用 `exa-native-horizon-v4`。旧版实录缺少两项记录。高档从 [Draws](../../crates/native-renderer/src/gpu.rs) 读取 `terrain.lighting.contacts` 与 `terrain.lighting.reflections`。每个世界帧都要执行[接触遮蔽](native-quality.md#屏幕空间环境遮蔽)和[反射追踪](native-quality.md#屏幕空间反射)，进入、首页和停止阶段两者都为假。计数能证明绘制路径被编码，某个像素是否接受了遮挡或射线命中由离屏对照单独检查。

沿用上文的隔离构建和非输入桌面守卫。使用 `c3711395` 的渲染器和本次驱动，RX 7900 XTX Vulkan，1280×800。保留两次停服和清理检查。本地日志见 `target/m11k-window-1797909529624` 与各自的 `target/r10-native-<ID>` 及相邻的 `.logs/verified-sha256.csv`。启动器与客户端的 SHA256 各自在两轮间相同。桌面 CPU 184 项、启动器示例 126 项通过。

- 远景 `d4ced0a971ea4f148321695effc533a8`，68.066 秒、5632 帧、75 批。5252 个世界帧均执行两项绘制，另外 309 个进入帧、23 个首页帧和 48 个停止帧都未执行。图片逐张复核，雪坡很亮，粗层树冠仍呈阶梯状，重开时落地点附近叶片和地面阴影可见。独立实录审核通过五图，拒绝 20 种替图及 20 项事件篡改，包含关掉任一光照步骤。
- 工业 `b82a3c2a712f45038937afffc66fdf89`，28.138 秒、1059 帧、101 批。独立实录审核通过 12 张原图，拒绝 132 种替图。受阻和可建预览分别为红色和绿色。近看原图能读出空罐液量、体积和绝压，提示条在仪表下方，暂停、设置和重开仍可辨。此模式沿用原有工业字段。两次实窗均未测显示器输出或运动中的连续反射。

## 远景缓存重建与停服复读

[原生回环](../../crates/native-renderer/src/terrain/recovery.rs)用本机单人沙盒、真实 TLS/QUIC、虚拟控制器和生产网格调度，在 CPU 内存保存提交内容。复用上文离屏路线的覆盖复算，空网格也参与。使用全新正十进制 i64，构建目录固定在本树，独占本机回环。第一条精确命中且仅一项通过、两次停服及双锁检查完成后才运行第二条。保留失败目录，不复用编号。

```bash
export EXA_TERRAIN_RUN=$(date +%s%N)
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --lib terrain::recovery::streamed_rebuild -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::live::tests::horizon::audit_rebuilt_world -- --ignored --exact --nocapture --test-threads=1
```

森林达到完整覆盖后保存可见网格副本，清空全部驻留资源。在近区和远景都只完成部分重建时再次清空。两次均通过弱引用检查原缓冲已释放。第二次重置后拒绝首笔非空上传，检查错误传回且没有装入失败缓冲，再等同一会话和流代次完全恢复。正常停服重登后要求新来源、原身份、飞行关闭、原森林列落地。两次恢复都逐项比较可见键、顶点的 14 个 u32、实体与水面分界、植被锚点。

Linux 复测编号 `1798102246050924511`，两项各一过。每次完整覆盖均为 392 段近区、581 个远景目标、81 个完整根、82,944 列。可见集合含空网格共 799 项、2,224,236 个顶点。两次重置释放 800 和 34 个非空 CPU 缓冲，前者含隐藏的驻留资源。下表等待时间从各阶段开始轮询算起，重建行从注入失败后起算。更新耗时只计 `Terrain::update` 与内存复制，排除网络轮询、覆盖复算、记录与约 8 ms 的主动等待。

| 阶段 | 耗时，秒 | 更新次数 | 更新 P50 / P95 / 最大，µs |
| --- | ---: | ---: | ---: |
| 传送至森林 | 20.192 | 2242 | 104.459 / 525.836 / 1478.758 |
| 同一会话重建 | 11.831 | 1308 | 170.729 / 373.597 / 681.285 |
| 停服后重登 | 18.606 | 2085 | 94.699 / 342.467 / 678.395 |

[独立读档](../../crates/server/src/voxel/live/tests/horizon.rs)从同一种子另建内存世界，仅生成出生点和森林各 7×7 列。停服档恰有 98 列、784 段，逐格一致，未多存远景预览。核对落地角色、空背包、身份和两把锁。逐帧记录见 `target/r10-terrain-1798102246050924511/frames.csv`，日志在 `target/linux-r10/rebuild-1798102246050924511` 和 `terrain-audit-1798102246050924511-4TlLDYj9`，审计前后目录和文件清单一致。首轮 `1798102042140325916` 未注入错误。两轮均未触发真实设备丢失，未计 GPU、呈现或显存回收。

## 自然出生与补给

[原生回环](../../crates/native-renderer/src/terrain/recovery/spawn.rs)覆盖 [R7 自然出生](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/natural_spawn.gd) 的联网状态和近景网格。沿用上节的独占、失败保留和停服复核顺序，每轮换新号。

```bash
export EXA_TERRAIN_RUN=$(date +%s%N)
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --lib terrain::recovery::spawn::natural_spawn -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::live::tests::horizon::audit_natural_spawn -- --ignored --exact --nocapture --test-threads=1
```

Linux 首轮 `1798131096951935256` 错读离线物品数组，已保留。改从联网地面物品视图核对后，`1798131268406105167` 两项各一过。角色落在 (35.5, 25.002, 28.5)，虚拟左键捕获后前进 12 步，每步按 G，首步跳跃。权威高度峰值 26.33 米，水平移动 1.68 米，输入确认至 12。飞至出生点偏移 (12, 25, 24) 米处，执行 `/spawn`，随后停服重登。两次返回均核对全部 392 段近景顶点、材质分界和植被锚点。身份不变，重开换来源，地面无补给，背包保留一份。

停服审计从种子 12345 重建两个 7×7 邻域，合计 63 列、504 段逐格相同，核对落脚面、箱子和角色背包。两锁均可独占，审计前后清单、长度、时间与散列相同。证据在 `target/linux-r10/spawn-1798131268406105167` 及对应的 `target/r10-terrain-1798131268406105167/frames.csv`。本项只等近区完成，地面和俯瞰的 GPU 截图仍待实测。 原缓存重建与独立复读也已用新号 `1798131331718750598` 复验通过。

## 生态与洞穴流送

[原生路线](../../crates/native-renderer/src/terrain/recovery/ecology.rs) 固定使用 [R7 生态测试](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/ecology.gd) 的种子 12345 和八个坐标，来自 [服务端生成测试](../../crates/server/src/voxel/ecology.rs)。重建站点的日志和清单在 `target/linux-r10/sites-1798131448190870647`。沿用上节独占和新号要求，首项精确通过并确认停服、双锁释放后，才用同号执行第二项。

```bash
export EXA_TERRAIN_RUN=$(date +%s%N)
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --lib terrain::recovery::ecology::biome_streaming -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::live::tests::horizon::audit_biomes -- --ignored --exact --nocapture --test-threads=1
```

Linux `1798131495999610924` 回环 40.21 秒。草原、森林、针叶林、荒漠、湿地、雪地、冻湖和洞穴每站至少再更新 75 次。每次最多尝试两次上传。到站后从当前世界同步重算 392 段，对比驻留网格全部打包顶点、固体与水面分界以及植被锚点，覆盖 15 种生态方块和水。另核湖面结冰、洞穴 3×3×4 净空及上下岩层。原身份重开，飞行关闭，洞穴位置、392 段数据和网格复核通过。

独立停服读档 6.64 秒，按出生点和八站的邻域并集逐格核对 357 列、2856 段，保留出生补给、空背包。前后清单一致。日志在 `target/linux-r10/ecology-1798131495999610924`。本项验证控制器和 CPU 数据，未验八个视角的 GPU 输出。

## 村庄与城堡

[原生路线](../../crates/native-renderer/src/terrain/recovery/structures.rs) 采用 [R7 建筑测试](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/structures.gd) 和 [原生成器](../../crates/server/src/voxel/structures.rs) 的四处坐标。站点清单散列见 `target/linux-r10/sites-1798131448190870647/sha256`。沿用上节独占和新号要求，首项精确通过并确认停服、双锁释放后，才用同号执行第二项。

```bash
export EXA_TERRAIN_RUN=$(date +%s%N)
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --lib terrain::recovery::structures::settlements -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::live::tests::horizon::audit_settlements -- --ignored --exact --nocapture --test-threads=1
```

Linux `1798131662863355078` 回环 41.56 秒。沿正负 X 的城堡和村庄依次检查 392 段近景、中心段非空实体网格，使用虚拟鼠标和 E 瞄准并打开城堡工具箱，读取一件带实例的撬棍。在负 X 村庄用左键拆墙，核对物品类型与数量、重开后墙洞和背包。在正 X 村庄通过原生物品栏的快速转移逐次拿走三个物品栈，再次重开确认空箱、原工具身份和耐久 15。两次均核身份、会话更换和停服清理。

独立复读 6.23 秒。按种子和八处邻域还原 331 列，独立应用一格拆墙和三次取物，核对全部 2648 段、27 个容器及完整背包。清单与散列前后一致。日志在 `target/linux-r10/structures-1798131662863355078`。未测 egui 点击命中、GPU 截图与窗口时序。

## 负坐标步行跨区

对应 R7 `5f33eebc` 的 [streaming.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/streaming.gd) 第 17–73 行。旧入口仍能从原 multiplayer 测试取得 `STREAMING_TEST_SAVE`。下面的[新入口](../../crates/client/tests/multiplayer.rs)复用同一条跑道和 QUIC 登入流程，在向东越过 80 米、向西越过 −35 米并断开后保存两份独立归档，重连复核，再交给[原生控制器](../../crates/native-renderer/src/terrain/recovery/streaming.rs)。每轮新建目录，失败保留，三项依次精确命中一项且退出码为零才能继续。

```bash
export CARGO_TARGET_DIR="$PWD/target/linux-r10"
export EXA_TERRAIN_RUN=$(date +%s%N)
cargo +stable test --release --offline --locked --jobs 2 -p exa-client --test multiplayer prepare_negative_streaming -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --lib terrain::recovery::streaming::negative_streaming -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::live::tests::horizon::audit_negative_streaming -- --ignored --exact --nocapture --test-threads=1
```

Linux `1798137401026837744` 在种子 12345、世界 v29 上用虚拟左键取得控制，再按 A 走到相邻负列。输入确认至 108，权威 X 从 −35.060 到 −50.180 米，缓存始终不超过 392 段。越界前、回退期结束后、重登后分别核对 X 原点 0 和 −112 米两条边各 56 段的客户端与渲染缓存，含空段。三次重算全部近景网格。停服释放资源及双锁，重登保留原身份、更换会话来源。

[独立审计](../../crates/server/src/voxel/live/tests/horizon.rs)只对这项夹具接受固定身份。在原有 98 列上重建新增的 7 列，核对全部 840 段、地面物品、容器和背包。审计前后各文件散列一致。证据在 `target/linux-r10/streaming-1798137401026837744`，基准清单 SHA-256 为 `6841a73285d09c2ad408dd59cd998edd38d8a1f06ac12699feafc7c57a0cc0c0`。接手前仅留编译日志的 `1798137118318004787` 不计通过，首轮 `1798137193677113475` 只抽查一对边缘段。这里使用 CPU 缓冲，尚缺该视角的 GPU 截图与实窗验收。

## Linux 联网地形回读

[离屏专项](../../crates/native-renderer/src/gpu/horizon/sites.rs)使用真实 Vulkan 硬件，按完整名称选择，拒绝软件适配器。独占回环与测试显卡，关闭窗口显示环境变量，不操作桌面输入。以下示例适用本机 RADV 集显，需让动态加载器找到 Vulkan 并按本机情况调整设备地址和名称。原有 RX 7900 XTX 参照测试仍按原名称和独显类型筛选。每次在本树 target 新建目录，检查设备与驱动并保留日志，丢失或复位立即停止。

```bash
unset DISPLAY WAYLAND_DISPLAY
export CARGO_TARGET_DIR="$PWD/target/linux-r10"
export EXA_R10_ADAPTER='AMD Ryzen 9 7900X 12-Core Processor (RADV RAPHAEL_MENDOCINO)'
export DRI_PRIME='pci-0000_12_00_0!'
export EXA_M3C_DIR=$(mktemp -d "$CARGO_TARGET_DIR/demo-XXXXXXXX")
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --features gpu --test offscreen live_demo -- --exact --ignored --test-threads=1 --nocapture
export EXA_SITE_DIR=$(mktemp -d "$CARGO_TARGET_DIR/survey-XXXXXXXX")
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --features gpu --lib gpu::horizon::sites::survey_views -- --exact --ignored --test-threads=1 --nocapture
```

对应 R7 `5f33eebc` 的 [natural_spawn.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/natural_spawn.gd) 第 44–67 行、[structures.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/structures.gd) 第 123–142 行、[ecology.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/ecology.gd) 第 57–70 行。原生端沿用[相同坐标](../../crates/native-renderer/src/terrain/sites.rs)与角度。两处出生视角、四处聚落、八处生态及重开洞穴按 1280×800、纵向 72°、单采样、照片材质回读。每张使用 64×40 个像素中心射线，在已知区逐格查找首个不透明方块，跳过水面、家具命中、未知格和部分擦边样本。比较反向深度，绝对误差小于 0.000002。每张至少 200 个命中、16 种颜色。未检验整个桌面光照、动态植被、UI、人物或远处全部像素。

Linux，Rust stable 1.100.1，Mesa 26.3.2，PCI 12:00.0。实录均在 `target/linux-r10` 下。

- `vulkan-1798137452938826760` 的 [live_demo](../../crates/native-renderer/tests/offscreen.rs) 从部分网格到 128 段。横竖视图中央射线先命中墙，转身后命中地面。断开释放 128 段，空场深度覆盖为零。
- `vulkan-1798137745156082750` 在湿地第 4116 帧因近景当前段降到 389 而中止。权威位置与地形数据未丢，3 段排队重建。改为停留期逐帧核位置和 392 段地形，拍摄前另等 392 段当前网格、81 列细层与零回退。
- `vulkan-1798137837525155664` 精确一项通过，92.10 秒。17 张 PNG 和 17 份深度文件散列复核通过，逐图查看缩图。16 个视图共 29,252 处方块深度一致，另有一张仅近区对照。洞穴飞行与落地相差 0.002 米，分别核深度。日志、逐帧记录、相机和图像见 `sites.log`、`survey/frames.jsonl`、`survey/views.txt` 与 `survey/`。
- 东城堡截图时周边细层已就绪，远处仍截断。再等 21.96 秒，581 项上传完成、81 根与 82,944 列全部覆盖。固定相机与驻留集开关远景，415,516 个像素的深度增加，16 个命中至少 2048 米，最远约 2306 米。其他站只要求周边就绪。部分加载图仍可见空白和粗层台阶，不能据此判定连续移动画质、完整远景时延或帧率通过。

## 方块编辑与遮蔽

[编辑专项](../../crates/native-renderer/src/gpu/horizon/editing.rs)对照 R7 `5f33eebc` 的 [editing.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/editing.gd) 第 27–104 行。使用上一节的 Vulkan 硬件、虚拟输入和隔离设置。全新编号，第一项精确通过并退出、双锁释放后再读档。

```bash
export EXA_TERRAIN_RUN=$(date +%s%N)
export EXA_SITE_DIR="$PWD/target/r10-terrain-$EXA_TERRAIN_RUN"
mkdir "$EXA_SITE_DIR"
cargo +stable test --release --offline --locked --jobs 2 -p exa-native-renderer --features gpu --lib gpu::horizon::editing::edit_and_reopen -- --exact --ignored --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::live::tests::horizon::audit_editing -- --exact --ignored --test-threads=1 --nocapture
```

Linux 集显 `1798138255035048086`，两项各一过。第一击只捕获，随后采掘 (36, 24, 28)，核对首格物品定义、名称和数量，瞄准下方支撑面放回，再次采掘。对同一视角的 160×160 中央区域，两次采掘各改变 25,440 处深度，放回后深度与初始值逐位相同，重开后与第一次采掘相同。编辑段三次更换 GPU 缓冲，(48, 0, 48) 保留原缓冲。V7 复用同一采样器，在 41760 秒、步进 0.13 秒时读取目标格中心的暴露值，依次为 0、1、0、1、1。打开背包前再次瞄准支撑面，背包状态下的右击没有发出放置请求，九个服务端 tick 后地形和库存不变。

[停服复读](../../crates/server/src/voxel/live/tests/horizon.rs)按种子 12345 重建出生区，只移除一格，验证 49 列 392 段、原位置、仅一个方块的背包、所有容器及地面物品。日志和前后散列见 `target/linux-r10/vulkan-1798138255035048086`，五组图与深度在相应 `editing/`。直接设置控制器的背包状态，未验证 egui 指针路由、双人抢放或 Windows 实窗。初轮 `1798138075860273139` 和显式检查固定远段的 `1798138138044662655` 均保留。
