# exa 运行时状态机索引

按玩家正在做的事查找状态。表中列出互斥阶段和负责转换的代码。窗口焦点、会话、角色世代、单次请求和后台任务各自独立。例如，玩家可以在菜单里保持在线，设计面板关闭时后台也可能仍在取消计算。

当前入口为 [exa](crates/desktop/src/main.rs)，使用[协议 37](crates/protocol/src/messages.rs)和[世界 v29](crates/server/src/voxel/regions.rs)。

[启动和同步](#进入游玩与退出) · [车辆和物品](#车辆居民与地面物品) · [制作](#生存制作拆解与修理) · [界面和输入](#界面和操作) · [工业](#建造和工业) · [地形](#地形与异步结果) · [验证](#验证入口)

排查一次操作时，先核对它属于哪次登录、哪一代角色、哪个目标。再沿着按下、入队、权威处理、快照发布、界面反馈逐步检查。入队失败保留可重试的意图，已入队操作按各自回执或可观察证据判定结果。页面关闭和请求完成可以发生在不同帧。

## 进入、游玩与退出

| 玩家看到的流程 | 状态归属与转换 | 必须保留的边界 |
| --- | --- | --- |
| 开始、取消、返回或退出 | [MenuStartup](crates/client-runtime/src/controller/startup.rs) 按实际菜单呈现从 First → Second → Ready，离线演示可直接进入。[Lifecycle](crates/client-runtime/src/host.rs) 管理 Home → Entering → World，只有 Stopping 持有待执行的返回、换场或退出决定。对外只读 Flow | 取消清除待启动目标，保留已呈现次数。退出不能被新启动覆盖。[桌面 Exit](crates/desktop/src/lifecycle.rs) 在清理期间保留首个致命错误。单人保存失败回首页，允许手动重试退出 |
| 联机与本地服 | [Session](crates/client-session/src/session.rs) 持有[桌面](crates/desktop/src/main.rs)注入的[启动函数](crates/local-server/src/lib.rs)。[Connection](crates/client-session/src/session/connection.rs) 从 Offline 进入 Demo、Remote 或 Starting。只有 Starting 接受 Ready 并转 Local。停服进入 Saving，工作线程持锁到保存结束，再由 Finished 通知会话 | 保存期间迟到的 Ready 不得再发起连接。Finished 先到时也须关闭本地传输。重复关闭保留错误，保存错误优先。旧传输单独回收，不得向新会话投递消息 |
| 权威服发送 | [交付策略](crates/server/src/voxel/delivery.rs)将关键回执和[整批快照](crates/server/src/voxel/live.rs)放入实时队列。远景独立排队。[WriteOrder](crates/server/src/network/peer.rs)在 LiveFirst 优先取实时消息。从时钟或首张地面分页起，UntilWorld 要求连续写实时消息直到对应的 World3d 才能恢复远景。成功写出快照后更新地形额度 | 关键消息入队失败时终止该会话，独立信号能打断阻塞中的写入。[回环测试](crates/server/src/network/commands/tests.rs)用 1 字节接收窗口验证终止与登出 |
| 桌面接收 | [单一 FIFO](crates/client-session/src/network_client/inbox.rs)按完整帧入队。普通消息 256 槽，仅 `Chunk3d.blocks` 长度和容量均为 4096 时用独立的 392 槽，另留 1 槽给断开事件。[Session::tick](crates/client-session/src/session.rs) 每次合计最多取 256 个事件 | 出队释放对应额度。某类满时唯一读者等在当前消息，后帧不能越过。持续拥堵仍可能触发服务端慢端保护 |
| 登录来源与时钟 | [Source](crates/client-session/src/session/connection.rs) 在 Welcome 后启用来源号，重复 Welcome 更换来源。[Reception](crates/client-state/src/voxel/online.rs) 从 AwaitClock → AwaitItems → Streaming。首次时钟发布日历，后续同步只提高下一整帧的时钟下限 | 旧来源不能污染新连接。当前来源的时钟回退、目录提前或重复等错误进入 Failed，保留最后一帧并禁止继续输入。配方可用性由[制作目录](crates/client-state/src/voxel/crafting.rs)单独判断 |
| 收到世界快照 | [帧校验与发布](crates/client-state/src/voxel/online/adoption.rs)准备场景、驾驶预测、私人回执和地面物品，全部通过后才确认输入、更新世界并重放 | 私人视图与车辆、对话请求流一起创建、延续或清除。任一候选失败时，旧帧、输入队列和确认序号保持不变 |
| 发送请求 | 连接持有[七组独立编号](crates/client-session/src/session/requests.rs)，分别用于食水与护理、制作、工艺单元、供电供水、装配检查、蒸馏和铺管。客户端只在消息成功入队后推进发送编号 | 制作和供电供水还要跟进本人快照已处理的最大编号。换代重置制作编号，同一连接再次收到 Welcome 时保留发号进度。移动与容器 Ping 独立处理 |
| 网络断开 | [QuicSession](crates/client-session/src/network_client.rs) 分开记录收发状态与线程退出。远端断开时按序取完已排队消息再报告一次原因。工作线程意外退出且未发终止事件时，轮询补报一次 | 本地主动关闭立即拒收新动作，丢弃积压和迟到事件，取消[身份锁等待](crates/client-session/src/identity.rs)和网络读写。已开始的 UUID 写入仍持锁完成。断线清空世界，不自动重发 |
| 登录与命令 | [接纳登录](crates/server/src/network/commands/login.rs)后若回执无人接收，撤销注册、注销设计任务并请求保存。[玩家命令](crates/server/src/network/commands/player.rs)入队后即使发起方停止等待也按序处理 | 上一代移动输入只推进接收序号。登出与发送失败可重复触发清理，旧连接的注销不能影响同一 UUID 的新连接 |
| 出生与角色切换 | [WorldPhase](crates/client-state/src/voxel.rs) 从 AwaitWelcome 到 Loading，首次邻域就绪后进入 Playing 或 AwaitSuccessor。[Host::advance](crates/client-runtime/src/host.rs) 比较会话代次、阶段与生命状态 | 变化时重置世界操作与插值，当帧跳过移动。已就绪的角色仍受未知空间阻挡。死亡界面仍在线 |
| 运动、飞行、纠正 | [Locomotion](crates/simulation/src/lib.rs) 从权威飞行和接地事实选择地面、空中或飞行规则。[预测队列](crates/client-state/src/voxel.rs) 入队后才预测，快照确认后重放。[Movement](crates/client-session/src/movement.rs) 插值 | `seq` 只确认已执行输入。飞行优先于接地，仍做碰撞。纠正与新生命不能从旧位置插值 |
| 沙盒传送 | [TravelProgress](crates/server/src/voxel/commands.rs) 直接到达或进入 Preparing，后续按步准备目的地，最终返回 Arrived 或错误 | 等待期间只首次提示准备。死亡或上车等情况按处理时的角色状态复核，成功才切换位置 |
| 生存食水 | [Needs](crates/server/src/voxel/needs.rs) 从正常消耗进入零值抢救期，再进入持续扣血。两项都大于零才清除倒计时。扣至零 HP 走原有死亡结算 | 离线或死亡时停止消耗。继任在已验证的角色切换后重置身体并发食水，保留 UUID 的领取和采果时间。区域再生使用世界时钟。[即时操作](crates/server/src/voxel/needs/actions.rs)试算失败只更新本次请求的反馈与编号，保留身体、背包和冷却 |
| 生存短休 | [Rest](crates/server/src/voxel/recovery.rs) 从无动作到原地短休，开始请求号就是动作 ID。沿用食水请求的连接、世代与去重检查，取消须匹配当前动作，无需背包版本一致。到时、主动取消、移动跳跃、攻击、采掘放置、受伤、返回出生点或断线即结束 | 运动和饥渴先结算，敌人攻击与死亡结算后才允许存活且仍在休息者恢复一次。聊天和菜单不暂停。动作仅属于当前连接，疲劳和回血余量随世代保存，离线冻结，继任重置。本人快照不改变生命切换和运动确认 |
| 生存体温 | [Thermal](crates/server/src/voxel/thermal.rs) 每 30 个存活在线步按服务端脚位和日历取样，低于 36、35、33°C 依次进入寒冷、失温、严重失温，回暖时按同一阈值退出。遮顶、三面围挡、雪冰和活动按下一次取样刷新，首次采样前显示感知中 | 寒冷隔步累计回血，失温暂停并延长近战间隔。严重失温持续 150 步走统一受伤路径，回到 33°C 清零计时。敌人攻击后统一结算死亡、遗物和剩余短休。体温和秒内余量按世代保存，离线和死亡冻结，继任重置。本人快照中的趋势与庇护不入档，沙盒和漫游不结算 |
| 生存外伤 | [Injuries](crates/server/src/voxel/injury.rs) 在 NPC 命中时轮换部位，新增损伤并进入流血，包扎后止血，短休恢复到零后解除包扎，同部位再受击可重新流血。腿伤在[共享运动](crates/simulation/src/lib.rs)中生效，权威快照先更新伤势再[重放](crates/client-state/src/voxel.rs) | 饥渴、低温、失血和敌人命中依次走 hurt，零 HP 后不再扣血。失血余量、部位序号和伤势按世代保存，离线及死亡冻结。沙盒和漫游没有外伤 |
| 自救 | [Dressing](crates/server/src/voxel/injury.rs) 与短休互斥，开始请求号标识动作。仅本人流血部位可开始，90 步内持续检查背包版本、槽位和绷带 ID。主动取消须匹配动作号，移动、攻击、方块操作、传送、受伤或背包变化中断 | 单纯失血仍可包扎。敌人和死亡先结算，存活到最后一步才原子止血、扣一件并更新版本。断线不续，继任无伤。仅向本人发进度和反馈 |
| 权威服玩家 | [注册和登出](crates/server/src/voxel/player.rs)为每次连接新建输入队列、发送通道、操作与订阅。在线上限为 16 人。[档案上限](crates/server/src/player_data.rs)为 10,000 个不同 UUID，重连复用原记录，匿名连接不占档案名额。[登录](crates/server/src/voxel/persistence.rs)先核对玩家存档与[角色记录](crates/server/src/voxel/survival/profile.rs)，再恢复身体、本代成长和 UUID 冷却。记录残缺、成长或死因世代不匹配时拒绝连接。登出先生成离线记录，驾驶员还须[通过停车检查](crates/server/src/voxel/regions/dismount/disconnect.rs)。检查失败时保留在线角色及上次离线记录 | 死亡清除待执行输入、飞行、传送意图、发声与视线标识、私人面板和待办动作。已有铺管起点在结算后取消。沙盒保留操作限速，生存继任重建本代操作。已执行输入序号和按连接去重的工业请求跨生命保留 |
| 观察订阅 | [近区](crates/server/src/voxel/streaming.rs)、[远景](crates/server/src/voxel/distant.rs)、[设备](crates/server/src/voxel/industry/subscription.rs)与[地面分页](crates/server/src/voxel/live.rs)分别跟踪本人已入队的状态 | 死亡和继任继续按原订阅卸载、更新和发送增量。断线丢弃全部基线，新连接从空订阅开始，旧写入方补充的额度不能转给新连接。[回归](crates/server/src/voxel/player/tests.rs) |
| 设备订阅 | 每个连接比较已入队的列、按编号去重的可见设备和上次检查的工业修订。列集合变化时发完整列表，即使列表为空 | 只有远处设备变化时只推进检查进度。消息入队失败保留原基线，广播结束后断开该连接 |
| 本人死因 | [hurt](crates/server/src/voxel/injury.rs) 首次归零时确定来源。坠出世界 → 食水（同时空时脱水）→ 失温 → 失血 → 战斗。只有 Fatal 进入一次结算，AwaitingSuccessor 冻结死因和身体 | [生存清单](crates/server/src/voxel/survival.rs) 只给当前死者保存匹配世代的记录。断线和重开保留，继任清除。运动包包含世代，旧包只校验接收序号，不执行移动、攻击或拾取，不改变 World3d.seq |
| 固定步与玩家动作 | [调度](crates/server/src/voxel/tick.rs)先检查暂停和日历，流送与广播后再确定本步玩家。按 ID 逐人移动，再以移动后的场景处理动作。同一输入先[拾取](crates/server/src/voxel/survival/actions/pickup.rs)再[近战](crates/server/src/voxel/survival/actions/melee.rs) | 丧尸行动后逐人结算死亡，必要回执失败时剔除已断线者。居民步进后，仍按玩家表原顺序维护计时动作与库存。[步进回归](crates/server/src/voxel/tick/tests.rs) |
| 暂停和死亡 | [Activity](crates/server/src/voxel/mod.rs) 与 [LifePhase](crates/server/src/voxel/player.rs) 由在线人数、死亡记录和生命值推导 | 最后一人离开暂停模拟与工业。沙盒尝试复活，生存只[结算一次遗物](crates/server/src/voxel/survival.rs)，按世代确认下一角色。编号耗尽时非空遗物不得提交，角色仍为 Fatal。发送失败可以关闭传输，[不会改写其离线记录](crates/server/src/voxel/survival/death_tests.rs) |
| 区域道路 | [RoadJob](crates/server/src/voxel/road_network/job.rs) 发现候选、选择出口、找出竞争线路、逐条比较，再处理下一条候选。预算耗尽或地表暂不可用时保留待处理项 | 只有全部候选处理完才能缓存整个区域。没有可行路线的区域仍可完成。绘制前先检查目标列是否属于该区域 |
| 区块生成 | [GeneratedColumn](crates/server/src/voxel/terrain/column.rs) 共用地形、建筑和道路绘制。预览只返回方块。实时探索等后台准备好路网后再生成库存 | 校验八段地形、容器位置和工具身份后才提交。重复位置、与归档工具冲突或居民生成出错都不得留下部分探索记录 |
| 聚落丧尸 | [首次提交列](crates/server/src/voxel/terrain/column.rs)在道路绘制及完整性、容器与工具校验后，以本列新生成的储物点和暂存地形[选择至多一只](crates/server/src/voxel/population.rs)。出生选址未完成时跳过。校验失败则整列拒绝，位置不安全、身份冲突或满员只跳过丧尸 | 已探索列即为一次性记录。迁出或击杀后保留空列，预览、重访与加载不再抽取。网络 ID 和 UUID 索引随 hecs 插入、移除、清空和恢复同步更新。[权威路径测试](crates/server/src/voxel/population/authority.rs) |
| 丧尸调度与同步 | [空间查询](crates/server/src/voxel/npcs/spatial.rs)在玩家移动和近战后，按存活玩家三维距离取并集。≤16 米每步更新，(16, 32] 米按协议 ID 分六组轮转，再远休眠。每步按协议 ID 依次结算，距离相同的目标按玩家 ID 选择 | [步行碰撞](crates/server/src/voxel/pedestrians.rs)逐人更新玩家位置，每次移动前重新查询附近丧尸。跨格立即迁移索引，击杀立即移除，读档从 hecs 实体重建。休眠不补步，绝对攻击时刻保留。碰撞和占位独立查询。每步以接收者当前脚位重算 X/Z 各 ±48 米的快照，传送和重连不沿用旧集合 |
| 动作发声与听觉 | [Emitter](crates/server/src/voxel/npcs/hearing/emitter.rs) 从贴地位移、已出手近战和已提交建拆、铺管取样。每人最多暂存四声，满六步丢弃。[玩家轮转](crates/server/src/voxel/npcs/hearing.rs)按 ID 排序，每步最多八声、16,384 次读格。[单声扫描](crates/server/src/voxel/npcs/hearing/delivery.rs)按动作分别续查，每声至多 512 个局部候选、128 个听者。先[探测直达](crates/server/src/voxel/acoustics.rs)，必要时[共享传播搜索](crates/server/src/voxel/acoustics/search.rs) | 传播预算耗尽时保留已确定的结果，不推进扫描游标，不补播。仅确定听见时更新单个静态声源，按发声步较新、剩余强度较大、玩家 ID 较小选取。与调度相位无关，不提前移动或唤醒。死亡、成功传送、离线清空待发声和步距。Hearing 从 Silent 进入 Heard，调查结束或视觉覆盖后以 DismissedThrough 记录截止步，迟到的旧声音不能重启调查。[听觉回归](crates/server/src/voxel/npcs/hearing/tests.rs) |
| 丧尸感知与调查 | [目标选择](crates/server/src/voxel/npcs/decision.rs)为每只调度中的丧尸重新筛选距离小于 13 米的存活玩家。按三维距离、玩家 ID 检查视线，首个可见目标胜出。[Pursuit](crates/server/src/voxel/npcs.rs)允许边接近边攻击。优先级为当前可见、静态目击点、静态声源、待机。前两者丢弃听觉记录 | 到点 ≤0.25 米、目击满 120 步或声音满 960 步后放弃对应记录。按世界 tick 检查，唤醒不续期。仅本步可见目标可受击。玩家死亡、传送成功或离线使旧记录失效，实体移除或读档丢弃记忆。[视线回归](crates/server/src/voxel/npcs/tests/vision.rs) |
| 丧尸行走 | [Steering](crates/server/src/voxel/npcs/steering.rs) 根据当步意图直行或排队。[按等待起始步、协议 ID 分配预算](crates/server/src/voxel/npcs/steering/search.rs)，[地面 A*](crates/server/src/voxel/navigation/search.rs)，每步至多 4 次、合计 480 次展开。成功后按原端点[复核下一段](crates/server/src/voxel/navigation/terrain.rs)，失败冷却。伤害和共享物理位移各自仍按协议 ID 升序执行 | 连续 6 次前进无进展时短暂停步。偏离、封路、目标移动或身体变化后重新判断。待机、贴身停步、调度间隔超过 6 步、实体移除及读档清空路线。等待不延长记忆。[实际世界步回放](crates/server/src/voxel/npcs/tests/walking.rs) |
| 保存调度 | [Checkpoints](crates/server/src/network/checkpoint.rs) 从 Idle → Requested → Writing。写入期间的多次请求合并为 WritingWithQueuedRequest，完成后转 Requested | 停服先等旧写入，再捕获最新快照。[写入锁](crates/server/src/voxel/regions.rs)按会话拒绝过期序号，同一路径还须匹配上次清单 |
| 发布存档 | 写入前复用[读档校验](crates/server/src/voxel/persistence.rs)核对玩家物品和堆叠上限，检查箱子和地面物品的 ID，跨持有者核对工具 UUID。[PendingCheckpoint](crates/server/src/voxel/regions/write.rs)登记本次排他创建的文件。所有归档写成、临时清单同步并重命名后，才更新 Committed、退役旧文件和提交压缩候选 | 失败时先关闭清单，再清理本次新建的文件。保留复用的区域文件和已存在的同名文件。[故障测试](crates/server/src/voxel/regions/write/tests.rs) |
| 重开存档 | [世界 v29 清单](crates/server/src/voxel/manifest.rs)要求区块 v3、玩家 v1、实体 v2、工业 v8 和[车辆居民 v1](crates/server/src/frontier_data.rs)属于同一批提交。区域索引可引用已验证的既有区域 | 必须恰好包含全部已生成列，重复、遗漏或额外列均拒载。不支持的版本拒载且不写回。[通用备份](crates/server/src/voxel/versions.rs)仅供未来显式升级使用 |

## 车辆、居民与地面物品

| 流程 | 状态归属与转换 | 失效或恢复 |
| --- | --- | --- |
| 上下车与驾驶 | [控制器](crates/client-runtime/src/frontier.rs)提交原始票据。[回执检查](crates/client-state/src/voxel/transfer/receipt.rs)核对接收者、请求和座位。[座位切换](crates/client-state/src/voxel/transfer.rs)等待角色和车辆状态一起发布 | 换座等待期间暂停移动并重置插值，失焦或角色切换撤销旧操作 |
| 驾驶和离座 | [权威驾驶](crates/server/src/voxel/driving.rs)在当前位置重采邻居，检查试步与燃料账目，提交成功才确认输入。[短期预测](crates/client-state/src/frontier/driving.rs)只使用当帧已知障碍，未知地形暂停重放。界面和运动逻辑从 Prediction 读取同一个暂停原因 | 上下车、死亡和断线停车复核离线记录的 UUID 与车载工具归属，允许离线记录仍属上一代。最后一次驾驶强制停车，留一次修订给下车。此后仍能转头。[正常下车](crates/server/src/voxel/garage/seat.rs)要求安全出口，[存档投影与断线](crates/server/src/voxel/regions/dismount.rs)及[死亡停车](crates/server/src/voxel/survival/driver_death.rs)分别处理退路 |
| 车辆维护和货箱 | [车库](crates/server/src/voxel/garage/commit.rs)按当前修订试算背包、燃料或货物。[车队](crates/server/src/voxel/fleet/replace.rs)校验后一次更新车身、座位、空间和工具索引 | 失败只更新回执，成功后才提交背包和冷却。检查车辆可取得上车权限，同车维护可以保留权限 |
| 票据复核 | [面板](crates/client-runtime/src/frontier/view.rs)绘制时分开签发操作与翻页票据。观察和按键时比较来源、角色、朝向和动作顺序，车辆及居民操作另核对目标、页签和背包修订 | 条件短暂失效后，恢复相同内容也不能复用旧票据。委托游标变化不撤销仍有效的车辆按钮 |
| 车辆与居民面板 | [会话](crates/client-session/src/session/online.rs)分别处理车辆操作、居民交互和委托翻页。[车库](crates/server/src/voxel/garage.rs)和[居民对话](crates/server/src/voxel/dialogue.rs)分别校验并结算 | 同类操作等待本人回执。车库 Selection 区分关闭、维护和已检查。只有已检查的车辆允许上车，同车维护可保留资格，新车架不继承。死亡、继任、断线清除私人面板，不能用旧票据操作新目标 |
| 居民报价与委托 | [报价](crates/server/src/voxel/survivors/roster/ledger/panel.rs)允许只变时刻的刷新。交易提交要求刷新后的来源完全一致。[日历结算](crates/server/src/voxel/survivors/roster/ledger/settlement.rs)独立生效 | 重新查看签发新令牌。失去交互资格关闭对应报价，保留上一条回执和请求编号。交易失败也要反映已结算的到期事件 |
| 委托认领与冷却 | [Phase](crates/model/src/relief.rs) 从 Waiting 进入 Active，认领后将委托绑定到角色 UUID 与世代。交付或违约后回到冷却期 | 离线保留认领。永久死亡须在继任前结算原世代的承诺。冷却期保留上次发放编号 |
| 委托翻页与公告 | [名册](crates/server/src/voxel/survivors/roster/tracking.rs)按居民编号从游标之后读取至多 16 条，多查一条确定续页。[整帧校验](crates/protocol/src/frontier/frame.rs)用权威位置的近区范围核对公告和本页委托 | 同一页的行、总数和后续游标能随交付或到期而变化。[对话候选](crates/client-state/src/frontier/dialogue.rs)分别核对居民回执和翻页回显，整帧采纳时才更新二者。丢弃候选保留待确认请求 |
| 地面物品查询与移除 | [GroundStore](crates/server/src/voxel/ground/store.rs)保存权威顺序。超过 1,024 件时按[4 米立方格](crates/server/src/voxel/ground/store/cells.rs)缩小候选范围，拾取仍取当前列表中首个可达物品。方块、设备和管段放置复用相同索引，按整数占地复核 | [所有权转移](crates/server/src/voxel/ownership.rs)成功后才修正后续下标和登记本步移除的 ID。降至 1,024 件时释放索引。读档使用恢复后的顺序，索引不入档 |
| 地面物品同步与显示 | [客户端](crates/client-state/src/ground.rs)区分尚无数据、接收中、已收齐和已发布。末页通过时释放跨页工具 UUID 集合，等对应 World3d 通过校验，物品、编号和格内计数一起发布。[建造与反馈查询](crates/client-state/src/ground/view.rs)只读已发布数据 | 采纳移除时扣减格内件数，最后一件移除后才腾空。[Layout](crates/renderer/src/ground.rs) 只在 Batched 保留分组、补丁和对应版本。回到 1,024 件及以下时释放索引并恢复 Singles。离线和小集合直接遍历 |
| 地面物品绘制 | [Handoff](crates/desktop/src/ground.rs) 在上传数量符合当前发布后建立。绘制数量匹配时才同时报告上传和绘制统计 | 新帧或设备重建撤销整份交接，绘制数量不符清除旧绘制统计。窗口最小化时仍可释放旧世界资源 |

## 生存制作、拆解与修理

| 流程 | 状态归属与转换 | 失效或恢复 |
| --- | --- | --- |
| 协议 37 登录 | [服务端](crates/server/src/network/commands/login.rs)先校验生存配方，再注册角色。依次发 Welcome3d、时钟、ItemCatalog，仅生存追加 RecipeCatalog（配方与练习）。[客户端](crates/client-state/src/voxel/crafting.rs)在首次生存快照前按本次物品表建索引，AwaitRecipes → Ready 或 Invalid | 版本不符拒绝登录。缺表或坏表时制作不可用，重复或迟到的表不替换已有状态。换代保留表，重连重新接收。World3d 只向本人同步本代成长、动作及最近事件 |
| 职业与练习 | [Progression](crates/model/src/progression.rs)初始未选职业，三项经验均为零。可先练习。每代只能选一次，制作中不能选。木匠、医护员、机械师分别为木工、急救、机械加 10 经验，不发装备 | 成功结算才奖励配方经验，每项封顶 60。0、10、30、60 对应 0–3 级。达到门槛才可开始，按开始时等级取基础耗时的 100%、90%、80%、70%，向上取整到模拟步，至少一步 |
| 预检与发送 | [会话](crates/client-session/src/session/crafting.rs)绑定本次登录、玩家、世代、背包版本及已处理的最大请求号。开始前重做[预检](crates/simulation/src/crafting/practice.rs)，两端用 [bind_target](crates/simulation/src/crafting/recipe.rs) 将目标格与物品实例一起绑定。开始动作参数只有配方 ID 和可选目标格。成功入队才更新本地制作请求号并等待，库存和经验由快照更新 | Pending 区分 Profession、Start、Cancel。面板与中断操作共用 cancellable_craft，只可取消刚入队的开始请求或权威活动动作。取消入队失败保留原状态。快照中的已处理最大号达到待确认号即解除等待，与运动 seq、食水请求无关。同一连接再收 Welcome 会作废旧确认与等待，保留发号进度。断线或成功换代重置，不重发 |
| 去重与反馈 | [服务端](crates/server/src/voxel/crafting/request.rs)校验连接对应玩家、在线档案、存活世代及[请求范围](crates/protocol/src/crafting.rs)。请求号 1 至 i64::MAX，背包版本 0 至 i64::MAX。忽略身份或范围不符、重复或倒序的请求。通过后先更新 `CraftView.request_id`，再核对版本和动作，拒绝也占号。请求号用尽须重连 | 开始成功仅表示进入倒计时，开始号即动作号。主动取消须版本和动作号都匹配，反馈用取消请求号。完成或被动中断的 `result.request_id` 用开始号。例如 2 号取消被拒，1 号仍可完成，已处理最大号保持 2 |
| 倒计时与中断 | 落地且空闲时才可开始。[TimedAction](crates/server/src/voxel/player.rs)让制作、短休与包扎互斥，取消须同时匹配动作种类和编号。移动输入（含受阻）、实际位移超过 1 毫米、跳跃、离地、攻击、方块操作、传送、受伤（含失血）均可打断。每步核对连接、世代、背包版本和目标格内容，变化即中断。单纯切换快捷格可继续 | [世界步](crates/server/src/voxel/tick.rs)先处理运动、身体消耗、战斗及死亡，再让存活角色的倒计时减一步（30 Hz）。最后一步受伤也先中断。死亡转交遗物，清除动作和可见反馈，保留本代成长到成功继任。断线不续做 |
| 结算 | 开始不扣料。[最后一步](crates/server/src/voxel/crafting/practice.rs)按实时背包和成长重新[试算](crates/simulation/src/crafting/practice.rs)，[分配工具 UUID](crates/server/src/items.rs)时排除零值、批内重复及世界已登记值，涵盖在线和离线玩家、地面、箱子、遗物 | 成功才一起登记新实例、替换背包、版本加一并更新经验。空间不足、编号耗尽或复验失败不提交本次变化。选职或结算成功请求后台保存，落盘前仍可能回滚 |
| 成长记录 | [生存清单](crates/server/src/voxel/survival.rs)在死因表后按玩家 UUID 保存世代、可选职业与三项经验。沙盒无此表。配方、倒计时、请求和反馈不入档。继任成功重置成长 | 缺记录、世代不符或经验越界拒载。见[成长回归](crates/server/src/voxel/survival/progression_tests.rs) |

## 界面和操作

| 流程 | 状态归属与转换 | 失效或恢复 |
| --- | --- | --- |
| 菜单与焦点 | [菜单](crates/ui/src/menu.rs)管理页面与设置草稿，[桌面宿主](crates/desktop/src/ui/bridge.rs)消费 Start、Disconnect、RequestExit 和设置动作 | 登录可取消，停服等待保存完成。关闭菜单时保持光标自由 |
| 按键绑定 | 游戏菜单进入[按键绑定](crates/ui/src/menu/bindings.rs)，用 Capture 同时保存待绑定动作和冲突提示，成功后应用并保存 | 冲突保留原绑定。Esc、失焦和离开页面取消等候。只在控制视角时映射世界操作，面板和聊天保留原键 |
| 同一帧的键鼠输入 | [Activation](crates/ui/src/activation.rs) 从 Idle 进入 Held，松开时 Released 保留原控件，按键确认进入 Queued。多轮绘制结束只消费一次 | 建造、制作、设计优先处理快捷键。车辆、居民、设备操作遇到混合输入进入 Conflict。同批松开再按下不把前一次点击转给新控件 |
| 行动记录与继任 | [JournalMode](crates/ui/src/hud/controls.rs) 区分关闭、打开和输入法组字。[Notice](crates/ui/src/hud.rs) 区分未发出、聊天已发送、等待下一代 | 组字期间不提交聊天。[桌面输入](crates/desktop/src/keys.rs)仅在同批事件内消除输入法提交和按键文本的重复。继任等待 3 秒后提示可手动重试，不自动重发。服务端错误优先 |
| 角色面板 | Tab 打开[随身物品](crates/ui/src/inventory.rs)。B 和 T 切换状态与任务，C 进入制作，行动记录仍由 HUD 接管 | 任务页只读本人的开局进度、时段建议和委托页。切页时清理上页的按下状态，容器继续使用独立的存取界面 |
| 面板切换与首帧 | [Navigation](crates/desktop/src/ui/world/panels.rs) 将本批输入交给面板，或记住制作页首次绘制前的离开意图 | 打开面板的同批按键不能穿透到世界。只在相同作用域消费一次离开意图，失焦或换页撤销 |
| 世界输入 | [Input](crates/client-runtime/src/input.rs)直接采样[共享输入](crates/model/src/player.rs)，仅在玩家主动左击后申请捕获，[Owner](crates/desktop/src/lib.rs)核对请求编号并释放指针 | 首击只接管视角。失焦、死亡或打开界面清空按键和动作。虚拟输入不操作桌面指针 |
| 面板焦点 | [顺序切换](crates/ui/src/focus.rs)从首次匹配的当前控件移到相邻控件，首尾相接。焦点缺失时正向从首项进入，反向从末项进入 | 建造和设计跳过加减按钮。设备检查在数字编辑后等待重新布局，再执行挂起的切换。面板自行检查点击和键盘选择冲突 |
| 背包、聊天和箱子 | [世界面板](crates/desktop/src/ui/world.rs)与控制器同步当前界面。[Access](crates/client-runtime/src/host/inventory.rs)在 Closed、Preview、Waiting、Open 中只持有一份访问状态 | 只接受请求位置的新快照。等候超过 3 秒、访问丢失或位置变化时关闭。旧快照不能重开，松开预览键不能关闭正式访问 |
| 只读容器预览 | [临时访问](crates/client-runtime/src/host/inventory/preview.rs)与正式开箱分开，预览不能签发存取操作。两者都通过[有序会话](crates/client-session/src/session/containers.rs)在 Open 后发送 Ping，等匹配的 Pong 后才接受同一玩家、世代和位置的新快照 | 松键、换目标、失焦、访问丢失或 3 秒没有新快照时撤销预览。Close 入队失败会重试，后续受限操作须排在 Close 之后。按 E 重新申请正式访问 |
| 生存教学与清晨提示 | [开局教学](crates/ui/src/hud/goals.rs)按制刀请求号跟踪学习进度。[TutorialWrite](crates/desktop/src/ui/session.rs) 写入本机学习标记，其间的菜单修改等该次写入结束后保存。制刀后按 F1 查看[当前物资与庇护建议](crates/ui/src/hud/survival.rs)。同一存活角色连续看到夜间跨入 06:00 时显示远行建议，07:00 恢复白天提示 | 相邻同步时刻须单调且相差不超过 30 步。换人、重连、失焦、死亡或退出生存 HUD 时清除观察记录。学习标记不提供物资或过夜证明 |
| 容器存取 | [跨页选择](crates/client-runtime/src/host/inventory/slots.rs)保留来源、数量和两侧版本。背包或箱子移动请求入队失败时保留选择，允许重试。入队后仅在背包和容器版本各推进一次、同一物品或工具实例的两侧数量变化吻合时才[显示存取结果](crates/ui/src/inventory/transfer.rs) | 存取没有独立回执号。服务端错误优先，两秒仍无变化或证据不匹配时提示核对，四秒内可接受迟到的确认，超时后不自动重试。已观察到的成功结果不会因另一玩家随后操作而退回未确认状态 |
| 随身制作 | 生存背包按 C 进入[制作页](crates/ui/src/crafting.rs)，[Search](crates/ui/src/crafting/controls.rs) 把请求焦点与实际编辑分开。选择配方、修理或拆解目标格后确认。[控制器](crates/client-runtime/src/host/crafting.rs)校验本次选择并提交 | 重选、离开或失焦清除未提交操作。收起界面后已开始的动作继续，死亡或切换会话时清理界面 |
| [连续制作](crates/ui/src/crafting/batch.rs) | 普通制作一次确认 1–10 次。只有当前请求成功完工、没有其他待确认或活动请求时，才用最新目录重新准备并提交下一次 | 材料不足、拒绝、中断、切换配方、停止后续、失焦或离页均停止续做。当前提交仍由服务端结算。[浏览状态](crates/ui/src/crafting/browser.rs)只在同一会话和角色内恢复，不恢复操作或确认 |
| 食用、饮用、领取与采果 | [会话](crates/client-session/src/session.rs)成功入队才推进独立请求号。同一世代只允许一项食水请求等待回执，期间仍可休息或包扎。本人快照的回执号达到或超过该请求号时解除等待，换代或重置世界时等待失效。[权威处理](crates/server/src/voxel/needs.rs)核对连接 ID、存活世代、请求号、库存版本和物品或射线目标，先在副本试算，再整体提交。快照携带本人最近一次处理结果 | 相同或更早的请求号不重复处理。失败也占用请求号，断线不重发。换代清理回复，背包、箱子、编辑与设备命令也检查世代。运动确认序号不参与物品操作 |
| 物品显示 | 联网时[背包槽位](crates/client-runtime/src/host/inventory/slots.rs)用本次登录定义计算分类、数量上限、耐久与重量。离线演示从[共享物品表](crates/item-catalog/src/lib.rs)初始化 | 已知 ID 保留[中文名称](crates/client-session/src/presentation.rs)，陌生 ID 归入“其他”。断线清除登录定义，重连重新接收 |
| 选取、分堆、拖放 | [背包槽位](crates/client-runtime/src/host/inventory/slots.rs) 用空选择或带来源、数量及版本的载荷表示操作。快捷转移独立发命令 | 版本变化或取消清除选择。[背包命令](crates/server/src/voxel/inventory.rs)在版本检查后原地移动，失败时保留槽位与版本。[容器转移](crates/server/src/voxel/containers.rs)另验位置、可达性和容量 |
| 方块编辑 | [宿主](crates/client-runtime/src/host/commands.rs)复核作用域、手持选择和视角。[会话](crates/client-session/src/session/building.rs)用 `EditFailure` 区分缺少设计、未命中和提交失败。成功入队才把方块目标格、命中面和朝向交给[反馈观察器](crates/client-runtime/src/controller/feedback.rs)，设备操作单独等待同步。[服务端](crates/server/src/voxel/editing.rs)按权威射线检查遮挡和目标，预检冷却、背包与箱子版本。采掘试放全部掉落物，放置检查占位和选中物品 | 拒绝时保留原地形、库存和查看者。成功拆空箱才关闭对应查看界面。提交后发声并标记地形变化。[编辑回归](crates/server/src/voxel/editing/tests.rs) |
| 采掘、放置、拾取反馈 | [Observer](crates/client-runtime/src/controller/feedback.rs)比对原目标、背包版本和权威变化，证据不明确时等待 850 ms。被新通知取代后进入 Superseded，迟到变化不能覆盖新提示 | 换人、掉线、拒绝、地形丢失或版本跳变会撤销观察。[手部动作](crates/renderer/src/actors/hand.rs)只表示意图 |
| 天气、音效和光照 | [天气驱动](crates/client-runtime/src/weather.rs)按同步日历和已知地表采样。[桌面音频](crates/desktop/src/sound.rs)的 Output 从等待进入开启设备和播放，虚拟输入使用内存播放，设备失败释放旧队列后等 5 秒重试，[天空](crates/renderer/src/gpu/sky.wgsl)按场景参数绘制 | 失焦、静音或断线时停声。[Listener](crates/client-runtime/src/audio.rs) 区分游玩、菜单和死亡，死亡清除脚步，换生命或会话重建基线。世界音量独立于系统音量 |
| 丧尸脚步 | [空间混音](crates/client-runtime/src/audio/spatial.rs)从显示位置估算位移，0.94 米重踏、0.71 米拖步交替。15 米内最多 16 条跟踪、3 个声部 | 检查停步、出界和镜头跳变。不接收 AI 意图，不计算墙体声阻。关闭音频不影响服务端听觉 |
| 角色与动作 | [Actors](crates/renderer/src/actors.rs)按会话和实体身份维护动作样本，[运动](crates/renderer/src/actors/motion.rs)推导步态，Greeting 区分待招手、挥手与结束。[手部](crates/renderer/src/actors/hand/motion.rs)只在挥动时持有 Swing | 传送或切换角色时不能从旧位置插值，飞行中断下落时不触发落地 |
| 抗锯齿切换 | [Antialiasing](crates/renderer/src/gpu.rs) 在 Off、Fxaa、Msaa、Taa 之间切换，只持有当前模式的资源 | 仅连续且兼容的 TAA 帧可沿用历史，切换模式后重新积累。[Vulkan 回读](crates/renderer/src/gpu/taa/tests.rs) |
| 间接光 | [History](crates/renderer/src/gpu/indirect.rs) 绑定就绪的目的地，首次计算后才有包含中心与帧数的 Sample | 玩家或来源改变、位移达到 16 米、离开世界时清除历史。设备仍可在下次地形就绪时重新积累 |
| 工业模型 | [Parts](crates/desktop/src/equipment.rs) 在后台解码，解码成功进入 Ready。上传后核对当前设备数量，匹配才进入 Installed | 解码失败进入 Failed，上传失败仍可重试。设备重建退回 Ready，复用已解码模型 |
| 地表材质 | [Job](crates/desktop/src/materials.rs) 从 Pending 进入 Installed、Failed 或 DeviceError。换设备时仅已安装的材质需要重新生成 | 后台解码失败时原生窗口保留临时材质，虚拟世界验收报错。设备上传错误向上传递，停止过程中不尝试安装 |
| 降水遮挡与水面 | [降水](crates/renderer/src/gpu/weather.rs)使用已知地表，[水面](crates/renderer/src/gpu/water.rs)按不透明场景深度调整透光 | 画面回退开关只影响显示，水面侧壁保持不透明 |
| 自动截图 | [桌面入口](crates/desktop/src/main.rs)强制虚拟输入。[Screenshot](crates/desktop/src/lifecycle.rs) 只计目标场景实际呈现的帧，重试回读沿用原截止时刻，在世界中等待[脚下合法列的当前网格](crates/client-runtime/src/terrain.rs)齐全后[回读](crates/desktop/src/readback.rs) | 近区上传完成不代表远景满覆盖。退出仍须等待会话清理 |
| 开发用虚拟输入 | [Pass](crates/desktop/src/ui/automation.rs) 区分空布局、绘制中、已呈现和已排队操作，操作绑定当前页面 | 失焦撤销旧布局和输入，保留本次 MCP 会话的隔离目录 |

## 建造和工业

| 流程 | 转换入口 | 回应规则 |
| --- | --- | --- |
| 设备检查与建造 | [设备检查](crates/client-runtime/src/host/inspection.rs)和[建造预览](crates/client-runtime/src/host/industry.rs)按作用域和目标修订绑定操作。泵阀控制、热参数和单元许可各自携带预期值 | 发送成功才禁用控件。[Feedback](crates/client-runtime/src/host/inspection/control.rs) 从 Sent 转到 Confirmed、Conflict 或 Unconfirmed。匹配目标值只能说明观察到变化，不能证明是谁操作的。超过 2 秒可人工重试。关闭丢弃这类等待态。[生存供电与供水](#生存供电与供水)另等私人回执 |
| 放置设备 | [会话](crates/client-session/src/session/building.rs)从选中格提取方向、罐尺寸或塔设计，供预览和发包共用。[共享模拟](crates/simulation/src/equipment/placement.rs)按命中面确定原点，保留提交的规格供校验 | [权威服](crates/server/src/voxel/industry/construction.rs)重新判定命中并核对背包。建造和铺管都检查地形、设备、物品、角色与车辆等占位。[设备提交](crates/server/src/voxel/industry/state.rs)成功后才扣料，拆除不消耗编号 |
| 设备控制 | [控制候选](crates/server/src/voxel/industry/control.rs)核对视线、设备修订与冷却时间。工艺单元按连接缓存上次请求及结果 | 同号同内容重放原结果，同号异义拒绝。控制不可改变安装规格、库存或内能 |
| 设备可见性 | [设备索引](crates/simulation/src/equipment_store.rs)按占用范围检查区块段。卸载一列后，只要还有一个相交段留在客户端，就保留该设备 | 卸载时只有实际移除设备才推进设备和几何修订。权威设备列表仍可在相同服务端修订下更新可见范围 |
| 设备清单 | [客户端](crates/client-state/src/voxel/replication.rs)拒绝过期、超量、含重复编号或无效记录的整批更新。合法清单内容相同也接纳较新服务端修订 | 仅状态变化时只推进本地设备修订。设备编号集合或几何改变时，另推进几何修订，若客户端已就绪则立即重放输入 |
| 铺管 | [Route::receive](crates/client-session/src/session/pipe.rs) 处理 Off → Selecting → Starting → Routing → Laying。成功回到 Selecting，拒绝时按回复决定是否保留起点。取消进入 Cancelling。pipe_request 从当前阶段直接给出操作种类和编号，[提示](crates/ui/src/build/hint.rs)绑定对应回执 | [服务端](crates/server/src/voxel/pipe_laying.rs) 从最后回复取起点，[复核存续](crates/server/src/voxel/pipe_laying/anchors.rs)后再处理重放。成功、拒绝、重放和取消回执都须入队，失败则断开。断线后清除等待，已提交的扣料与设备保留，不自动重试 |
| 铺管预览 | [缓存](crates/client-session/src/session/pipe/preview.rs)同时记录已确认起点、当前所见起点修订、终点、地形和设备几何版本。起点卸载或超过 32 米时取消 | 起点修订单独变化也会使旧路线失效。已入队的铺设保留提交时的预览，等候权威回复。[试算](crates/server/src/voxel/pipe_laying/plan.rs)要求能完整记下 6 步冷却，失败时不扣料 |
| 结构检查 | [Assembly](crates/client-session/src/session/assembly.rs) 从 Idle → Checking → Report。[服务端](crates/server/src/voxel/assembly.rs)为完整或不完整的报告保留共同的[安装基线](crates/server/src/installation.rs)，结构或泵方向变化时发送 Stale，最后一份有效报告消失后停止追踪 | 同时核对主设备和请求号。报告只接受一次失效通知，迟到的同号回执不能恢复旧报告。诊断不改变设备运行许可 |
| 蒸馏回执 | [客户端](crates/client-session/src/session/distillation.rs)从 Closed → Idle → Computing → Finished。取消回到 Idle，关闭返回 Closed | 忽略其他编号。完成报告必须[匹配提交参数](crates/protocol/src/distillation.rs)，同号异参转为失败且不发布结果。终态拒绝迟到的进度和重复结果。取消入队失败时保留待发编号 |
| 蒸馏任务 | [每个连接](crates/server/src/network/distillation/session.rs)缓存最近一份答复。同号重放，更新的计算请求先撤销本人的旧任务再检查参数 | [撤销](crates/server/src/network/distillation/delivery.rs)使旧结果失去发布资格。[唯一计算槽](crates/server/src/network/distillation/worker.rs)在工作线程返回且服务端收取结果后才可复用。断线丢弃缓存，关服等待计算结束 |
| 蒸馏草稿与建造 | [设计面板](crates/client-runtime/src/host/design.rs) 以已提交规格区分草稿、当前结果和过期图表 | 工艺参数变化显示上次结果。塔径仅改变建造几何。保存草稿和建造都不表示求解成功 |
| 设计文件 | [Submission](crates/ui/src/design.rs) 按操作携带参数。[文件票据](crates/ui/src/design/file.rs) 区分保存和导入。[建造页读取器](crates/desktop/src/ui/world/build/reader.rs) 从 Idle → Reading，失效后进入 Draining 收完旧结果再空闲 | 导入期间修改草稿再改回也不能复活旧结果。放弃未呈现的导入，已确认的保存按点击时的内容继续执行 |
| 塔体设计温度 | [Summary](crates/client-runtime/src/host/design.rs) 从 Empty → Submitted → Completed。关页时从匹配报告取顶板、底板与再沸器温度 | 仅向完整设计匹配的规划塔显示设计值。编辑、重算、取消、观察到死亡、换代或会话重置时失效。沙盒即时复活若没有发布死亡或换代信息，客户端无从识别 |
| 沙盒物料与热量交换 | [Exchange](crates/server/src/voxel/industry/exchange.rs)区分注水、装料、加减热和排空。核验玩家和目标后在设备与账目副本上试算 | 提交时一起更新设备、账目和修订，清除旧读数。任何一步拒绝均保留原值 |
| 管路求解 | [端口拓扑](crates/industry/src/process/topology.rs)按设备编号分组，组内使用局部索引。[求解器](crates/industry/src/process/solver.rs)按水路、热回路或工艺单元选择路径，完成守恒检查后返回结果 | 路径按几何缓存，每步重新读取库存和控制。成员或几何不匹配时拒绝求解。新增设备可能造成并组，由权威服重建拓扑 |
| 双流换热 | 每次[试步](crates/industry/src/process/thermal.rs)重算输送量，按设备索引登记[活跃流道](crates/industry/src/process/thermal/exchange.rs)，按设备顺序换热，最后核对守恒 | 最多试算八次，失败后将步长减半。流量按原步长折算，失败试步不写入物料、热量或读数 |
| 输送、稳态与暂停 | [调度器](crates/server/src/voxel/industrial_runtime.rs)按组提交，稳态记录输入后休眠。[拓扑刷新](crates/server/src/voxel/industrial_runtime/topology.rs)只给成员与几何不变的组保留令牌。[派发前](crates/server/src/voxel/industrial_runtime/dispatch.rs)复核设备，空服丢弃在途解 | [提交前审计](crates/server/src/voxel/industry/flow/audit.rs)核对成员、安装规格、控制、库存与守恒。失败保留事实。[OperatingState、ControlState、ReadingQuality](crates/model/src/equipment.rs) 分别描述运行、调节和读数质量 |
| 设备读数 | [Instruments](crates/client-runtime/src/host/inspection/instruments.rs)按读数质量给出可用测量值、暂停和故障状态 | 零流量是有效读数。缺失时不补零，暂停或未知状态不得沿用旧液位 |

### 生存供电与供水

生存用[配方](crates/server/assets/recipes/README.md#供电与供水配方)取得设备。泵沿用原控制，电缆无开关。[设备面板](crates/ui/src/inspection.rs)分列开关、库存与运行读数。开关开启只代表允许运行，缺读数时不能推断已供电。[近区接线提示](crates/client-session/src/session/utility/hints.rs)只反映已知几何，不能决定放置、分配电力或替代服务端诊断。

| 阶段 | 操作与提交 | 失效或恢复 |
| --- | --- | --- |
| 选定目标 | [会话](crates/client-session/src/session/utility.rs)要求生存已就绪、本人存活且瞄准可达设备。绑定登录、玩家、世代、设备 ID、几何、控制修订及已用请求号 | 开箱、短休、包扎、制作或制作请求待回时不能提交。连续生产不改控制修订，仍须复查实时库存 |
| 预检与确认 | [原生控制器](crates/client-runtime/src/host/utility.rs)提交开关、装料或取水。弃料与排罐二次确认保留[会话原计划](crates/client-session/src/session/utility/panel.rs) | 计划满 60 秒过期。重选、关窗、失去目标、背包版本或绑定变化使旧确认失效。提交前重算并比对原动作和燃料来源 |
| 单笔等待 | 成功入队才推进编号并进入 Pending。[面板](crates/ui/src/utility.rs)关闭仍等待。[本人快照](crates/server/src/voxel/survival.rs)只带最近一次结果，号与设备都匹配才进入 Finished，包含业务拒绝 | 旧号或同号异设备不能解锁。更大号覆盖时为 Superseded，结果未知。无超时重发。死亡、换代、新 Welcome 或断线清等待，同一连接继续递增 |
| 权威复核 | [协议](crates/protocol/src/utility.rs)内外世代须一致，请求号为 1 至 i64::MAX。[服务端](crates/server/src/voxel/utility.rs)忽略身份、生命或请求号范围不符及重复倒序请求。有效新号即使业务失败也占号，独立于运动、食水和制作 | 重验互斥动作、编辑冷却、射线、设备类型与修订。成功才更新设备和工业修订、清读数、设 6 步冷却并标记待保存。回执不保证已落盘 |
| 库存与损失 | 发电机、取水机、净水器可启停。[同一库存试算](crates/simulation/src/utility/transfer.rs)允许运行中按槽装一件燃料或整批领 1–64 份。背包、设备、账目验证后一起提交，缺货或放不下整批拒绝 | 发电机须先关闭，按精确剩余毫焦全部丢弃，不返物。常压罐按原水摩尔数和内能逐位复核，排空只记外排，不产饮用水。有物料、余燃料或成品的设备不能拆 |
| 食水 | 领取只增加随身 `exa:drinking_water`，使用快捷栏 U 才消耗。[H 水边直饮和 K 出生区应急补给](crates/server/src/voxel/needs.rs)沿用原路径 | 不要求工业设施。涉及背包的操作仍受同一背包版本约束 |

### 在线工业调度与存档

[工业时钟](crates/server/src/network/mod.rs)每 200 毫秒尝试一次，上一批未完则跳过。[运行时](crates/server/src/voxel/industrial_runtime.rs)在生存每轮重建一份共享供电预算。沙盒沿用测试动力与[工业指令](crates/server/src/voxel/commands.rs)，记录泵功，不扣生存燃料，也不调度取净水。

| 阶段 | 结算顺序 | 失效或恢复 |
| --- | --- | --- |
| 分网 | [电缆](crates/industry/src/power/topology.rs)按六面相邻连通，网号取本组最小电缆 ID。发电机和负载只接邻线，不跨网导电。同网多接点可用，[网内预算](crates/industry/src/power.rs)按发电机 ID 升序扣款，每台开启机组每步最多 800 J，受余量限制 | 无邻线为断开，同时贴多个独立网为歧义。歧义电源不供电，歧义负载不能取电。无独立电池，未用额度不结转 |
| 先结算管组 | 已完成组按最小设备 ID 升序，复核组身份、成员和输入事实。[泵功](crates/industry/src/process/pump_power.rs)按实际非零流量逐泵核算，按未取整的焦耳数核对总功，逐泵向上取整到毫焦计费 | 任一所需电网断开、歧义、缺电或过载，整组暂停，不部分输送或扣费。无泵功的被动流动不需电。其他组继续用剩余额度 |
| 再结算水机 | 开启的取水机和净水器混排，按设备 ID 升序共用余电。[接罐](crates/simulation/src/utility.rs)要求水平四邻只接一台常压罐底层。取水依次查正下方、同层四邻、无设备的空气邻格下方，不消耗水方块 | 同层邻区未知、缺罐或多罐不能确定连接。取水需可达水源，净水只取罐内原水。重查当前地形与设备，遮挡或改线后不能沿用旧判断 |
| 逐机提交 | [取水](crates/server/src/voxel/industrial_runtime/water.rs)每步最多 10 升，按实际入罐量每升 20 J。净水每步精确取 0.5 升、耗 300 J、产 1 份，最多存 64 份。罐流量合计本轮管路和水机净变化 | 满罐、缺水、成品满、供电不足或账目异常只拒绝对应事务。[原子发布](crates/server/src/voxel/industry/power.rs)成功才扣预算，同时更新库存、燃料和交换账目。后续调度重新判断 |
| 下一轮 | 水机结算后才截取下轮管组输入。稳态且输入未变可休眠，过期解丢弃，变化后重算 | [最后一人离开](crates/server/src/voxel/mod.rs)后暂停，不提交在途解。恢复时废弃旧组身份，不补离线生产 |
| 世界 v29 | [工业 v8](crates/server/src/industry_data.rs)（`DNGIND08`）保存设备身份、控制、物料、内能、燃料、成品、下一 ID 与[账目](crates/server/src/industry_data/ledger.rs)。读数、接线、预算和回执不入档 | 全部发电机余额等于装入减丢弃及泵、取水、净水耗电。全部成品等于产出减领取，净水耗电须与产量相符。缺档、混版、溢出或不平衡拒载 |

[工业读档](crates/server/src/voxel/industry.rs)校验文件标记、数据版本、提交批次与库存。[设备转换](crates/server/src/industry_data/records.rs)使用稳定的存档名称，塔体设计只接受一条完整且不超过 1024 字节的 MessagePack 记录。见[坏档保护与重开回归](crates/server/src/voxel/survival/utility_tests.rs)。

## 地形与异步结果

| 范围 | 转换入口 | 丢弃或交接条件 |
| --- | --- | --- |
| 区块段修改 | [Grid](crates/simulation/src/grid.rs)在值变化时才取得段的写权限，保留其他读者持有的快照。[`PalettedSection`](crates/simulation/src/grid/section.rs)在已有标签上改写压缩槽，新标签触发展开 | 比较段时以格子内容为准。网络首发和编辑使用同一格序，存档重新编号时清除未用标签。[保存后的压缩替换](crates/server/src/voxel/regions.rs)只适用于仍指向原段的网格项 |
| 权威近区 | [选择器](crates/server/src/voxel/streaming/selection.rs)按当前脚点、已发列和剩余容量决定卸载、加载或等待，[流送](crates/server/src/voxel/streaming.rs)成功后才改订阅 | 先卸后装。生产队列为实时更新保留一半容量，整列先预留 8 个槽。持续拥堵使实时队列满时仍移除慢客户端 |
| 近区网格 | [Near](crates/client-session/src/presentation/near/scheduler.rs)按[局部快照](crates/client-session/src/presentation/neighborhood.rs)构建 CPU 网格或只重算植被。设备增删按占位外扩一格标记受影响段 | 世代变化撤销旧槽位。邻块、卸载或设备几何变化撤销结果。空段也是有效交接 |
| 地形上传 | [帧预算](crates/client-runtime/src/terrain/upload.rs)允许首次尝试，已用时间小于 2 ms 时才允许第二次。每帧最多尝试一次远景上传。植被只更新原有近段，其余结果交给[显示层](crates/client-runtime/src/terrain/coverage/upload.rs) | 满载时预检可否腾出空间，上传完成时才选定淘汰项。拒收时保留待传结果。空批次仍检查暂留期限。切换视图时按[快照](crates/client-runtime/src/terrain/coverage/sync.rs)撤销或更换票据，校验失败保留原会话 |
| 村庄储藏箱 | [权威列生成](crates/server/src/voxel/terrain/column.rs)只在整列未知时创建方块和[库存](crates/server/src/voxel/loot.rs)。打开和转移共用[箱子事务](crates/server/src/voxel/containers.rs)，检查世代、可达性及箱子和背包两个版本 | 搜空仍保存箱子，拆除后列仍已探索。同次服务端运行中保留已拆箱子的末次版本，原地重建从下一版开始。断线后旧会话请求失效 |
| 远景生成 | [服务端调度](crates/server/src/network/distant.rs)持有批次和列占用记录。[选列](crates/server/src/voxel/distant/batch.rs)按玩家轮换并共享缓存补齐额度。[源列与瓦片缓存](crates/server/src/voxel/distant/cache.rs)各自按最近使用顺序、条数和字节预算淘汰 | [瓦片](crates/server/src/voxel/distant_tile.rs) 收齐所有列后进入 Ready，步幅 32 的根瓦片需归约到 Reduced。编辑后退回 Collecting，重复失效不多扣列。失败或部分返回都释放批次占用。地形编辑使源列和对应各级瓦片失效。临时预览不进入探索、碰撞和存档 |
| 远景视图 | [服务端](crates/server/src/voxel/distant/dispatch.rs)按入队成功的视图和瓦片推进连接基线。[DistantCache](crates/client-state/src/distant.rs)只接受更新的有效视图，细瓦片进出目标集合时通知[近区遮蔽更新](crates/client-state/src/voxel/replication.rs) | 离开目标集合就停止取样。重新进入时即使原始数据仍在缓存，也须重新排队建网格 |
| 远景网格 | [调度器](crates/client-session/src/distant.rs)通过单个 [MeshSlot](crates/client-session/src/distant/slot.rs) 执行 Idle → Building → Ready → Idle。[后台线程](crates/client-session/src/distant/worker.rs)只读任务数据并返回网格或取消回执 | 构建中失效先转 Cancelling 并等待回执。就绪后失效直接丢弃。会话代次、目标、数据修订和网格修订均有效时可跨视图复用。交付才清除待重建标记，空网格也可交付 |
| 显示覆盖 | [覆盖选择](crates/client-runtime/src/terrain/coverage/selection.rs)与[显示缓存](crates/renderer/src/terrain.rs)区分可用、选中和临时回退 | 子层未齐时保留可用父层。近区列收到八段上传才接管。[覆盖报告](crates/client-runtime/src/terrain.rs)只认当前票据，包含空网格。无完整覆盖时单独报告比例 |

## 调用方迁移

- Rust 端用 `Session::connected()` 判断是否持有传输，用 `session.model.phase()` 判断是否能操作角色。启动本地服、握手和等待地形时，两者可能不同。退出时以 `local_running()` 和 `shutdown_pending()` 判断清理是否完成，单独使用 `LocalServer` 的调用方在 `stop()` 后等待 `LocalEvent::Finished`。
- 原先读取 `Session` 的 `demo`、`assembly_*`、`distillation_*` 请求状态和 `pipe_mode`、`pipe_start`、`pipe_pending` 的地方改用同名查询方法。报告、规格和回复按引用返回。远景错误用 `Mesher::error()` 读取。调用方通过会话操作触发转换，避免直接修改互相关联的字段。
- 只需编号时可继续使用 `craft_pending()` 和 `pipe_pending()`。绘制取消按钮时用 `cancellable_craft()`，其中已排队的取消请求不会再提供取消目标。需要区分选起点、铺设和取消时用 `pipe_request()`。
- 正式桌面通过 `Controller::open_with_launcher` 注入 `exa_local_server::start`。仅远程或离线使用 `Controller::open`。设备控制入队后仍需等待权威修订并核对期望值。

## 验证入口

| 出现的现象 | 优先查看的转换用例 |
| --- | --- |
| 首页卡住、退出后又启动、旧连接来包 | [首次呈现与退出](crates/client-runtime/tests/controller.rs) · [接收顺序与原子发布](crates/client-state/src/voxel/online/tests/frames.rs) · [保存失败](crates/desktop/src/lifecycle.rs) |
| 松键误触、箱子重开、旧提示覆盖结果 | [键鼠冲突](crates/ui/src/activation.rs) · [预览与正式开箱](crates/client-runtime/src/host/inventory/tests.rs) · [存取延迟确认](crates/ui/src/inventory/transfer.rs) · [动作反馈](crates/client-runtime/src/controller/feedback/tests.rs) |
| 制作取消、上车或继任停在等待 | [入队失败与取消](crates/client-session/src/session/crafting/tests.rs) · [上车资格](crates/server/src/voxel/garage/seat/tests/selection.rs) · [继任反馈](crates/ui/src/hud/tests.rs) |
| 切换世界或重建设备后仍显示旧内容 | [工业模型](crates/desktop/src/equipment/tests.rs) · [地面物品](crates/desktop/src/ground/tests.rs) · [间接光](crates/renderer/src/gpu/indirect/tests.rs) · [抗锯齿](crates/renderer/src/gpu/taa/tests.rs) |

- 串行运行 `just check`、`just test`、`just scripts-test` 和 `just test-multiplayer`。单人服另可运行 `cargo +stable test --locked --jobs 2 -p exa-local-server --test singleplayer`，覆盖取消、锁档、保存失败和重开。
- 制作的[配方与练习回归](crates/server/assets/recipes/README.md#修改后验收)区分生产表和测试配方。核对[最后一步受伤与死亡](crates/server/src/voxel/crafting/tests/lifecycle.rs)、[争用与继任](crates/client-session/tests/multiplayer/crafting/stock.rs)及[断线重开](crates/client-session/tests/multiplayer/crafting/lifecycle.rs)。界面入口见[制作页测试](crates/ui/src/crafting/tests.rs)。这些行为由测试覆盖，未纳入[既有形式化证明](verification/README.md)。
- 会话与 UI 见[原生验收矩阵](docs/r10/test-matrix.md#r7-行为验收矩阵)和[桌面验证](crates/desktop/README.md)。用虚拟输入与隔离目录检查焦点、断线及退出。
- 工业联机用 `cargo +stable test --locked --jobs 2 -p exa-client-session --test industry --test distillation -- --test-threads=1`，复查取消后重开、旧回复晚到和断线清理。
- [接收队列](crates/client-session/src/network_client/inbox.rs)用 `cargo test -p exa-client-session --lib --jobs 2 network_client::inbox::tests`，[双端争用与重连](crates/client-session/tests/multiplayer/utility.rs)用 `cargo test -p exa-client-session --test multiplayer --jobs 2 utility::`。另见[停服账目核对](crates/server/src/voxel/utility_graphics/audit.rs)，其中 `stopped_station` 依赖完整图形运行记录，默认忽略。

此索引覆盖游戏运行时。已有协议枚举、单个可选载荷和集合成员关系直接表示状态。连续物理量、着色器参数、动画曲线和统计计数保持数值表示。
