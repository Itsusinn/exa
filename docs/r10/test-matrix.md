# 原生客户端验收记录

[原生 Rust + wgpu 桌面程序](../../crates/native-desktop/README.md)的验收分为本机回环、渲染回读、隔离实窗和独立包。复跑命令见[分层验收](acceptance.md)。

## 当前回归分工

默认串行执行 `just check`、`just test`、`just scripts-test`。默认测试包含桌面逻辑和真实回环 QUIC。下表主测负责枚举边界，补充层只验证跨模块连接。标有“专项”的用例需要另行运行。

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
| 远景缓存、视图变更、网格取消与交付 | server/src/voxel/distant、client-core/src/distant、client/src/distant | [双端 QUIC](../../crates/client/tests/distant/stream.rs)检查挖掘后旧结果丢弃、新结果交付、折返和重连。完整覆盖与重建另跑[原生专项](native-horizon.md#远景缓存重建与停服复读) |
| 近远交接、负坐标接缝、几何与碰撞 | [terrain-display](../../crates/terrain-display/)、native-client、native-renderer | render-capture 与 render-replay 核对录制和重放，[MCP](local-mcp.md) 检查实际呈现帧和 PNG，原生渲染器负责 Vulkan 回读 |
| 脚本、打包与依赖层级 | scripts/ 下 Cargo script | 独立包和双窗口在目标桌面专项复核 |

同一行为新增案例优先扩展主测数据表，仅当真实传输、窗口呈现或磁盘重开能发现独立故障时才跨层复验。临时世界按用例隔离，跨进程验收保留编号、文件锁、身份与审计记录；禁止用提高超时或改成忽略测试掩盖默认路径失败。

- **共享测试夹具**：[快照夹具](../../crates/snapshot-fixtures/src/lib.rs)只依赖协议，提供区块、玩家、车辆与居民样本；[工业夹具](../../crates/industry-fixtures/src/lib.rs)只依赖模型，提供回流塔、工艺单元布局与设计报告样本；[原生夹具](../../crates/host-fixtures/src/lib.rs)为各测试创建独立目录与回环服。三者均属 `TestSupport` 层，仅由开发依赖引用。
- **联机回归模块**：[multiplayer](../../crates/client/tests/multiplayer.rs) 按职责划分为 `transport`、`world`、`storage`、`survival`、`succession`、`exploration`、制作和供水子模块，共用[回环权威服](../../crates/client/tests/support/loopback.rs)，停服须成功通知并等待任务退出。

### 专项入口

真实网络回归另跑 `just test-multiplayer`，工业双端运行 `cargo test --locked --jobs 2 -p exa-client --test industry`。跨进程界面与停服审计见 [native-ui 手册](../../crates/native-ui/README.md)与[原生桌面手册](../../crates/native-desktop/README.md#从自然出生到脚踏驾驶)。[供水站查账](../../crates/server/src/voxel/utility_graphics/audit.rs)核对投产时间线与成品包写回，[远景停服复读](../../crates/server/src/voxel/live/tests/horizon.rs)确认远景预览未写入存档。

| 实窗入口 | 核对的交互 |
| --- | --- |
| [`--native-window`](native-window.md) | 离线首击捕获、转向、失焦清键与缩放 |
| [`--native-menu`](native-menu.md) | 首页、设置持久化与退出 |
| [`--native-world`](native-world.md) | 单人生存 UI、聊天、关服与同身份重开 |
| [`--native-industry`](native-industry.md) | 工业设备、仪表与设计文件 |
| [`--native-drops`](native-drops.md) | 双窗口地面拾取、分页发布与批绘交接 |
| [`--native-horizon`](native-horizon.md) | 远景覆盖、植被、光照过渡与近远交接 |

上述六项通过 Windows [隔离启动器](native-window.md) 发出 MCP 场景请求。Linux 在 Xvfb 上单独运行[单人和双端验收](local-mcp.md)，默认 `just test` 不启动实窗。硬件回读与长时负载按各模块要求使用精确测试名与 `--ignored --exact --test-threads=1`。独立包走[成品验收](native-package.md)。

## Linux 原生窗口联机

本次迁移在 Xvfb 与 Mesa 软件 Vulkan 上通过了 `just mcp-test smoke` 和 `just mcp-test multi`，包括 960×600 的实窗截图、单人生存保存重开和双端互见与退出。另在 AMD RADV 硬件上通过了[离线漫游和联网地形回读](native-horizon.md#linux-联网地形回读与方块编辑)，后者在 16 个视角核对了 29,252 个不透明深度样本。Windows GNU Debug 交叉包已核对 9 个成员、文件摘要与构建特性。Windows 实窗仍待实机复验。

[MCP 自动验收](local-mcp.md#linux-自动验收)由脚本创建虚拟显示，覆盖菜单、缩放、截图、生存重开与双端玩家互见。还可直接验证发布所用的普通 `desktop` 客户端（虚拟输入 + Vulkan 软件或硬件驱动），隔离目录统一放在 `target/` 下，分别指定世界、证书、UUID、设置、设计文件与回环端口：

- `exa --demo --capture <绝对路径> --capture-frames 64` 与无参数首页可验证中文排版、离线漫游 16 列 128 段近区与正常退出。
- `exa --singleplayer --capture <绝对路径> --capture-frames 3` 与 `cargo +nightly -Zscript scripts/dev.rs --capture <绝对路径> --capture-frames 3` 可验证内置服与独立服的 QUIC TLS 登录、近区就绪（内陆 49 列 392 段、世界角落 16 列 128 段）、照片材质绘制、退出保存及同身份重开。
- 短帧自动截图只等待合法近区就绪，不代表 2 公里远景满覆盖、物理键鼠输入、系统音频设备或 Windows 实机表现已通过。

## R7 行为验收矩阵

当前协议 37、世界 v29、工业 v8。以下汇总原生路径已具备的自动化/离屏/实窗覆盖及仍待在 Windows 实机补齐的缺项。

| 范围 | 现行验证覆盖 | 仍待补齐的缺项 |
| --- | --- | --- |
| 窗口、菜单与基础生存 UI | [离线漫游](native-window.md)、[首页菜单与证书重试](native-menu.md)、[单人生存重开](native-world.md)，以及[界面缩放与中文排版测试](../../crates/native-ui/README.md#生存-hud-和面板缩放) | Windows 实体键鼠、系统 IME、跨屏物理 DPI 切换、最小化与切窗焦点恢复 |
| 生存生理、制作、自救与继任 | [桌面回环](../../crates/native-desktop/README.md#出生补给野果与短休)覆盖补给、寒区庇护、受伤包扎、死亡继任、遗物回收、新档采木制作、城堡拆解修理及双进程争料/救援 | 真实音频设备听感、双客户端实窗交互 |
| 生存供电供水与沙盒工业 | [桌面供电供水检查](../../crates/native-desktop/README.md#生存供电供水检查)、[工业检查与设计器回环](../../crates/native-ui/README.md#设备检查与过程控制)、[工业沙盒实窗](native-industry.md) | 仪表深度补偿后的 Windows 成品包供水站重开与写回复验、双实窗并发操作 |
| 角色、车辆、居民与委托 | [渲染器离屏专项](../../crates/native-renderer/README.md#步行角色)验证角色关节、车辆入座、第一人称手与动作碎屑；[桌面工坊与争用回环](../../crates/native-desktop/README.md#从自然出生到脚踏驾驶)验证自然驾驶、货格/驾驶座争用、居民交易与委托到期 | 双实窗驾驶与交互表现、弱网长时运行 |
| 大集合地面物品与近远交接 | [双窗口地面物品实窗与连续拾取回环](native-drops.md)覆盖 1,026→1,024 切档、十万件单行补位、输入积压、保护圈上传调度与双进程争用 | 多显卡持续帧率与显存释放测量 |
| 2 公里远景、天气与画质管线 | [远景实窗与流送回环](native-horizon.md)、[渲染器离屏专项](../../crates/native-renderer/README.md#实机验收)覆盖森林 81 根满覆盖、缓存重建、负坐标跨区、照片材质、近景植被、日月降水与水面、FXAA/MSAA/TAA、四层方向光阴影、近区体素间接光及屏幕空间遮蔽/反射 | 持续移动闪烁检查、多分辨率/多显卡 GPU 耗时与显存基线、正式画质分档标定 |
| 独立打包与跨平台构建 | [Windows 独立包验收](native-package.md)与 Linux MinGW-w64 交叉包校验（9 项成员、许可清单、PE 导入表与存档写回审计器） | 当前提交在干净 Windows 环境下的 Debug/Release 成品实窗全场景复验 |

### 跨层不变量核对要点

- **会话与票据**：车辆、居民、委托追踪、制作、食水护理、供电供水与工业控制各自维护请求序号与显示时作用域；无权威回执不得视作确认，失焦、换页、死亡、继任或断线立即作废未发草稿与旧票据。
- **地面传输与发布**：超过 1,024 件时 `GroundPage` 基线须与对应 `WorldFrame` 整批通过校验后同时发布；服务端 64 槽实时队列整批预留时钟、分页与快照，不足时不推进基线并在广播后断开慢端。
- **存档完整性**：世界 v29 清单与 `chunks`、`players`、`entities`、`industry`、`frontier` 五类边档同批原子提交；任何版本不符、缺档、混版、重复键、未知工具冲突或交换账目失衡均拒载且保持磁盘原件不变。

### 原生、双端与发布入口

[工作区](../../Cargo.toml)通过[分层验收](acceptance.md#原生回归)检查依赖层级、客户端分包独立构建与正式桌面装配。`exa-client` 集成测试覆盖远景、蒸馏、地面传输、工业与多人 QUIC，[单人回环](../../crates/local-server/tests/singleplayer.rs)位于 `exa-local-server`。实窗与成品包分别按[原生实窗](native-window.md)和[独立包验收](native-package.md)执行。
