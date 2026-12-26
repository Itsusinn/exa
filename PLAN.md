# exa — Rust + wgpu 架构与验收

**正式客户端入口已全面切换为原生 Rust + wgpu（`exa-desktop`），Windows 实机键鼠、双窗口交互、画质分档与独立包写回验收仍在进行。** 当前协议为 37、世界归档为 v29（`DNG3D001`）、工业归档为 v8（`DNGIND08`）。

- **已落地范围**：R1–R7 的生存世代、伤势与恢复、聚落搜刮与跨区道路、局部丧尸调度与视听寻路、随身制作与职业、生存供电与双罐净水、车辆驾驶与居民委托，以及沙盒工业 1–5D（含两点铺管、双流换热、二元稳态蒸馏设计与独立工艺单元）和 2 公里只读远景体积流均已接入原生端。
- **原生宿主与界面**：[原生桌面](crates/desktop/README.md)统一管理 Windows 与 Linux 窗口、虚拟输入、音频与设备生命周期；[客户端状态层](crates/client-state/)负责预测和重放，[会话层](crates/client-session/)维护网络连接，[运行时](crates/client-runtime/README.md)负责输入、场景切换与环境驱动。[渲染器](crates/renderer/README.md)提供照片材质、近景植被、动态昼夜天气、方向光阴影、近区体素间接光及屏幕空间遮蔽/反射；[游戏界面](crates/ui/README.md)覆盖角色三页签（背包/状态/任务）、按键绑定、开局引导与时段建议、连续制作及准星目标信息（WAILA）。共享音频、工业模型与纹理从 [assets/](assets/) 编译期嵌入。
- **当前验收重点**：Linux 已完成逻辑回归、TLS QUIC 回环、Xvfb 隔离窗口与 Vulkan 离屏回读；[R7 行为验收矩阵](docs/r10/test-matrix.md#r7-行为验收矩阵)与 [Windows 独立包验收](docs/r10/native-package.md)记录剩余实机与成品缺项。

玩家操作见 [README.md](README.md)，构建、测试与协作约定见 [AGENTS.md](AGENTS.md)，状态归属与失效条件见[运行时状态机索引](STATE_MACHINES.md)。过往里程碑与重构实测记录可查 Git 历史（如 [`2dfee7f6`](https://github.com/Itsusinn/exa/blob/2dfee7f6/PLAN.md) 与 [`0d52dae7`](https://github.com/Itsusinn/exa/blob/0d52dae735977d994f4d7b26c5d1539a49a37fa2/PLAN.md)）。

## 待验收

- [ ] **实机键鼠与窗口**　离线漫游和单人游戏中检查行走、跳跃、碰撞、鼠标捕获与释放、菜单和聊天输入隔离。切换 DPI、缩放窗口、最小化、失焦再返回，确认画面、焦点和按键状态恢复正常。
- [ ] **两个独立客户端**　连接同一权威服，核对移动同步与纠正、近战与敌人攻击、拾取、背包、共享箱子、方块编辑、聊天和死亡复活。断线重连后检查状态与退出清理。
- [ ] **画面与性能**　对照移动画面检查闪烁、远景粗化和近远交接。测量多种显卡、分辨率下的 GPU 耗时与显存，覆盖双客户端、长时探索、远景回退池满载及工业负载，据此制定画质分档。

## 当前架构

查找状态的归属、事件、失效条件和回归入口，见[运行时状态机索引](STATE_MACHINES.md)。

运行时按生命周期拆分状态。[宿主](crates/client-runtime/src/host.rs)持有场景和停服后的去向，[会话](crates/client-session/src/session.rs)持有连接与请求，[客户端状态](crates/client-state/src/voxel/online.rs)按来源校验并发布整帧。输入界面保留交互所需的票据，制作取消、驾驶暂停和铺管请求直接读取所属层的状态。[桌面](crates/desktop/src/lifecycle.rs)在等待保存时继续处理事件，渲染资源按设备、场景和帧分别失效。协议与存档版本保持不变。

近区地形以 [`PalettedSection`](crates/simulation/src/grid/section.rs) 为唯一常驻段类型。[网格](crates/simulation/src/grid.rs)以 `Arc` 共享快照，值相同就跳过写入。压缩段已包含目标方块时只改对应槽位，遇到新方块类型时展开这一段。未变化段继续与旧快照共享。两条输出路径保持既有版本和字节布局。

- 网络首发与编辑广播共用 [`chunk_message`](crates/server/src/voxel/streaming.rs)，按协议 37 展开为 4096 格。[协议层](crates/protocol/src/wire.rs)统一双方 MessagePack 编解码和长度检查，客户端校验后将解码所得的方块数组移入网格。
- 存档通过[借用视图](crates/model/src/palette.rs)把原始段、单色段和压缩段交给[数值编解码器](crates/codec/src/section.rs)。它按实际使用的方块 ID 升序建表，忽略编辑后不再使用的标签。[服务端](crates/server/src/chunk_data.rs)负责稳定名称、区块 v3 的 rkyv 布局和领域校验。[区域写入](crates/server/src/voxel/regions/write.rs)仍复用未变化的文件，以世界 v29 清单替换为提交点。

[Rust 形式化验证](verification/README.md)使用 `--no-cheating`。下面分别列出两个入口的项目验证项，二者共享调色板证明，计数有重叠。

- `just verus` 通过 190 项，覆盖时钟与日历、背包与物品归属、生存死亡与继任、16³ 区块段磁盘与内存调色板、输入确认与重放、铺管扣料与设备表提交、工业组发布、存档调度与蒸馏任务。
- `just vest` 通过 128 项，覆盖[地形、接收与网格槽位](verification/README.md#v7-地形与调度)、生产使用的[存档公共头](verification/README.md#v8-存档公共文件头)、[网络帧](verification/README.md#v9-网络帧)与[远景瓦片载荷](verification/README.md#v10-远景瓦片载荷)，以及[区块调色板位布局](verification/README.md#v11-区块调色板位布局)。

供电调度、取净水与批量领取、工业拓扑与浮点守恒审计、区块表查找、写时复制、距离和视线计算、MessagePack 正文和网络投递、GPU 上传、Tokio 调度、rkyv 和完整世界恢复仍在形式化证明范围外，由原生测试覆盖。

| 模块 | 职责 |
| --- | --- |
| [desktop](crates/desktop/src/main.rs) | 唯一正式入口 `exa`，启用 `desktop`。负责 Windows 和 Linux 窗口、事件、音频设备、菜单装配和退出。 |
| [client-runtime](crates/client-runtime/src/host.rs) | Controller 协调启动、焦点和虚拟输入，Host 持有会话并调度固定步、插值和场景切换。[地形模块](crates/client-runtime/src/terrain.rs)协调网格生成与上传。 |
| [ui](crates/ui/src/lib.rs)、[renderer](crates/renderer/src/lib.rs) | 分别生成 egui 界面与 wgpu 场景，主线程管理 GPU 资源。 |
| [client-state](crates/client-state/)、[client-session](crates/client-session/) | 前者负责状态、预测和重放，后者负责会话、Quinn/QUIC、输入提交、插值和 CPU 网格。网络与磁盘工作在后台执行。 |
| [simulation](crates/simulation/) | 共享 Rapier 运动、体素与实体碰撞、射线、铺管、接罐与水源判定，以及随身制作、装料和领取的预检与结算。只从模型层取得工作区领域数据。 |
| [protocol](crates/protocol/) | 定义消息和版本，负责序列化适配、设备记录转换与领域类型的兼容导出。 |
| [model](crates/model/)、[industry](crates/industry/) | 前者定义时钟、玩家输入与身体状态、背包与物品、网格边界、车辆动作、配方、职业技能、设备事实、几何与设计，后者计算物性、工业过程、蒸馏设计、电网连通和功耗。求解器只读输入快照。 |
| [codec](crates/codec/) | 纯 Rust 二进制编解码。处理区块调色板数值转换，用 Vest 组合器验证公共归档头、网络帧和磁盘位布局。网络适配器负责流读写，服务端管理文件和映射生命周期。 |
| [server](crates/server/) | `serve_world` 独占权威世界，处理命令、hecs 实体、战斗、制作计时与提交、生成、同步、工业调度、供电与库存记账和保存。单人通过回环 QUIC 使用同一服务端逻辑。 |
| [local-server](crates/local-server/src/lib.rs) | 桌面注入单人启动函数。工作线程持有存档锁，提供当次证书，退出时等待权威服停机并完成保存。 |
| [item-catalog](crates/item-catalog/src/lib.rs) | 共用物品资源供服务端、离线漫游和本地化使用。联网时以登录表为物品事实来源。 |
| [本地 MCP](crates/desktop/src/mcp.rs) | [Linux 验收脚本](scripts/acceptance.rs)通过标准输入输出驱动实际桌面客户端。Windows [启动器](crates/desktop/examples/acceptance.rs)负责非输入桌面、进程回收和结果复核。发布包只在外部验证。 |
| [industry-fixtures](crates/industry-fixtures/)、[snapshot-fixtures](crates/snapshot-fixtures/)、[host-fixtures](crates/host-fixtures/) | 仅供测试。快照夹具只依赖协议，连接、时钟推进和断言由各层负责。工业布局和[设计报告样本](crates/industry-fixtures/src/design.rs)只依赖模型。报告样本用于回执和显示测试，物性与守恒测试使用真实求解结果。原生回环测试按需启动本地权威服，使用独立的测试目录、身份和证书。 |

### 依赖与单人服边界

- [依赖规则](scripts/layers.json)与[检查器](scripts/check_layers.rs)（`just layers`）校验全特性、全平台的直接与传递依赖；[CI](.github/workflows/verus.yml) 同时对比合并基线。`exa-simulation` 的工作区生产依赖限于 `exa-model`；客户端状态、会话、控制器、UI 与渲染器的生产依赖树均不得引入 `exa-server`、`exa-local-server` 或 `TestSupport` 层夹具。详见[依赖检查](AGENTS.md#依赖检查)与[当前回归分工](docs/r10/test-matrix.md#当前回归分工)。
- 桌面通过 [`Controller::open_with_launcher`](crates/client-runtime/src/controller/startup.rs) 注入本地服启动函数，单人与多人共用同一 QUIC 客户端和权威模拟，离线漫游仅加载本地只读演示。[连接生命周期](crates/client-session/src/session/connection.rs)将本地服保存与网络线程退出解耦，主动断开立即停止收发并丢弃旧事件，保存完成前禁止切换本地世界。

### 世界流送、设备与空间查询

- **近远景地形**：世界 X/Z 范围 `[-32768, 32768)`、高度 128，按 16³ 分段。[近区范围](crates/protocol/src/voxel/near.rs)最多 49 列 / 392 段，按世界边界裁剪，供目的地就绪、居民公告、委托追踪和车辆覆盖共用。2 公里远景只读复用同一地形生成器逐方块归约，不写探索事实或扩大交互范围。[地形覆盖模块](crates/client-runtime/src/terrain/coverage.rs)管理父子瓦片的可见性、上传票据和旧网格退役。
- **设备几何与管路**：建造预览、放置、地面物品遮挡与跨段可见性共用[整数占地](crates/simulation/src/equipment/footprint.rs)，角色碰撞仍取实际形状；客户端在任一相交区块段驻留时保留设备，几何变更才触发待确认输入重放。两点自动铺管保留 32 段和 8,192 次搜索上限，装配检查与流量审计共用服务端安装规格基线。
- **局部空间索引**：丧尸按 4 米水平格索引，依存活玩家距离分 ≤16 m（30 Hz）、16–32 m（5 Hz）与休眠三档调度，仅同步 X/Z ±48 m 内目标。[聚落角色编号](crates/model/src/population.rs)以高 8 位 `0x81` / `0x82` / `0x83` 区分室内丧尸、河谷救援队与道路工程队居民，低 24 位编码归属列。车队按相交列与编号双路径查询，地面物品超过 1,024 件时启用 4 米立方格空间索引与按模型批绘。

### 权威模拟、同步与存档

- **输入、整帧校验与限流**：保持 30 Hz 固定步长，输入进入有界发送队列后才更新预测；`World3d.seq` 确认最后已执行输入，快照通过[整帧校验](crates/protocol/src/frontier/frame.rs)（含匹配的分页地面物品基线）后原子发布并重放未确认输入。[权威服](crates/server/src/voxel/delivery.rs)按连接维护 64 槽实时队列与 2 槽远景队列，实时快照整批预留槽位，关键回执或快照入队失败即断开慢连接。
- **玩法规则与工业求解**：编译期嵌入的 [`gameplay.toml`](crates/server/assets/gameplay.toml) 与登录下发的物品/配方目录由权威服统一结算；持续动作（短休、包扎、制作）互斥，每步先结算伤害与死亡再推进动作。[industry](crates/industry/) 独立求解 PR78 物性、水力、双流换热、工艺单元、二元稳态蒸馏设计与六邻接电缆电网（生存模式优先保障管组泵功，再按设备 ID 分配取水与净水余电；含塔管组仍暂停运行），服务端审计组身份与物料能量守恒后才提交权威状态。
- **原子存档**：[归档写入](crates/server/src/archive_io.rs)以 `write_all` 顺序写出文件头与载荷并执行 `sync_all`，重命名[世界 v29 清单](crates/server/src/voxel/regions.rs)是唯一提交点，共同绑定区块 v3、玩家 v1、实体 v2、[工业 v8](crates/server/src/industry_data.rs)（库存须与交换账目平衡）和[车辆居民 v1](crates/server/src/frontier_data.rs)。发布前复用读档校验，失败仅清理本次排他新建文件。

## 兼容边界

1. **世界和归档**　只读写世界 v29 和对应的五类归档，旧版、缺档、混版、重复键或账目不平均在加载入口拒绝且不覆盖原文件。当前清单已固定的道路规则、探索边界与语法合法的未知物品 ID 原样往返；协议 37 物品行保留 `legacy_name` 字段以维持物品目录的字节兼容性，不作名称查找或迁移。未来获批的格式升级须先经[版本入口与成套备份](crates/server/src/voxel/versions.rs)完整校验并备份原档，再按区域写入顺序原子替换清单。
2. **桌面表现**　角色、手持、工业设备、植被、水面、昼夜天气、世界音频与远景统一使用当前原生渲染路径。画质选项、独立世界音量、设备能力回退、流式加载期间的父层覆盖与测试探针各自保留，不切换历史渲染分支。
3. **启动和验证**　仅识别 `EXA_*` 环境变量，默认从当前 `exa` 用户目录读取身份、设置和设计文件。[分层验收](docs/r10/acceptance.md)包括[隔离实窗](docs/r10/local-mcp.md)、原生 Vulkan 回读和[发布包复核](docs/r10/native-package.md)。

## 回归检查

代码改动串行运行 `just check`、`just test`、`just scripts-test` 和[对应专项](AGENTS.md#常用验证入口与形式化验证)。网络改动加跑 `just test-multiplayer`，单人生命周期见[回环测试](crates/local-server/tests/singleplayer.rs)。窗口与输入使用虚拟输入，画面通过实际图形会话或原生 Vulkan 回读验证。发布前在 Windows 运行 `just export-debug`、`just export-release` 并实测产物。使用 `target/` 下的隔离存档、证书和独立端口，不执行 WASM 检查。

[状态转换回归](STATE_MACHINES.md#验证入口)已在 Linux 通过工作区、脚本与多人 QUIC 测试。独立 Xvfb 和 Lavapipe 验证了单人保存重开、虚拟输入和双客户端加入退出。RX 7900 XTX 的 Vulkan 回读覆盖抗锯齿切换、断线时的间接光、角色和手部动作、水面深度、按键冲突、箱子预览、跨页存取和开局引导。Windows 实机键鼠、声卡与长时负载仍待验证。
