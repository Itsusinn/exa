# exa 运行时状态机索引

按玩家正在做的事查找状态。表中列出互斥阶段和负责转换的代码。窗口焦点、会话、角色世代、单次请求和后台任务各自独立。例如，玩家可以在菜单里保持在线，设计面板关闭时后台也可能仍在取消计算。

## 进入、游玩与退出

| 玩家看到的流程 | 状态归属与转换 | 必须保留的边界 |
| --- | --- | --- |
| 开始、取消、返回或退出 | [主场景 Flow](godot/src/main.gd) 的 `_update_flow` 处理 HOME → ENTERING → WORLD，图形启动时先完成窗口及菜单背景首绘，再发起 ENTERING 中保留的单人或联机请求。无窗口模式直接连接，离线演示直达 WORLD。RETURNING 和 QUITTING 都等待清理 | 取消、断开和退出场景清除待发请求。重复退出不能替换首次选择。存档失败返回主页并显示错误，允许用户再次退出 |
| 联机与本地服 | [Connection](client/src/session/connection.rs) 从 Offline 进入 Demo、Remote 或 Starting。只有 Starting 接受 Ready 并转 Local。停服进入 Saving，Finished 释放本地服 | 已关闭的传输单独等待回收。保存期间迟到的 Ready 不得再发起连接 |
| 网络断开 | [QuicSession](client/src/network_client.rs) 持有收发队列和一次性停止信号。[Session::tick](client/src/session.rs) 每次最多取 256 个事件 | 区分队列暂空与工作线程消失。断线清空世界。新 Welcome 更新代次、清除请求和网格，沿用同一连接的请求序号 |
| 出生与角色切换 | [WorldPhase](client-core/src/voxel.rs) 从 AwaitWelcome 到 Loading，首次邻域就绪后进入 Playing 或 AwaitSuccessor。[桥接 advance](godot-extension/src/lib.rs) 在切换时清除一次性动作 | 已就绪的角色遇到未知空间仍被阻挡。死亡界面仍在线。切换时给宿主一帧恢复相机 |
| 运动、飞行、纠正 | [Locomotion](simulation/src/lib.rs) 从权威飞行和接地事实选择地面、空中或飞行规则。[预测队列](client-core/src/voxel.rs) 入队后才预测，快照确认后重放。[Movement](client/src/movement.rs) 插值 | `seq` 只确认已执行输入。飞行优先于接地，仍做碰撞。纠正与新生命不能从旧位置插值 |
| 生存食水 | [Needs](server/src/voxel/needs.rs) 从正常消耗进入零值抢救期，再进入持续扣血。两项都大于零才清除倒计时。扣至零 HP 走原有死亡结算 | 离线或死亡时停止消耗。继任在已验证的角色切换后重置身体并发食水，保留 UUID 的领取和采果时间。区域再生使用世界时钟 |
| 生存短休 | [Rest](server/src/voxel/recovery.rs) 从无动作到原地短休，开始请求号就是动作 ID。沿用食水请求的连接、世代与去重检查，取消须匹配当前动作，无需背包版本一致。到时、主动取消、移动跳跃、攻击、采掘放置、受伤、返回出生点或断线即结束 | 运动和饥渴先结算，敌人攻击与死亡结算后才允许存活且仍在休息者恢复一次。聊天和菜单不暂停。动作仅属于当前连接，疲劳和回血余量随世代保存，离线冻结，继任重置。本人快照不改变生命切换和运动确认 |
| 生存体温 | [Thermal](server/src/voxel/thermal.rs) 每 30 个存活在线步按服务端脚位和日历取样，低于 36、35、33°C 依次进入寒冷、失温、严重失温，回暖时按同一阈值退出。遮顶、三面围挡、雪冰和活动按下一次取样刷新，首次采样前显示感知中 | 寒冷隔步累计回血，失温暂停并延长近战间隔。严重失温持续 150 步走统一受伤路径，回到 33°C 清零计时。敌人攻击后统一结算死亡、遗物和剩余短休。体温和秒内余量按世代保存，离线和死亡冻结，继任重置。本人快照中的趋势与庇护不入档，沙盒和漫游不结算 |
| 生存外伤 | [Injuries](server/src/voxel/injury.rs) 在 NPC 命中时轮换部位，新增损伤并进入流血，包扎后止血，短休恢复到零后解除包扎，同部位再受击可重新流血。腿伤在[共享运动](simulation/src/lib.rs)中生效，权威快照先更新伤势再[重放](client-core/src/voxel.rs) | 饥渴、低温、失血和敌人命中依次走 hurt，零 HP 后不再扣血。失血余量、部位序号和伤势按世代保存，离线及死亡冻结。沙盒和漫游没有外伤 |
| 自救 | [Dressing](server/src/voxel/injury.rs) 与短休互斥，开始请求号标识动作。仅本人流血部位可开始，90 步内持续检查背包版本、槽位和绷带 ID。主动取消须匹配动作号，移动、攻击、方块操作、传送、受伤或背包变化中断 | 单纯失血仍可包扎。敌人和死亡先结算，存活到最后一步才原子止血、扣一件并更新版本。断线不续，继任无伤。仅向本人发进度和反馈 |
| 本人死因 | [hurt](server/src/voxel/injury.rs) 首次归零时确定来源。坠出世界 → 食水（同时空时脱水）→ 失温 → 失血 → 战斗。只有 Fatal 进入一次结算，AwaitingSuccessor 冻结死因和身体 | [世界 v24](server/src/voxel/survival.rs) 只给当前死者保存匹配世代的记录，旧档填未知。断线和重开保留，继任清除。运动包包含世代，旧包只校验接收序号，不执行移动、攻击或拾取，不改变 World3d.seq |
| 暂停和死亡 | [Activity、LifePhase、Pursuit](server/src/voxel/mod.rs) 由在线人数、死亡记录、位置、生命值和视线推导。NPC 接近和攻击距离有交集 | 最后一人离开暂停模拟与工业。沙盒尝试复活，生存只[结算一次遗物](server/src/voxel/survival.rs)，按世代确认下一角色 |
| 聚落丧尸 | [首次提交列](server/src/voxel/terrain.rs)在道路绘制及完整性、容器与工具校验后，以本列新生成的储物点和暂存地形[选择至多一只](server/src/voxel/population.rs)。出生选址未完成时跳过。校验失败则整列拒绝，位置不安全、身份冲突或满员只跳过丧尸 | 已探索列即为一次性记录。迁出或击杀后保留空列，预览、重访与加载不再抽取。网络 ID 和 UUID 索引随 hecs 插入、移除、清空和恢复同步更新。[权威路径测试](server/src/voxel/population/authority.rs) |
| 丧尸调度与同步 | [Npcs](server/src/voxel/npcs.rs) 在玩家移动和近战后，按存活玩家三维距离取并集。≤16 米每步更新，(16, 32] 米按协议 ID 分六组轮转，再远休眠。每步按协议 ID 依次结算，距离相同的目标按玩家 ID 选择 | 移动跨格立即迁移索引，击杀立即移除，读档从 hecs 实体重建。休眠不补步，绝对攻击时刻保留。碰撞和占位独立查询。每步以接收者当前脚位重算 X/Z 各 ±48 米的快照，传送和重连不沿用旧集合 |
| 动作发声与听觉 | [Emitter → Npcs::listen](server/src/voxel/npcs/hearing.rs) 从贴地位移、已出手近战和已提交建拆、铺管取样。每人最多暂存四声，满六步丢弃。玩家按 ID 轮转，每步最多八声、16,384 次读格。每声轮查至多 512 个局部候选，向 [propagate](server/src/voxel/acoustics.rs) 交至多 128 个听者 | 仅确定听见时更新单个静态声源，按发声步较新、剩余强度较大、玩家 ID 较小选取。与调度相位无关，不提前移动或唤醒。死亡、成功传送、离线清空待发声和步距。已消费或被视觉覆盖的旧声音不重放。[听觉回归](server/src/voxel/npcs/hearing/tests.rs) |
| 丧尸感知与调查 | [decide → Intent](server/src/voxel/npcs.rs) 只处理本步调度的丧尸。按三维距离和玩家 ID 选择 13 米内最近可见的存活玩家。仅本步可见目标可受击。优先级为当前可见、静态目击点、静态声源、待机。前两者丢弃听觉记录 | 到点 ≤0.25 米、目击满 120 步或声音满 960 步后放弃对应记录。按世界 tick 检查，唤醒不续期。玩家死亡、传送成功或离线使旧记录失效，实体移除或读档丢弃记忆。[视线回归](server/src/voxel/npcs/tests/vision.rs) |
| 丧尸行走 | [Steering](server/src/voxel/npcs/steering.rs) 根据当步意图直行或排队。按等待起始步、协议 ID 分配[地面 A*](server/src/voxel/navigation.rs)，每步至多 4 次、合计 480 次展开。成功后按原端点复核下一段，失败冷却。伤害和共享物理位移各自仍按协议 ID 升序执行 | 连续 6 次前进无进展时短暂停步。偏离、封路、目标移动或身体变化后重新判断。待机、贴身停步、调度间隔超过 6 步、实体移除及读档清空路线。等待不延长记忆。[实际世界步回放](server/src/voxel/npcs/tests/walking.rs) |
| 保存、重开与迁移 | [Checkpoints](server/src/network/checkpoint.rs) 从 Idle → Requested → Writing。写入期间的多次请求合并为 WritingWithQueuedRequest，完成后转 Requested | 停服先等旧写入，再捕获最新快照。[区域提交](server/src/voxel/regions.rs) 区分 Pending 和 Committed，发布清单前保留上次提交。旧档先验证和备份 |

## 界面和操作

| 流程 | 状态归属与转换 | 失效或恢复 |
| --- | --- | --- |
| 菜单与焦点 | [menu.gd](godot/src/menu.gd) 的 `show_page` 统一切页和焦点，settings 记住返回页。busy 的取消能力取决于当前流程 | 连接可取消，退出保存不可取消。画质预设、自定义、界面缩放和动效偏好独立于当前页面 |
| 世界输入 | [Pointer](godot/src/main.gd) 从 FREE 经主动点击进入 CAPTURED，脚本使用 VIRTUAL | 失焦、死亡或打开面板时清空按键和动作。首次点击只接管视角，只有持有系统指针时才释放 |
| 背包、聊天和箱子 | [Overlay](godot/src/hud.gd) 互斥显示 NONE、INVENTORY、BODY、JOURNAL、REQUESTING_CHEST、CHEST | 只接受请求位置的箱子。等待超过 3 秒可关闭，已开箱子以服务端快照为准。关闭后迟到的快照不能自行重开 |
| 食用、饮用、领取与采果 | [会话](client/src/session.rs)成功入队才推进独立请求号。[权威处理](server/src/voxel/needs.rs)核对连接 ID、存活世代、请求号、库存版本和物品或射线目标，先在副本试算，再整体提交。快照携带本人最近一次处理结果 | 相同或更早的请求号不重复处理。失败也占用请求号，断线不重发。换代清理回复，背包、箱子、编辑与设备命令也检查世代。运动确认序号不参与物品操作 |
| 选取、分堆、拖放 | [container_panel.gd](godot/src/container_panel.gd) 用空选择或带来源、数量及版本的载荷表示操作。快捷转移独立发命令 | 版本变化或取消清除选择。[服务端](server/src/voxel/containers.rs) 重验位置、版本、可达性和容量 |
| 采掘、放置、拾取反馈 | [Observation](godot/src/action_effects.gd) 从 IDLE 进入 WAITING，重叠操作进入 AMBIGUOUS，850 ms 后允许再次归因 | 只对原目标和相符的权威变化播放反馈。换人、掉线、拒绝、失去地形或版本跳变都放弃归因。[手部动作](godot/src/first_person_view.gd) 只表示意图 |
| 天气、音效和光照 | [时钟与采样](godot/src/weather_driver.gd) 同步前固定 08:00。[Playback](godot/src/world_audio.gd) 在静音、环境声、本人步距跟踪和死亡之间切换。[GiPhase](godot/src/main.gd) 等待目标地形、恢复、短时补光 | 失焦、静音、断线停声。死亡保留环境声并清除两类脚步，换生命或会话重建基线。传送后检查目标 49 列，不能仅按区块总数恢复 GI。关闭 GI 取消逐帧回调 |
| 丧尸脚步 | [ZombieAudio](godot/src/zombie_audio.gd) 从只读演员快照按 ID 累积水平位移，0.94 米重踏、0.71 米拖步交替。15 米内最多 16 条跟踪，3 个空间声部共用世界总线 | 快照复用仍检查停步超过 0.35 秒和出界，移除时停声，长帧或镜头跳变重置。不接收 AI 意图，不计算墙体声阻。[混音](godot/tests/zombie_audio.gd)与[实际遭遇](godot/tests/zombie_encounter.gd)分别验证 |
| 角色远近切换与手部动作 | [Detail](godot/src/actor_visual.gd) 超过 28 米切远景，回到 24 米以内切近景。[Motion](godot/src/first_person_view.gd) 只对 AIRBORNE → GROUNDED 触发落地反馈 | 远近切换重置步态。飞行中断下落时不触发落地，传送和角色切换清除手部动作 |
| 降水遮挡与水面 | [GridBinding](godot/src/weather_surface.gd) 区分无有效网格、仅降水和降水与水面共用网格 | 位置过期或干燥时清除。重新启用水面时即使地形修订未变也要重新绑定 |
| 自动截图 | [Capture](godot/src/main.gd) 等待菜单或世界、进入 CAPTURING、完成或超时 | 只提交一次。近区上传完成不代表远景满覆盖 |

## 建造和工业

| 流程 | 转换入口 | 回应规则 |
| --- | --- | --- |
| 设备检查与建造 | [PanelMode 和 PendingChange](godot/src/industry_view.gd) 区分关闭、检查和建造。控制、热参数和单元许可各自携带预期值 | 发送成功才禁用控件。比对新版本与预期值，冲突显示提示，超过 2 秒可人工重试。关闭丢弃等待态 |
| 铺管 | [Route::receive](client/src/session/requests.rs) 处理 Off → Selecting → Starting → Routing → Laying。成功回到 Selecting，拒绝时按回复决定是否保留起点。取消进入 Cancelling | [服务端](server/src/voxel/pipe_laying.rs) 从最后回复取起点，重复请求重发结果。检查可能使单击当场失效。不能自动重试已提交的整批铺管 |
| 结构检查 | [Assembly](client/src/session/requests.rs) 从 Idle → Checking → Report。[服务端](server/src/voxel/assembly.rs) 可再发 Stale | 同时核对主设备和请求号。诊断可失效，不改变设备运行许可 |
| 蒸馏计算 | [Design](client/src/session/requests.rs) 从 Closed → Idle → Computing → Finished。取消回到 Idle，关闭返回 Closed。[Delivery](server/src/network/distillation.rs) 从 Running 转 Cancelling | 客户端按到达顺序处理回复，终态拒绝迟到的进度。取消入队失败时保留待发编号。服务端等工作线程返回才释放槽位 |
| 蒸馏草稿与建造 | [设计面板](godot/src/distillation_view.gd) 以已提交规格区分草稿、当前结果和过期图表 | 工艺参数变化显示上次结果。塔径仅改变建造几何。保存草稿和建造都不表示求解成功 |
| 输送、稳态与暂停 | [Runtime](server/src/voxel/industrial_runtime.rs) 按连通组提交，稳态记录输入后休眠。拓扑或设备变化唤醒。空服丢弃在途解 | 提交前同时核对组身份与原始设备。失败保留事实。[OperatingState、ControlState、ReadingQuality](model/src/equipment.rs) 分别描述运行、调节和读数质量 |
| 设备读数 | [Instruments.sample_state](godot/src/industry_instruments.gd) 统一把既有状态字符串投影成 LIVE、PAUSED 或 MISSING | 零流量是有效读数。暂停或未知状态不得沿用旧液位。双流道独立判断 |

## 地形与异步结果

| 范围 | 转换入口 | 丢弃或交接条件 |
| --- | --- | --- |
| 权威近区 | [StreamStep](server/src/voxel/streaming.rs) 每步由位置、已发送列和剩余容量选择卸载、整列加载、暂缓或已同步 | 先卸后装。生产队列为实时更新保留一半容量，整列先预留 8 个槽。持续拥堵使实时队列满时仍移除慢客户端 |
| 近区网格 | [Near 与 Worker](godot-extension/src/terrain/near.rs) 分别管理待建、在途、可领取的段，以及 Dormant、Running、Failed 工作者 | 世代变化撤销旧槽位。邻块、卸载或设备几何变化撤销结果。空段也是有效交接 |
| 村庄储藏箱 | [权威列生成](server/src/voxel/terrain.rs)只在整列未知时创建方块和[库存](server/src/voxel/loot.rs)。打开和转移共用[箱子事务](server/src/voxel/containers.rs)，检查世代、可达性及箱子和背包两个版本 | 搜空仍保存箱子，拆除后列仍已探索。同次服务端运行中保留已拆箱子的末次版本，原地重建从下一版开始。断线后旧会话请求失效 |
| 远景生成 | [服务端调度](server/src/network/distant.rs) 持有批次和列占用记录。[DistantCache](client-core/src/distant.rs) 区分目标、缓存与待重建块 | 失败或部分返回都释放批次占用。临时预览不进入探索、碰撞和存档 |
| 远景网格 | [MeshSlot](client/src/distant.rs) 从 Idle → Building → Ready → Idle。失效转 Cancelling，故障转 Failed | 取消后等工作端回执。代次、目标或修订失效不得发布。普通移动可复用仍有效的块 |
| 显示覆盖 | [覆盖选择](godot/src/distant_coverage.gd) 与[显示缓存](godot/src/distant_view.gd) 区分可用、选中和临时回退 | 子层未齐时保留可用父层。近区列收到八段上传才接管。无完整覆盖时单独报告比例 |

## 调用方迁移

- Rust 端用 `Session::connected()` 判断是否持有传输，用 `session.model.phase()` 判断是否能操作角色。启动本地服、握手和等待地形时，两者可能不同。退出时以 `local_running()` 和 `shutdown_pending()` 判断清理是否完成，单独使用 `LocalServer` 的调用方在 `stop()` 后等待 `LocalEvent::Finished`。
- 原先读取 `Session` 的 `demo`、`assembly_*`、`distillation_*` 请求状态和 `pipe_mode`、`pipe_start`、`pipe_pending` 的地方改用同名查询方法。报告、规格和回复按引用返回。远景错误用 `Mesher::error()` 读取。调用方通过会话操作触发转换，避免直接修改互相关联的字段。
- Godot 的 `configure_equipment` 和 `configure_thermal` 返回值只表示命令是否进入发送队列。即使返回 `true`，也要等设备修订变化并比对期望值，才能向玩家确认更改。

## 验证入口

- Rust 运行 `just check`、`just test`。实际 QUIC 路径可单独运行 `just test-multiplayer`。发送队列边界见 `temporary_backpressure_pauses_bulk_streaming_but_keeps_live_snapshots`。
- 会话和 UI 运行 `just godot-smoke`、`just godot-multiplayer`、`just godot-survival`、`just godot-containers`。菜单、音频和反馈的独立脚本见 [README](README.md#界面回归)。
- 工业运行 `just godot-industry-route`、`just godot-industry-flow`、`just godot-industry-thermal`、`just godot-industry-units`、`just godot-distillation`。跨场景复查要覆盖取消后重开、旧回复晚到和断线清理。

此索引覆盖游戏运行时。已有协议枚举、单个可选载荷和集合成员关系直接表示状态。连续物理量、着色器参数、动画曲线和统计计数保持数值表示。R2-E 使用协议 30 与世界版本 24。
