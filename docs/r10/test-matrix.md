# 原生客户端验收记录

[原生 Rust + wgpu 桌面程序](../../crates/native-desktop/README.md)的验收分为本机回环、渲染回读、实窗和独立包。复跑命令见[分层验收](acceptance.md)。

## 当前回归分工

默认串行执行 `just check`、`just test`、`just scripts-test`。默认测试包含桌面逻辑和真实回环 QUIC。下表主测负责枚举边界，补充层只验证跨模块连接。标有“专项”的用例需要另行运行，历史实测记录不代表本次通过。

| 核心行为 | 主测位置（相对 crates/） | 补充验证与条件 |
| --- | --- | --- |
| 30 Hz、碰撞、负坐标、未知空间阻挡 | simulation、server/src/voxel | client-core/src/voxel 验证已知范围与预测 |
| 丧尸调度、感知、行走、攻击与局部碰撞 | server/src/voxel 下的 npcs、acoustics、navigation、pedestrians | client/tests/multiplayer 的 exploration 检查两个客户端看到的追击与调查结果。聚落生成与重开在 server/src/voxel/population 复核 |
| 服务端权威、入队才预测、确认后重放、断线清理 | client-core/src、client/src/session | client/tests/multiplayer 真实 QUIC，含 TLS 与重连；server/src/network 保留慢客户端和流送边界 |
| 协议 37、登录顺序、分页原子发布、1 MiB 上限 | protocol/src/frontier、client-core/src/voxel/online | codec 验帧，client/tests/frontier_ground 验传输，不复刻旧消息枚举 |
| 世界 v29、工业 v8、原子提交、坏档与混版拒绝、备份 | server/src/voxel/regions、server/src/archive_io、server/src/industry_data.rs | 使用隔离副本重开，保留版本错误和原件未改写断言 |
| 地形流送、编辑保护、工具实例、制作原子性、死亡与继任 | server/src/voxel、server/tests | native-client 验回执与状态清理，native-ui 验交互和中文投影 |
| 物料与能量守恒、铺管事务 | process、server/src/voxel/industry | client/tests/industry 验双端竞争和回执，专项存档复核使用同一轮编号 |
| 首击捕获、失焦清键、UI 互斥、过期事件 | native-client/src、native-desktop/src/ui | 专项实窗只用虚拟输入验证事件分发、呈现和退出 |
| 远景缓存、视图变更、网格取消与交付 | server/src/voxel/distant、client-core/src/distant、client/src/distant | [双端 QUIC](../../crates/client/tests/distant/stream.rs)让观察者保留待上传网格，另一人挖掘后检查旧结果丢弃、新结果交付、折返和重连。完整覆盖与重建另跑[原生专项](native-horizon.md#远景缓存重建与停服复读) |
| 近远交接、负坐标接缝、几何与碰撞 | native-renderer、render-scene | render-capture 与 render-replay 验当前采集和重放，render-wgpu 专项验 Vulkan 像素 |
| 脚本、打包与依赖层级 | scripts/ 下 Cargo script | 独立包和双窗口在目标桌面专项复核 |

同一行为新增案例优先扩展主测数据表。仅当真实传输、窗口呈现或磁盘重开能发现独立故障时才复制流程。临时世界按用例隔离，跨进程验收保留编号、文件锁、身份与审计记录。禁止用提高超时或改成忽略测试掩盖默认路径失败。

建造规格与设备检查的单人流程并入[工业双端回环](../../crates/native-ui/README.md#变径罐和双端换热报告)。制作页保留按下与松开之间的库存变化，设计页保留跨帧文件操作和图表回读，背包保留跨修订拖放。UI 核对取消按钮和斜杠交接，取消后的重算与制作结算由 Controller 验证。桌面急救随继任路线复跑。下文历史记录中的工坊、驾驶、救援、补给等单次停服读档已退役，现行命令见[桌面手册](../../crates/native-desktop/README.md#从自然出生到脚踏驾驶)。

[建造会话测试](../../crates/client/src/session/building/tests.rs)对照预览与实际入队的方向和规格。[模拟层](../../crates/simulation/src/equipment/placement.rs)覆盖初始状态、命中面和非法输入。[权威服](../../crates/server/src/voxel/industry.rs)与[铺管测试](../../crates/server/src/voxel/pipe_laying.rs)核对拒绝时的库存、编号和修订。[模型测试](../../crates/native-renderer/src/machinery/tests.rs)与[铺管预览测试](../../crates/native-renderer/src/facility/tests.rs)核对端口位置和接头形状。实际成像另按[工业设备回读](../../crates/native-renderer/README.md)验收。

[清单](../../crates/server/src/voxel/manifest/tests.rs)和[归档发布](../../crates/server/src/voxel/regions/write/tests.rs)分别检查拒载顺序和失败回滚。存档测试共用[隔离目录文件快照](../../crates/server/src/archive_io.rs)比较每个文件的路径和字节。[区块](../../crates/server/src/chunk_data/capture_tests.rs)对照带负坐标、空列和乱序物品的归档字节，[设备](../../crates/server/src/industry_data/tests.rs)对照跨段角点、共格规则与工业 v8 往返。

[工业夹具](../../crates/industry-fixtures/src/lib.rs)向求解器、权威服和 QUIC 测试提供相同的回流塔与工艺单元布局。设备编号、端口与偏移在夹具层验证，各调用方保留自己的求解、存档和网络断言。[原生夹具](../../crates/host-fixtures/src/lib.rs)负责为各测试创建独立目录，供双端测试共用回环服，并核对单次使用的供水存档。生产包通过开发依赖使用这两组夹具。

[村镇容器争用](../../crates/client/tests/multiplayer/storage.rs)按七组坐标逐项启动新世界和两条连接，每组独立计时。失败时按日志中的坐标和物品定位。服务端的入驻和巡逻用例共用[居民夹具](../../crates/server/src/voxel/test_fixture/residents.rs)，各模块自行断言遮挡、交互、车辆和存档行为。

[联机回归入口](../../crates/client/tests/multiplayer.rs)保留负坐标跑道的精确夹具名 `prepare_negative_streaming`。传输和登录用 [transport](../../crates/client/tests/multiplayer/transport.rs)，方块和联机动作归 [world](../../crates/client/tests/multiplayer/world.rs)，容器和工具归 [storage](../../crates/client/tests/multiplayer/storage.rs)，伤势与庇护归 [survival](../../crates/client/tests/multiplayer/survival.rs)，遗物和重开归 [succession](../../crates/client/tests/multiplayer/succession.rs)，追击和城堡守卫归 [exploration](../../crates/client/tests/multiplayer/exploration.rs)。保留原有制作和供水模块。各组共用[回环权威服](../../crates/client/tests/support/loopback.rs)，停服需成功通知并等待任务退出。

### 专项入口

真实网络回归另跑 `just test-multiplayer`。工业双端用 `cargo test --locked --jobs 2 -p exa-client --test industry`，同一目标内运行建塔、回流、单元和管路等场景。跨进程操作用 [工业检查页](../../crates/native-ui/README.md)的同号准备、操作和停服审计。供水在争用结算后重开核对归属与能量，再验证排空和停服。居民追踪的票据失效由离线 UI 验证，重连由 Controller 验证，双端到期保留独立世界。

[供水站查账](../../crates/server/src/voxel/utility_graphics/audit.rs)保留投产时间线与成品包写入的核对。[远景停服复读](../../crates/server/src/voxel/live/tests/horizon.rs)按各条路线检查磁盘上的探索范围和编辑结果，防止远景预览写入存档。[森林采样](server-cpu.md#复跑)在停表后自动复算本轮数据。

| 实窗入口 | 核对的交互 |
| --- | --- |
| [`--native-window`](native-window.md) | 离线首击捕获、转向、失焦清键与缩放 |
| [`--native-menu`](native-menu.md) | 首页、设置持久化与退出 |
| [`--native-world`](native-world.md) | 单人生存 UI、聊天、关服与同身份重开 |
| [`--native-industry`](native-industry.md) | 工业设备、仪表与设计文件 |
| [`--native-drops`](native-drops.md) | 双窗口地面拾取、分页发布与批绘交接 |
| [`--native-horizon`](native-horizon.md) | 远景覆盖与近远交接 |

上述六项通过 Windows 隔离启动器单独运行。默认 `just test` 不启动实窗。硬件回读与长时负载按各专项的设备和目录要求，使用精确测试名与 `--ignored --exact --test-threads=1`。独立包走[成品验收](native-package.md)。下文保留各版本的实测记录，已退役的画质、死亡、急救、救援、供水、建站、投产窗口不再作为复跑入口。

## Linux 原生窗口联机

Linux x86-64 在独立 Xvfb 上运行普通 `desktop` 客户端，使用虚拟输入和 Vulkan llvmpipe。隔离目录均位于 `target/linux-r10/`，各自指定世界、证书、UUID、设置、设计文件和回环端口。

- `x11-Gjm3rlY4` 记录中文首页和离线漫游。首次尝试 `x11-LxlvAsu2` 的虚拟显示缺少 DRI3，未能验证 Radeon。
- `x11-OCW2j1Bb` 使用 `exa --singleplayer --capture <绝对路径> --capture-frames 3` 启动内置服，第 258 帧近景 392 段就绪，窗口回读后正常退出，生成独立世界与 UUID。
- `catalog-BNgBn0JY` 单独在 AMD 集成显卡上做 Vulkan 离屏复核。修正 80% 缩放下默认字体的耐久读数越界后，六档缩放每档 64 个图标、192 个文字区都有像素。此项不测窗口呈现。
- `x11-id1DCxQH` 通过 `cargo +nightly -Zscript scripts/dev.rs --capture <绝对路径> --capture-frames 3` 串行构建并启动两个 Linux 程序，客户端用当前证书经 QUIC 登录。窗口回读后客户端断开，服务端收到关闭信号并保存世界。
- `x11-41FIYW1Y` 复制上轮存档、配套目录和身份文件，换端口并重新签发证书。读回第 1 天 08:01，玩家 1 登录，退出后再次保存。两轮 UUID 文件逐字节一致。

两轮联机回读均为 1280×800，近景 49 列、392 段就绪，照片材质绘制 71 次。远景只覆盖 82/82944 列。尚未验完整远景、物理输入、音频设备、硬件 GPU 性能及 Windows 实机。

### 2026-12-25 单人服分离复核

在 Linux x86-64 用 stable Cargo 串行构建。`exa-client`、`exa-native-ui` 和 `exa-native-renderer` 分别通过默认特性及全特性构建。[全平台生产依赖树](acceptance.md#原生回归)均无权威服和单人服。正式桌面经 `exa-local-server` 使用权威服。独立服无窗口和 GPU 依赖。

在 Xvfb、Vulkan llvmpipe 下使用虚拟输入和隔离存档。离线演示回读 16 列、128 段。生存单人新建、退出和同身份重开均回读 49 列、392 段，UUID 文件逐字节一致。另用 `scripts/dev.rs` 启动独立服并用当前证书登录，近景同样就绪，客户端退出后服务端断开并保存。各图均为 1280×800。此项未测完整远景、硬件性能、物理键鼠或 Windows。

### 2026-12-26 建造与设备几何复核

在 `caa27ae` 上用 Xvfb、虚拟输入和 Vulkan llvmpipe 运行普通桌面端，输出目录为 `target/linux-r10/architecture-nzwaIdaP/`。离线漫游回读 16 列、128 段。单人沙盒使用双端热控验收后的世界和南侧操作员身份副本，回读 49 列、392 段。1280×800 画面中可见换热器与两侧接头，设备实物绘制 11 批、36 个部件，截图帧设备实例写入为零。退出后身份文件逐字节一致，原热控验收目录的文件清单、大小、修改时间和 SHA256 均未变化。此帧远景只覆盖 81/82944 列，未验硬件显卡性能、Windows 或实窗铺管操作。

### 2026-12-26 存档发布与重开复核

从森林、远景编辑、单台换热器、十二台设备和生存五套隔离存档取副本。用 `8dbb986` 加载并另存，交给 `67963e9` 读取、另存并重开，再交回 `8dbb986` 做同样操作。每个方向均逐一比较 53 个文件的路径和内容，只归一化新提交的批次 UUID 及独立验算过的车辆居民归档校验值。两次比较均一致，原始文件 SHA256 未变。此项覆盖世界 v29 和工业 v8 的双向兼容。

在 `67963e9` 的实现上运行[远景缓存重建与停服复读](native-horizon.md#远景缓存重建与停服复读)，编号 `1798282733860302551`。首次加载、拒绝上传后重建、退出重进均覆盖 82,944 列，799 个可见网格逐项一致。独立读档核对 98 列、784 段及落点，目录和文件的大小、修改时间及文件内容保持不变。

在 `target/linux-r10/architecture-2WM5fCRn/` 用 Xvfb 和 Vulkan llvmpipe 复跑离线漫游与单人沙盒。两张图各为 1280×800，近区分别就绪 128 段和 392 段。单人使用热控世界与身份副本，重开后可见换热器和两侧接头，退出后 UUID 字节一致。截图帧只覆盖 81 列远景，此项未测硬件显卡、物理输入或 Windows。

### 2026-12-26 地形、聚落与道路复核

在 `3aa7c86` 和 `0932be8` 上分别采集种子 12345、17、200、9、91827、46 的 887 列，含正负坐标和两侧边界。逐列核对预览与正式方块，再将两次生成的地形、194 个容器、6 处小镇布局、11 条道路的中心线与占地逐字节对照。两份结果均为 29,164,290 字节，SHA256 均为 `9b22d01b78bf56a085e0af6eb2d29c0eeee2ec49986a95615670873081d51dc6`。

重构期间复跑[两名玩家远行](../../crates/server/src/network/expedition.rs)，13 次停靠共 1,950 个模拟步，p95 为 4.63 ms，最长 8.06 ms。重访后仍有 585 个容器和 9,560 段，后台保存和完整重开均通过。此项使用进程内队列。真实回环与停服后独立读档见[村庄与城堡](native-horizon.md#村庄与城堡)。在 `0932be8` 上也复跑了上述五套存档与 `8dbb986` 的双向对照，两次各 53 个文件均一致。

### 2026-12-26 生存存档、动作与登出复核

在 `ce9f699` 上复跑五套 v29 存档与 `8dbb986` 的双向对照，两个方向各 53 个文件按前述规则核对一致。对有两名角色、一份遗物及一处采集记录的[生存清单](../../crates/server/src/voxel/survival/progression_tests.rs)逐表注入重复键，修复前遗物列、食水、采集区域、恢复、体温及伤势会接受重复记录。修复后九张表都拒绝重复键和整表 `nil`，拒载前后整套存档一致。空世界仍写入原先的九张空表。

[死亡结算回归](../../crates/server/src/voxel/survival/death_tests.rs)将遗物编号置于最后合法值，角色携带物品死亡时已无可用编号。服务端中止该角色的连接，另一名玩家仍收到快照。再次登出不生成离线记录，保存失败不改变上次存档。测试恢复编号余量后重试，重开只找到一个遗物包。另测[步行角色登出](../../crates/server/src/voxel/player/tests.rs)时无法生成存档记录的情形，在线角色与上次离线记录均保留，修正后可重连。

Linux [双客户端争料、制作和修理](../../crates/native-desktop/README.md#双进程争料与并行制修)编号 `1798285366709`。同一块石头仅一人取得。机械师制作撬棍还剩 134 步时断线，旧票据失效，未扣料。重连后机械师制作撬棍与木匠修理工具的时间重叠。独立服务端和两个客户端全部重启后，机械师已继任并选择医护，木匠仍为第一代。两次停服审计均确认一个遗物包、七个唯一工具身份，审计前后目录、文件内容和修改时间一致。两轮证书不同，每次退出均释放三把锁。

Linux [补给与短休](../../crates/native-desktop/README.md#出生补给野果与短休)编号 `1798285487923`，核对八次本人回执。重开后补给剩 1,797 秒、采集剩 297 秒、疲劳 4。

[急救与继任](../../crates/native-desktop/README.md#第一代死亡与遗物取回)首次运行 `1798285494193` 时，返回出生点后 Tab 未能打开背包。关闭聊天的那帧仍拦截按键，若回执已到，测试会跳过下一帧。改为[检查输入已归还](../../crates/native-desktop/src/ui/world/tests/station/driver.rs)再按 Tab，另在[离线测试](../../crates/native-desktop/src/ui/world/tests.rs)中分别检查这两帧的按键归属。

在 `38894c5` 上复跑编号 `1798285788936`。生命值降到 96 后，经鼠标选左腿包扎，取消和跳跃打断均未扣绷带。完成包扎并短休后重开，生命值 97、左腿损伤 12、绷带 3 份。第一代死亡和重开均显示六处流血、遗物包 1。重复点击未再次请求继任，第二代取回原撬棍一次，退出后世界锁和身份锁均可重新取得。以上桌面用例使用 Linux 虚拟输入、CPU 布局与 TLS QUIC 回环，未验证实机键鼠、GPU 画面或 Windows。

### 2026-12-26 连接关闭和登录复核

在 `612fd1e` 上用独占的测试身份锁阻止首次登录。主动关闭后发送 Ping 仍成功，网络线程直到锁释放才退出，且创建了 UUID。真实 QUIC 对端另发两条 Pong 和终止原因，主动关闭仍能取到消息。在 `58e5f2a` 的实现上重试，关闭后立即拒绝 Ping、丢弃旧事件，网络线程在释放身份锁前已结束，未创建 UUID。[远端断开用例](../../crates/client/tests/multiplayer/transport.rs)仍依次收到两条 Pong 和一次终止原因。关闭时保留已有身份的检查见[启动测试](../../crates/client/src/network_client/tests.rs)。

[服务端写入顺序](../../crates/server/src/network/peer/tests.rs)把远景消息提前放入队列，逐次提交 25 个地面物品分页和世界快照。带时钟和无时钟两种情况下，远景都等到快照后才可发送。[命令接纳测试](../../crates/server/src/network/commands/tests/lifecycle.rs)分别检查注册前和应答前失去登录接收方、已入队命令失去接收方、重复登出及旧世代输入。

[继任回归](../../crates/client/tests/multiplayer/succession.rs)使用全新正整数 `EXA_RESCUE_FIXTURE` 时，初始存档和两份身份位于 `target/rescue-quic/<编号>/`。原测试在 `1798286428435` 上通过，但漏复制了车辆和居民归档，独立读档失败。改为读回初始存档，再由正式写入方生成运行副本。编号 `1798286514723` 通过双客户端继任和重开，上一轮读档器独立重开 49 列并另存，初始目录内各文件 SHA256 未变。

原 [CI](../../.github/workflows/verus.yml) 用两个精确名称只选中背压用例，手写帧对端的旧名称未命中。改为运行完整的 `multiplayer` 与 `frontier_ground` 测试目标。Linux 本地复跑时 40 项通过、4 项专项夹具默认忽略。另用 actionlint 检查工作流，未运行 GitHub 的 Windows 作业。

在 `5963eac` 上复跑[单人继任](../../crates/native-desktop/README.md#第一代死亡与遗物取回)，编号 `1798286967566`。重开后第二代生命值为 100，原撬棍仅取回一次。用例在 Linux 上使用虚拟输入与 QUIC 回环，未操作桌面鼠标。

### 2026-12-26 工业事务与换热

- [建造和控制](../../crates/server/src/voxel/industry/tests/construction.rs)覆盖末尾编号、背包容量、操作冷却溢出、账目拒绝后的重试和单元请求重放。[后台提交](../../crates/server/src/voxel/industry/flow/tests.rs)核对重复、越组或缺失的设备编号、安装规格、燃料、控制、浮点累加顺序和读数时间。客户端还检查[同帧交错回执](../../crates/client/src/session.rs)，已失效的装配检查不能被旧报告覆盖。
- 在 `81289ba` 上，给塔体设计追加一个 MessagePack 空值后，工业归档仍可恢复。[回归](../../crates/server/src/industry_data/tests/records.rs)保留有效的文件头和 rkyv 布局，现会拒绝多余值、第二份设计、截断和超长载荷。正常元组和具名对象仍可读取。用 `81289ba` 和 `ff70028` 的设备归档代码双向读写 16 类设备，16 份工业归档与 16 份网络记录逐字节一致。读数只出现在网络记录中。
- 对照 `5963eac` 与 `ea9992b` 的换热求解，取纯水回路和密闭烃类与水换热两种布置，各取六组控制、六组泵与设备顺序。每组按 0.2、0.1、0.001、0.2、0.2、0、0.21 秒依次试步。176 步发生换热，184 步成功且无换热，144 步拒绝。泵功、完整设备快照或错误消息组成的 491,088 字节记录完全相同。[常规单测](../../crates/process/src/process/thermal/tests.rs)另查最后一次折半、单侧断流、逆流和独立换热器。
- 在 `1fff64e` 上用 Linux 复跑[双端热控](../../crates/native-ui/README.md#双端热控冲突)编号 `1798288045305435838`，停服复核修订 4、目标 350 K、手动功率 25%，库存未变。[热流](../../crates/native-ui/README.md#双流换热和密闭罐)编号 `1798288060425088910`，两边各保留 6,000 升，计入泵功后能量差小于 0.000001 焦耳。两组均按准备、原生界面操作和[停服审计](../../crates/client/tests/industry/thermal_flow.rs)分阶段运行，审计前后文件清单与摘要一致。
- 同一版本在三个独立存档中以虚拟输入连接单人服。[建拆与铺管](../../crates/native-client/src/host/industry/tests/online.rs)确认取消、超距失效与再次铺设。[泵与装配检查](../../crates/native-client/src/host/inspection/tests/online.rs)确认失焦前的操作失效，第二次检查收到四条换热线路。[蒸馏设计](../../crates/native-client/src/host/design/tests/online.rs)确认取消后重算完成，越界参数报告失败，退出后世界文件存在。未操作真实窗口或鼠标。

### 2026-12-26 物性与蒸馏设计

- 对照 `1fff64e` 和 `5db7202` 的求解代码。在 Linux 上记录定温定压 486 例、定压定焓 45 例、定内能定容 50 例、定温定容 216 例，包含拒绝的输入。2、3、6、8、12 块塔板各用 1 和 7 mol/s 进料，10 份报告均通过独立复算。每份分别改动再沸器热负荷、气相组成、冷凝温度和塔底流量，40 次均被拒绝，另拒绝 4 个越界、非数值或已取消的请求。两版的相态、浮点值、报告与错误记录共 88,747 字节，逐字节相同。常规回归见[物性测试](../../crates/process/src/thermo/tests.rs)和[蒸馏测试](../../crates/process/src/distillation/tests.rs)。
- [连接测试](../../crates/client/src/session/distillation/tests.rs)把同号报告的进料量增大到下一个可表示的浮点数。修复前会话将其标为完成，修复后转为失败，不暴露报告，迟到的重复回复也无法覆盖。下一次提交仍可完成。[后台测试](../../crates/server/src/network/distillation/tests.rs)用通道控制任务返回时机，覆盖取消、同号复用、并发争用、异常与关服。真实 QUIC 的[蒸馏集成测试](../../crates/client/tests/distillation.rs)另查取消期间的移动输入及断线。
- [工业集成测试](../../crates/client/tests/industry.rs)保留原有 23 个入口，常规运行 9 项。余下 14 项按各自的准备、原生界面虚拟操作、停服重开审计顺序运行，七组共 21 个阶段通过。每组均使用全新隔离目录，审计前后存档文件清单、摘要与修改时间相同。

| 场景 | 本轮编号 | 停服重开后的检查 |
| --- | --- | --- |
| [铺管](../../crates/client/tests/industry/pipe.rs) | `1798288450434539954` | 21 段新管、共用支架和 6,500 升水 |
| [阀门](../../crates/client/tests/industry/valve.rs) | `1798288493089965321` | 发生净输送，水量合计 7,000 升 |
| [装配](../../crates/client/tests/industry/assembly.rs) | `1798288538243341151` | 新罐 15，四条连接完整 |
| [塔体](../../crates/client/tests/industry/column.rs) | `1798288584794364293` | 恢复塔 12，原塔和已装入的 40 mol 进料保持不变 |
| [工艺单元](../../crates/client/tests/industry/units.rs) | `1798288616296276330` | 两种产品和三通两条支路均有累计流量 |
| [回流](../../crates/client/tests/industry/reflux.rs) | `1798288633790665495` | 原规划回路未变，新设备编号 1000–1003 |
| [双流换热](../../crates/client/tests/industry/thermal_flow.rs) | `1798288653182159171` | 每侧仍有 6,000 升，计入泵功后能量差小于 0.000001 焦耳 |

### 2026-12-26 近区订阅与世界边界

- 从 `17c945a` 到 `1c51fb5`，用同一批 49 列 392 个解码段驱动在线接收。原缓冲区复用数从 0 增至 392，方块与待更新坐标的 1,613,408 字节记录一致，末格非法的替换没有发布。[网格单测](../../crates/simulation/src/grid.rs)另查借用与转移所有权两种入口、旧快照隔离和越界输入。[订阅单测](../../crates/client-core/src/voxel/replication.rs)检查整列卸载的邻域与逐段并集相同，非法设备清单不推进修订。
- 在 `1c51fb5` 上，列坐标 `[-2048, 2047]` 的 16 列和 128 段都已上传，桌面仍要求 49 列。[目的地回归](../../crates/native-client/src/terrain/tests.rs)在 `8ef2310` 上通过 16、20、28 列三种裁剪范围，缺列或越界仍拒绝就绪。[真实单人回环](../../crates/native-client/src/terrain/tests/live.rs)登录、传送、重连时均核对 392 段，再传送至 `[-32760, 110, 32760]`，当前段与目标段均为 128，无暂留段。
- 用 `8ef2310` 的普通桌面端和上述世界、身份副本，Xvfb 下以虚拟输入和 Vulkan llvmpipe 回读到 `target/linux-r10/terrain-rWIkOIMw/`。单人重开和离线漫游分别在第 108 和 65 帧完成，两张图均为 1280×800，照片地形绘制分别为 43 和 9 次，身份文件未变。边角回读时远景覆盖 26/25600 列。未测满覆盖、物理输入、硬件显卡性能和 Windows 实机。

#### 地形交接整合复核

- 对照 `34ff2c1` 的原始选择器，取两侧世界边界、负坐标接缝和内部共 121 个中心，组合不同的已发列子集、过期列和九档容量，78,228 次选列结果一致。[近区回归](../../crates/server/src/voxel/streaming/selection.rs)保留逐列排序参考和等量换列反例。[远景回归](../../crates/server/src/voxel/distant/tests.rs)检查部分入队、连接换中心、轮换去重和共享缓存补齐额度。
- [近区后台任务](../../crates/client/src/presentation/near/scheduler/tests.rs)与同步入口共用采样。以 `17c945a` 为基线，在 `9ee71b6` 上重跑 32 段完整网格和 32 次仅刷新植被的对照，覆盖负坐标、上下界、邻段缺失、跨列设备与细瓦片。包含 8,684 个锚点和 8 次设备影响的 10,437,788 字节记录一致。另检查设备跨越八段交点、段内平移及移除后的[刷新集合](../../crates/client/src/presentation/near/tests.rs)。
- [显示层](../../crates/render-replay/tests/coverage.rs)分别在 `34ff2c1` 和 `0bf33cd` 跑两次会话、11 次中心设置和 99 步状态变化。切换、暂存、取消、重标记、迟到交接、覆盖与资源归属的 38,618,591 字节记录一致，安装 5,653 项，撤销后的迟到回调未安装任何一项。
- 在同一台 Linux 主机交替执行新旧代码。独立选列探针以 `rustc -O` 编译，中心为 `[-7, -13]`，49 列已齐，队列余额 32，各测 10 轮，每轮 10 万次的耗时中位数从 128.97 ms 降至 11.03 ms。显示层使用开发构建，各 9 轮。300 次远景修订、300 次单段变更、392 次逐段确认的中位耗时分别从 191.42、195.80、135.32 ms 降至 90.04、110.98、73.82 ms。这些样本只计各自的 CPU 操作，不含网络和绘制。
- 用 `9ee71b6` 的桌面端在 Linux Xvfb 下以虚拟输入和 Vulkan llvmpipe 回读。世界角落与离线漫游分别在第 108 和 65 帧完成，均为 16 列 128 段，见 `target/linux-r10/terrain-EgUQ0J7q/`。新建和重开同一沙盒分别在第 261 和 263 帧完成，均为 49 列 392 段，见 `target/linux-r10/terrain-VcXGV0Un/`。四次均无近区待传段，重开前后身份文件一致。新建和重开时覆盖 81/82,944 列，未测远景满覆盖、硬件显卡性能或 Windows 实机。
- `9ee71b6` 通过工作区依赖基线、格式与严格 Clippy。工作区测试通过 2,529 项，原有 170 项继续忽略。逐名对照 `17c945a` 增加 25 项，无删除和新增忽略。脚本测试 21 项通过。独立重跑多人 QUIC 通过 32 项，4 项按原标记忽略。远景集成 4 项通过。Verus 验证 167 项，零错误，Vest 复用缓存通过。

### 丧尸感知与行动复核

- Linux 上用临时 Rust 对照程序分别编译 `9ee71b6` 和 `a0bee7d` 的寻路与声学模块。在平地、门洞、围墙、混合材料、缺列和错开通道上，组合两类目标、六档搜索预算和八档声学预算。3,456 次寻路中成功 451 次，共 6,870 个路点。1,728 次声波各交入 128 个听者，其中 684 次耗尽预算。18,261 次听见，读格 917,635 次。逐路点通行判定、搜索统计、各听者结果和读格数的输出合计 2,356,638 字节，两版完全相同。
- [视线测试](../../crates/server/src/voxel/npcs/decision.rs)用 32 种可见性组合对照穷举，另在[真实世界步](../../crates/server/src/voxel/npcs/tests/vision.rs)验证同一步内发生致死攻击后，下一只丧尸会重新选择目标。[步行回归](../../crates/server/src/voxel/npcs/steering/tests.rs)和[听觉回归](../../crates/server/src/voxel/npcs/hearing/tests.rs)检查同优先级排队、剩余额度、让行与重试、轮转和传播中断。
- 单线程复跑 125 项服务端专项，原有计数逐项一致。附近有 4 只丧尸时，远处分别放 0 和 9,996 只，120 步均访问 2,978 个候选，快照最大 295 字节。附近 100 只时，同样步数内有 123 次寻路请求、848 次展开和 2 次推迟。24 座小镇的 1,192 列产生 133 只守卫。
- `a0bee7d` 通过依赖基线、格式、严格 Clippy 和桌面窗口特性检查。工作区通过 2,552 项，原有 170 项继续忽略。与上一轮逐名对照增加 23 项，无丢失或新增忽略。脚本通过 21 项，真实 QUIC 通过 32 项、原有 4 项忽略，单线程探索联机另跑 4 项通过。Verus 验证 167 项、零错误，Vest 复用缓存通过。这些证明只覆盖[既有验证范围](../../verification/README.md)。
### 地面物品局部查询复核

- [服务端对照](../../crates/server/src/voxel/ground/store/spatial_tests.rs)按 66 次移除前的实际列表核对拾取与占位，跨越 1,024 件分界，并检查满包、版本耗尽、负坐标接缝及恢复中断。[v29 重开](../../crates/server/src/voxel/ground/tests/baseline.rs)在接缝两侧放入普通物品和带 UUID 的工具，核对读档后的拾取优先级及分页转为内联时剩余工具的身份。
- Linux 上用临时 Rust 程序以 `rustc -O` 编译 `ea8e8f8` 的索引模块，依赖采用测试构建。每组 10 万件、250 次查询，分别计 5 轮中位数，查询前已完成索引构建。分散样本的整表与索引耗时分别为 136.88 和 0.09 毫秒，同一列内 15 × 15 格密集样本为 121.79 和 4.08 毫秒。首查含建索引分别为 3.63 和 3.87 毫秒。32 次移除中，单独修正索引的耗时中位数分别为 32.63 和 29.62 微秒。
- 该样本只检验距离查询和原始下标。半数查询取已有物品位置，半数在更高的位置落空。未计视线、网络及完整模拟步开销。全部堆叠在同一格时，候选数仍可达到列表全长。

[客户端查询回归](../../crates/client-core/src/ground/tests/view.rs)覆盖未发布分页、丢弃候选帧、同格多件、跨页移除、超大占地和退回内联。Linux 上用临时程序以 `rustc -O` 对比 `d2eca1a` 与 `07696d7b`，依赖采用测试构建。从 10 万件起，每次从表头交替移除 16 或 1 件，共 16 次，逐次核对剩余行。对最后的 99,864 件发起 256 次查询，一半取原始物品坐标，另一半在更高处落空。逐项核对有无物品，再计 5 轮中位数。

| 分布 | 单格扫描 → 索引，毫秒 | 3 × 3 × 3 格扫描 → 索引，毫秒 | 25 页暂存合计，毫秒 | 16 次增量校验与发布合计，毫秒 |
| --- | ---: | ---: | ---: | ---: |
| 分散 | 111.15 → 0.030 | 539.22 → 0.143 | 64.04 → 77.17 | 2.53 → 3.07 |
| 同格 | 72.02 → 0.049 | 343.70 → 0.188 | 64.26 → 70.19 | 2.60 → 2.91 |

分页和增量各取一轮累计值。客户端为方块计数表按分页总件数预留容量，即使件数集中在同一格也会增加内存占用。增量仍需保持行序。以上只计本机 CPU 路径，未计网络、GPU 或完整帧耗时。

[权威服分页回环](../../crates/client/tests/frontier_ground.rs)使用单独导出的 10 万件沙盒，经过 25 张分页接收完整列表，并从第 9 步推进到第 10 步。

Linux 在 `5e1051f2` 上通过依赖基线、`just check` 和桌面 `window-check` 严格 Clippy。工作区通过 2,577 项、忽略 170 项，相比 `7d28c595` 新增 25 项，按名称和结果核对未丢失原用例。脚本通过 21 项，独立运行真实 QUIC 多人套件通过 32 项、忽略 4 项。Verus 验证 167 项、零错误，Vest 复用缓存通过。新索引与[固定步结算](../../crates/server/src/voxel/tick/tests.rs)由原生测试覆盖。

[连续拾取复核](native-drops.md#地面查询改动后的连续拾取复核)通过 12 个 Release 阶段。另按[双进程拾取](../../crates/native-desktop/README.md#双进程地面拾取与分页边界)运行独立服务端和两个桌面测试进程，两个编号各通过五个阶段。`1798293778003` 从 1,026 件降到 1,024 件，`1798293887054` 从 10 万件降到 99,999 件。每次断线及重开后核对两份身份，确认三把锁已释放，停服复读的物品与两份背包均一致。[单人建造回环](../../crates/native-client/src/host/industry/tests/online.rs)通过放置、拆除返还、取消、超距失效与重新铺设两段管道。使用虚拟输入，未验证实际窗口或 GPU 画面。

## R7 行为验收矩阵

当前协议 37、世界 v29、工业 v8。下列记录对应实测时的版本，尚未验证的项目单列。

### 已有原生证据与缺项

Windows 本机测试使用隔离目录、虚拟输入和串行构建。下列提交对应各自实测时的代码，后续改动仍需回归。按[原生桌面手册](../../crates/native-desktop/README.md)的同名小节设置新编号，具体测试名、命令和检查顺序见各节。证据目录均相对于本树 `target/`，不随 Git 分发。以下每行只覆盖列出的行为，没有一行据此批准旧脚本退役。

| 范围与版本 | 已观察到的行为 | 证据与未覆盖部分 |
| --- | --- | --- |
| 单人实窗历史记录至 `2b2f0025` | [漫游](native-window.md)、[菜单](native-menu.md)、[生存重开](native-world.md)、[仪表与设计](native-industry.md)、[供水供电](native-utility.md)、[从原料建站](native-station.md)、[投产和停服审计](native-operation.md) | 各报告有独立编号、截图范围和错误轮次。供水、建站、投产专用驱动已退役，不能推出双实窗、全部尺寸或独立发布成品通过 |
| 测试动力和供水争用 `d63dae9`、`89f4aad` | 沙盒逆压输送、调阀和重开，独立服下两名用户分别装料和领取，停服核账 | `m8k1-sandbox-1797882796384`、`m8k2-utility-peers-1797883446683`。缺双实窗及完整工艺链 |
| 人物、车辆、手持与粒子 `2dc48b3` 至 `4efac6e` | [原生渲染](../../crates/native-renderer/README.md)分项验证人物关节、座位、第一人称手和世界事件触发 | `m9a-actors-1797883865486`、`m9b-fleet-1797884606661`、`m9c-hand-1797885126784`、`m9d-feedback-1797885996365`。离屏 GPU 不覆盖长时实窗帧率、实体遮挡全景或听感 |
| 自然驾驶、工坊、货格、委托 `007ccf7` 至 `12e9d28` | 采掘、制作、驾驶，随后分档核维修交易、同修订争用和私人委托 | [桌面路线](../../crates/native-desktop/README.md#从自然出生到脚踏驾驶)列出四组编号。CPU 布局和回环，缺双实窗、弱网、长时补给 |
| 救援、仓库和城堡 `fdff13c` 至 `5bc9b94` | 两个客户端进程与独立服，核失温死亡和拾取、共享容器冲突、继任重开、守卫追逐与战利品 | `m9j-rescue-1797888606228`、`m9k-warehouse-1797888989242`、`m9l-keep-1797889303257`。[M12e 双窗口救援](native-rescue.md)补失温死亡、他人取一份、满包拒绝、重连继任、遗物清空和两端停服背包。仓库及城堡双实窗和全部村镇内容待验 |
| 争料、修理和新档制作 `98669fe` 至 `aa96a66` | 两名胜者分轮争用、断线取消及并行制修。另档核先后搜刮、储物和拆解 | `m9m-bench-1797889777936`、`m9n-salvage-1797890456462`、`m9o-skill-1797890959671`。先后搜刮未验证同时在线，均缺实窗 |
| 自然补给 | [natural_provisions](../../crates/native-desktop/src/ui/world/tests/station/drive/provisions.rs) 核 K、U、背包点击、两种 H、Z、菜单拦截和跳跃。停服后核库存与冷却 | `m9p-needs-1797891641203`。背包和暂停菜单关闭后均要求首击重新捕获。未复现原截图及后续战斗 |
| 寒区避难 | [cold_shelter](../../crates/native-desktop/src/ui/world/tests/station/drive/provisions/shelter.rs) 核雪地封顶、受寒、回血与拆顶。当时两轮分别停服复读 | `m9q-thermal-1797891928593`。原三面墙布置，原生档另用新身份和默认扩展种子。未验实窗天气 |
| 急救 | [急救](../../crates/native-desktop/src/ui/world/tests/station/drive/provisions/aid.rs)核敌人伤害、取消、跳跃打断、单份耗材和恢复。[继任](../../crates/native-desktop/src/ui/world/tests/station/drive/provisions/aid/legacy.rs)核死亡后重开、旧追踪票据失效、重复确认、回程近战磨损和遗物取回 | `m9r-aid-1797892255204`、`m9s-succession-1797892607276`。单人虚拟输入和存档。M12a [继任音画检查](../../crates/native-desktop/src/ui/world/tests/station/life.rs)和 `m12a-succession-1797911119746` 补受伤双边、粒子、手持、虚拟混音与地面遗物清理。M12b [实窗继任](native-life.md)补受伤、日志草稿、两次死亡卡片、第二代和遗物回收八图。缺实际音频输出 |
| R7 地面物品，`122b47a` | [两端回环](../../crates/native-desktop/src/ui/world/tests/station/workshop/drops.rs)逐项核权威发布、分组、单件索引和两人背包。1026 → 1025 → 1024、十万 → 99999，各含重连、独立服重启及两次[停服审计](../../crates/server/src/voxel/personal/tests/workshop/drops.rs) | `m9t-drops-1797892905265`。四高度、两旧名、最大 u32 编号。CPU 投影与本机网络，不覆盖真实 GPU 上传、帧率和弱网 |
| R7 地面物品双实窗，`452d330`、`7aed0a8` | [隔离 Vulkan 窗口及独立服](native-drops.md)逐帧审核两档拾取、零行与单行更新、重建与重连、双身份背包、停服世界和 18 张图。1024 件仍合并为三次绘制 | `m9u-drops-1797893415225`、`m9v-pair-1797893415225`。十万件密排，不能逐件判遮挡。全景墙沿短亮线，未测显存释放、弱网和持续性能 |
| 地面物品、远近交接，`1ff54d1`、`a6e5635` | [洞口双窗回归](native-drops.md)逐帧定位保护圈迟到。给细层远景保留上传机会，两档场景重跑，核 392 段、目标列、重连与停服 | `m9w-wall-1797894331389`、`m9x-guard-1797894737318`。1026 件场景复测两端四张图洞口天空色像素为零。远景迟到仍可能露空 |
| distant 系列，`42b62f4` 至 `1d20e23`、`bd5c20e` | [远景](native-horizon.md)核部分与完整覆盖、增量重选、雾化、跨列、传送折返与重开。实窗 v2 加入植被队列、提交和同帧截图核验 | `m10a-horizon-1797895027609`、`m10b-incremental-1797895795955`、`m10c-atmosphere-1797896094107`、`m10d-window-1797896497808`、`m10j-foliage-window-1797900285834`。未验长程稳定性和弱网 |
| sky_cycle、weather_surface、water、river、world_audio，`6a21064` 至 `a6bf552` | [世界环境](native-weather.md)核日夜、雨雪、屋顶遮挡、地表受潮、反向深度水面、河床。软件混音核失焦静音，实窗与离屏分列 | `m10e-sky-1797897408811`、`m10f-rain-1797897811641`、`m10g-water-1797898128044`、`m10h-river-1797898553163`。未覆盖全部实窗天气切换、声卡或全局光照 |
| vegetation 系列、surface_v4，`a977e74`、`177263e` 至 `45d93b4` | [植被](native-vegetation.md)核八处生态点、树冠与地表、风动、跨段罐体建拆、采掘、顶点标签与静动计时。[材质墙](../../crates/native-renderer/README.md)分离邻接与倒角效果 | `m10i-vegetation-1797899579777`、`m10k-anchors-1797900495809`、`m10l-tags-1797900723370`、`m10m-surface-1797900870372`、`m10n-vegetation-timing-1797900992701`。离屏计时不含呈现，未验多人同步建拆与完整 R7 画质对照 |
| 画质和动态阴影，`4faf799` 至 `a191d93` | [世界画面抗锯齿](../../crates/native-renderer/README.md#世界画面抗锯齿)分别核 FXAA、2× 与 4× MSAA、TAA 重投影和反向深度。[投影](../../crates/native-renderer/README.md#世界方向光阴影)核日月、四档距离、视锥外人物、载具、物品、风动叶片和设备 | `m10p-msaa-1797901571526`、`m10q-temporal-1797902028976`、`m10r-shadows-1797902417707`、`m10t-dynamic-1797903171903`、`m10u-wind-1797903480682`。Vulkan 离屏和工业实窗，未验全部组合的性能。十万件投影另见[七段对照](native-quality.md#十万件地面物品) `m11d-drops-1797905925841` |
| quality_gi 与远景，`cdaac1e` 至 `9dcfa90` | [森林过渡](../../crates/native-renderer/README.md#森林过渡)按原取样区检查四组亮度曲线、失焦和重连。[远景实窗](native-horizon.md#近区光照与远景切换)逐帧检查切换和跨列历史，[工业实窗](native-industry.md#间接光启用后回归)检查仪表读数 | `m10w-indirect-1797903909663`、`m10x-forest-gi-1797904268704`、`m10y-light-window-1797904663662`、`m10z-industry-1797904884417`。仅近区地形参与反弹，非原 SDFGI。设置页操作、长程性能和画质取舍仍需核对 |
| 画质与分场景计时 | [预设往返、全高对照、完整覆盖及四段场景](native-quality.md)。逐帧 GPU 时间戳与 CPU 计时，设备和人物使用独立显示夹具，真实单人服和远景流持续运行 | `m11a-quality-1797904981150`、`m11b-msaa-warm-1797905262145`、`m11c-scenes-1797905688288`。仅离屏，未含显示刷新、界面和多人负载 |
| 流式加载与双会话飞行 | [飞行、急返与重开](native-quality.md#飞行急返与重开)核四次传送和两次登录共 600 秒加速飞行、移动中换向、回到观察点、释放与重建 | `m11e-flight-1797906103872`。长程两次观察末均完整，移动中有局部缺口。离屏 60 Hz 限速，未验长程实窗或显存回收 |
| quality_settings | [暂停页画质设置](native-quality.md#暂停页画质设置)核旧配置、设置焦点、世界音量和重开 | `m11f-menu-1797907239668`。生产 egui CPU 布局与环境投影。[历史实窗画质切换记录](native-quality.md#已退役的实窗切换画质记录)核四档、恢复自定义、GI 与抗锯齿逐帧切换，`m11n-preferences-1797910343302`。当前六项实窗矩阵不含在线画质切换与完整设置组合 |
| lighting、distant、quality_gi | [世界颜色映射](native-quality.md#世界颜色映射)核固定曝光、白点、浮点颜色、多重采样边缘、两种雾效和间接光过渡。[屏幕空间环境遮蔽](native-quality.md#屏幕空间环境遮蔽)核近距接触、远断层、纯直射光与漫游深度。[屏幕空间反射](native-quality.md#屏幕空间反射)核红色标记倒影、粗糙面、射线落空与湿地切档 | `m11g-color-1797907420411`、`m11i-contact-1797908520322`、`m11j-reflections-1797909060376`。[远景与工业实窗](native-horizon.md#屏幕空间光照回归)核逐帧开关与仪表。未验各平台显示输出及与 R7 的视觉一致性 |
| lighting | [固定光照机位](native-quality.md#固定光照机位)核原四机位、太阳、云层、三台设备深度对照、反射开关和 72 帧转向 | `m11l-lighting-1797909791403`。历史照明近似，尚未证明运动无闪烁，室内背光面偏暗 |

### Linux 迁机后复核

在本树 `target/linux-r10` 下使用独立目录、stable 离线锁定构建、两项编译并发与单测试线程。原生逻辑、归档、回环和明确标出的 Vulkan 离屏回读分项记录。

| 范围 | 实测结果 | 保留项 |
| --- | --- | --- |
| [含许可清单的交叉包](native-package.md#含-cargo-许可清单的交叉包) | Debug 和 Release 各九项，252 个依赖包，内外摘要通过，脚本测试 10 项通过 | 19 条标准文本引用待人工核对，Windows 独立启动与写回待验 |
| [Windows GNU 交叉包](native-package.md#linux-交叉打包) | `package-debug-1798138513098328996`、`package-release-1798138760817432527` 各八项，独立解压、内外摘要、客户端与独立服回执和 PE 直接导入表通过 | 开发树交叉构建，Windows 干净构建、独立启动与写回待验 |
| [仪表遮挡与距离](native-station.md#linux-仪表离屏复核) | `vulkan-1798139381336165457` 复用失败轮隔离副本，五机位十表盘、前景遮挡和七次距离采样，34 幅 Vulkan 回读通过 | 固定光照，距离用 18° 测试视野。Windows 新建站、投产和成品重开待验 |
| [仪表距离](../../crates/native-renderer/README.md#仪表距离与显隐) | `meter-regress-tfc53xQ7` 核整块仪表按 13／15 米进出、状态更新、同号重装与换源。渲染 115 项、界面 107 项通过 | Windows GNU 交叉检查通过，另有单罐离屏距离复核，未验实窗边界或全部设备的逐件像素 |
| [生存 HUD 和面板缩放](../../crates/native-ui/README.md#生存-hud-和面板缩放) | `hud-1798140669498681807` 16 组生存、准星、日志和死亡布局，`inventory-1798140701794753659` 同尺寸实连回环逐格导航和悬停，`vulkan-1798140733746844980` 物品格复验 | 系统 DPI 1，警告用合成状态，面板允许滚动，Windows 实窗待验 |
| [物品名称和分类](../../crates/native-ui/README.md#物品名称和分类) | `catalog-1798140264512518497` 核 63 项名称分类及旧物品，`vulkan-1798140345705699713` 六档各 64 个图标和 192 个文字区，`inventory-1798140359921377435` 回环拆并、饮水及容器转移通过 | 物品格离屏与虚拟键鼠分开，完整 HUD 尺寸、实窗和双端渲染待验 |
| [物品名称高度](../../crates/native-ui/README.md#物品名称高度) | `menu-full-1798139858394558815` 六档中文字体下两种同名物品字框、图标、数量和耐久通过，界面普通测试 110 项通过、20 项忽略 | CPU 布局，实窗与更多物品待验 |
| [菜单文字裁剪](native-menu.md#菜单文字裁剪回归) | `menu-title-cCHJqd3l` 核三个子页的完整标题、首行及小窗沙盒点击，菜单 12 项通过 | 桌面驱动只做交叉检查，实窗待重跑 |
| [菜单证书重试](native-menu.md#独立服证书失败和菜单重试) | `vulkan-1798139742456533961` 独立进程服务端，三次登录拒绝、正确证书重试、三次过期请求拒绝，九图回读及退出通过 | 虚拟指针、离屏，Windows 标题、实窗与发布包待验 |
| [主机重试](../../crates/native-client/README.md#失败后重连与存档保护) | `recovery-Vh34HMWQ` 的 host_quic 5 项通过。含三种证书失败、四种拒载、身份不变、旧请求失效和双锁释放 | Windows 菜单错误呈现及成品重试 |
| [双客户端](../../crates/client/tests/multiplayer.rs) | `quic-WHOwhLuS` 的 multiplayer 34 项通过，含旧协议拒绝、证书失败、重连、争用及私有状态。另有 controller 5 项通过 | 4 项供水夹具与图形专项忽略，未覆盖双实窗 |
| [区域归档](../../crates/server/src/voxel/regions/v29.rs) | 拒载旧版、缺档、混版和损坏文件，发布失败只清理新文件 | [成套备份](../../crates/server/src/voxel/versions.rs)独立测试，读档不触发升级 |
| [十万件连续拾取](native-drops.md#十万件连续拾取的单人回环) | 同位 `live-1798097061622969452`、异构 `live-1798096938023280573` 六个精确测试各通过一项。每组 64 次虚拟按键、同身份两次重开、停服审计。跨帧批次回归见[投影测量](../../crates/native-renderer/README.md#地面投影-cpu-专项) | 成品与 GPU 性能 |
| [弱网地形发送节奏](../../crates/native-client/README.md#地形发送节奏) | `pair-repeat-1798142573181130939` 五轮持续故障均确认 46 步。`pacing-1798142649682192382` 补验恢复后双端 392 段与远景增长，多人回归 34 项通过 | 故障持续至输入收敛，待确认队列仍可能触顶。未验长时公网、双实窗及 Windows 成品 |
| [两分钟持续丢包](../../crates/native-client/README.md#两分钟持续丢包) | `endurance-1798143906252728675` 单端双向注入 120.03 秒，最终确认 2246，观察端位置一致，双端各 392 段，远景 43 → 44 | 交替飞行 3335 次采样中 1135 次未入队，最长确认间隔约 1.23 秒。单轮回环，未验双实窗、公网及完整远景 |
| [双客户端弱网回环](../../crates/native-client/README.md#双客户端弱网回环) | `pair-1798142145280194289` 普通回归 6 项通过。单端双向延迟 55 ms，每 13 包丢 1 包，持续一秒。满队列拒绝第 17 步，约 1.48 秒恢复，观察端推进 44 刻，最终确认 46，位置一致 | 限速前的持续丢包专项 30 秒内未收齐确认，复验见上行。未验双实窗 |
| [双客户端连续争用](native-drops.md#双客户端连续争用) | `live-1798101619834321791` 两个原生控制器、两条 QUIC 连接，33 轮 65 次按键共 64 件，重启反序登录及独立读档，三项精确测试通过 | 同进程，未测双实窗帧间隔及弱网 |
| [独立进程拾取](native-drops.md#独立服与两个客户端进程) | `live-1798103282319077219` 独立服、双测试进程，各收 64 条补丁，分帧和合帧均命中，重登连接号互换，读档归属一致 | 虚拟输入及 CPU 投影，丢包、窗口、GPU 待验 |
| [拾取输入积压](native-drops.md#拾取输入积压) | `live-1798101849244563690` 64 次入队，13 次满队列拒绝，合帧投影与两次重开、停服读档通过 | 单人本机，暂停客户端轮询，未测网络丢包 |
| [自然出生与补给](native-horizon.md#自然出生与补给) | `spawn-1798131268406105167` 虚拟前进、跳跃、拾取、俯瞰、回出生点及重登，392 段近景两次一致，独立复读 63 列 504 段 | 地面和俯瞰另有离屏图，实窗待验 |
| [生态与洞穴流送](native-horizon.md#生态与洞穴流送) | `ecology-1798131495999610924` 八处驻留网格、洞穴重登及停服 357 列 2856 段通过 | 八站另有离屏图，实窗待验 |
| [村庄与城堡](native-horizon.md#村庄与城堡) | `structures-1798131662863355078` 正负坐标四站、工具箱、拆墙、取物和两次重开，独立读档核 27 个容器及 2648 段 | 虚拟键鼠与物品栏动作，缺实窗和 egui 指针转移 |
| [方块编辑与遮蔽](native-horizon.md#方块编辑与遮蔽) | `vulkan-1798138255035048086` 两挖一放、五幅深度、缓冲复用、背包拦截、遮蔽和停服 392 段通过 | 直接设置背包状态，缺实窗与双人图形交互 |
| [Linux 联网地形回读](native-horizon.md#linux-联网地形回读) | `vulkan-1798137452938826760` 离线漫游五图，`vulkan-1798137837525155664` 联网 17 图，含东城堡全覆盖、八个生态站和重开洞穴 | 集显单采样离屏，其余站只验周边，未测窗口与持续帧率 |
| [负坐标步行跨区](native-horizon.md#负坐标步行跨区) | `streaming-1798137401026837744` 真实 QUIC 建档、虚拟步行、两边各 56 段换入换出、重登和独立复读 105 列通过 | 近区 CPU 网格，缺实窗与 GPU 视图 |
| [远景缓存重建](native-horizon.md#远景缓存重建与停服复读) | `rebuild-1798102246050924511` 复算 81 根，两次清缓存、拒绝首笔非空上传、重建与重登后 799 份可见记录一致。独立读档仅有 98 列，784 段逐格核对 | 使用 CPU 缓冲，实际设备丢失和显存释放未测 |
| [蒸馏设计器缩放](../../crates/native-ui/README.md#j-页定向验证) | `scale-1798130629235236924` 复现七组越界或同页内容缺失。调整文字留白、输入宽度和排列后 `scale-1798130781797062781` 共 16 组通过。真求解 `design-1798130790316864555`、文件与取消 `design-baseline-1798130801444836660`、三口塔 `column-1798130838790798726` 和五口塔 `reflux-1798130873256569283` 均通过 | CPU 合成六板报告、系统 DPI 1，未验实窗和硬件缩放 |
| [蒸馏设计器图表](../../crates/native-ui/README.md#j-页定向验证) | `design-1798130504492291510` 真求解 21 点、改参旧图、曲线与表格选级、非零残差、越界诊断及失焦重开通过。前四轮保留文本焦点、身份锁路径与滚动中点击失败记录。原取消和文件回环 `design-baseline-1798130528194066749` 复验通过 | 1240×1050 逻辑点，窗口缩放和 GPU 画面待验 |
| [双人泵阀联动](../../crates/native-ui/README.md#双人泵阀联动) | `valve-1798130115739616029` 两端 50% 和 25% 开度分别读到 5.761 和 2.303 L/s，全关和停泵归零，反向重开、7000 L 和 184.300 J 泵功复读通过。共用建档改动后 `assembly-1798130220292474819`、`pipe-1798130262181987542` 均复验通过 | 同进程双连接，双窗、GPU 箭头、弱网待验 |
| [跨高铺管和同格支架](../../crates/native-ui/README.md#跨高铺管和同格支架) | `pipe-1798129990418988888` 双端坏线拒绝和争铺、单人取消与失焦、第二条线 21 段扣料 32 → 11、重开 18 + 21 件和 6500 L 复读通过。泵功 1149.338 J，能量残差绝对值小于 0.000001 J | CPU 布局，实窗端点标记、网格复用和清除待验 |
| [变径罐和双端换热报告](../../crates/native-ui/README.md#变径罐和双端换热报告) | `assembly-1798129708813235584` 直径 4 米高 6 米建罐、双端改泵、两次旧报告失效、反序重登和独立读档通过。首轮 `1798107050462116004` 将异步读数混入设备事实比较，记录已保留。双端热控 `thermal-pair-1798129763109212526` 复验通过 | 同进程双连接，实窗、罐体网格复用和液位压头另验 |
| [三口塔设计和接管](../../crates/native-ui/README.md#三口塔设计和接管) | `column-1798106872281153099` 双端争建、三罐接管、七种坏导入、冻结 3 米设计、建造重开与独立读档通过。首轮 `1798106728639432188` 测试页间时间倒退已修正，五口塔 `reflux-1798106935307225147` 复验通过 | 虚拟输入与 CPU 布局，未测实窗和预览网格复用 |
| [五口塔接管与建造](../../crates/native-ui/README.md#五口塔接管与建造) | `reflux-1798106566435356642` 九路报告、J 保存和 B 导入、四次建造、三通 12 姿态、第五口起管取消、重开后 71 + 4 件和账目复读通过。前两轮 `1798106307151782183` 漏虚拟捕获、`1798106511999660214` 误判三通初始数量，均保留 | 单人 CPU 布局，实窗、网格复用和双端待验 |
| [再沸、部分冷凝和三通分流](../../crates/native-ui/README.md#再沸部分冷凝和三通分流) | `units-1798106045341486127` 核 64 台设备、启用保草稿、冷凝器出口气相摩尔分率 0.51913、两支路分别增 9.193 和 5.107 mol、停机重开与四组物料独立复读。共用检查抽取后双流换热 `flow-1798106065811584025` 也通过 | 单人 TLS QUIC 与 CPU 字框，实窗、模型复用与资源释放待验 |
| [双流换热和密闭罐](../../crates/native-ui/README.md#双流换热和密闭罐) | `flow-1798105718011714615` 实测手动 70%、流动期间更新采样且保留草稿、目标 340 K 受限、停泵和重开。独立核每侧 6000 L、泵功 5720.277 J、能量残差小于 0.000001 J。首轮 `flow-1798105517401362235` 误判身份文件行尾，已保留 | CPU 布局和 TLS QUIC，未验四幅实窗、网格复用与释放 |
| [双端热控冲突](../../crates/native-ui/README.md#双端热控冲突) | `live-1798105089825327358` 实测修订 0 → 2 → 3，手动 25%、旧修订 340 K 私有拒绝、重读提交 350 K，反序重登与独立读档通过。首轮 `live-1798104932839674526` 缺编辑后重绘，已保留 | 未接管换热器，CPU 字框，双实窗待验 |
| [双端委托到期](../../crates/native-ui/README.md#居民委托到期与重连) | `live-1798104016765318463` 全程在线，`live-1798103963489060378` 接单人断线跨过第 14400 拍。两组各三项精确测试通过，含旧票据拒绝、重开、独立读档，声望分别 −1 和 0，库存绷带 11。复用双端启动器后两组复验分别为 `live-1798105393039985432`、`live-1798105318317116118` | 预置已认领委托，CPU 布局，未测长期多轮补给与双实窗 |
| [自然急救 Vulkan 回读](../../crates/native-ui/README.md#自然急救-vulkan-回读) | `aid-Us5lUQct` 七组原图和对照图，28 处文字差异均不少于 516 像素。重开和 11 文件独立审计通过 | Linux 集显，蓝底离屏，未验 Windows 实窗 |
| [自然急救](../../crates/native-ui/README.md#自然受伤与包扎回环) | `aid-xizGotm0` 自然受伤、同点操作、六笔请求、取消与移动中断、短休及同身份重开，精确一项通过。`aid-uZA7tbAL` 补七组连续两帧字框。`aid-audit-7gYJePJa` 核合成双会话与反例。`aid-decode-ed674GW3` [停服复读](native-life.md#急救停服归档)核四格物品、左腿损伤 12 和 HP 97 | 旧急救实窗路线已退役。当前 CPU 回环通过，双窗口与 Windows 实窗尚未复跑 |

### R7 增量和跨层验收

| 链路与入口 | 必须保留的观察与反例 |
| --- | --- |
| 改动 1–4，crafting_bridge、crafting_ui、hud、item_visual_v6 | 38 个唯一配方与练习逐一配对，28 个制作，保留原八项供水翻页和新增五部件材料、工具、磨损、技能及拒绝原因。`EXA_PARTS_RUN` 独立 F0 做 11 次修订，双轴同栈，重开经验 16。另开 `EXA_PARTS_GATE=1`，材料和工具齐备但经验仅为 4 时，动力机制作按钮禁用，无启动票据或待处理请求。63 种图标与模型，部件堆叠 64，无耐久或食用，背包、箱和快捷栏按稳定 ID 显示，未知 ID 不借图标。28／40 像素轮廓互异、覆盖率大于 12%，另核两档照明掉落实图、模型几何和手持避让 |
| 改动 5–7，utility_construction、utility_operation、utility_sandbox | v29 增加 frontier。建站前 8 件、运行前及 F1C 审计 13 件，沙盒从本轮 industry 的 `INDUSTRY_FLOW_FIXTURE` 取 10 件。核紧凑头、模式、同代索引、区域引用、身份、哈希、长度和独占启动，拒旧副本、链接和缺档。沿用 A1 的 15 次制拆、15 次放置、停服账目与三项拒绝，12 件只适用历史 |
| 改动 8–10，survival、action_effects、wiring_v6 | 生前可追踪、死后关闭、继任无旧回执。拾取用精确 ID 消失、本人日志与入账确认；同坐标不合并身份，切档材质正确，复用存活批、及时隐藏释放空批，回到逐件显示。候选过多停粒子不影响真实拾取 |
| [会话](../../crates/client/src/session/online.rs) | 车辆、居民、追踪各自编号，绑定显示时来源、玩家、生命、动作、修订和排他游标。无回执不可当确认，重复、同号异义、过期按钮、队列满、换连接及继任均核不重复提交或扣料。V 释放控制，失焦关闭，恢复不自动捕获。座位等待不补发移动和一次性动作，上下车镜头无拖影，驾驶 ACK 增长、pending 清零、两端车位差小于 0.01 m，远端司机不重复绘为行人 |
| [车辆](../../crates/server/src/voxel/garage)、[驾驶](../../crates/simulation/src/vehicle) | 核装配、道路与障碍、未知列、死亡断线和重启。两人同时检查仅一人能上车，提交时重验版本、视线、干地与下车通道，仅司机能下车。workshop 19 笔请求，带 60000000 mJ 拆机拒绝且两修订不变，取消弃料保余额，确认后可拆。第 9 格存二逐件取空，维修后轴 85→100，收空架。补独立进程同货格争用，旧图形轮未覆盖 |
| [居民与派系事件](../../crates/server/src/voxel/survivors/roster/notice)、[公共投影](../../crates/protocol/src/frontier/notices)、[客户端发布](../../crates/client-core/src/voxel/online.rs) | 巡逻迎客与遮挡、有限库存、声望、商队补给、等待／发布／已认领、排他期限、过期只结算一次、断线与重开保留、继任终止旧单。两端同一可见居民的公告一致且无持有人隐私。重复乱序、跨拍、公告与私有页冲突整拍拒绝。核模型与协议状态，不把 V 面板测试算作独立公告界面验收 |
| [委托](../../crates/server/src/voxel/survivors/roster/tracking) | frontier 缺 3 板拒绝不增修订，接单只本人见，刷新不吞居民回执，交付一次、河谷声望 1。workshop 3 板换 1 绷带，17 项分 16+1，尾页 X=280 无下一页，刷新回 X=24，另一人 0 项。并验游标前插入、游标项交付及陈旧页拒绝 |
| 自然路线 | 种子 12345 新世界，步行采松木 3、石 10、铁矿 27，逐块核瞄准和库存。制板三次、锤、车架、双轴和座共 8 笔，余板 2、石 8、矿 20、锤耐久 31。放架、装三件、检查、上车共 6 回执，核脚踏位移、驾驶员及权威位置。未覆盖自然获得动力机、任意种子和长途 |
| [地面传输](../../crates/client/tests/frontier_ground.rs)与[队列](../../crates/server/src/voxel/live/tests.rs) | 8 项含真实 QUIC。十万件 25 页，第 24、25 页仍不可见，匹配 WorldFrame 才发布，移除上限每拍 16，1025→1024 转内联。正文上限 1 MiB，64 槽余 26 拒绝不推基线、余 27 整批准入。坏序、错拍、截断、旧裸包断开不污染重连。`max_sync_batch_reserves_exactly_twenty_seven_live_slots` 用 `EXA_EXPORT_GROUND_FIXTURE` 导出，传绝对路径 `EXA_GROUND_FIXTURE` 再验权威十万件，缺变量时该分支只验 1 件 |
| [存档](../../crates/server/src/voxel/regions/v29.rs) | 世界清单和 chunks、players、entities、industry、frontier 五类边档，核角色世代、车辆和货物、居民库存、委托、地面、工业控制及账目。旧版、缺档、混代、损坏、尾随、计数错误拒载且无覆盖，发布失败仅撤新件，重启不复活已取物品 |
| [共享输入](../../crates/client/src/distant/r10/r10_input.rs)与[采集](../../crates/render-capture/src/dataset.rs) | 当前采写 v3/37，分开 frame.tick、clock_sync 和输入 seq。读取器绑定消息摘要、登录顺序、分页和损坏边界，服务端拒绝旧协议。离线 `apply_legacy_snapshot` 仅作为本地状态更新路径保留，不解码历史录制格式。 |

### 原生、双端与发布入口

[工作区](../../Cargo.toml)包含两个共享测试包。[原生回归](acceptance.md#原生回归)覆盖分层、三个客户端库独立构建和正式桌面装配。`exa-client` 的集成测试覆盖远景、蒸馏、地面传输、工业和多人联机，[单人回环](../../crates/local-server/tests/singleplayer.rs)随启动实现迁至 `exa-local-server`。窗口与成品分别按[原生实窗](native-window.md)和[独立包](native-package.md)验收。
