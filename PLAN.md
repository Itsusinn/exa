# exa — Rust + wgpu 架构与验收

**2026-12-25，R10 的正式客户端入口已切换为 Rust + wgpu，Windows 实机和独立包验收仍在进行。** Linux 已支持 X11 窗口及独立服联机，详见[验收记录](docs/r10/test-matrix.md#linux-原生窗口联机)。

R1–R3 建立了生存角色世代、伤势与恢复、聚落搜刮和跨区道路的基础规则。

R4-A 至 F 已接入局部丧尸调度、视线与目击记忆、动作听觉、地面寻路、首次探索聚落时的室内丧尸和客户端空间脚步。

R5 在生存模式加入[随身制作与职业](README.md#随身制作与职业)。徒手采木石，按 Tab 打开背包，再按 C 制板、做石刀和石锤。可以制作储物家具，清空并收回家具后拆出木板、布料或废金属，再制绷带、修撬棍。每代可选一次职业，也可从零练习。

R6 在随身制作中加入[生存供电与双罐净水](README.md#生存供电与双罐净水)。用木料或煤矿石发电，通过电缆驱动工业泵、取水机和净水器，可整批领取随身饮用水，无独立电池。保留 H 直饮、K 应急补给和沙盒测试动力及工业指令。

R7 加入车辆装配、驾驶、货箱、居民交易与求援委托。地面物品由会话按权威快照发布，大集合按模型批绘，拾取仍按唯一 ID 结算。

### R10 原生迁移进度

当前 Rust + wgpu 迁移以 R7 `5f33eebc` 为基线，沿用协议 37、世界 v29 和工业 v8。原生宿主复用共享模拟和会话，桌面按需启动单人权威服，独立服务端不依赖窗口或显卡。

- [原生客户端](crates/native-client/README.md)处理输入、预测、联机和会话切换。[原生桌面](crates/native-desktop/README.md)承接 Windows 与 Linux 窗口、虚拟输入、音频与设备生命周期。[渲染器](crates/native-renderer/README.md)负责 wgpu 场景和资源，[游戏界面](crates/native-ui/README.md)使用 egui。
- [R7 行为验收矩阵](docs/r10/test-matrix.md#r7-行为验收矩阵)分别记录原生回归、回放、图形、实窗、联机、存档和成品证据。Linux 的逻辑与回环测试、Windows 交叉编译检查均单列。受伤包扎实窗、多人同步、远景与长帧、兼容性和发布回归仍有缺项。
- [Windows 独立测试包](docs/r10/native-package.md)分 Debug 和 Release 检查。建站仪表深度修正后仍需重新取得实窗建站、投产、成品重开与写回的完整证据。按用户要求提前切换启动、构建和发布入口。原生程序从 [assets/](assets/) 内嵌共享音频、模型和纹理。

玩家操作见 [README](README.md)，构建、测试与协作约定见 [AGENTS.md](AGENTS.md)。历次实现细节和测试日志可查 [精简前的计划](https://github.com/Itsusinn/exa/blob/0d52dae735977d994f4d7b26c5d1539a49a37fa2/PLAN.md)。

### 角色面板和按键绑定

Tab 打开[角色面板](crates/native-ui/src/inventory/grid/board.rs)，默认保留背包。状态页显示生命、生存读数、六处伤势和护理操作。[任务页](crates/native-ui/src/hud/goals.rs)复用 F1 的教学进度与时段建议，读取本人的当前委托页，收起 F1 后仍可回顾。Linux 虚拟输入覆盖切页和失焦，Vulkan 回读检查了宽窄窗口的状态、任务、真实包扎进度与取消按钮。另在隔离 Xvfb 窗口进入单人生存新档，使用虚拟输入和 Vulkan 软件渲染核对 1280×800 的背包、任务、状态和 Esc 菜单，关闭后确认已停服并返回首页。

Esc 菜单的[按键绑定](crates/native-ui/src/menu/bindings.rs)复用本机设置的保存与重试流程。17 项[世界操作](crates/native-client/src/input/bindings.rs)支持字母键和空格，面板快捷键和文字输入独立。建造、设计、制作、设备检查和车辆居民面板共用[焦点轮转](crates/native-ui/src/focus.rs)，各自决定可选项和按键冲突处理。[桌面测试](crates/native-desktop/src/ui/tests.rs)验证修改后立即应用和重启读回，另有按键冲突、失焦取消与恢复默认测试。尚未在 Windows 和实体键盘上验收。

### 开局引导与交互反馈（2026-12-26）

生存模式的 [F1 开局目标](crates/native-ui/src/hud/goals.rs)依次引导移动、采木、打开背包、制板和制刀。随身材料允许跳步，持有石刀或收到对应制刀动作的成功完工回执后自动收起。临时进度按会话和角色世代隔离，仅将教学完成标记写入[本机设置](crates/native-client/src/settings/storage.rs)。[单人回环](crates/native-desktop/src/ui/world/tests/station/drive/practice.rs)验证自然采集、制刀、收纳和重开，Vulkan 回读另用持刀夹具检查 F1 回顾和窄屏布局。

教学完成后，[F1 生存建议](crates/native-ui/src/hud/survival.rs)根据随身物资、同步时刻和庇护读数变化。17:00 开始提醒备好庇护，夜间沿用 19:00 至次日 06:00 的体温规则。单人回环核对重开前后的物资、雪地补顶和短休，双人 QUIC 验证拆墙后庇护变化。[受控时刻测试](crates/native-ui/src/hud/tests/goals/survival.rs)覆盖天亮、恢复白天提示及观察中断。跨时段 Vulkan 回读使用模拟快照，未在真实世界等待整夜。

[游戏画面](crates/native-ui/src/hud/display.rs)左上角显示生命、食水、疲劳与短暂反馈，右上角显示时刻、同帧天气与目标。玩家编号和世代移到行动记录，身体页保留精确读数。[准星提示](crates/native-ui/src/hud/readings.rs)优先显示当前目标的操作与放置成本。[生存预警](crates/native-ui/src/hud/alerts.rs)在流血与两项伤害倒计时并发时合并倒计时，保留包扎建议。以上状态不写入世界存档。

[食水预览](crates/native-client/src/host/inventory/body.rs)按登录物品表和本人状态计算一份的实得与溢出。超过 95% 时收起对应饮食建议，超过 65% 时不推荐会溢出的随身食水。两项阈值只影响提示。[身体页与 HUD](crates/native-ui/src/vitals.rs)分别显示个人采果倒计时、上次采集点在尝试时的综合等待和出生区补给冷却。Linux 单人重开与双人 QUIC 验证食水操作，满值和更换采集点用夹具覆盖，Vulkan 回读检查了 430×370 下的预览与倒计时。

[制作页](crates/native-ui/README.md#随身制作与职业)优先列出可准备配方，支持教学定位、分类、中文搜索和同角色浏览恢复。[连续制作](crates/native-ui/src/crafting/batch.rs)逐件等待完工并重新预检。Linux 单人回环验证了两份松木做三次时产出八块木板后停止，以及主动停止、离页、换页和失焦。Vulkan 回读检查了松木定位、窄屏列表和连续制作确认页。

[背包与容器](crates/native-ui/src/inventory/grid/board.rs)在宽屏并排显示，窄窗按侧或行切换。快捷栏固定在底部，跨页保留来源和选取数量。[会话](crates/client/src/session.rs)直接返回发送结果。只有移动请求入队成功，界面才清空选择并等待同步。Linux [单人回环](crates/native-ui/src/inventory/tests/online/pages.rs)验证分半存入、重开后跨页取回和键盘快移，另检查 18 组尺寸与缩放下的全槽导航。[双人争用](crates/native-desktop/src/ui/world/tests/station/workshop/warehouse/aisle.rs)核对撬棍归属和双方提示。满箱与其他玩家随后存入的画面用合成快照，满箱回滚由服务端测试覆盖。

[编辑请求](crates/client/src/session/building.rs)未入队时，[控制器](crates/native-client/src/controller/commands.rs)根据失败原因提示重新瞄准、准备塔体设计或重试。入队后，[方块反馈](crates/native-client/src/controller/feedback.rs)复用本次射线命中结果，最多观察 850 毫秒。目标格、背包修订和单格增减吻合时显示物品变化。请求重叠或证据不足时可能显示「未确认」。制作沿用本人的权威回执。[离线漫游](README.md#离线漫游)保留只读练习场，隐藏固定生命值与空快捷栏。

[方块轮廓与近处照明](crates/native-renderer/README.md#方块轮廓与近处照明)在原生三维场景中显示选中表面和按朝向绘制的放置预览。Linux Vulkan 单人沙盒回环向下挖掘八次，核对站立放置被拒后背包不变、没有碎屑，起跳后放置成功。夜间画面用 20 时的天空参数，窄坑自救提示与三维场景分别回读。

Linux 隔离实窗使用虚拟输入，覆盖首击控制、采放、开箱、漫游走跳与碰撞、背包、菜单和返回首页。[单人生存回环与 Vulkan 回读](crates/native-ui/src/crafting/tests/online.rs)覆盖松木制板、采果、操作拒绝和背包变化。分区布局以纯色背景检查 1280×800 的 1.875 倍和 430×370 的 1.25 倍画面。多风险画面采用合成状态，另用[急救回环](crates/native-ui/src/inventory/tests/online/aid.rs)检查实际包扎。Windows、实体键鼠与双客户端实窗仍待验收。

### 准星目标信息（WAILA）

[顶部卡片](crates/native-ui/src/hud/target.rs)按当前视角的[首个可见方块](crates/native-client/src/host/industry/blocks.rs)和本次登录物品表显示名称、图标与采集条件。按住 Shift 查看随身数量和坐标，保留飞行下降。瞄准界面沿用现有交互距离、家具分件和遮挡判定。窄窗让卡片与两侧读数分行，空间紧张时保留生命和食水数字。

[共享射线查询](crates/simulation/src/targeting/frontier.rs)分别返回与建造、采集和角色可见性相关的命中信息。HUD 与渲染器复用同一视角下的查询结果。只显示最近可见丧尸的生命条和读数，其他玩家只遮挡，Shift 距离量到目标表面，近战仍由服务端判定。单人回环实测丧尸受击从 30/30 降到 20/30，移开准星后卡片消失。重叠、遮挡、死亡与最远距离由可控场景覆盖。

[容器预览](crates/native-client/src/host/inventory/preview.rs)在按住 Shift 持续瞄准同一可达容器 300 毫秒后申请临时访问，显示当前占用、首组物品与剩余项数。普通瞄准只展示总容量，飞行时保持下降。[双人回环](crates/native-ui/src/inventory/tests/online/target/preview.rs)检查在医疗柜与箱子之间切换、他人取物、正式开箱与争用。Linux Vulkan 回读覆盖空箱、非空箱、等待访问和松键。

[设备卡](crates/native-ui/src/hud/target/device.rs)核对设备编号与修订后读取 [E 页仪表](crates/native-client/src/host/inspection/instruments.rs)。储罐显示物料、液位和净流入，管道和阀门按端口朝向与流量正负显示流向，三通只显示总流量。泵按同步流量和[模型压升](crates/process/src/process/pump_power.rs)推算液压功率。建造和铺管提示优先。[单人回环与 Vulkan 回读](crates/native-ui/src/inspection/tests/online/flow/target.rs)核对泵、管道与储罐的同帧流量，另用[桌面回环](crates/native-desktop/src/ui/world/inspection/tests/utility/screen.rs)检查电缆与空手切换。反流、弯管、缺电和并发警告由[可控场景](crates/native-ui/src/hud/tests/scales/equipment.rs)覆盖。

[热过程与塔体](crates/native-ui/src/inspection/tests/online/target.rs)复用分侧仪表，分别显示热量方向、流量与温度。规划塔没有在线测点。[设计器](crates/native-client/src/host/design.rs)只在关闭时从已校验的本人报告保留一份温度摘要，按完整设计匹配顶板、底板和再沸器设计值。四组工业回环覆盖换热器、冷凝器、再沸器、三口塔和五口塔，核对停服重开与摘要失效。Linux Xvfb 隔离实窗通过虚拟输入在 1280×800 和 430×370 查看停泵的换热器及三维场景。运行中读数使用独立 Vulkan 界面回读。

Linux [单人和双客户端回环](crates/native-ui/src/inventory/tests/online/target.rs)检查瞄准、移开、失焦及两名玩家各自的按键。Vulkan 纯色背景回读覆盖 1280×800 原比例及 1.875 倍、430×370 的 1.25 倍，另以模拟伤势检查并发预警。未验证 Windows 或实体键鼠。

## 待验收

- [ ] **实机键鼠与窗口**　离线漫游和单人游戏中检查行走、跳跃、碰撞、鼠标捕获与释放、菜单和聊天输入隔离。切换 DPI、缩放窗口、最小化、失焦再返回，确认画面、焦点和按键状态恢复正常。
- [ ] **两个独立客户端**　连接同一权威服，核对移动同步与纠正、近战与敌人攻击、拾取、背包、共享箱子、方块编辑、聊天和死亡复活。断线重连后检查状态与退出清理。
- [ ] **画面与性能**　对照移动画面检查闪烁、远景粗化和近远交接。测量多种显卡、分辨率下的 GPU 耗时与显存，覆盖双客户端、长时探索、远景回退池满载及工业负载，据此制定画质分档。

## 当前架构

查找状态的归属、事件、失效条件和回归入口，见[运行时状态机索引](STATE_MACHINES.md)。

[Rust 形式化验证](verification/README.md)在 V11 合计通过 244 项，R6-G1 复跑通过 245 项。两个入口都使用 `--no-cheating`，计数不含依赖，重复验证的 41 项只计一次。

- `just verus` 通过 167 项，含 R6-G1 新增的 `UtilityInventory::clone` 返回值检查。已有规格覆盖时钟与日历、背包与物品归属、输入确认与重放、铺管扣料与设备表提交、工业组发布、存档调度与蒸馏任务。V4 的 56 项仍直接验证 16³ 区块段的磁盘与内存调色板。两者共用按字打包和读取内核，分别保留 ID 排序和首现顺序。
- `just vest` 通过 119 项，含 [V7 地形、接收与网格槽位](verification/README.md#v7-地形与调度)。[V8 存档公共头](verification/README.md#v8-存档公共文件头)、[V9 网络帧](verification/README.md#v9-网络帧)与 [V10 远景瓦片载荷](verification/README.md#v10-远景瓦片载荷)在生产中使用 Vest。[V11 区块调色板位布局](verification/README.md#v11-区块调色板位布局)用 Vest 证明动态槽位、非法字拒绝和固定调色板下的逐字往返，保留 V4 执行内核。

供电调度、取净水与批量领取、工业拓扑与设备完整比较、浮点守恒审计、区块表查找、距离和视线计算、网络投递、GPU 上传、Tokio 调度、方块名称解析、rkyv 和完整世界恢复仍在证明范围外。

| 模块 | 职责 |
| --- | --- |
| [native-desktop](crates/native-desktop/src/main.rs) | 唯一正式入口 `exa`，启用 `desktop`。负责 Windows 和 Linux 窗口、事件、音频设备、菜单装配和退出。 |
| [native-client](crates/native-client/src/host.rs) | Controller 协调启动、焦点和虚拟输入，Host 持有会话并调度固定步、插值和场景切换。 |
| [native-ui](crates/native-ui/src/lib.rs)、[native-renderer](crates/native-renderer/src/lib.rs) | 分别生成 egui 界面与 wgpu 场景，主线程管理 GPU 资源。 |
| [client-core](crates/client-core/)、[client](crates/client/) | 前者负责状态、预测和重放，后者负责会话、Quinn/QUIC、输入提交、插值和 CPU 网格。网络与磁盘工作在后台执行。 |
| [simulation](crates/simulation/) | 共享 Rapier 运动、体素与实体碰撞、射线、铺管、接罐与水源判定，以及随身制作、装料和领取的预检与结算。只从模型层取得工作区领域数据。 |
| [protocol](crates/protocol/) | 定义消息和版本，负责序列化适配、设备记录转换与领域类型的兼容导出。 |
| [model](crates/model/)、[process](crates/process/) | 前者定义时钟、玩家输入与身体状态、背包与物品、网格边界、车辆动作、配方、职业技能、设备事实、几何与设计，后者计算物性、工业过程、蒸馏设计、电网连通和功耗。求解器只读输入快照。 |
| [codec](crates/codec/) | 纯 Rust 二进制编解码。Vest 组合器处理公共归档头和双方共用的网络帧。网络适配器负责流读写，服务端管理文件和映射生命周期。 |
| [server](crates/server/) | `serve_world` 独占权威世界，处理命令、hecs 实体、战斗、制作计时与提交、生成、同步、工业调度、供电与库存记账和保存。单人通过回环 QUIC 使用同一服务端逻辑。 |
| [local-server](crates/local-server/src/lib.rs) | 桌面注入单人启动函数。工作线程持有存档锁，提供当次证书，退出时等待权威服停机并完成保存。 |
| [catalog](crates/catalog/src/lib.rs) | 共用物品资源供服务端、离线漫游和本地化使用。联网时以登录表为物品事实来源。 |
| [terrain-display](crates/terrain-display/) | [正式客户端](crates/native-client/src/terrain.rs)与离线回放共用 [Display](crates/terrain-display/src/coverage/mod.rs) 管理近远景覆盖、上传票据与旧网格退役。 |
| [render-replay](crates/render-replay/) | [校验录制格式和时序](crates/render-replay/src/recording.rs)，再由 [Playback](crates/render-replay/src/playback.rs) 按步交付相机姿态和世界事件。兼容导出原有的覆盖接口。 |
| [render-capture](crates/render-capture/) | 启动隔离权威服，记录真实网络消息和采样时点，供多次回放共用。 |
| [render-scene](crates/render-scene/) | 用可选的 [compiler](crates/render-scene/src/compiler/mod.rs) 将采集结果和画廊转换为场景包，默认库只读并校验网格与交接顺序。 |
| [render-wgpu](crates/render-wgpu/) | 在独立进程里回放场景包，核对可见物体、深度和性能。正式桌面端调用 [native-renderer](crates/native-renderer/)。 |
| [industry-fixtures](crates/industry-fixtures/)、[snapshot-fixtures](crates/snapshot-fixtures/)、[host-fixtures](crates/host-fixtures/) | 仅供测试。快照夹具只依赖协议，连接、时钟推进和断言由各层负责。工业布局和[设计报告样本](crates/industry-fixtures/src/design.rs)只依赖模型。报告样本用于回执和显示测试，物性与守恒测试使用真实求解结果。原生回环测试按需启动本地权威服，使用独立的测试目录、身份和证书。 |

### 依赖与单人服边界

[依赖规则](scripts/layers.json)逐包列出层级和允许的直接依赖。[检查器](scripts/check_layers.rs)从 stable Cargo 取得所有特性、所有平台的声明及解析图，区分普通、可选、构建和开发依赖。仅测试使用的边不进入生产树。缺失分层、失效许可和越层均失败，[CI](.github/workflows/verus.yml) 还与合并基线比较已有包的权限。运行 `just layers` 可单独检查，规则说明见[依赖检查](AGENTS.md#依赖检查)。

共享夹具归入 `TestSupport` 层，生产依赖树不得通过普通依赖或构建依赖到达该层。客户端隔离规则按层覆盖新增的状态、会话、控制器和视图包。分包测试与职责见[当前回归分工](docs/r10/test-matrix.md#当前回归分工)。

**P1-1 共享模拟**　`exa-simulation` 的工作区生产依赖只有 `exa-model`。协议 37 沿用原字段与次序，世界 v29 存档布局不变。车辆请求的玩家、世代与请求序号留在[协议层](crates/protocol/src/vehicle.rs)，预览与权威服共用[车辆动作与视角](crates/model/src/vehicle/interaction.rs)，服务端继续核验身份、世代、重放和提交条件。[兼容测试](crates/protocol/tests/shared_layout.rs)对照迁移前的 MessagePack 字节和旧背包物品键。分层复核执行 `just layers --base HEAD` 和 `cargo tree --locked -p exa-simulation -e normal`。

[车辆目标](crates/model/src/vehicle/interaction.rs)统一请求中的车辆编号和可用修订范围，放置请求的车辆编号由服务端在成功后分配。[驾驶模拟](crates/simulation/src/vehicle/drive.rs)根据车头和有符号车速计算驾驶员身体，保留最后一次下车修订。服务端和预测端都在原始试步通过校验后才对最后一次行驶强制停车。燃料消耗、碰撞损伤和已到达的位置仍然生效。

[权威车队](crates/server/src/voxel/fleet.rs)按车辆编号存储，列索引只记录与车身实际相交的列。[范围查询](crates/server/src/voxel/fleet/spatial.rs)在覆盖列数超过车辆数时直接按编号遍历车辆。两条路径都检查车身和驾驶员的包围盒。驾驶、下车、存档和死亡共用[身份与座位检查](crates/server/src/voxel/driving.rs)，各自保留生命状态、下车位置和提交要求。

[准星射线](crates/simulation/src/targeting.rs)统一眼位、视角校验和方向计算。方块和设备允许脚在世界下方、眼睛仍在界内的查询，车辆要求两者都在界内。[客户端预览](crates/client-core/src/frontier/preview.rs)在同一次选择中复用射线，按水平距离先排除远车，再求旋转车身的交点。车库与驾驶预测按编号排除目标车，保留其他车辆的完整车身与驾驶员占位。重叠的同形车辆仍会互相阻挡。

[车队试算](crates/server/src/voxel/fleet/replace.rs)先核验动作、修订和空间，准备成功才独占车辆与索引供一次提交。[车库事务](crates/server/src/voxel/garage/commit.rs)把燃料账变更限定在维护操作，把工具身份预约限定在存入货箱。车队拒绝操作时背包、燃料和冷却保持原值。[操作票据](crates/native-client/src/frontier/view.rs)由绘制时生成，观察和按键时只重算可选动作，逐项核对原票据。详见[车辆回归](docs/r10/test-matrix.md#车辆空间查询复核)。

客户端状态、远程会话、原生控制器、UI 和渲染器的生产依赖树都不能到达权威服或单人适配层。桌面通过 [Controller::open_with_launcher](crates/native-client/src/controller/startup.rs) 注入启动函数，离线漫游直接加载演示数据。单人和多人使用同一 [QUIC 客户端](crates/client/src/network_client.rs)和权威模拟。单人取消启动后忽略迟到的 Ready，保存完成后才允许开启下个世界。电网提示和排罐预览使用 [process](crates/process/src/lib.rs) 的纯计算，实际库存和能量仍由权威服提交。

[连接生命周期](crates/client/src/session/connection.rs)将本地权威服的保存与网络线程的退出分开。主动关闭后立即停止收发，旧线程结束前可重新连接远端。对端断开时按队列顺序交付至唯一的终止事件。服务端的[命令队列](crates/server/src/network/commands.rs)在登记登录前检查接收者，发布失败时清理已登记的连接。每个连接的握手、连续读帧和写入顺序由[连接任务](crates/server/src/network/peer.rs)维护，世界循环独占模拟和存档调度。边界用例见[联机回归](docs/r10/test-matrix.md#当前回归分工)。

### 设备建造与几何

[建造输入](crates/simulation/src/equipment/placement.rs)共用于预览和权威放置，自动铺管保留显式端口。[建拆事务](crates/server/src/voxel/industry/construction.rs)在改写设备表前核对冷却时间、占位、物品和修订，放置时只扣选中格，回收时先试算退料。[设备控制](crates/server/src/voxel/industry/control.rs)另行处理工艺单元请求的重放。[角色占位](crates/simulation/src/lib.rs)按完整身高检查设备、居民和车辆冲突，地形移动单独保留上下各 0.001 米的容差。

[设备几何](crates/model/src/geometry.rs)按类型列出端口。管路拓扑和交互取世界坐标，[原生模型](crates/native-renderer/src/machinery.rs)取相对占地原点的局部坐标，无需复制物料或读数。预览和放置使用[整数占地](crates/simulation/src/equipment/footprint.rs)依次检查地形格子，按三轴范围判断地面物品是否挡住设备，角色碰撞仍取实际形状。卸载区块列时按[相交区块段](crates/simulation/src/equipment_store.rs)保留设备。跨负坐标接缝且越过高度分段的 6 × 12 米储罐覆盖 432 格，最多检查 8 段。验收入口见[当前回归分工](docs/r10/test-matrix.md#当前回归分工)。

[铺管规划](crates/simulation/src/pipe_route/search.rs)按格缓存占位，按入面记录代价，从不可变前驱还原路径。预览直接消费通过[路径检查](crates/simulation/src/pipe_route/path.rs)的管段。两端共用[起点端口校验](crates/simulation/src/pipe_route.rs)，[服务端](crates/server/src/voxel/pipe_laying/plan.rs)独立校验上报路径、占位和冷却时间后才整批提交。保留 32 段和 8,192 次出队上限。

[装配检查](crates/server/src/assembly/connections.rs)在单次请求中为换热器、三口塔或回流塔建立端口索引。设备控制与流量审计共用[安装规格](crates/server/src/installation.rs)，报告失效判断另外检查泵方向，忽略无工艺端口的支架。多名查看者共用一份按设备编号排序的基线。见[铺管与装配检查复核](docs/r10/test-matrix.md#铺管与装配检查复核)。

### 地形与设备订阅

[近区范围](crates/protocol/src/voxel/near.rs)用有符号列坐标表示。公共居民、委托追踪、车辆覆盖、回放计数和[目的地就绪判断](crates/native-client/src/terrain.rs)共用按世界边界裁剪的范围。地形截图与间接光初始化都要求脚下目的地的当前上传票据齐全。角落只有 16 列，漏一列仍不能就绪。见[边界回归](docs/r10/test-matrix.md#2026-12-26-近区订阅与世界边界)。

[近区选择](crates/server/src/voxel/streaming/selection.rs)按当前位置先找应卸载的列，再查预排的距离顺序。[权威服](crates/server/src/voxel/streaming.rs)预留整列队列容量后才生成地形，发送成功后记入订阅。[远景视图](crates/server/src/voxel/distant/dispatch.rs)只用已入队的中心汇总需求。[预览批次](crates/server/src/voxel/distant/batch.rs)轮换玩家、排除重复列，完成缓存补齐后才复制已探索列。

[客户端消息处理](crates/client-core/src/voxel/replication.rs)和[服务端读档](crates/server/src/chunk_data.rs)将已解码的区块段交给[网格](crates/simulation/src/grid.rs)，与借用输入共用校验，通过后复用已有缓冲区。整列卸载一次标记受影响的邻域。远景细瓦片只影响近区遮蔽。

[设备清单](crates/client-core/src/voxel/replication.rs)整批核对编号和[设备事实](crates/model/src/equipment/validation.rs)，通过后才接纳服务端修订。[设备索引](crates/simulation/src/equipment_store.rs)按编号一次比较新旧记录。仅控制、库存或读数变化时保留预测状态。设备增删或几何变化时，已就绪的客户端重新执行待确认输入。只要编号和各设备覆盖的列不变，就能复用列索引。

[近景任务](crates/client/src/presentation/near.rs)持有[本段和邻段共至多 27 段的共享引用](crates/client/src/presentation/neighborhood.rs)、缺段处可用的细瓦片，以及落在本段或周围一格内的设备占位。设备增删后，用同一[边界规则](crates/simulation/src/equipment/footprint.rs)反查需刷新植被的段。仅刷新植被时跳过实体面和水面生成。[原生上传](crates/native-client/src/terrain/upload.rs)在每帧内汇总成功回执，[显示层](crates/terrain-display/src/coverage/sync.rs)负责票据、视图切换和暂留网格的交接。

服务端按连接已排队的近区列确定[可见设备](crates/server/src/voxel/industry/subscription.rs)。列集合变化会替换整份清单。仅工业修订变化时，比较设备全部内容，包含原地变化的控制量和派生读数。远处工厂运行不会让本地重复接收同一份清单。

[远景预览](crates/server/src/voxel/distant.rs)分别给源列摘要和组装瓦片分配 32 MiB 载荷预算，条数上限分别为 131072 和 2048。两者复用[缓存实现](crates/server/src/voxel/distant/cache.rs)，独立记录使用顺序。[瓦片规划](crates/protocol/src/distant.rs)、客户端缓存和显示层共用瓦片层级与根区坐标。客户端按[目标集合变化](crates/client-core/src/distant.rs)更新细瓦片采样和近区遮蔽。[调度器](crates/client/src/distant.rs)复核后台结果的归属和修订，[网格生成](crates/client/src/distant/geometry.rs)只处理单块体积数据。各阶段的失效条件见[状态机索引](STATE_MACHINES.md)。

### 运行与存档

- **小文件持久化**　在本机 Linux 的 NTFS 卷上，用 228、304、328 字节的归档分别做 50 轮写入对照。旧方式扩展文件、写入映射、刷新并同步后，普通读取正常，直接读取的 150 份均为全零。[新写法](crates/server/src/archive_io.rs)用 `write_all` 顺序写入原有文件头和载荷，完成 `sync_all` 后才允许发布清单，两种读取结果均与写入的 150 份一致。[回归测试](crates/server/src/archive_io/tests.rs)覆盖小文件重开和全零文件拒载，在支持直接 I/O 的 Linux x86-64 文件系统上额外核对直接读取的字节。隔离副本连续三次启动和保存成功，另通过原生单人回环及 Vulkan 回读。尚未验证跨系统重启的持久性。

- **输入与同步**　Rust 以 30 Hz 模拟，未知空间和世界边界阻挡移动。输入进入有界队列后才预测。`World3d.seq` 确认该玩家最后执行的输入，客户端应用权威快照后重放未确认输入。纠正、复活和切换会话时重置插值。QUIC 验证 TLS 证书并拒绝协议版本不匹配的客户端。
- **P1-2 消息交付**　[权威服](crates/server/src/voxel/delivery.rs)按连接维护 64 槽实时队列和 2 槽远景队列。[连接任务](crates/server/src/network/peer.rs)先写登录消息，再由唯一写入方优先发送实时消息。铺管、装配检查、蒸馏和 Pong 与已订阅地形变更、设备状态一样，入队失败即终止该连接。独立终止信号可打断卡在 QUIC 流量控制上的写入，登出仍清理设计任务并请求保存。已提交的铺管保留扣料与设备，重连读取权威状态，不自动重试。
- **整帧校验**　[协议校验](crates/protocol/src/frontier/frame.rs)从本人权威身体位置推导近区，核对同帧的公开角色、座位、私人页和公告。全部通过后，[在线接收](crates/client-core/src/voxel/online/adoption.rs)才把同一帧的范围和记录交给[场景准备](crates/client-core/src/frontier.rs)，继续检查人数、顺序、车辆姿态、座位坐标和占位。单独构建场景仍校验公开记录。
- **批次与限流**　[实时快照](crates/server/src/voxel/live.rs)一次预留当步可选的时钟、全部地面物品分页与对应 `World3d`，整批入队后才推进地面物品基线。容量不足时不发送前缀，完成同一轮广播后移除失败玩家。[近区](crates/server/src/voxel/streaming.rs)加载整列先预留 8 槽，未发的加载和卸载按最新位置重算。[远景](crates/server/src/voxel/distant.rs)拥堵时暂停预览，未入队的视图与瓦片不推进代次或修订。整批预留只保证入队，客户端仍须完整校验后才发布。
- **P1-3 玩家生命周期**　[Player](crates/server/src/voxel/player.rs) 按五种职责组织在线状态。`Profile` 保存 UUID、名字及领取和采果冷却，`Character` 保存本代生命、身体、背包与成长。`Connection` 持有输入序号、发送通道、地形额度及按连接去重的工业请求，`Actions` 管理当前生命的操作和私人面板，`Subscriptions` 记录已入队的近区、远景、设备与地面物品基线。[登录恢复](crates/server/src/voxel/persistence.rs)只读取持久事实，确认角色绑定或发放起始工具后才发布连接。[食水存档](crates/server/src/voxel/needs.rs)按原顺序合并本代消耗与 UUID 冷却，协议 37、世界 v29 字节布局不变。
- **生命与连接边界**　[输入队列](crates/server/src/voxel/inputs.rs)在死亡时丢弃未执行输入，保留接收序号和最后执行序号。沙盒没有可用出生点时继续等待，复活保留背包。生存死亡先[核对遗物编号及停车条件](crates/server/src/voxel/survival/driver_death.rs)，再处理车辆和名册事务，最后由[既有验证内核](crates/server/src/voxel/ownership/life.rs)结算遗物或提交继任。非空背包要求下一遗物编号小于 `i64::MAX`。若[结算或离线记录生成失败](crates/server/src/voxel/survival/death_tests.rs)，保留当前角色供重试，禁止发布残缺的离线记录。同一连接沿用观察基线，重连重建订阅和请求状态。[跨生命回归](crates/server/src/voxel/player/tests.rs)覆盖堵塞出生点、过期请求、分页增量和远景重订阅，[死亡重连回归](crates/server/src/voxel/personal/tests/lifecycle.rs)覆盖私人选择、回执、旧输入与新一代工具。这些跨模块行为由原生测试覆盖。
- **持续动作与即时操作**　`TimedAction` 只允许短休、包扎、制作中的一种。[模拟步](crates/server/src/voxel/tick.rs)先处理伤害和死亡，再推进存活者的当前动作。[即时食水操作](crates/server/src/voxel/needs/actions.rs)先试算，再一并更新身体、物品和冷却。饮水不动背包，使用食物只改对应物品格及版本。[制作请求](crates/server/src/voxel/crafting/request.rs)与食水各自确认，开始后仅在最后一步按实时材料、工具与经验[结算](crates/server/src/voxel/crafting/practice.rs)。[客户端](crates/client-core/src/voxel/crafting.rs)区分新动作预检和同一动作延续。
- **P1-3 Linux 验收**　`just check`、`just layers --base HEAD`、`just scripts-test` 和 `just test-multiplayer` 通过。首次 `just test` 中，工业热控用例两次领取只隔 13 步，触发 15 步限速后超时。保留原限速与断言，改用 `RUST_TEST_THREADS=4 just test` 重跑，2301 项通过、173 项忽略。Verus 和 Vest 分别复核 167 项和 119 项证明。
- **世界与时间**　已有存档决定模式。生存模式禁用 `/tp`、`/fly` 和 `/industry`，沙盒死亡自动复活并保留背包。第 1 天 08:00 起每 30 个模拟步推进一秒。无人时暂停日历、NPC 和工业，继续网络与保存，离线不补算。客户端从同步日历推导昼夜和天气，不修改时间尺度。
- **饥渴与补给**　[服务端](crates/server/src/voxel/needs.rs)每步只结算在线存活的生存角色。两项均为 0–10000 的整数，每步静止累计 4、实际位移超过 1 毫米累计 5，每 75 单位扣 1 饱食，每 45 单位扣 1 水分。耗尽任一项后第 1800 步首次扣 2 HP，随后每 150 步扣一次。饥渴及濒危计时独立于角色世代比较，快照只向本人同步。领取和采集按世界时钟限制 UUID 与采集区域，断线期间不补算身体消耗。见[玩家操作](README.md#生存食水)。
- **疲劳与短休**　[服务端](crates/server/src/voxel/recovery.rs)以 1/36 点为最小单位，疲劳上限 10000 点。每步静止加 1 单位，实际位移超过 1 毫米加 4 单位。起跳、成功挖掘和命中分别另加 2、3、5 点。达到 6000、9000 点后近战间隔由 12 步增加到 18、24 步，运动预测不变。按 Z 在原地短休最多 5400 步，每步减 2 点。未流血、饱食水分均高于 6000、体温至少 35°C 时，每累计 150 个有效恢复步回 1 HP（不超过 100），每个伤处减 4 点损伤。满血仍能恢复局部损伤。寒冷或头躯干损伤时每两步累计一次，两者同时存在时每三步累计一次。当步受击先打断，休息保留实体碰撞与敌人目标。动作随断线结束，身体余量按角色保存。见[操作与打断条件](README.md#疲劳与短休)。
- **体温与庇护**　[服务端](crates/server/src/voxel/thermal.rs)按在线存活角色每 30 步采样，地面五处各三格、头顶八格、四向各五格，最多 43 次只读查询。只取实际近区地形，未知格不作保温或寒区依据。脚下和相邻雪冰、高度、日夜及该秒实际移动至少 10 步决定降温速率。露天最冷时每秒降 0.04°C，从正常到严重失温需 96 秒，再过 5 秒首次扣血。遮顶与三面围挡可回暖。属于局部近似，无法识别完整房间、门窗密封或大型洞厅。见[体温与庇护](README.md#体温与庇护)。
- **伤势与包扎**　[权威伤害](crates/server/src/voxel/injury.rs)保留 100 HP，敌人命中一次扣 4 HP，按左腿、右臂、躯干、右腿、左臂、头循环，每次局部损伤加 16，封顶 100。流血按 1–31、32–63、64–100 分三级，每步累计各处等级和，最高 5，满 150 扣 1 HP。先结算已有流血，再处理敌人命中和死亡，最后提交仍有效的包扎或短休。双臂损伤总和每 20 点向上取整多等一步近战。[共享运动](crates/simulation/src/lib.rs)按双腿损伤合计递减步速和起跳速度，下限 40% 和 88%。[本地预测](crates/client-core/src/voxel.rs)收到本人伤势后以同一规则重放未确认输入，部位变化不切换生命或改变确认序号。
- **自救操作**　[身体页](crates/native-client/src/host/inventory/body.rs)从生存背包进入。包扎独占 90 步，与短休互斥，失血不打断自救。复用食水请求的连接、世代、去重与反馈，持续检查物品，成功后止住指定部位的血并扣一件绷带，清除最后一处流血时清零失血余量。详见[操作说明](README.md#受伤与包扎)。
- **生存角色**　死亡时清空待执行输入并移交随身物品，角色退出碰撞和敌人目标列表。服务端核对当前世代后创建下一代，重复或过期确认无效。死亡界面仍算在线。公共遗物包按区块列索引，向每个玩家显示 16 米内最多 32 个。按 G 在 2 米内取回可容纳的物品，校验视线。未取空的包随世界保留，暂无定时清理。
- **地形**　X/Z 范围 `[-32768, 32768)`，高度 128，按 16³ 分段。近区最多 49 列、392 段，按世界边界裁剪。2 公里远景优先使用已探索方块，未知列按同一生成器逐方块生成并归约，只供显示，不写存档或扩大交互范围。子层就绪前保留父层覆盖，编辑和会话切换时丢弃过期结果。
- **物品**　当前协议 37，客户端与服务端须同时更新，旧版登录被拒绝。登录时一次同步[定义表](crates/catalog/items/README.md)。采集、建造、工业补给、背包、箱子和图标按 ID 匹配，物品名仅供显示。新生存角色获得独立撬棍、口粮、饮用水和两件绷带。工具不可堆叠。近战时，只有手持撬棍命中目标才扣 1 点耐久。石刀和石锤在操作成功时按配方磨损。仍可徒手采掘。重量和体积仅统计显示，不限制移动或拾取。尚未实现容器嵌套。
- **随身制作**　生存登录时，物品表后追加一次[配方和练习规则](crates/server/assets/recipes/README.md)。客户端按本次物品表校验目录，职业、技能、进度和结果仅随本人世代与背包同步。只用快捷栏和背包共 36 格，按格一次拆一件。撬棍小修加 8、常修加 24，保留原实例，超过 60 则拒绝。八条设备和五条车辆配方沿用同一套规则。没有工作台、附近容器供料或冶炼。
- **计时与结算**　[共享模拟](crates/simulation/src/crafting/practice.rs)提供预检与结算。[服务端](crates/server/src/voxel/crafting.rs)核验连接、世代、请求号、背包版本和目标格。制作与短休、包扎互斥。收起界面继续计时，取消、移动、离地、攻击、受伤或断线可打断。每步先处理伤害和死亡。完成时重验，整笔提交扣料、工具磨损、产物与经验，新工具分配独立 UUID。中断不扣制作材料。
- **职业与技能**　木匠、医护员、机械师分别给木工、急救、机械加 10 经验，保留已有练习，不发装备。当前 28 条制作、8 条拆解和 2 条修理每次成功给对应技能加 2 经验。三项技能各在 10、30、60 经验升级，上限 60。每级缩短基础耗时的 10%，向上取整到模拟步，进阶配方另查等级。
- **保存**　`DNG3D001` [世界 v29](crates/server/src/voxel/regions.rs) 清单记录模式、时钟及生存角色世代、死亡时间、遗物包、身体状态和采集计时，原子提交区块（v3）、玩家（v1）、实体（v2）、工业（v8）和[车辆与居民（v1）](crates/server/src/frontier_data.rs)归档。定时及断线保存合并到后台任务，退出前排空命令并等待写盘。不支持的版本在清单首字段处拒载。保留[版本检查和成套备份](crates/server/src/voxel/versions.rs)，当前读档不会创建备份或写回旧档。
- **发布与重开**　[存档写入](crates/server/src/voxel/regions/write.rs)只跟踪本次排他创建的路径，重命名清单是唯一提交点。[清单读取](crates/server/src/voxel/manifest.rs)先校验格式和同批归档引用，读取区域索引后再逐一核对列。备份工具按有限缓冲区复制和比对文件，缺少空目录也不复用，保留已占用的编号。
- **归档索引**　[区块归档](crates/server/src/chunk_data.rs)按列定位箱子和地面物品，保留列内输入顺序，落盘按 Z、X 排列。[工业归档](crates/server/src/industry_data.rs)按边长 4 格的立方体寻找可能相交的已读设备，再以整数占地核对重叠和支架共格规则。地形仍逐格验证，加载时只信任本次归档中的设备。
- **生存记录**　[生存清单](crates/server/src/voxel/survival.rs)在 v29 中必须含七张 UUID 表及遗物列、采集区域两张坐标表。无人登录时可为空表。[解码](crates/server/src/voxel/survival/maps.rs)拒绝缺表、空值及重复键。[角色记录](crates/server/src/voxel/survival/profile.rs)按 UUID 关联世代、死因、食水、恢复、体温、伤势、职业与经验，读档和重连共用同一查询。死亡保留本代成长，成功继任后重置。沙盒无成长记录。制作进度和回执不入档。

### 丧尸调度与局部查询

[分格索引](crates/server/src/voxel/npcs/spatial.rs)使用水平 4 米格。碰撞和听觉按 X、Z 和格内顺序访问。调度与快照最终按网络编号排序，可以在格表容量较小时直接筛查已占格。调度再看三维距离，快照按接收者的水平范围裁剪。[步行占位](crates/server/src/voxel/pedestrians.rs)在一步内复用障碍列表的内存，每次移动前重新查询邻居。玩家移动后更新脚位，丧尸移动或移除后立即更新索引。

[目标选择](crates/server/src/voxel/npcs/decision.rs)在每只丧尸决策时重新检查玩家存活状态，依距离和玩家 ID 依次投射视线，找到第一名可见玩家即停止。同一步内前一只丧尸击杀的玩家不再参与后续决策。声音的[材料衰减与读格预算](crates/server/src/voxel/acoustics/samples.rs)由直达探测和绕行传播共用。

[行动计划](crates/server/src/voxel/npcs/steering.rs)持有目标身份、计划位置、等待或重试状态及让行进度。[调度器](crates/server/src/voxel/npcs/steering/search.rs)按连续等待时间分配搜索额度。[半格站位](crates/server/src/voxel/navigation/stand.rs)、[地形通行](crates/server/src/voxel/navigation/terrain.rs)与[搜索和回溯](crates/server/src/voxel/navigation/search.rs)均不访问玩家或连接。详见[状态机](STATE_MACHINES.md)与[回归记录](docs/r10/test-matrix.md#丧尸感知与行动复核)。

### 聚落角色身份与居民查询

[角色编号](crates/model/src/population.rs)将合法的归属列编码为低 24 位。高 8 位的 `0x81`、`0x82`、`0x83` 分别留给首次探索生成的丧尸、河谷救援队和道路工程队居民。[生成器](crates/server/src/voxel/population.rs)结合世界种子、角色类别和网络编号产生持久 UUID。[协议](crates/protocol/src/community.rs)以相同规则校验阵营和居住列。合法编号只表明该列可以有此角色，实际存在与否由服务端决定。

[居民名册](crates/server/src/voxel/survivors/roster.rs)按编号查询附近列，无需为每个候选创建 UUID。占位查询按阵营与 X 列检索有序区间，区间数超过居民数时直接核对全部已登记居民。两条路径均按身体实际交集判断，休眠居民仍占位。[公开场景](crates/server/src/voxel/frontier/scene.rs)从同一条记录取位置、朝向和本步问候，[公告](crates/server/src/voxel/survivors/roster/notice.rs)按同一规则复核。

[委托账本](crates/server/src/voxel/survivors/roster/ledger/settlement.rs)按到期时刻和居民编号结算。同一世代的多笔违约连续计入暂存声望，整批通过后才更新居民、持有人索引、声望和日历。角色死亡先结算到期批次，再单独处理仍持有的委托。死亡处理失败后重试不会重复扣除已到期委托的声望。

[车库](crates/server/src/voxel/garage.rs)和[居民对话](crates/server/src/voxel/dialogue.rs)共用[玩家](crates/server/src/voxel/player.rs)的生存角色与连接检查。居民对话还要求名册绑定当前世代。[私人快照](crates/server/src/voxel/personal.rs)先只读核对回执、游标和名册时刻，再分别刷新两类面板。发布前核对所选居民的实际位置、本人声望、协议约束和连接状态。

居民交互先排除远目标，再用一次巡逻视线查询核对站位、遮挡和瞄准。[会话](crates/server/src/voxel/survivors/exchange.rs)保管报价与最近的回执。[结算](crates/server/src/voxel/survivors/exchange/settlement.rs)从同一请求导出名册操作和背包交易，分别试算，核对两者的交易结果和声望，再以名册提交作为最后一个可失败步骤。接单不改背包。

### 权威世界与补给规则

**P2-1 子系统边界**　[VoxelWorld](crates/server/src/voxel/mod.rs) 协调固定步进、跨玩家交互、死亡与继任、存档和广播。[每步结算](crates/server/src/voxel/tick.rs)按原顺序调度玩家、NPC 和居民。[GroundStore](crates/server/src/voxel/ground/store.rs)只在拾取成功后记录移除。[IndustryState](crates/server/src/voxel/industry/state.rs)管理设备编号、修订和账目。放置成功时分配下一个编号，拆除只推进修订。控制请求和后台结果共用设备身份与安装规格校验。运行 `cargo +stable test --locked -p exa-server --lib --jobs 2 -- voxel::ground::store:: voxel::industry::state::` 复核两类事务。

**地面物品查询**　[权威列表](crates/server/src/voxel/ground/store.rs)是拾取、分页、保存共同使用的顺序。在线唯一移除路径在拾取成功后维护[空间索引](crates/server/src/voxel/ground/store/cells.rs)。大集合在恢复物品实例后建索引，查询用[整数占地](crates/simulation/src/equipment/footprint.rs)枚举相交的 4 米立方格。拾取继续检查精确距离、地形与实体遮挡。索引保留列表下标，跨格取最小合格下标，单次成功移除仍需线性修正。小集合直接扫描。

[服务端分页](crates/server/src/voxel/ground.rs)先用[协议构造器](crates/protocol/src/frontier/ground.rs)核对整页结构，再查登录物品表，通过后复制当页。跨页物品编号和工具 UUID 仍由发送方和接收方各自核对。

[客户端只读视图](crates/client-core/src/ground/view.rs)只暴露整帧已采纳的列表和索引。预览只需知道某格是否被占用，分页时按物品所在方块计数，拾取反馈复用物品 ID 集合。两者和首帧一起发布，降至 1,024 件时释放索引。[复核记录](docs/r10/test-matrix.md#地面物品局部查询复核)列出查询收益、分页和移除成本。

**同一步内的操作顺序**　[固定步](crates/server/src/voxel/tick.rs)在地形与设备广播后按玩家 ID 移动全员，再依次处理[拾取和近战](crates/server/src/voxel/survival/actions.rs)。同一输入共用遮挡判断，先结算拾取，再按当前手持工具结算攻击。丧尸行动后仍按玩家 ID 处理死亡，剔除中途断线者。[方块编辑](crates/server/src/voxel/editing.rs)在改写地形前确定箱子与背包变化。采掘预先试放掉落物，放置只扣选中槽位。[背包移动](crates/server/src/voxel/inventory.rs)复用共享模拟的失败原子性，成功才推进版本。

**P2-2 补给规则**　[gameplay.toml](crates/server/assets/gameplay.toml) 在编译时嵌入，修改后须重新构建并重启服务端，单人模式须重建桌面程序。新建和读档共用[一次性解析与校验](crates/server/src/voxel/gameplay.rs)，物品引用沿用[物品表](crates/catalog/items/README.md)的稳定 ID。初代和继任物资分别指定背包槽位与数量，槽位 0 留给唯一工具。出生区落地物、领取半径与补给、采集产出与个人和区域冷却、沙盒工业套件均由权威服执行。旧角色保留原背包，世界 v29 保存历史领取和采集时刻，剩余时间按当前规则计算，协议 37 不变。

在仓库根目录运行 `cargo +stable test --locked -p exa-server --lib --jobs 2 -- voxel::gameplay:: voxel::needs:: kit_capacity_and_obstructed_placement` 检查非法定义、替换规则后的发放和提示、冷却边界、容量不足、重开及继任。双客户端热控回归使用 `cargo +stable test --locked -p exa-client --test industry --jobs 2 industrial_thermal_controls_sync -- --exact`。

### 工业与写实化路线

[物性入口](crates/process/src/thermo.rs)分别提供[定温定压相平衡](crates/process/src/thermo/equilibrium.rs)与[逆算](crates/process/src/thermo/inverse.rs)，共用 [PR78 状态方程](crates/process/src/thermo/pr78.rs)。蒸馏设计用[泡点](crates/process/src/distillation/equilibrium.rs)和[塔方程](crates/process/src/distillation/column.rs)构造残差。[牛顿迭代](crates/process/src/distillation/iteration.rs)与[独立复算](crates/process/src/distillation/validation.rs)共享 8 秒预算，最后一次检查取消和超时后才写回三项残差。服务端将[连接回执](crates/server/src/network/distillation/session.rs)和[单槽后台任务](crates/server/src/network/distillation/worker.rs)分开管理。数值与联机证据见[物性与设计回归](docs/r10/test-matrix.md#2026-12-26-物性与蒸馏设计)。

水路、[双流换热](crates/process/src/process/thermal.rs)和[工艺单元](crates/process/src/process/units.rs)共用[管阻与泵压升](crates/process/src/process/hydraulics.rs)。换热与工艺单元分别匹配流道，共用物料和能量转移。每次候选都须[核对守恒](crates/process/src/process/solver.rs)，[三通](crates/process/src/process/splitter.rs)同时平衡三个支路的压力与流量。服务端[核对组身份和输入](crates/server/src/voxel/industrial_runtime/dispatch.rs)，[按现有设备复算守恒](crates/server/src/voxel/industry/flow/audit.rs)后才可使用权威预算。见[工业回归](docs/r10/test-matrix.md#2026-12-26-工业事务与换热)。

- **工业 1–4B** 已支持设备建拆、两点铺管、参数化罐体、泵阀输送、有限正丁烷/正戊烷物性和双流换热。服务端每 200 ms 检查活跃组，按组校验拓扑、库存和能量后提交，稳定组休眠。
- **工业 5A–5D** 已支持二元稳态设计、塔体建造、接管检查及独立再沸、部分冷凝和单入口双出口液体分流。设计报告与接管检查不驱动运行。新单元默认停用，含塔管组仍暂停，整塔连续分离尚未实现。
- **R6 生存供电**　用[设备配方](crates/server/assets/recipes/README.md#供电与供水配方)制作发电机、电缆、取水机、净水器和原有罐、管、泵、阀。发电机逐件装入原木、木板或煤矿石。[电缆按六面相邻分网](crates/process/src/power/topology.rs)，机器不能跨网导电。每轮每台开启的发电机最多供 800 J，受燃料余额限制，无独立电池。先按组结算实际泵功，所需电网供电不足则整组暂停，再按设备 ID 依次为取水机和净水器分配余电。沙盒保留测试动力和工业指令，不运行取净水。
- **取水与净水**　两类水机都须水平紧邻唯一一台常压罐底层。取水机从可达水源每步最多取 10 升，按实际入罐量每升耗 20 J，不消耗水方块。净水器每步用 0.5 升原水和 300 J 生产 1 份随身饮用水，最多存 64 份。一次领取 1–64 份，缺货或背包空间不足则整批拒绝。保留 H 直饮和 K 应急补给。见[生存供电与供水](STATE_MACHINES.md#生存供电与供水)。
- **工业存档**　只接受 [v8](crates/server/src/industry_data.rs)（`DNGIND08`）。保留设备身份、控制、物料、内能、燃料余额、成品与[交换账目](crates/server/src/industry_data/ledger.rs)。全体设备的库存与账目必须相符，缺档、混版或不平衡拒载。接线、预算、仪表读数和操作回执不入档。
- **写实化** 已完成阶段 1 材质校准、阶段 2 光照与反射、阶段 3A/B 微表面与风化细节，并补齐分层远景、水面与日光、近景植被、地表与树冠、工业模型与仪表、角色与持物反馈、昼夜天气与世界音频。几何风格和实体磨损仍待完善。阶段 4 聚焦上列性能与交付验收。

## 兼容边界

1. **世界和归档**　只读写世界 v29 和对应的五类归档。[发布与重开](crates/server/src/voxel/persistence.rs)共用玩家物品校验。当前清单中已固定的道路规则、探索边界和语法合法的未知物品 ID 继续原样往返。协议 37 的物品行保留字段顺序和 `legacy_name` 原值，保证目录与录制字节一致。该字段不用于查找或转换。后续升级需要单独实现旧结构的读取与校验，在发布新清单之前调用通用备份。
2. **桌面表现**　角色、手持、工业设备、植被、水面、天气、世界音频与远景统一使用当前实现。画质、音量、设备能力检查、流式加载期间的父层覆盖与测试探针各自保留。
3. **启动和验证**　仅识别 `EXA_*`，默认从当前 `exa` 用户目录读取身份、设置和设计。[原生验收](docs/r10/acceptance.md)保留离线录像、Vulkan 回读和 Windows 隔离启动。早期实验与验收原文可查 [清理前的记录](https://github.com/Itsusinn/exa/blob/0ff87d5c769208e1e051733dcce2731b1faaaa1e/PLAN.md)。

### 多代兼容清理盘点

相对 `0ff87d5` 按文件主责统计，行数取近似删除量，包含专属测试、代码移动和改写。按下表顺序划分清理范围，世界和工业归档随同一份清单提交。

| 层次 | 文件与目录 | 删除约行数 | 影响与验证 |
| --- | --- | ---: | --- |
| 世界与物品 | `crates/server/src/voxel/{mod,persistence,regions,survival,towns}.rs`、`chunk_data.rs`、`entity_data.rs`、`crates/model/src/item.rs` | 3,470 | 移除 v1–28 逐代解码、补齐和旧名称转换。用[拒载测试](crates/server/src/voxel/regions/v29.rs)检查旧版本、未知版本、混版和损坏。保留生理、职业、道路和小镇的当前格式测试。 |
| 工业 | `crates/server/src/industry_data.rs`、原 `industry_data/v7.rs`、`voxel/industry.rs`、`voxel/survival/utility_tests/` | 1,870 | 删除七代读取和换算。用[工业归档测试](crates/server/src/voxel/survival/utility_tests.rs)逐个替换文件头，核对清单与边档未改写，另验版本、库存和账目。 |
| 渲染与交互 | `crates/native-{client,desktop,renderer,ui}/src/`、`crates/client/src/presentation.rs` | 2,010 | 清理地表与植被、工业、角色与物品、天气与音频、远景、水面的历史分支。以当前实现验证 GPU 回读、UI 操作、世界重开和资源释放。 |
| 路径和配置 | `crates/client/src/identity.rs`、`crates/native-client/src/settings/`、`crates/server/src/config.rs`、`scripts/support/mod.rs` | 160 | 删除旧前缀和旧目录探测，验证默认路径、显式指定、旧值被忽略及原文件保护。 |
| 验收工具 | `crates/render-wgpu/examples/`、`crates/render-wgpu/Cargo.toml` | 7,920 | 删除跨引擎对照、报告及双宿主启动分支，保留[Windows 原生回放](docs/r10/wgpu-window.md)和隔离桌面。 |
| 文档 | `docs/r10/`、模块手册、仓库入口及验证记录 | 4,730 | 删除旧工程导出、回放、计时及验收指令，分开记录当前操作与历史证据。 |

后续批准新格式升级时，先扩展[版本入口](crates/server/src/voxel/versions.rs)，按来源格式分别校验清单和归档。完整通过后备份清单和关联目录，备份失败即停止。沿用[区域写入](crates/server/src/voxel/regions.rs)的提交顺序，先写新归档，最后原子替换清单。当前版本不会自动执行这些升级步骤。

## 服务端历史验证

### R4-E 聚落首次探索与持久化（2026-12-20）

两种模式共用[列提交](crates/server/src/voxel/terrain/column.rs)。出生选址（包括扩圈）只保留原初始敌人。之后在道路绘制和地形、容器、工具校验通过时，按种子与列坐标做 50% 抽取，只对本次结构生成的至多 8 个储物点各检查最多 40 个位置。每列最多一只，离出生地水平至少 18 米。要求室内木地板、顶盖和 3×2 可走空间，主楼被列界截断时也允许连续石墙边的五格通道。[候选规则](crates/server/src/voxel/population.rs)依赖现有模板尺寸与材料。

网络 ID 为 `0x81xxxxxx`，两轴各占 12 位。UUIDv8 包含种子和网络 ID，与新建工具和初始实体分开。按现有实体归档上限计入初始、活动和休眠丧尸共 10,000 只。查两个派生有序集合、至多 16 名在线玩家、已存玩家与恢复的物品实例，复用 4 米格索引及设备占地查询。设备布局改变后首次查询可能重建列索引。满员、身份冲突或占位只跳过该候选，地形和物资照常提交，后来腾空不回填。只核对提交时可见的身份，不追溯已消失的任意历史 UUID，也不限制未来玩家自带的 UUID。协议 32、世界 26、实体 v2、工业 v7 不变。

[实际权威测试](crates/server/src/voxel/population/authority.rs)覆盖流送、传送、反序探索、损坏列与冲突、满员、跨列追击、休眠、重开、击杀和搜刮。种子 12345 城堡守卫在 14 米外听见挥空后跨列，生存角色 3 次命中后剩 96 HP。[双端 QUIC](crates/client/tests/multiplayer/exploration.rs)验证双方收到相同的命中位置与 HP，离开返回、重连和重启后未复生。原 R3 仓库脱水场景先由访客实际近战击杀守卫，再建立双人检查点。种子 200 带敌过桥往返 1,211 步，剩 90 HP。

四种子实测用 R3 的独立村堡、城镇样本，排除出生初始化列。村庄和城堡共 21 个新储物列，8 列通过门槛，生成 7 只村庄丧尸与 1 只城堡丧尸。小镇 565 列中 285 列通过，生成 254 只。Windows Debug 另测 24 镇各 7×7 列，含出生区共 1,192 列。262 个新储物列中 144 列通过门槛，生成 133 只。同步探索 2.524 秒，保存 2.822 秒，重开 14.457 秒。独立双人流送专项最终复测 1,950 步，p95 4.13 毫秒，峰值 7.54 毫秒，含远景任务调度和后台保存，不含套接字与绘制。未测完整冷远景、图形窗口、导出、长期密集战斗或 Release 性能。

### R4-D 丧尸有界地面寻路与动态改道（2026-12-20）

[决策与行动](crates/server/src/voxel/npcs.rs)只处理 R4-A 本步调度的实体。先按协议 ID 判定视线、选择意图并依次结算伤害，再分配搜索预算，最后按同一 ID 顺序经 [pedestrians::step](crates/server/src/voxel/pedestrians.rs) 调用共享 `step_player_with_frontier` 并立即更新碰撞索引。追击使用 `Approach`，调查静态点使用 `At`。保留 0.32 前进输入、贴身停步、攻击距离与冷却。寻路层只接收当步意图，不读取玩家表。听见或记得目标都不能授权攻击。

[行走控制](crates/server/src/voxel/npcs/steering.rs)在已知平地检查前方最多 0.55 米，无法直行时排队。按首次等待步、协议 ID 分配预算，降频圈跨步保留排位。每世界步最多 4 次搜索、合计 480 次展开，剩余不足一次完整搜索时留到后续调度。[四邻接 A*](crates/server/src/voxel/navigation.rs)限起点 X/Z 各 ±20 格、Y ±8 米，每次至多展开 384 个站位，发现和排队各限 512，路径至多 64 点。端点无效、局部无路、超界或耗尽分别等 12、24、45、45 步再试。未知地形不加载，失败不跟随残缺路线。

路线保留每段原端点，逐步检查通行与支撑。改建、偏离、身体更换、调查地点改变或可见目标相对规划点移动至少 0.75 米时重新判断。墙角视线切换时，同一身体和同一点可沿用可行路段，避免反复回中。连续六次前进没有明显进展时错开等待 8–14 步，再复核路段。待机、贴身停步、调度间隔超过六步、实体移除或读档清空路线。记忆按原时限到期。协议 32、世界 26、实体 v2、工业 v7 不变。

[实步回放](crates/server/src/voxel/npcs/tests/walking.rs)覆盖开阔追击、隔墙挥空后先远离声源再穿单格门、重见与近战、偏心调查点、目击绕障与超时、增设家具和设备后换道、实体退让、悬边与整格阻挡、解封、半格道路双向、缺列、休眠和身份更换。原隔墙近战测试封住侧路，确保整个观察期仍在攻击范围内。负坐标跨列测试在接缝两边补齐地面，继续核验跨格当步索引与重开。

**Windows Debug 整步实测**　单人 `VoxelWorld::tick`，含玩家和丧尸模拟、碰撞和快照构造，小队列抑制新区块下发。不含网络、快照编码与后台存盘。计数为整组累计，重算指路线状态未清空时再次搜索，延期按每步未获配的请求累加。

| 场景 | 步数 | 搜索 / 展开 / 失败 / 重算 / 延期 | p50 / p95 / p99 / 峰值（毫秒） |
| --- | ---: | --- | --- |
| 4 近 | 120 | 0 / 0 / 0 / 0 / 0 | 0.472 / 0.520 / 0.525 / 0.603 |
| 4 近 + 9,996 远 | 120 | 0 / 0 / 0 / 0 / 0 | 0.480 / 0.526 / 0.534 / 0.703 |
| 100 近 | 120 | 111 / 665 / 0 / 0 / 3 | 14.293 / 18.016 / 18.353 / 18.415 |
| 半格平台单门，100 近 + 6 降频 | 150 | 106 / 2,036 / 0 / 0 / 1,264 | 11.395 / 11.738 / 11.930 / 12.150 |
| 同一平台封路 | 150 | 150 / 57,600 / 150 / 44 / 9,612 | 9.995 / 10.153 / 11.166 / 12.286 |

单门与封路场景都覆盖六个降频相位，分别在第 32、106 步让全部实体至少搜索一次。单步最多分别实测 4 次搜索、135 次展开和 1 次搜索、384 次展开。封路全部达到展开上限，不能据此断言局部图无路。同一平台单独调用 A* 各 31 次，单门展开 50 次，p50 / p95 为 0.383 / 0.392 毫秒，封路展开 384 次，为 1.895 / 1.949 毫秒。以上负载低于 30 Hz 的单步时间，不能外推到极端重叠、密集设备或持续多人联网。

**回归**　[AGENTS.md 专项命令](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#旧版回归与对照)通过 73 项，含 D1 的 12 项和 D2 的 14 项。种子 200 带敌生存过桥去程 604 步，往返 1,211 步，剩 90 HP，重开校验通过。真实 QUIC 西坡循声曾因看到踏面太晚而折返格心，调整前探距离后，原双端追击与循声测试均连续六份状态一致并持续接近。`just check` 通过，`just test` 591 项通过、3 项默认忽略，`just test-multiplayer` 单独运行 23 项通过。

仅规划已知整格地面和道路半格踏面。设备、家具按碰撞体避让，未专门规划其顶面。依赖偏离格心才能通过的缝隙、超预算长路和密集拥堵仍可能走不通。未增加全局群体规划、跳跃、破门、游泳或人口生成。未测图形、导出或 Release 性能。

### R4-C 服务端动作声与循声调查（2026-12-20）

[动作记录与听觉](crates/server/src/voxel/npcs/hearing.rs)取服务端执行步、操作者脚位和脚位上方一米的声源格。移动前后都贴地才累计水平位移，忽略不超过 1 毫米的抖动，每 1.05 米一步。飞行、离地清零。近战沿原冷却，命中或挥空各响一次，工具事务失败不响。方块或设备建拆、整批铺管在原事务成功后各响一次，预览、拒绝、重复请求和控制调节不响。取操作者位置可避开新放置的实心块和远端管段。空中动作仍从实际高度传播，调查点在下方最多一个声强范围内找首个已知支撑，找不到就跳过。

[三维传播](crates/server/src/voxel/acoustics.rs)沿已知地形六邻格求最小衰减。脚步、近战、建拆强度分别为 7、15、21。每走一格减 1，水、树叶、容器、家具、道路台阶和平台另减 2，其余实心方块另减 7，首尾格也算吸收。未知不通，不加载区块。设备暂按透明处理。服务端听觉独立于 客户端播放、世界音量和帧率。

每名玩家保留最近四声，满六个世界步丢弃。每步按玩家 ID 轮转最多八声，共用 16,384 次读格，含落点查询。每声以 R4-A 的 4 米格索引按坐标和桶内顺序轮查最多 512 个实体，取至多 128 个听者。三档分开轮转，预算中断时保留轮转起点。用处理时的地形和耳位计算，未决或超额会漏听，不补播。先传声再按原活动圈调度，不唤醒远处或补步。

[决策](crates/server/src/voxel/npcs.rs)依次选择可见玩家、四秒内的有效目击点、单个静态声源。前两者丢弃旧声音。声音按较新的发声步、较高的接收强度、较小的玩家 ID 决胜。降频圈可在后续调度步使用记录。R4-C 当时沿用 `Intent::Investigate` 直线接近，R4-D 接入绕障，距目标不超过 0.25 米或距发声满 960 步就放弃。32 秒给降频圈内先慢后快的接近留出时间。听觉不更新隐藏玩家位置，也不授权攻击。死亡、成功传送和断线使旧身体的记录失效，实体移除和重开不继承。协议 32、世界 26、实体 v2、工业 v7 不变。

[实际步进测试](crates/server/src/voxel/npcs/hearing/tests.rs)覆盖脚步和假移动、遮挡、命中与挥空、攻击冷却、静态调查、视觉抢占、低频圈错相、多人竞争、过载和生命切换。单桶前 512 个超距实体保持休眠，后 150 个有效听者分两批收到声音。[真实回环 QUIC](crates/client/tests/multiplayer/exploration.rs)在种子 200 西坡用沙盒传送，先观察 14 份静止快照，挥空后两端连续六份丧尸状态一致、逐步接近，始终在 13 米视距外。原生存过桥往返另测。

**Windows Debug 合成负载**　16 人每步各提交一次建造声，直接在发声入口施压，超过正常建造频率。128 只丧尸分布在四周降频圈。每组 24 步，计入玩家和丧尸模拟、碰撞及 16 份快照构造，不含网络和后台保存。听者和听见数按声累计。

| 场景 | 处理声数 | 候选 / 听者 / 听见 | 总读格 / 单步峰值 | 预算中断声数 | 整步 p50 / p95 / 峰值（毫秒） |
| --- | ---: | ---: | ---: | ---: | ---: |
| 开阔 | 192 | 24,576 / 14,900 / 14,900 | 161,273 / 7,012 | 0 | 7.987 / 8.317 / 8.454 |
| 石墙围合 | 144 | 18,432 / 10,805 / 0 | 393,216 / 16,384 | 24 | 13.448 / 13.850 / 13.919 |

沿用 R4-A 单人局部负载，各 120 步。4 只近处、远处 0 或 9,996 只，候选访问均为 2,978 次，最大快照 279 字节，p95 为 0.523 和 0.532 毫秒。100 只近处访问 805,650 次，最大快照 3,161 字节，p95 为 19.301 毫秒。万只只同步时为 300,161 字节。读格上限只约束听觉。另一次将 128 个身体挤在约一格内重叠的极端试验中，开阔场景整步 p95 达 551.593 毫秒，碰撞等其他开销仍需关注。不能推断实时帧率。未测长时联机、图形或导出，未接入绕障寻路、人口生成或声音播放。

**回归**　[AGENTS.md 专项命令](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#旧版回归与对照)通过 47 项，包括 C1 的七项传播测试。种子 200 去程 604 步，往返 1,211 步，剩 90 HP，保存重开通过。`just check` 通过，`just test` 通过 565 项，默认忽略冷远景采样、跨镇负载和图形双端三项。`just test-multiplayer` 单独复跑 23 项全部通过。

### R4-B 丧尸视线与最后目击点（2026-12-20）

[服务端决策](crates/server/src/voxel/npcs.rs)只在 R4-A 已调度的丧尸上运行。逐一检查在线存活玩家，沿用脚位三维距离小于 13 米、双方脚位上方 1 米间的 `clear_line_grid`，按距离和玩家 ID 选最近可见者。只有本步可见且距离小于 1.65 米才能攻击，间隔 30 步、伤害 4。距离大于 1.25 米时继续接近，前进输入仍为 0.32。

每只丧尸最多保留一次目击。失去视线后，`Intent::Investigate` 只携带静态地点。进入 0.25 米范围或距目击满 120 个世界模拟步时放弃，原地保留朝向。共享运动继续计算重力与碰撞。新的可见目标可以接管。用玩家 ID 和当前身体的会话标记判断记录是否有效，死亡、成功传送和重新登录都会更换标记，同一步内致死立即排除。休眠不刷新时间，唤醒时重新判断。记忆随实体移除，读档从空记忆开始，协议 32、世界 26、实体 v2、工业 v7 不变。

**验证**　[双人遮挡回归](crates/server/src/voxel/npcs/tests.rs)在 R4-A 先复现近处墙后玩家阻止追击，再验证两份快照连续十步一致且接近可见者。[实际 tick 场景](crates/server/src/voxel/npcs/tests/vision.rs)覆盖墙后横移、到点与超时、休眠、重见与换人、隔墙近战、家具、储罐、楼板、未知区块、同一步致死、复活与继任、重连、传送、实体移除和存档重开。[真实回环 QUIC](crates/client/tests/multiplayer/exploration.rs)在种子 200 用沙盒传送进入视距，双端连续六份丧尸状态相同，距离逐步减小。生存过桥另走原有无传送路线，去程 604 步、往返 1,211 步、剩 90 HP，重开校验通过。

**Windows Debug 局部负载**　按下方 R4-A 口径，每组 120 步。4 只近处、远处分别为 0 和 9,996 只，两组均访问 2,978 次，最大快照 279 字节，p95 分别为 0.524 和 0.529 毫秒。100 只近处访问 805,650 次，最大快照 3,161 字节，p95 为 19.241 毫秒。万只仅同步快照仍为 300,161 字节。单玩家样本无法推断多人密集区的视线开销，未测长期联网、图形或导出。本步仅直线调查，没有绕障、声音、视野锥、天气修正、人口变化或客户端表现改动。

**回归**　[AGENTS.md 专项命令](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#旧版回归与对照)通过 23 项。`just check` 通过，`just test` 通过 544 项，默认忽略冷远景采样、跨镇负载和图形双端 3 项。`just test-multiplayer` 单独复跑 22 项全部通过。

### R4-A 丧尸局部模拟与按玩家同步（2026-12-20）

[空间索引](crates/server/src/voxel/npcs/spatial.rs)在 X/Z 按 4 米向下取整分格，格内仅存 hecs 句柄。生成、读档、移动与移除同步维护。玩家移动后先处理动作，再按在线存活玩家的三维距离取并集。16 米内每步执行，至 32 米按协议 ID 对 6 取余轮转，更远休眠。每次只走共享模拟的 1/30 秒，不补算，沿用 13 米追击、视线和原攻击冷却。出生、传送、近战、移动和建造查询不依赖活跃名单。每人按 X/Z 各 ±48 米重新选取丧尸，按协议 ID 排序，玩家与地面物品沿用原有同步。协议 32、世界 26、实体 v2、工业 v7 不变。[实体归档](crates/server/src/entity_data.rs)保留所有已探索列和全部存活实体，按列二分归入，仍按 Z、X、协议 ID 排序。

**Windows Debug 专项**　运行 `cargo test -p exa-server --lib --jobs 2 -- npc signed_columns --nocapture --test-threads=1`。[局部性测试](crates/server/src/voxel/npcs/tests.rs)每组一个玩家，120 步。访问次数统计索引桶内候选句柄读取，包含调度、碰撞和快照的重复访问。计时覆盖 `VoxelWorld::tick` 到快照入队，单独编码 MessagePack 正文测大小。

| 近处 / 远处丧尸 | 候选访问合计 | 快照最大字节 | p50 / p95 / p99 / 峰值（毫秒） |
| --- | ---: | ---: | --- |
| 4 / 0 | 2,978 | 279 | 0.463 / 0.503 / 0.511 / 0.689 |
| 4 / 9,996 | 2,978 | 279 | 0.476 / 0.520 / 0.528 / 0.639 |
| 100 / 0 | 805,650 | 3,161 | 17.173 / 18.936 / 19.092 / 19.261 |

测试使用小队列抑制新区块发送，远处为合成分布，不生成对应地形。另测 10,000 只丧尸全部在同步范围、模拟圈外，保留全部 ID 的单人快照为 300,161 字节。[真实 QUIC 双端测试](crates/client/tests/multiplayer/world.rs)验证一人远传并返回时丧尸数 3 → 0 → 3，另一端始终看到原有三只，玩家仍互见。密集同格的碰撞候选仍可能接近平方增长。上述数据不含网络、后台保存或 GPU 成本，未测万只同时活动、异常巨量地面物品或长时间联网负载。不增加生成数量、感知、声音、寻路或掉落。

**回归**　上述专项 12 项通过。`just check` 通过，`just test` 通过 534 项，沿用默认忽略的冷远景采样、跨镇负载和图形双端三项。`just test-multiplayer` 单独复跑 21 项通过。没有修改证明入口或运行图形验收。

### R3-F 生存远行、平衡和持久化（2026-12-20）

**已实现**　[路网](crates/server/src/voxel/road_network.rs)修正引路点挤占聚落互选名额的问题。原规则先把引路点计入最近两处，之后又排除互选引路边。规则 2 在初选和完整邻域复核时都排除引路点，保留引路独立提名、占地和搜索预算。新世界采用规则 2。已有 v29 按存档中的规则继续生成和保存。

**已验证的兼容性**　[种子 46 回归](crates/server/src/voxel/road_tests.rs)中，规则 1 不连接 (−281,97) 与 (−87,281)，规则 2 生成跨 13 列的 201 格通路。两种规则均在生成 6 列后保存重开，逆序复查预览与路由。新路用健康及双腿重伤两种步速往返。默认种子的原有 64 格道路在两种规则下逐格一致，挖掉的踏面重开后仍为空。

**物资实测**　每个种子取原点附近 1,536 × 1,536 米的 64 个小镇规划区和对应 16 个村堡规划区。按中心所在规划区计整座聚落，在权威世界生成建筑所在列，统计[小镇](crates/server/src/voxel/town_tests.rs)和[村庄、城堡](crates/server/src/voxel/structures.rs)的初始库存，含空容器，不计出生箱和角色物品。

| 种子 | 镇 / 村 / 堡 | 容器 | 口粮 | 水 | 绷带 | 撬棍 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 12345 | 9 / 0 / 2 | 300 | 361 | 203 | 115 | 60 |
| 17 | 9 / 3 / 0 | 313 | 391 | 238 | 112 | 55 |
| 200 | 5 / 2 / 0 | 200 | 194 | 150 | 80 | 31 |
| 91827 | 11 / 0 / 1 | 376 | 418 | 262 | 123 | 78 |
| 合计 | 34 / 5 / 3 | 1,189 | 1,364 | 853 | 430 | 224 |

合计 9.437 km²，每平方公里约 126 个容器、145 份口粮、90 份水、46 卷绷带、24 把撬棍。物资集中在聚落，密度不能换算为沿路必得数量。每家完整杂货店口粮和水各 2–4 份，诊所绷带 4–6 卷。按连续移动、无恢复溢出估算，一家店的饮水约够一人走 50–100 分钟，两人均分减半。当地物资充足且不可再生，抵达前和多人搜空后仍需要野外补给。本轮保留原表和 R2 消耗、冷却，不据四个样本降低难度。

**生存回放**　种子 200 的新生存角色从出生点出发，真实 30 Hz 权威输入和流送，三名敌人保留，无传送、飞行或清怪夹具。步行过桥至村内杂货店共 77 米、604 步，击杀一名敌人，取两份口粮用一份，异地 K 被拒。原路撤离后 K 补给成功，往返 1,211 步（40.37 秒），剩 90 HP，撬棍耐久 57。重开后核对空箱、存活敌人数、背包逐槽与 1,800 秒冷却。[独立食水测试](crates/server/src/voxel/needs.rs)从空包开始，分别推进 180 分钟钟表和消耗。按静止消耗每 30 分钟 K 一次，最低饱食 / 水分 71.2% / 52%。按持续移动消耗每 10 分钟在同一片树叶和水面用 H，最低 88% / 80%。两组每轮均能恢复满值。这两组只模拟食水与行动请求，未把敌人、伤势和体温计入三小时生存结论。

**连续跨镇采样**　Windows Debug [服务端专项](crates/server/src/network/expedition.rs)用两名沙盒玩家从相反方向依次传送至 24 座镇的杂货店附近，再交换首轮目的地。每轮各等满 49 列，至少停留 150 tick，第 61 tick 请求后台保存。共 1,950 tick，墙钟 64.97 秒，含初始化和重开全测 96.28 秒。按单步计时的 p50 / p95 / p99 / 峰值为 0.712 / 3.985 / 5.243 / 7.499 ms，未超过 33.33 ms。包含世界推进、近区、远景发送与调度、保存快照和回收，不含两步之间的远景完成回调、后台计算与写盘耗时。用有界消息接收器及时排空，未计入 QUIC 编解码、工业计算、GPU 或客户端耗时。开头约 10 秒与导出程序验收重叠。

- 两名玩家分别接收 3,818 / 3,785 条远景消息，后台返回 22,388 列结果。远景摘要和体积块缓存逐步采样峰值分别为 6,243 项 / 33,554,432 字节和 1,712 项 / 33,554,414 字节，限额各为 32 MiB，条目上限分别为 131,072 和 2,048。路网区域、尝试和结果缓存峰值 545 / 44 / 64，限额 576 / 256 / 64。各峰值独立统计，载荷上限不含索引和工作线程。
- 第一轮后 73 个容器，末轮 585 个。交换目的地回访没有增加或改变库存。末轮 1,196 列共 9,568 段均已转为紧凑存储。验读后台快照，再最终写盘，切换到独立生存世界后重开原沙盒，核对时钟、列集合、容器内容和空远景缓存。测试进程采样的 Windows 峰值工作集约 110 MiB，包含读档阶段。已探索列、规划与容器事实随探索增长，缓存上限不限制进程总内存。

### R3-E 聚落道路、短桥与台阶（2026-12-20）

**已实现**　[路网](crates/server/src/voxel/road_network.rs)连接小镇出口、村庄四向通道和旋转后的城门。聚落在曼哈顿距离 384 格内互选最近两处，出生附近的干地引路可单独选择 576 格内两处。原规则 1 的引路点会占用互选名额，规则 2 的修正见上方 R3-F。[候选选择](crates/server/src/voxel/road_network.rs)遍历时只保留最近两处，等距按中心坐标排序。每条边按距离和出口顺序保留最优两对，[寻路](crates/server/src/voxel/road_route.rs)限制 24,576 个节点、16,384 个取样点和 160 格绕行。三格宽碎石路挖填最多两格，清除路上树冠，跨越两岸间至多 12 格水面或冰面的平直木桥带支桩。相同标高、台阶一致的干地可共用路口，桥面或高差冲突时整路取舍。没有可行连接就不铺路。

[规划任务](crates/server/src/voxel/road_network/job.rs)逐步发现候选、尝试线路和检查优先级更高的竞争线路。单轮最多读取 24 个新区域、执行一次[两阶段搜索](crates/server/src/voxel/road_route/search.rs)、处理 32 步。精细搜索保留粗搜索的节点编号和采样缓存，两轮合用预算。[引路点](crates/server/src/voxel/roads.rs)按世界创建时的种子与保护范围计算一次。

[台阶](crates/model/src/furniture.rs)位于低侧，四向踏面和多向半板占半格高。只有贴地步行接触踏面时才尝试抬脚，第二步须相邻碎石或木板，顶空仍须可通过。镇内高差沿用同一规则。运动预测与权威、瞄准、采放和批量网格共用局部包围盒。存档包含道路规则、冻结的探索列和校验值。不改已探索列，不补货，跨旧边界的聚落不接外路。跨镇几何由种子、规则、布局和冻结边界重算，已生成的部分以存档为准。

**原生验收**　[回放](crates/server/src/voxel/road_tests.rs)从新世界实际出生点起走，预载权威地形，在共享 30 Hz 模拟中逐格转向，无传送、飞行、跳跃或动态角色。以水平路径计距离，时间按模拟步数折算，双腿各伤 100 时步速为 40%。六个固定样本中四个有引路，健康和重伤角色都能原路返回。样本比例不代表全部种子。

| 种子 | 首个聚落中心 X/Z | 到入口距离 | 健康用时 | 双腿重伤用时 |
| --- | --- | ---: | ---: | ---: |
| 17 | 村庄 −200, 8 | 232 m | 58.3 s | 139.8 s |
| 200 | 村庄 72, 40，途经 12 格木桥 | 58 m | 14.3 s | 34.6 s |
| 9 | 小镇 91, 292 | 321 m | 78.5 s | 191.9 s |
| 91827 | 小镇 279, 92 | 308 m | 74.3 s | 183.0 s |
| 12345（默认）、314 | 无出生直连 | — | — | — |

种子 17 绕过村井继续到小镇 −291, 103 的东出口，全程单向 387 m，健康 95.8 s、重伤 232.3 s。默认种子另测两座小镇之间的 64 格中心线、城堡 −552, −1144 的西向城门内外，均双向通过。镇内健康角色遍历 540 格街道，5 次上坡无需跳跃，16 栋的 42 个容器均可触及。反向预览与权威逐格一致，半程保存重开保留挖除的台阶。

**开销与回归**　[每世界缓存](crates/server/src/voxel/roads.rs)限 576 个聚落区域、256 个出口对尝试和 64 个完整区域结果。开服前同步生成出生地，游戏内冷路网在后台按区域合并请求，队列 32 项。流送与传送每步各最多生成两列，等待期间保持未知阻挡，旧请求失效后不能传送玩家。未知远景在远景任务中复用几何，不建立库存或探索事实。Windows debug 单线程专项中六次新建各耗时 143–626 ms。冷传送改换目的地并流送 49 列，测试每步额外休眠 5 ms，61 次 tick 共 407 ms，最慢 tick 3.01 ms。另跑默认忽略的冷预览，256 列耗时 0.435 s，不含网络和绘制。单次测量不保证稳定帧率。

`just check`、`just build` 通过，`just test` 518 项通过、1 项默认忽略，`just test-multiplayer` 21 项通过。真实 TLS / QUIC 两端均收到桥和台阶，步行端 125 次输入逐次核对预测与权威，误差小于 0.03 m，观察端收到终点。Verus 166 项、Vest 119 项通过，更新了远景方块边界，未对寻路、运动或存档迁移作形式化证明。

### R3-D 小镇、街区与规划存档（2026-12-20）

[候选定位](crates/server/src/voxel/town_layout/candidate.rs)只读取种子与坐标。[规划缓存](crates/server/src/voxel/town_layout/cache.rs)在当前快照内复用规划成功和否决的结果。[街道](crates/server/src/voxel/town_layout/streets.rs)和[地块](crates/server/src/voxel/town_layout/lots.rs)按原顺序使用同一随机序列。地块与[建筑模板校验](crates/server/src/voxel/structures/anchors.rs)共用房型的宽度、前后边界和屋顶高度限制。

**已实现**　[规划器](crates/server/src/voxel/town_layout.rs)按 192×192 格单元选择 97–159 格的镇址，避开世界边缘、初生区、村庄、城堡和存档中冻结的探索列。主街和分支宽三格，3–6 个出口，8–18 栋临街住宅、杂货店、诊所和仓库。逐路段和地块挖填，路面与原地表最多差一格，地块最多两格，底下六格用石料支撑。房屋用既有旋转、锚点、库存和工具身份逻辑。独立仓库配置装卸棚、工具箱、两架货架和物资箱。

[小镇存档](crates/server/src/voxel/towns.rs)在第一次权威提交镇址内的列时记录整份规划，后续预览与权威优先取已记录的布局。未开始的规划按世界共用 576 个缓存槽，拒绝结果也缓存。远景只生成几何，沿用原列修订、探索状态和会话失效检查。读档先核对规则、结构资源和旧探索边界，再按涉及的单元重算一次校验规划，拒绝缺项、重复或不一致的记录。规划事实随探索增加，存档与读档成本也会增加。

**原生验收**　[专项测试](crates/server/src/voxel/town_tests.rs)用真实地形在 X/Z 单元 −16 至 15 各查 1,024 处，种子 12345、17、200、91827 分别得到 228、184、198、190 镇，覆盖 97–159 的所有奇数边长和 8–18 栋。默认种子单元 `[-2,-1]` 从东出口用共享 30 Hz 角色逐格验证 540 格街道，遍历树中有 5 次上跳，四种朝向的 16 栋都可从街边平走进门，42 个储物点均通过触及与视线检查。正坐标另测挖填和地块外原貌。乱序与逆序生成、逐体素预览对比、半途重开、缓存冲突、玩家编辑和空库存保留及损坏保护均有测试。

**耗时与回归**　Windows debug 以单测试线程运行 `town` 筛选，17 项通过。上述四种子各扫描 1,024 单元用时 418–487 ms。负坐标样本 81 列逐体素预览 95.3 ms，权威生成 100.8 ms，探索约半数后清单 4,983 字节。默认忽略的冷预览专项另跑通过，256 列用时 0.421 秒，约 608 列/秒，不含 QUIC 和绘制。均为本机单次采样。日志在本工作树 `target/r3d/`。

`just check` 通过，`just test` 486 项通过、1 项默认忽略，`just test-multiplayer` 20 项通过。真实 QUIC 双客户端分别竞争仓库工具箱中的撬棍和物资箱中的口粮，每次只有一方成功，另一方收到版本冲突。`just verus` 166 项通过，`just vest` 命中缓存，另在 `target/r3d/vest` 全新目录复跑相同参数确认根包 119 项通过。小镇规则和 v25 清单由原生测试覆盖，未新增形式化证明。

### R3-C 家具、房间和搜索（2026-12-20）

[七种单格家具](crates/model/src/furniture.rs)共用分件盒，按四种朝向追加方块 ID 24–51。共享运动、预测与重放按每个盒碰撞，瞄准和视线沿途检测实际表面。近区按段批量上传，缝隙保留后方墙面，远景仍为体素近似。厨房保留原有围挡，家具不算墙体或屋顶。床不加速时间，不新增治疗或制造。

[结构锚点](crates/server/assets/structures/README.md)保留原五箱和抽取身份，村庄增加橱柜、两架货架和医疗柜，城堡主楼增加工具箱、货架和卧室。储物家具共用权威容器、版本检查与存档。已探索列不回填。七个新物品 ID 使用此前不合法的 `exa:furniture/` 前缀，旧档中的 `exa:bed` 等未知物品仍不可放置。

Windows 原生 `just check`、`just test`（468 项通过，1 项远景吞吐采样默认忽略）、`just test-multiplayer`（19 项）通过。覆盖七类家具四向拆放、盒与网格对应、穿过间隙和实体遮挡、预测重放、四旋转房间和仓储、负坐标、半途重开、退役版本和未知物品。真实双客户端分别竞争医疗柜绷带和货架口粮，每组仅一人取走。`just verus` 166 项、`just vest` 根包 119 项通过，已更新远景载荷 ID 上限。家具几何、摆放和库存生成由原生测试覆盖。

### R3-B 村庄搜刮（2026-12-20）

沿用原选址、地坪、井、四地块和城堡。[模板与库存](crates/server/assets/structures/README.md)固定四间房屋的用途，保留 `north_west/pantry` 抽取身份，新增床边箱、杂货店两箱和诊所药箱。首次完整生成至少有一份口粮、一份饮用水和两卷绷带。室内陈设是普通方块。只给未探索列生成库存，旧列不补货。协议 30、世界 24、出生与野外补给、永久死亡和 `/spawn` 不变。

[结构测试](crates/server/src/voxel/structures.rs)覆盖默认种子的四个旋转、五个箱子的步行路线、共享碰撞、瞄准和视线，以及正负坐标乱序生成与半途存盘重开。[服务端回归](crates/server/src/voxel/loot_tests.rs)验证旧列不回填，厨房角落按 R2 采样判为庇护，移除正上方三层屋面后变为露天。[远景预览](crates/server/src/voxel/distant.rs)可见箱子但不创建库存。`just check`、`just test`（454 通过，1 项吞吐采样默认忽略）、`just test-multiplayer`（18 项）通过。[双客户端 QUIC](crates/client/tests/multiplayer/storage.rs)分别竞争同一组口粮、绷带或同一把撬棍，均仅一人取走。`just verus` 166 项通过，`just vest` 通过并复用构建缓存。新布局与库存下限由原生测试覆盖，未新增证明。

### R3-A 村庄储藏箱与战利品（2026-12-20）

[结构定义](crates/server/assets/structures/README.md)在一处住宅设置储藏箱，适配原有木屋和会堂。新世界、近区流送和沙盒传送共用[权威列生成](crates/server/src/voxel/terrain/column.rs)，校验通过后一次提交整列与箱子。未知远景仅生成几何。保存空箱和拆除结果，已探索列不补货。沿用协议 30、世界 24 及原工具实例编码。没有增加城镇规划、房型和家具。

[服务端回归](crates/server/src/voxel)覆盖正负坐标乱序与半途重开、出生箱共存、预览不探索、跨归档工具冲突拒绝、满包、非空禁拆、搜空重放、原地重建、命中磨损、死亡及继任。`just check`、`just test`（450 通过，1 项远景吞吐采样默认忽略）和 `just test-multiplayer`（17 项真实 QUIC，含两人竞争同一把撬棍）通过。`just verus` 166 项、`just vest` 根包 119 项通过。新生成逻辑由测试覆盖，未新增形式化证明。

### R2 与 Verus、Vest 合并验证（2026-12-20）

`be67d3f` 与 `da3c144` 合并后，输入提交、接收、执行和重放沿用 V5 已验证的队列。旧世代输入只推进接收序号。服务端执行、客户端预测和重放共用腿伤移动参数。新增回归验证第一代的延迟拾取不会由第二代执行，第二代输入可正常确认。

Windows 上 `just check`、`just build` 通过，`just test` 442 项通过、1 项远景吞吐采样默认忽略，`just test-multiplayer` 单跑 16 项通过。`just verus` 166 项、`just vest` 119 项通过，去重后 244 项。生理和伤势规则仍由原生测试覆盖。

## 回归检查

代码改动串行运行 `just check`、`just test`、`just scripts-test` 和[对应专项](AGENTS.md#常用验证入口与形式化验证)。网络改动加跑 `just test-multiplayer`，单人生命周期见[回环测试](crates/local-server/tests/singleplayer.rs)。窗口与输入使用虚拟输入，画面通过实际图形会话或原生 Vulkan 回读验证。发布前在 Windows 运行 `just export-debug`、`just export-release` 并实测产物。使用 `target/` 下的隔离存档、证书和独立端口，不执行 WASM 检查。
