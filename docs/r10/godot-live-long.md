# R10-D2b3b1 · R6 实时森林、飞行与跨区块采掘

> 本文记录旧版 Godot 工程实验，复跑命令适用于当时的源码树。当前桌面入口和验证步骤见[原生回归](acceptance.md#原生回归)。

**三次独立长程中，一次发生 Vulkan 设备丢失，随后无回读采样和一次 capture 重试通过。** 采样轮森林 281.348 秒首覆盖，281.356 秒全就绪，四次跨界后从松键到全就绪 0.868 秒。首次故障仍未归因，不能据两次成功断言稳定。

## 复跑

先按[短程说明](godot-live.md#在-windows-复跑)准备 Godot 4.7.2 Mono、已导入的正式工作树、匹配的 debug DLL 和 GODOT_BIN。独占 Cargo 与 GPU，在仓库根目录运行 PowerShell 7。每次仅允许下列固定入口启动一个 Godot。发现隔离失败、设备丢失或复位迹象即停并保留原件，不直接运行脚本。启动器在本树 target 下创建 r10-live-ID，保留失败目录，禁止复用。换用同路线新包时，更新路径和从外部取得的完整指纹，勿从待查目录自取期望值。

```powershell
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$env:CARGO_TARGET_DIR="$PWD\target"
$env:RUSTC_WRAPPER=''
$env:EXA_R10_ADAPTER='AMD Radeon RX 7900 XTX'
$env:EXA_LONG_PACKAGE=(Resolve-Path 'target/r10-b2-7fd24d1c/run1').Path
$env:EXA_LONG_SHA='ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
cargo +stable build --locked --jobs 2 -p exa-render-capture --example live_world
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
$pair='target/debug/examples/replay_pair.exe'
$c=[guid]::NewGuid().ToString('N')
$s=[guid]::NewGuid().ToString('N')
& $pair --live $env:EXA_LONG_PACKAGE $env:EXA_LONG_SHA $c --long capture
& $pair --live $env:EXA_LONG_PACKAGE $env:EXA_LONG_SHA $s --long no-readback --sample
$env:EXA_LONG_RUN=(Resolve-Path "target/r10-live-$s").Path
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair long_recorded -- --ignored --nocapture
```

- 长程 profile 为 `r10-live-r6-long-v1`。可去掉性能轮末尾的 `--sample`，用新 ID 跑无采样的无回读进程。capture 禁止采样。省略 `--long` 仍是短程 v1，短程无回读必须采样。长程冷加载等待上限 1800 秒，游戏总计时器 2400 秒，独立 Windows Job 看门狗 2520 秒。短程 210/240 秒及其他模式时限不变。
- [启动器](../../crates/render-wgpu/examples/replay_pair/live.rs) 通过 Package::open_expected 核验[完整 B2 包](../../crates/render-scene/README.md)，再校验 A2 机位、负向飞行、编辑与重开意图，写入独立 route.json，SHA-256 传给游戏。完整包绑定本轮所有离线步骤，sites、motion 和 steps 保留原时钟、位置和方向作为参照。实窗不读离线网格。双靶仍由原 live_world 准备并在 Job 退出后核对身份、归档、背包和两段体素。
- [原生启动](../../crates/render-wgpu/examples/replay_pair/native.rs) 继续使用独立非输入桌面、固定命令和环境白名单。NO_FOCUS、虚拟操作、EXA 路径、窗口 PID、动态回环 UDP 端口、关闭和重启均沿用[短程约束](godot-live.md#数据隔离和核账)。每轮检查 launch.json 的 passed、退出码、设备、桌面、窗口、DLL 和包摘要、before.json、after.json、audit.json、out/result.json。带采样时还要求 resources.json v2 的 available。long_recorded 可只读重算观察值和负例，不替代启动时的隔离和停服核账。
- [实窗驱动](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_live.gd) 走正式主场景、单人沙盒、/fly on 与 /tp。保留自动 _process、30 Hz 模拟、120 FPS 上限、关闭 VSync、Forward+、MSAA4、生产 SDFGI 的等待和补光、植被、实体、天气和 HUD。保留 Dummy 声音驱动。全部性能数据包含同进程权威服、QUIC、客户端和记录器。

## 观测口径

[长程脚本](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_live_tour.gd) 在 forest 眼高机位等待全就绪，再观察 12 秒。从 takeoff 姿态连续按虚拟 left 和 sprint，已处理远景中心越过四个负 X 边界后松开，等待实际停点全就绪并观察 3 秒。mountain、cave、castle、gallery 逐站等待近区、保护圈和 GI 恢复，各保留约 1 秒。随后回到原双靶，复用两击、保存、重开及退出。B2 的 aerial 眼高 163 m 超过 128 m 世界上界，只作离线参照。gallery 仅访同坐标，A3 的 24 台设备不在此沙盒。重开在新会话重新 /fly 和 /tp 到原靶确认，不要求复现 B2 重连过程中的下落坐标。

1. out/result.json 的 events.time 在进程单调时钟两次读取之间记录 Unix 微秒。站点起点是传送调用前事件的 before_us，着陆用松键后 release，终点取对应观测事件 after_us，包含本次检查耗时。arrived 表示客户端收到传送结果后第一次在后绘观察到 body 达到目标，near 表示 392 段装载、上传且 7×7 列完整、无待办。body 是包含预测与未确认输入重放的位置，position 是插值位置，eye 和 rotation 是实际相机。未暴露原始逐 tick 权威坐标。服务端远景计划中心、epoch、地形与物品修订和存档时钟可独立核对，不能将 B2 的 authority_tick 当作本次时钟。离线路线逐次等输入确认，实时飞行由生产循环提交输入。
2. guard 在处理后的中心、generation、epoch 与当前桥接状态一致时检查 9×9 细级保护圈。约每 100 ms 在后绘检查一次，受帧停顿影响。每次探测的单调时刻 probe_us 记在下一行，0 表示没有探测。相邻实测间隔提供持续状态的观测误差范围，另计证据生成和事件开销。coverage 是首次通过实际集合复核的 81 根覆盖。full 另等全部目标当前有效、队列清空、无回退及 GI 恢复。两项可能落在同一帧。hold 要求在线、视角、GI、天气、HUD，森林必须有植被批次。全载驻留期间不允许换 epoch、新上传、版本变化或覆盖回退。
3. [集合快照](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_live_cut.gd) 仅在里程碑、跨界与全就绪候选写 out/cuts.jsonl。sections 只计桥接仍有该段、已上传且无待办的段。near_visible 和 near_hidden 是实际近区节点。nodes 每行依次为 x、步幅、z、来源修订、网格修订、顶点数、树中可见。wanted 每行是键、桥接来源与网格修订、显示缓存来源与网格修订，缺项为 −1。零顶点完成结果也须交接。脚本合并四个齐全子区，[CPU 复核](../../crates/render-wgpu/examples/replay_pair/live_cut.rs) 独立重建负坐标下的 9×9 个 512 m 根和分层目标计划，核对对齐、归属、父子互斥、粗级避让保护圈、近远互斥。只给完整 8 段列和实际选中网格计面积，每根 1024 列，合计 82944 列。检查范围覆盖玩家四向至少 2048 m。覆盖不代表每个像素都有地形，也不保证粗化地形保真。里程碑之外不逐帧遍历全部集合。
4. out/frames.jsonl 每行一帧，frame 从 1 连续，pre_us 在绘制前，post_us 为后绘通知，draw 为引擎计数。calls、primitives 为后绘读出的可见视口统计。near 是生产调度器统计，jobs 每个三元组为已取结果的排队、工作和完成后等待微秒。upload_us 包含主线程地形预算路径，dirty、geometry、mesh、nodes、equipment、select、sync、far 的 _us 分别对应脏区、取几何、建网格、节点、设备刷新、近区调度、远景交接和远景上传。far_inner_us 已包含在外层耗时中。非 ready 行可能保留上次统计。todo、queued、in_flight 来自最近一次生产轮询，polled_ms 给出时刻。stale、discarded、expired 是分会话累计值。observe_us 为绘制前基础观测开销，prev_write_us 含上一帧后绘统计、序列化及定期刷新，probe_cost_us 含上一帧集合快照和写盘。未涵盖全部回调、判定和最终写盘成本。
5. 仅 capture 读 PNG 和双靶实际网格。无回读不截图、不取表面数组、不强制同步。后绘通知不是 GPU 完成或物理呈现时间。双靶事件时延沿用[短程计时语义](godot-live.md#计时语义)。

## D2b3b2 接入

[长程多进程复测与 CPU 复算](godot-live-report.md)记录历史 S0、后续 N1、N2、S1 的分阶段结果、采样空窗与重算命令。

按上面的无回读命令串行启动独立进程，每次使用全新 ID。分别保留有、无采样组和失败目录，固定适配器、DLL、包、画质及脚本版本，记录运行顺序。先逐轮核验，再按 phase 和事件边界分段。主间隔使用同一段内相邻 pre_us 之差，另算 pre 到 post 及 post 到次帧 pre。分别报告进程数、有效帧间隔数、驻留时长、最近秩 p50/p95/p99、最大值与尖峰帧号。每次传送、跨界、重连和双靶两击逐事件列出。冷加载、未满、驻留和清理分开。进程采样用[对时约定](process-sampling.md#d1b-对时约定)及 startup、events、finished 锚点，在各段仅计完整落入的相邻有效采样区间，记录覆盖时间与缺口。不要把进程采样分派给单帧或单一子系统。

## 首轮与故障记录

本机使用工作树 7d953900 加本步改动，B2 几何 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`，route.json 摘要 `754e0766a6038576e21b801c41177b5e36323f70fe68a0582274a2bd333f01df`。所有实录留在本树 target，未提交。

### 首次 capture 失败

`target/r10-live-a4553724928e4942b339a9897ee9b02f` 的 launch.json 为 passed=false，首次回环端口 61969。窗口进程抵达洞穴后，engine.log 在 command_queue_execute_and_present 报 Vulkan device was lost，vkGetDeviceFaultInfoEXT 返回 −4，signal 4，启动程序退出 3221225501（0xc000001d）。最后的 BLIT_PASS 和 UI_PASS 线索不能确定根因。Windows 应用程序日志 05:30:03 的 .NET Runtime 1026 记录 Godot 同一异常码。05:29:50 至 05:30:20 的 System 查询无匹配事件，不能据此排除设备或驱动问题。未调整驱动、TDR、渲染后端、画质或系统设置。

只用完整行诊断。out/frames.jsonl 最后完整帧 37246，cave_near，body (328.5,14,327.5)，epoch 8，已载入 368 段、上传 99 段，GI 仍在等待，末行截断，诊断读取跳过末尾 168 字节，14 份完整集合均与对应帧复算一致。森林第 33992 帧首次检出 81 根、581 个当前目标，驻留至第 35434 帧。跨界四次时根数为 79、81、79、81。松键后第 35972 帧已覆盖且只有 562 个当前目标，第 36019 帧全部就绪。山地第 37017 帧只有 70 根。逐张查看 forest、landing、mountain，分别可见近处树冠与远处粗级色块、飞行停点下方林地、明亮雪坡和树木，三图均有飞行 HUD。缺失后续站点、双靶、关服读档和最终时钟锚点，**整轮失败**，不用于性能统计。

```powershell
$env:EXA_LONG_FAILED=(Resolve-Path 'target/r10-live-a4553724928e4942b339a9897ee9b02f').Path
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair interrupted_cuts -- --ignored --nocapture
```

### 独立 no-readback --sample 通过

`target/r10-live-d31d0b260bb64f5a867e1687581131df`，窗口 PID 29036，端口 52677、64643，40263 帧，两次单人会话 generation 2、5，保存累计 10013 tick，支撑、两段与两块木板均通过核账。resources.json v2 有 4729 点，窗口发现前 4 点，4725 个速率区间，4480 个活动区间，间隔中位 75.537 ms，最大 127.066 ms，采样工作累计 2480.483 ms。whole_process_coverage=false。窗口和启动程序均退出 0，显卡状态 OK、错误码 0，System 和 Application 未查到该时段复位事件。仅据此允许一次新的 capture。

下表单位为秒。每行自该次传送计时，飞行恢复从松键计。根和当前目标取驻留末尾的集合，非 81/581 的站点仅验证近区、保护圈和呈现。每次远传均实见 GI 等待、补光 36 帧和恢复，连续飞行过程中 GI 保持开启。

| 站点 | 落点 | 近区 | 保护圈 | 首覆盖 | 全就绪 | 完整根 / 当前目标 | 植被批次 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 森林 | 0.169 | 2.944 | 3.924 | 281.348 | 281.356 | 81 / 581 | 223 |
| 飞行恢复 | — | 0.538 | 0.552 | 0.564 | 0.868 | 81 / 581 | 215 |
| 山地 | 0.220 | 3.294 | 4.279 | 未等 | 未等 | 70 / 338 | 102 |
| 洞穴 | 0.189 | 3.209 | 4.177 | 未等 | 未等 | 70 / 281 | 257 |
| 城堡 | 0.202 | 3.110 | 5.483 | 未等 | 未等 | 69 / 417 | 226 |
| 画廊坐标 | 0.073 | 2.354 | 3.263 | 未等 | 未等 | 70 / 416 | 0 |

森林第 33786 帧生产计数首次显示 81 根，第 33798 帧两份独立集合检查均满足全就绪，时间差包含审核，不能当作真实后台完成间隔。该站相邻探测最大间隔 348.598 ms，飞行恢复 108.831 ms。森林驻留 1442 帧、约 12 秒，实见 407 个选中远景键和 49 个完整近区列。该轮快照未见零顶点远景，零顶点纳入门槛由合成 CPU 测试覆盖。

飞行持续 3.988 秒，四次已处理中心从 −12 依次到 −13、−14、−15、−16，epoch 3 至 6，对应帧 35263、35415、35566、35717 的 body.x 约为 −193.60、−209.56、−225.52、−241.48 m，根覆盖 79、81、79、81。476 帧中 235 帧生产计数不足 81 根，284 帧近区计数齐且无待办。远景上传 106 次，远景工作线程 discarded 从 11 到 11，显示层 stale、回退和过期均为 0。第 35784 帧恢复期集合已覆盖，当前目标只有 564，至 35821 帧才全就绪。实际停点眼位 (−241.48,54.58,0.5)，B2 为 (−241.90,54.58,0.5)。后续传送至画廊坐标时 discarded 累计 16。没有据此推断未抽查帧无重叠或无缝。

按 events 帧号左开右闭取行，再取段内相邻 pre_us 差，最近秩，单位 ms。森林止于 forest 事件，不含紧接着为 takeoff 改向的额外一帧。结果仅为单个无回读采样进程，含检测器开销。

| 区间 | 间隔数 | p50 | p95 | p99 | 最大 | 最大终点帧 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| forest_tp → forest_full | 33649 | 8.330 | 8.619 | 9.440 | 291.831 | 1729 |
| forest_full → forest | 1441 | 8.337 | 8.516 | 9.258 | 10.456 | 34287 |
| takeoff → release | 475 | 8.330 | 10.397 | 14.379 | 18.232 | 35263 |
| release → landing_full | 103 | 8.332 | 9.843 | 10.440 | 25.141 | 35785 |
| landing_full → landing | 361 | 8.318 | 8.515 | 9.442 | 10.113 | 35999 |

observe_us 中位 47 µs，非零 prev_write_us 中位 74 µs，18 个非零 probe_cost_us 中位 11.484 ms、最大 19.254 ms。**第 1729 行 prev_write_us 为 289.552 ms**，与冷加载最大间隔重合。该段含后绘统计读取、序列化、写盘与可能的线程调度等待，不能将整个尖峰归为游戏或磁盘。原始数据不扣减这些时间。不同轮次不宜直接相减解释为纯 GPU 或服务端成本。

两击从输入返回到首次权威观察及入账分别为 46.588、42.004 ms，到两段替换为 1328.293、48.611 ms，到合格后绘为 **2100.056、49.679 ms**。对应[短程两轮](godot-live.md)合格后绘为 2105.204/24.634、2195.897/17.298 ms。长程首击的第 39008、39009 帧 pre 到 post 分别为 1277.006 和 771.763 ms，次击第 39054、39055 帧为 0.883 和 1.068 ms。双靶前、左、右、重开视点仅 68、69、69、0 根，重开到 resident 约 7.189 秒。长程首击同样有约两秒等待，次击本轮较长，样本不足以判定变化原因。

按[短程首击的复核方法](godot-live.md#首击长帧复核)，所有宿主锚点的时钟偏移交集宽 245 µs。第 39008 帧内完整落入 16 个采样区间（零基终点 4537–4552），第 39009 帧内为 9 个（4554–4562）。进程 3D 引擎计数覆盖分别为 1206.8419、677.7692 ms，忙时增量都为零。同期进程 CPU 平均占用 3.74、3.50 核。次击对应两帧无完整区间。计数只描述区间内的活动，不能据此区分客户端和同进程服务端，或认定驱动、编译或特定渲染阶段是根因。

### 唯一一次 capture 重试通过

`target/r10-live-8421e7cfa1424866a195594cf90d9942`，窗口 PID 37520，端口 54551、63095，40310 帧，累计 10119 tick。两次进程退出码均为 0，重试前后设备查询均为 OK。森林落点、近区、保护圈、首覆盖、全就绪分别在 0.167、2.959、3.929、279.883、279.895 秒观察到，最大相邻探测间隔 403.498 ms。飞行松键后 0.575 秒覆盖，0.958 秒全就绪。山地、洞穴、城堡、画廊坐标分别仅 70、70、69、70 根。双靶从输入返回到合格后绘 1772.256、116.368 ms。正确性轮包含读回和保存，未用于性能统计。

十张 1280×800 PNG 均经解码和逐张目视复核。forest 有清晰近树、草叶和远处成片色块，landing 俯视林冠，mountain 雪坡较亮，cave 正对暗石墙、准星有石块提示，castle 门内较暗，可见角色和家具，gallery 高处看到林地与山脊，没有画廊设备。before、left、right、reopen 依次显示两块木板、右侧一块、仅石台、重开仍为石台。快捷栏从空到 1、2、2。接缝实物三角形、原身份和停服读档核账通过。前三个双靶视点均 70 根，reopen 为 0 根，石台背后的地形明显截断。

## 检查与限制

```powershell
cargo +stable fmt --check -p exa-render-capture -p exa-render-wgpu
cargo +stable clippy --locked --jobs 2 -p exa-render-capture -p exa-render-wgpu --all-features --all-targets -- -D warnings
cargo +stable test --locked --jobs 2 -p exa-render-capture -p exa-render-wgpu --all-features --all-targets
cargo +stable tree --locked -p exa-server -e normal
git diff --check
```

本机检查日志在 `target/r10-d2b3b1-00b2d816276d`。两包 99 项通过、4 项默认忽略。按[短程方法](godot-live.md#在-windows-复跑)用原 capture 和两份原 sample 分别跑 recorded_rejections。长程两个成功目录分别跑 long_recorded，失败目录单独跑 interrupted_cuts。未补跑无关的 A3 导出测试。额外 CPU 负例用 64 个零作为外部指纹，按预期拒绝（wrong-sha.log）。初次只读诊断使用相对路径，Cargo 测试工作目录不同导致找不到文件，改为 Resolve-Path 后通过。实窗后补强了 CPU 侧重连意图、补光阶段、集合时序和采样间隔核验，两轮成功原件均已由最终代码重新读取，新增 fill_frames 见 sample-long_recorded.log 和 retry-long_recorded.log，未改原件。sample-stats.log 记录分段抽查，sample-check.jsonl、retry-check.jsonl 留存设备状态与事件筛查。

严格 Clippy、格式、链接和新文件空白检查通过，UID 唯一，导出预设仍排除 tests/*，独立服务端 normal 依赖无实验包、Godot 或 wgpu。发生设备丢失后仅按有限授权运行以上一次无回读和一次 capture，未额外启动短程、公共或固定质量窗口，旧短程回归限 CPU 实录。无采样长程仅验证参数与共用审核路径。未做多轮统计、专项成本归因、性能优化、导出或其他 GPU 验收。
