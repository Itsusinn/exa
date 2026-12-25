# exa 运行时状态机索引

按玩家正在做的事查找状态。表中列出互斥阶段和负责转换的代码。窗口焦点、会话、角色世代、单次请求和后台任务各自独立。例如，玩家可以在菜单里保持在线，设计面板关闭时后台也可能仍在取消计算。

## 进入、游玩与退出

| 玩家看到的流程 | 状态归属与转换 | 必须保留的边界 |
| --- | --- | --- |
| 开始、取消、返回或退出 | [主场景 Flow](godot/src/main.gd) 的 `_update_flow` 处理 HOME → ENTERING → WORLD，图形启动时先完成窗口及菜单背景首绘，再发起 ENTERING 中保留的单人或联机请求。无窗口模式直接连接，离线演示直达 WORLD。RETURNING 和 QUITTING 都等待清理 | 取消、断开和退出场景清除待发请求。重复退出不能替换首次选择。存档失败返回主页并显示错误，允许用户再次退出 |
| 联机与本地服 | [Connection](client/src/session/connection.rs) 从 Offline 进入 Demo、Remote 或 Starting。只有 Starting 接受 Ready 并转 Local。停服进入 Saving，Finished 释放本地服 | 已关闭的传输单独等待回收。保存期间迟到的 Ready 不得再发起连接 |
| 桌面接收 | [单一 FIFO](client/src/network_client/inbox.rs)按完整帧入队。普通消息 256 槽，仅 `Chunk3d.blocks` 长度和容量均为 4096 时用独立的 392 槽，另留 1 槽给断开事件。[Session::tick](client/src/session.rs) 每次合计最多取 256 个事件 | 出队释放对应额度。某类满时唯一读者等在当前消息，后帧不能越过。持续拥堵仍可能触发服务端慢端保护 |
| 网络断开 | [QuicSession](client/src/network_client.rs) 关闭接收端唤醒等待，停止信号可取消读写。发送端只发布一次终止事件，工作线程意外消失且未发终止时由轮询补报一次 | 队列暂空继续等。断线清空世界，不自动重发。新 Welcome 更新代次、清除请求和网格，沿用同一连接的请求序号 |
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

## 生存制作、拆解与修理

| 流程 | 状态归属与转换 | 失效或恢复 |
| --- | --- | --- |
| 协议 35 登录 | [服务端](server/src/network/commands.rs)先校验生存配方，再注册角色。依次发 Welcome3d、时钟、ItemCatalog，仅生存追加 RecipeCatalog（配方与练习）。[客户端](client-core/src/voxel/crafting.rs)在首次生存快照前按本次物品表建索引，AwaitRecipes → Ready 或 Invalid | 版本不符拒绝登录。缺表或坏表时制作不可用，重复或迟到的表不替换已有状态。换代保留表，重连重新接收。World3d 只向本人同步本代成长、动作及最近事件 |
| 职业与练习 | [Progression](model/src/progression.rs)初始未选职业，三项经验均为零。可先练习。每代只能选一次，制作中不能选。木匠、医护员、机械师分别为木工、急救、机械加 10 经验，不发装备 | 成功结算才奖励配方经验，每项封顶 60。0、10、30、60 对应 0–3 级。达到门槛才可开始，按开始时等级取基础耗时的 100%、90%、80%、70%，向上取整到模拟步，至少一步 |
| 预检与发送 | [会话](client/src/session/crafting.rs)绑定本次登录、玩家、世代、背包版本及已处理的最大请求号。开始前重做[预检](simulation/src/crafting/practice.rs)，比对目标与预览。开始动作参数只有配方 ID 和可选目标格。成功入队才更新本地制作请求号并等待，库存和经验由快照更新 | 等待期间制作通道只允许取消刚入队的开始请求。快照中的已处理最大号达到待确认号即解除等待，与运动 seq、食水请求无关。同一连接再收 Welcome 会作废旧确认与等待，保留发号进度。断线或成功换代重置，不重发 |
| 去重与反馈 | [服务端](server/src/voxel/crafting.rs)校验连接对应玩家、在线档案、存活世代及[请求范围](protocol/src/crafting.rs)。请求号 1 至 i64::MAX，背包版本 0 至 i64::MAX。忽略身份或范围不符、重复或倒序的请求。通过后先更新 `CraftView.request_id`，再核对版本和动作，拒绝也占号。请求号用尽须重连 | 开始成功仅表示进入倒计时，开始号即动作号。主动取消须版本和动作号都匹配，反馈用取消请求号。完成或被动中断的 `result.request_id` 用开始号。例如 2 号取消被拒，1 号仍可完成，已处理最大号保持 2 |
| 倒计时与中断 | 落地且无制作、短休、包扎才可开始，三者互斥。移动输入（含受阻）、实际位移超过 1 毫米、跳跃、离地、攻击、方块操作、传送、受伤（含失血）均可打断。每步核对连接、世代、背包版本和目标格内容，变化即中断。单纯切换快捷格可继续 | [世界步](server/src/voxel/mod.rs)先处理运动、身体消耗、战斗及死亡，再让存活角色的倒计时减一步（30 Hz）。最后一步受伤也先中断。死亡转交遗物，清除动作和可见反馈，保留本代成长到成功继任。断线不续做 |
| 结算 | 开始不扣料。最后一步按实时背包和成长重新[试算](simulation/src/crafting.rs)，[分配工具 UUID](server/src/items.rs)时排除零值、批内重复及世界已登记值，涵盖在线和离线玩家、地面、箱子、遗物 | 成功才一起登记新实例、替换背包、版本加一并更新经验。空间不足、编号耗尽或复验失败不提交本次变化。选职或结算成功请求后台保存，落盘前仍可能回滚 |
| 世界 v27 起的成长记录 | [生存清单](server/src/voxel/survival.rs)在死因表后按玩家 UUID 保存世代、可选职业与三项经验。沙盒无此表。配方、倒计时、请求和反馈不入档。继任成功重置成长 | v26 及更早的生存档保留物资与世代，初始化未选职业、零经验。v27 当时沿用区块、玩家、实体和工业归档版本。已有成长表缺记录、世代不符或经验越界拒载。[迁移回归](server/src/voxel/survival/progression_tests.rs) |

## 界面和操作

| 流程 | 状态归属与转换 | 失效或恢复 |
| --- | --- | --- |
| 菜单与焦点 | [menu.gd](godot/src/menu.gd) 的 `show_page` 统一切页和焦点，settings 记住返回页。busy 的取消能力取决于当前流程 | 连接可取消，退出保存不可取消。画质预设、自定义、界面缩放和动效偏好独立于当前页面 |
| 世界输入 | [Pointer](godot/src/main.gd) 从 FREE 经主动点击进入 CAPTURED，脚本使用 VIRTUAL | 失焦、死亡或打开面板时清空按键和动作。首次点击只接管视角，只有持有系统指针时才释放 |
| 背包、聊天和箱子 | [Overlay](godot/src/hud.gd) 互斥显示 NONE、INVENTORY、BODY、JOURNAL、REQUESTING_CHEST、CHEST、CRAFT | 只接受请求位置的箱子。等待超过 3 秒可关闭，已开箱子以服务端快照为准。关闭后迟到的快照不能自行重开 |
| 随身制作 | 生存背包按 C 或点「制作」进入 `Overlay.CRAFT`。[制作页](godot/src/crafting_panel.gd)选配方，修理和拆解另选目标格，准备 → 确认开始。选职也需确认。[桥接](godot-extension/src/crafting.rs)校验选择、开始或取消凭据。F6 或 Shift + F6 切换控件，确认时焦点先落在返回按钮 | 重选、退出页面或[窗口失焦](godot/src/main.gd)撤销未提交的确认。C 返回背包，Tab 或 Esc 收起，已开始的动作继续，HUD 显示进度。主动取消请在制作页点「取消行动」。死亡或切换会话清理界面 |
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
| 设备检查与建造 | [PanelMode 和 PendingChange](godot/src/industry_view.gd) 区分关闭、检查和建造。泵阀控制、热参数和单元许可各自携带预期值 | 发送成功才禁用控件。比对新版本与预期值，冲突显示提示，超过 2 秒可人工重试。关闭丢弃这类等待态。[生存供电与供水](#生存供电与供水)另等私人回执 |
| 铺管 | [Route::receive](client/src/session/requests.rs) 处理 Off → Selecting → Starting → Routing → Laying。成功回到 Selecting，拒绝时按回复决定是否保留起点。取消进入 Cancelling | [服务端](server/src/voxel/pipe_laying.rs) 从最后回复取起点，重复请求重发结果。检查可能使单击当场失效。不能自动重试已提交的整批铺管 |
| 结构检查 | [Assembly](client/src/session/requests.rs) 从 Idle → Checking → Report。[服务端](server/src/voxel/assembly.rs) 可再发 Stale | 同时核对主设备和请求号。诊断可失效，不改变设备运行许可 |
| 蒸馏计算 | [Design](client/src/session/requests.rs) 从 Closed → Idle → Computing → Finished。取消回到 Idle，关闭返回 Closed。[Delivery](server/src/network/distillation.rs) 从 Running 转 Cancelling | 客户端按到达顺序处理回复，终态拒绝迟到的进度。取消入队失败时保留待发编号。服务端等工作线程返回才释放槽位 |
| 蒸馏草稿与建造 | [设计面板](godot/src/distillation_view.gd) 以已提交规格区分草稿、当前结果和过期图表 | 工艺参数变化显示上次结果。塔径仅改变建造几何。保存草稿和建造都不表示求解成功 |
| 输送、稳态与暂停 | [Runtime](server/src/voxel/industrial_runtime.rs) 按连通组提交，稳态记录输入后休眠。拓扑或设备变化唤醒。空服丢弃在途解 | 提交前同时核对组身份与原始设备。失败保留事实。[OperatingState、ControlState、ReadingQuality](model/src/equipment.rs) 分别描述运行、调节和读数质量 |
| 设备读数 | [Instruments.sample_state](godot/src/industry_instruments.gd) 统一把既有状态字符串投影成 LIVE、PAUSED 或 MISSING | 零流量是有效读数。暂停或未知状态不得沿用旧液位。双流道独立判断 |

### 生存供电与供水

生存用[配方](server/assets/recipes/README.md#供电与供水配方)取得设备。泵沿用原控制，电缆无开关。[设备面板](godot/src/industry_dashboard.gd)分列开关、库存与运行读数。开关开启只代表允许运行，缺读数时不能推断已供电。[近区接线提示](client/src/session/utility/hints.rs)只反映已知几何，不能决定放置、分配电力或替代服务端诊断。

| 阶段 | 操作与提交 | 失效或恢复 |
| --- | --- | --- |
| 选定目标 | [会话](client/src/session/utility.rs)要求生存已就绪、本人存活且瞄准可达设备。绑定登录、玩家、世代、设备 ID、几何、控制修订及已用请求号 | 开箱、短休、包扎、制作或制作请求待回时不能提交。连续生产不改控制修订，仍须复查实时库存 |
| 预检与确认 | [桥接](godot-extension/src/utility.rs)用 `utility_prepare` 保留 Rust [原计划](client/src/session/utility/panel.rs)。开关、装料、取水用 `utility_submit`。弃料和排罐二次确认时用 `utility_confirm` 交回原票，不能从显示值重建请求 | 票据一次性，满 60 秒过期。重选、关窗、失去目标、背包版本或绑定变化使旧确认失效。提交前重算并比对原动作和燃料来源，不能自动改量 |
| 单笔等待 | 成功入队才推进编号并进入 Pending。[面板](godot/src/utility_panel.gd)关闭仍等待。[本人快照](server/src/voxel/survival.rs)只带最近一次结果，号与设备都匹配才进入 Finished，包含业务拒绝 | 旧号或同号异设备不能解锁。更大号覆盖时为 Superseded，结果未知。无超时重发。死亡、换代、新 Welcome 或断线清等待，同一连接继续递增 |
| 权威复核 | [协议](protocol/src/utility.rs)内外世代须一致，请求号为 1 至 i64::MAX。[服务端](server/src/voxel/utility.rs)忽略身份、生命或请求号范围不符及重复倒序请求。有效新号即使业务失败也占号，独立于运动、食水和制作 | 重验互斥动作、编辑冷却、射线、设备类型与修订。成功才更新设备和工业修订、清读数、设 6 步冷却并标记待保存。回执不保证已落盘 |
| 库存与损失 | 发电机、取水机、净水器可启停。[同一库存试算](simulation/src/utility/transfer.rs)允许运行中按槽装一件燃料或整批领 1–64 份。背包、设备、账目验证后一起提交，缺货或放不下整批拒绝 | 发电机须先关闭，按精确剩余毫焦全部丢弃，不返物。常压罐按原水摩尔数和内能逐位复核，排空只记外排，不产饮用水。有物料、余燃料或成品的设备不能拆 |
| 食水 | 领取只增加随身 `exa:drinking_water`，使用快捷栏 U 才消耗。[H 水边直饮和 K 出生区应急补给](server/src/voxel/needs.rs)沿用原路径 | 不要求工业设施。涉及背包的操作仍受同一背包版本约束 |

### 在线工业调度与存档

[工业时钟](server/src/network/mod.rs)每 200 毫秒尝试一次，上一批未完则跳过。[运行时](server/src/voxel/industrial_runtime.rs)在生存每轮重建一份共享供电预算。沙盒沿用测试动力与[工业指令](server/src/voxel/commands.rs)，记录泵功，不扣生存燃料，也不调度取净水。

| 阶段 | 结算顺序 | 失效或恢复 |
| --- | --- | --- |
| 分网 | [电缆](process/src/power.rs)按六面相邻连通，网号取本组最小电缆 ID。发电机和负载只接邻线，不跨网导电。同网多接点可用，网内按发电机 ID 升序扣款，每台开启机组每步最多 800 J，受余量限制 | 无邻线为断开，同时贴多个独立网为歧义。歧义电源不供电，歧义负载不能取电。无独立电池，未用额度不结转 |
| 先结算管组 | 已完成组按最小设备 ID 升序，复核组身份、成员和输入事实。[泵功](process/src/process/pump_power.rs)按实际非零流量逐泵核算，按未取整的焦耳数核对总功，逐泵向上取整到毫焦计费 | 任一所需电网断开、歧义、缺电或过载，整组暂停，不部分输送或扣费。无泵功的被动流动不需电。其他组继续用剩余额度 |
| 再结算水机 | 开启的取水机和净水器混排，按设备 ID 升序共用余电。[接罐](simulation/src/utility.rs)要求水平四邻只接一台常压罐底层。取水依次查正下方、同层四邻、无设备的空气邻格下方，不消耗水方块 | 同层邻区未知、缺罐或多罐不能确定连接。取水需可达水源，净水只取罐内原水。重查当前地形与设备，遮挡或改线后不能沿用旧判断 |
| 逐机提交 | [取水](server/src/voxel/industrial_runtime/water.rs)每步最多 10 升，按实际入罐量每升 20 J。净水每步精确取 0.5 升、耗 300 J、产 1 份，最多存 64 份。罐流量合计本轮管路和水机净变化 | 满罐、缺水、成品满、供电不足或账目异常只拒绝对应事务。[原子发布](server/src/voxel/industry/power.rs)成功才扣预算，同时更新库存、燃料和交换账目。后续调度重新判断 |
| 下一轮 | 水机结算后才截取下轮管组输入。稳态且输入未变可休眠，过期解丢弃，变化后重算 | [最后一人离开](server/src/voxel/mod.rs)后暂停，不提交在途解。恢复时废弃旧组身份，不补离线生产 |
| 世界 v28 | [工业 v8](server/src/industry_data.rs)（`DNGIND08`）保存设备身份、控制、物料、内能、燃料、成品、下一 ID 与[账目](server/src/industry_data/ledger.rs)。读数、接线、预算和回执不入档 | 全部发电机余额等于装入减丢弃及泵、取水、净水耗电。全部成品等于产出减领取，净水耗电须与产量相符。缺档、混版、溢出或不平衡拒载 |

[读档](server/src/voxel/industry.rs)按世界 v8–13 分别读取工业 v1–6，v14–27 读取[原 v7 布局](server/src/industry_data/v7.rs)。保留旧控制、成长、物料和交换记录，新增供电与成品账从零开始。历史 `pump_work_j` 包含测试动力，不能反推生存耗电。旧档完整校验并备份后随下次成功保存升级。[迁移回归](server/src/voxel/survival/utility_tests.rs)覆盖旧档保护与重开。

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
- 制作的[配方与练习回归](server/assets/recipes/README.md#修改后验收)区分生产表和测试配方。核对[最后一步受伤与死亡](server/src/voxel/crafting/tests/lifecycle.rs)、[争用与继任](client/tests/multiplayer/crafting/stock.rs)及[断线重开](client/tests/multiplayer/crafting/lifecycle.rs)。界面入口见[制作页测试](godot/tests/crafting_ui.gd)。这些行为由测试覆盖，未纳入[既有形式化证明](verification/README.md)。
- 会话和 UI 运行 `just godot-smoke`、`just godot-multiplayer`、`just godot-survival`、`just godot-containers`。菜单、音频和反馈的独立脚本见 [AGENTS.md](AGENTS.md#界面回归)。
- 工业运行 `just godot-industry-route`、`just godot-industry-flow`、`just godot-industry-thermal`、`just godot-industry-units`、`just godot-distillation`。跨场景复查要覆盖取消后重开、旧回复晚到和断线清理。
- [接收队列](client/src/network_client/inbox.rs)用 `cargo test -p exa-client --lib --jobs 2 network_client::inbox::tests`，[双端争用与重连](client/tests/multiplayer/utility.rs)用 `cargo test -p exa-client --test multiplayer --jobs 2 utility::`。另见[停服账目核对](server/src/voxel/utility_graphics/audit.rs)，其中 `stopped_station` 依赖完整图形运行记录，默认忽略。

此索引覆盖游戏运行时。已有协议枚举、单个可选载荷和集合成员关系直接表示状态。连续物理量、着色器参数、动画曲线和统计计数保持数值表示。R2-E 使用协议 30 与世界版本 24，R5 使用协议 33 与世界版本 27。
