# R7 客户端行为契约

以 `5f33eebcdb612e9b7b1365004b01b7a28abb7824` 的 [项目设置](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/project.godot) → [主场景](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/scenes/main.tscn) → [main.gd](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/main.gd) 为对照。R10 目标是唯一原生 Rust + wgpu 客户端。等价验收前保留 Godot 对照，独立服继续独立于窗口、GPU 和 Godot。

**已实现**指下述 R7 路径。**已验证**限末节列出的历史证据。本次 M1b 只静态核对源码、入口和证据，未运行游戏或构建。本次未实现原生宿主移植，原生实窗行为均未验证。协议 [37](../../crates/protocol/src/messages.rs)、世界 [v29](../../crates/server/src/voxel/regions.rs)、身份、设置、TLS、现有测试与共享规则保持不变。

## 谁接收输入，谁提交事实

- 主场景只有挂脚本的根节点。`_ready` 创建 GameBridge、相机、地形、HUD、工业、设计器和车辆居民视图。[hud.gd](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/hud.gd) 转发菜单、聊天、容器、背包和继任信号，身体页与物品页发治疗和使用请求。制作、工业、供水、设计器、V 面板直接调用桥接。移植时保留两条入口，避免同一次点击既发 UI 请求又触发世界操作。
- **复用** [Session](../../crates/client/src/session.rs) 管连接、命令和回执，[Movement](../../crates/client/src/movement.rs) 管步长与插值，[Client3d](../../crates/client-core/src/voxel.rs) 管权威状态、预测和重放。[simulation](../../crates/simulation/src) 提供移动、驾驶、碰撞、射线和预检，服务端决定动作、消耗、AI、计时和保存。[presentation.rs](../../crates/client/src/presentation.rs) 与 [mesh.rs](../../crates/client/src/mesh.rs) 的 CPU 几何可复用。
- **迁入宿主**的内容包括输入仲裁、一次性动作、请求上下文、确认票据、回执提示、快照投影与缓存失效。**迁入资源层**的内容包括模型、材质、字形、图标、音频、近远网格调度及 GPU 资源寿命。用 Rust 类型传递意图、只读视图和事件，保留完整 ID、空槽和顺序。下表是行为索引，方法名不约束新 API 命名。

| 流程与旧入口（相对 `godot/src/`） | GameBridge 源码 | 导出方法 | 原生落点 |
| --- | --- | --- | --- |
| 开局、退出、帧推进、世界动作 · main.gd、menu.gd | [lib.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/lib.rs) | `set_identity_path start_singleplayer start_singleplayer_mode start_demo connect_game disconnect_game clear_actions new_character send_chat edit_block advance` | 宿主 → Session、Movement |
| HUD、实体与特效 · hud.gd、action_effects.gd | [snapshot.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/snapshot.rs) | `snapshot pickup_effect_rows` | 已发布模型 → 只读视图 |
| 近区、远景与基础模型 · main.gd、distant_view.gd | [terrain.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/terrain.rs) | `visual_cell block_target take_dirty_chunks schedule_near take_near_mesh has_chunk distant_state distant_epoch distant_fallback_priority distant_poll distant_ready_key prioritize_distant_mesh take_distant_mesh chunk_geometry actor_geometry item_geometry` | presentation、远景缓存 → 上传队列 |
| 环境取样 · weather_driver.gd | [terrain/weather.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/terrain/weather.rs) | `weather_sample` | 已知地表 → 天空、表面、声音 |
| 物品及生存 · container_panel.gd、body_panel.gd | [inventory.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/inventory.rs) | `use_stack bandage rest claim_provisions gather_hint gather container_target open_container close_container transfer_container select_hotbar move_inventory quick_move_inventory` | Session 的 needs、inventory、container |
| 职业和制作 · crafting_panel.gd、crafting_details.gd | [crafting.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/crafting.rs) | `craft_state craft_catalog craft_select_profession craft_prepare craft_clear_selection craft_start craft_cancel` | [制作会话](../../crates/client/src/session/crafting.rs) + 选择与确认票据 |
| 车辆、居民、追踪 · frontier_view.gd | [frontier.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/frontier.rs) | `frontier_hint frontier_close frontier_press frontier_panel` | [三类请求和完成事件](../../crates/client/src/session/online.rs) + [装配面板](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/frontier/garage.rs) |
| 建造、仪表、管线和检查 · industry_view.gd、industry_dashboard.gd | [industry.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/industry.rs) | `rotate_equipment toggle_pipe_mode cancel_pipe_route click_pipe_route pipe_route_state configure_equipment equipment_wire_faces equipment_state set_unit_enabled equipment_model_layout configure_thermal equipment_target equipment_preview tank_build_spec set_tank_build_spec tank_build_capacity tank_geometry check_assembly clear_assembly assembly_report equipment_geometry pipe_geometry` | Session 设备命令、[请求状态](../../crates/client/src/session/requests.rs)、几何投影 |
| 生存电水 · utility_panel.gd、hud.gd | [utility.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/utility.rs) | `utility_panel utility_prepare utility_submit utility_confirm utility_cancel utility_close utility_status utility_preview_hints` | [UtilityPlan 与 UtilityStatus](../../crates/client/src/session/utility/panel.rs) |
| 蒸馏设计 · distillation_view.gd、distillation_profile.gd、industry_view.gd | [distillation.rs](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/distillation.rs) | `open_distillation validate_column_design use_column_design column_build_design column_selected column_build_kind column_geometry close_distillation cancel_distillation distillation_defaults calculate_distillation distillation_state` | Session 设计任务 + 本地文件与图表 |

10 个文件共 96 项。按 `godot/src/*.gd` 引用计，86 项有点号引用，另 3 项通过 `call` 调用（`distant_epoch`、`distant_poll`、`distant_fallback_priority`）。其中 `distant_state` 是全量回退。其余 7 项无正式脚本引用，仍须保留语义覆盖。测试用 `set_identity_path` 隔离身份、`chunk_geometry` 取同步样本，`start_singleplayer` 等价沙盒入口，`equipment_geometry`、`pipe_geometry`、`tank_geometry`、`column_geometry` 可随几何测试迁移，正式详细模型走 `equipment_model_layout`。引用计数只说明静态接线。

在仓库根用 PowerShell 复算，按文件和方法逐项比较，包含属性间夹有 `#[allow]` 的导出。应输出两次 96，差异为空。

```powershell
$r7 = '5f33eebcdb612e9b7b1365004b01b7a28abb7824'
$exports = foreach ($file in (git ls-tree -r --name-only $r7 -- godot-extension/src | Where-Object { $_ -like '*.rs' })) {
    $src = (git show "${r7}:$file") -join "`n"
    foreach ($m in [regex]::Matches($src, '(?s)#\[func\].*?\bfn\s+(\w+)\s*\(')) {
        "$file/$($m.Groups[1].Value)"
    }
}
$listed = foreach ($row in Get-Content docs/r10/r7-client-contract.md) {
    if ($row -match '^\|.*?\(../../(godot-extension/src/[^)]+)\) \| `([a-z_ ]+)` \|') {
        foreach ($name in $Matches[2].Split(' ')) { "$($Matches[1])/$name" }
    }
}
$exports.Count
$listed.Count
Compare-Object $exports $listed -CaseSensitive
```

## 从打开窗口到进入世界

1. **菜单和启动参数**　1280×800、画布缩放，主菜单只展示河谷。方向键或 Tab 导航、Enter 确认，Esc 逐层返回。首页有单人、多人、设置、退出。暂停页可继续、设置、返回首页或退出，世界继续运行。单人选沙盒或生存，默认分别用 `save/world3d.bin` 和 `save/survival/world3d.bin`，已有世界沿用原模式。多人默认 `127.0.0.1:9876`、`Explorer` 和 `res://../save/server.cert.der`。菜单和背景完成两次绘制后启动连接，忙碌页允许取消。离线漫游没有首页按钮，走 `--demo`，本地模拟行走，无登录、写档和在线命令。保留 `--singleplayer [--survival]`、`--connect`、`--server`、`--name`、`--cert`、`--fov`、`--yaw`、`--lighting direct` 和虚拟截图 `--capture`、`--capture-frames`。截图等菜单或世界就绪、指定帧数和近区待办清空，记录地面实例、远景覆盖和待办后保存 PNG 并退出。超时 120 秒或保存失败返回非零。
2. **兼容和落盘**　[app_config.gd](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/app_config.gd) 与 [服务端配置](../../crates/server/src/config.rs) 优先 `EXA_*`，缺键才读 `CDDA_*`。保留 `SAVE_PATH`、`SETTINGS_PATH`、`COLUMN_DESIGN_PATH`、`IDENTITY_PATH` 覆盖。设置和设计默认在 `%APPDATA%/Godot/app_userdata/exa/`，逐文件回退到同级 `Dungeon 3D/`。`settings.cfg` 与 `column-design.json` 继续原格式。[UUID](../../crates/client/src/identity.rs) 单独用 `%APPDATA%/exa/client.uuid`，旧目录是无空格的 `Dungeon3D`。并发首启加锁，损坏或不可读时报错，改昵称、换模式、重连不能另建身份。
3. **设置复测**　按 [menu.gd](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/menu.gd) 和 [quality.gd](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/quality.gd) 读写 ConfigFile 的 `interface/audio/input/video/custom_quality`。全屏切换，UI 自动缩放取窗口宽高相对基准的较小比例，夹在 0.8–1 后取倒数，另有 100/110/125%。FOV 55–100° 默认 72，灵敏度 0.5–2 默认 1，世界音量 0–100 默认 70，滑条和数值输入同步。低、中、高（默认）、极高、自定义切换阴影 48/72/100/144 米、雨雪 25/50/100%、GI 和互斥的 off/fxaa/msaa2/msaa4/taa。旧显式值与预设冲突按自定义恢复。重开核对自定义、全屏、动效、UI 音和世界静音，保存失败有提示。
4. **连通和就绪**　单人由 [LocalServer](../../crates/local-server/src/lib.rs) 后台锁档、加载、绑定回环随机端口，Ready 返回本次证书。多人按地址与证书文件连接。[Quinn](../../crates/client/src/network_client.rs) 在后台验证 DER 信任根和 `localhost`，握手超时 5 秒，双向流先发 Login（37、昵称、UUID）。错证书、旧版、重复登录应报错，不能进入世界。每条连接独占有序读流，写入不打断半帧。发送 64 槽，[接收 FIFO](../../crates/client/src/network_client/inbox.rs) 普通 256、合格区块段 392、断开预留 1。
5. **发布边界**　[Feed](../../crates/client/src/session/connection.rs) 收 Welcome3d 建立来源和玩家、朝向，重复 Welcome 换来源并清场。按 ClockSync、ItemCatalog、生存 RecipeCatalog、区块与世界消息消费。[在线模型](../../crates/client-core/src/voxel/online.rs) 在同一来源校验 World3d 的 snapshot、frontier 和 ground，首 tick 为正，后续逐一递增，时钟和 seq 不倒退。全部通过才一起发布。当前来源协议错误走断线，旧来源不能写入。首次 ready 还需玩家 ID 和身体附近地形已知，此时才隐藏菜单、采用出生朝向和快捷格。连接成功、收到地面页、近区上传完毕是不同观察点。

## 每帧、焦点和画面

- **先分配输入**　`_input` 先让可见界面处理，`_unhandled_input` 才给世界。进场、重连、恢复焦点、关面板后鼠标自由。仅聚焦、存活、就绪、无菜单/覆盖层/可见控件焦点且无座位等待时，首次左击空白画面只捕获。失焦释放鼠标和按键，清 F/G、取消管线、关闭车辆、制作、设备、设计和容器交互。Esc 先退当前操作或选择，再关面板、开暂停。聊天框、翻页和拖放不得穿透。PgUp/PgDn 滚当前区域，F6/Shift+F6 在制作、规格、设计中切焦点，设备检查用 Tab/Shift+Tab。
- **采样与步进**　WASD/方向键移动，Space 跳，沙盒飞行时 Space/Shift 升降、Ctrl 加速、松键悬停。鼠标按未受 UI 缩放影响的位移 × 0.0025 × 灵敏度转向，yaw 环绕、pitch 限 ±1.45 弧度。每显示帧先 `Session::tick`（最多 256 个事件，逐消息收回执），再消费 `take_frontier_events`、更新近区代次。代次或阶段改变、步前或步后等待座位、未就绪或死亡时清单击，只同步运动。正常帧校验有限输入，F/G 锁存到首个模拟步，补步不连发。菜单下继续轮询并给中性移动量。
- **预测和纠正**　`Movement::advance` 累计最多 0.1 秒，按 30 Hz 调 `Session::input`。[待确认队列](../../crates/client-core/src/voxel/inputs.rs) 最多 16 条，发送成功才增序、入队和预测。以 seq 确认该玩家已执行前缀，按权威身体和场景[重放后缀](../../crates/client-core/src/voxel/online/movement.rs)。未知空间阻挡。只插值相邻已完成步，相机在插值脚点上方 1.58 米，鼠标即时转向。纠正、传送、复活、换座和重连不能跨旧位置拖影。模拟身体、渲染位置和服务器位置应分别可查。
- **近远交接**　按 [Near](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/terrain/near.rs) 处理脏段、邻边、卸载和植被锚点。后台最多同时处理 2 项任务，主线程按代次和依赖重验，空结果也完成上传。R7 每帧近远合计最多 2 次，第二次受 2 ms 软预算约束，远景至多 1 次，回退替换可预留位置。传送后 GI 恢复要检查目的地 7×7 列各 8 段、无积压且有网格。按 [远景调度](../../crates/client/src/distant.rs) 和 [覆盖判定](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/distant_coverage.gd) 比对 generation、epoch 和瓦片修订。近区整列上传后才遮远景，子层未齐保留父层，卸载近区优先补远景。[暂留上限](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/distant_view.gd) 96 段、30 万顶点、3 秒。记录过期和缺口，分别报告 2 公里范围内完整根数与部分覆盖。远景不参与碰撞、瞄准、探索或落盘。
- **环境和实体**　按 [天气驱动](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/weather_driver.gd) 用同步世界秒、已知地表和遮挡呈现日月、云、雨雪、湿润、水面与植被，漫游固定 08:00。对照 Forward+、SDFGI 下地表、阴影、手持、人物受击和工业仪表，保留 WATER、VEGETATION、V4/5/6/7/9/11 回退语义（V9 依赖 V7，V11 依赖 V6）。按身份增删实体，排除本人和已坐车的步行替身。地形修订不能代替背包、角色、日志、伤势和设备修订。[世界声](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/world_audio.gd) 分环境、本人脚步和丧尸空间脚步，独立增益与静音，不改 Master 或系统音量。UI 音独立，失焦停声，换玩家或世代清步距和声源。

## 从准星到库存、生命与制作

| 操作 | 玩家看到的结果与验收判据 |
| --- | --- |
| 左键采掘、右键放置，1–9 或滚轮换格 | 准星显示目标、可建造性和拒绝提示，设备命中优先。4.5 米内由服务端重验射线、碰撞、选格和库存。地形更新和背包增减都到达且唯一匹配才确认特效，允许先后顺序互换。满包、非空箱、占位、水和底层等拒绝路径不得扣发。 |
| F 近战、受击，G 拾取 | 观察丧尸视听、追击、改道、攻击、脚步、血量和行动记录。挥手只是意图，撬棍命中才磨损，挥空或冷却不扣。耐久 ≤20% 标红，生命 ≤30 持续告警，关闭 UI 动效仍保留读数。失血、低血量与致死倒计时优先，最多两条生存警告，打开面板仍有生命提示。拾取按权威归属检查原 ID 和背包，见下文。 |
| Tab 背包、E 开箱或搜索家具 | 9 快捷格 + 27 背包格，空槽不压缩。左击/拖放移动、合并、交换，右击取半或放一，Shift 快移，方向键、Enter、空格等价。显示重量、体积、未知物品原名、实例与耐久。E 优先设备，箱子 3.5 米内请求，等同坐标快照，超过 3 秒未匹配或已开后丢失即关闭。存取带位置、箱与背包修订、来源、目标、方向和数量。争抢后比双方新快照，旧操作不重试。 |
| 行动记录与聊天，或按 / | 输入框保留翻页草稿，Enter 或按钮提交非空消息，按服务端日志核对另一端聊天和本人指令结果。漫游只读。两模式有 /help、/spawn，沙盒另有 /tp、/fly、/industry，复活或重连清飞行。 |
| 生存 U/H/K/Z、Tab 后 B | 使用指定格的食物或水，瞄水直饮或采果，出生区领应急补给，短休或取消。身体页方向键选择六处伤势，Enter 按指定绷带格开始或按动作 ID 取消。核对 needs_request、反馈、食水、疲劳、体温庇护、流血、包扎和恢复倒计时。移动、受伤等中断按服务端状态结束，重连不续动作。 |
| 生存 Tab 后 C | 按本次目录显示材料、磨损、技能、产物和耗时。制作木板和石锤，拆空家具，按实例修撬棍。准备冻结选择，开始和取消各验票据。失焦、离页撤销未提交确认，已开工可收页看 HUD。核对请求号、进行中、打断、拒绝和完成，只有完成才扣材料、磨损、入包并加经验。职业每代选一次，木工、急救、机械可先练后选。 |

### 地面发布和显示切换

[协议](../../crates/protocol/src/frontier/ground.rs) 和 [GroundCache](../../crates/client-core/src/ground.rs) 以连接、收件人和 tick 校验。≤1024 件走 Inline。大集合首帧每页最多 4096，最多 100000 件共 25 页。按偏移暂存，最后一页也不能单独发布，直到同帧 Paged 校验成功。后续大集合 Delta 只移除已有 ID，每步最多 16，降到阈值回 Inline。缺页、乱序、重复、错收件人或改写保留行不得展示半套数据。

只从 `ground_items()` 取已发布顺序。按来源、生命代和 `ground_changed_at()` 复用投影，空增量不重建。小集合逐件，大集合按物品类型批绘，未知名共用 unknown 外观，每 ID 一份变换，重合也不合并数量。手持和遗物另绘。切档同帧撤旧实例，清空批次释放资源。[拾取亮屑](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/action_effects.gd) 仅在附近候选不超 16、日志新增、背包修订加一且数量相符、恰一 ID 在两种表示中均消失时触发。特效上限不限制拾取。

## V 面板、三路回执和服务器台账

生存存活且控制视角时按 V，释放指针，按 [frontier_view.gd](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/frontier_view.gd) 将按钮绑定显示版本和索引。保留当时来源、玩家、世代、目标、朝向、修订或页游标，不能点击时换成新目标。V/Esc 只关本地面板并废弃按钮，「结束检查」「结束对话」才发 Close。失去访问权按新私人选择撤掉操作。三路各限一个未决请求，只有入队成功才等待。区分未发送、等待、拒绝和完成，同批后续未变帧不得吃掉完成事件。

1. **车辆**　瞄准可用平地按来源格放架，按[装配菜单](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/frontier/garage.rs) 装前后轴、座、动力机和货箱，按部位修理或拆回。木板、原木、煤矿石每次加一件，带油拆机拒绝，弃油要再次确认原车、修订、余额和背包。货箱 9 格保留空洞，指定来源和目的存一件或整叠，取出自动归包。清空后拆箱，拆完收架。核对车 ID、修订、耐久、货箱、包内实例和燃料守恒。
2. **驾驶**　检查成功再上车，双轴与车座可脚踏。W/S 前后、A/D 转向，松键停稳，V 下车。[Transfer](../../crates/client-core/src/voxel/transfer.rs) 对照原请求、vehicle_result 和同帧座位绑定。缺回执不算确认，重复旧结果不完成新操作，同号改写成功位、车号或修订须拒收。上下车等待期不采样、不积攒补步，拒绝保留原座位和未确认后缀，成功切换清旧输入且不重置视角。每个权威帧重建[驾驶预测](../../crates/client-core/src/frontier/driving.rs)，即使 ack 不变也纠正姿态、速度、燃料和碰撞损伤，未知路段暂停预测。本车锚点与相机共用插值偏移，旁观者见唯一驾驶员。[驾驶中](../../crates/server/src/voxel/frontier/driver_access.rs) 仍可查看设备，编辑、开箱、铺管和电水操作即使停车也应拒绝。
3. **居民**　按派系和迎客状态绘制居民。瞄准交谈，等私人面板显示交易、需求和报酬。按面板键、报价和背包修订交易，按委托序号接单，本人备齐后带背包修订交付。已被领取或等待补给时不显示错误动作。按 [Receipt::matches](../../crates/protocol/src/community.rs) 比玩家、世代、请求号和居民 ID。缺料、失去视线或旧报价拒绝，不扣物。成功核对本人库存、后续报价和两派声望，居民实际扣账查[服务端交换](../../crates/server/src/voxel/survivors/exchange.rs)。
4. **追踪**　不瞄目标也能刷新首页，显示本人总数、派系、序号、物资数量、坐标和剩余秒数。按[私人页](../../crates/protocol/src/frontier/private.rs) 每页至多 16 条，按居民 ID 升序，首页 after 为空，下一页使用已显示的 next_after 排他下界。即使游标所指委托已移除也不能改成页码。按 [Dialogue](../../crates/client-core/src/frontier/dialogue.rs) 独立核对页请求号和 after 回显，行数、总数或下一游标自然变化不能确认请求。居民与页回执互不覆盖。
5. **发布和派系事件**　[Relief](../../crates/model/src/relief.rs) 按世界时钟、缺货和支付能力自动发布，挂牌 90 秒，接单后 480 秒，冷却 30 秒，补给周期 120 秒。河谷需饮用水，道路需口粮。[声望](../../crates/model/src/community.rs) 分派系，交付 +1，违约 −1，限 ±2，正分才有信任交易。核对到期、补给、再发布和序号变化，拒绝旧交易不能回滚独立时钟事件。每个可见居民的[公开公告](../../crates/protocol/src/community/notice.rs) 有等待、已发布、已接取三态，核心校验并保存在 `Online::notices()`。R7 只通过对话和追踪显示相关结果，没有玩家发单按钮、独立公告板、商队动画或完整库存台账界面。

## 工业从建造到结算

1. **建造和拆除**　选设备看预览、碰撞和接口，R 切轴向或姿态，B 调罐径 2–6、高 3–12 和容量，塔看冻结设计。右键按选格、背包修订和视角放置，左键按目标 ID 和修订拆空机。核对模型、管架同格承托、接头、泵箭头、六面电缆和实际占位。P 开两点铺管，右键请求起点，确认标记后预览直管、弯头和用量，再右键提交。起点保留 32 米，终点 4.5 米，最多 32 新段。换格、Esc、失焦取消草稿，迟到回执不复活旧路线。两端检查整批成功只扣一次，冲突不留半条管。
2. **生存供电供水**　沿 [双罐路线](../../README.md#生存供电与双罐净水) 制作并连接发电机、电缆、取水机、两罐、泵阀和净水器。E 选燃料格装一件，启停并观察燃料、实际供电、流量、液位、成品和故障。「未测」不能当零，断缆停产、复接恢复。每份净水用 0.5 L 和 300 J，领取 1–64 份整批入包。停机弃燃料、排空原水须二次确认精确余量，无返还。重验旧计划的瞄准、设备、背包和 60 秒期限。收面板撤销未发计划，已发请求仍等本人结果，被新回执越过显示结果不明，不自动再发。
3. **沙盒过程**　用 /industry kit、fill、drain、charge、heat 验证常压水、密闭罐和正丁烷/正戊烷。E 开仪表，改泵启停与反向、阀开度、关闭/手动/目标温度控制、单元运行许可。按[检查页](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/industry_view.gd) 等设备修订变化且目标字段吻合，超过 2 秒未变要提示未确认，值冲突要提示他人更新。回读生效值与压力、温度、相态、流量、热负荷，旧草稿不能覆盖新修订。双流换热不串料，再沸器持液、冷凝器允许部分冷凝、三通限单入双出液体。核对停组仍保库存，注排、外热、泵功和交换账在服务端平衡。沙盒用测试动力，生存禁用工业测试指令。
4. **设计与接管**　J 打开二元稳态设计，改 2–12 板、进料、固定压力等，提交、看进度、取消再算。核对逐板温度、组成、流量、残差、产品和冷热负荷，改参标旧图，关闭后旧结果不能覆盖新请求。按 [设计文件](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/src/distillation_view.gd) 保存 schema 1、直径、热物性修订和 spec，临时文件替换，导入拒绝超过 65536 字节或坏结构，失败保留原稿或原文件。结构合法即可「用于建造」，塔高为板数加二。E 对换热单元、三口塔外部三罐、五口塔冷凝回流再沸接管分别请求检查，只接纳对应主机和请求的报告。报告、设计求解不消耗世界物料，不证明实际运行。含塔管组暂停，连续蒸馏未实现。

## 死亡、退出和停服重开

- **身后台账**　沙盒自动复活保包。生存死亡立即停输入、撤销私人操作，死因、时刻、位置和末次生存状态仅本人可见。驾驶者死亡由[服务端](../../crates/server/src/voxel/survival/driver_death.rs) 停车解绑，死位保留，公开包优先用下车点，无出口留在原位。[居民台账](../../crates/server/src/voxel/survivors/roster/ledger.rs) 先结到期再结该代剩余承诺，恰逢截止、重试或重开不能再扣声望。背包只转移一次，空包不生成。任何人 2 米内无遮挡按 G 优先收遗物，限可容纳数量，余物保留，核对工具 UUID 和耐久。重连仍须主动创建下一代，同 UUID 世代加一，出生朝向、物资、技能、职业、派系和请求状态按新代刷新，旧按钮无效，世界不重置。
- **离开**　连接中取消、断网、回首页、关窗都要停止接受旧工作。清地形与回退池、实体和地面批次、菜单之外的面板、票据、动作、插值、环境声和缓存。异常断开回首页保留原因，不自动重发。主动返回或退出显示忙碌并继续 tick，等 `local_running` 和 `shutdown_pending` 均为假。单人等 Finished，保存失败留在首页提示，不能静默退出。加载、网络、保存和回收不得阻塞主循环。
- **重读**　服务端无人时暂停。独立服正常停服等最终保存后，用同套 `DNG3D001` 清单及 chunks、players、entities、industry、frontier 归档重开。对照 [v29 兼容规则](../../README.md#存档与备份)、[停车快照](../../crates/server/src/voxel/fleet/snapshot.rs)、[车辆能耗](../../crates/server/src/frontier_data/energy.rs) 和[居民快照](../../crates/server/src/voxel/survivors/roster/snapshot.rs)。逐项比对地形、容器、遗物、背包格和实例、代次、车 ID/姿态/装配/货箱、车辆燃料余额（累计装入减行驶消耗和弃置量）、居民库存/委托/声望、工业控制和物料能量。车辆重开无人静止。连接号、驾驶绑定、面板、回执、进行中制作、设计报告和背包会话修订不作持久事实。旧档只用副本验证备份升级，坏档拒绝加载，不另建覆盖。

## 原生实窗如何判定

所有路径用隔离目录、独立端口和当次证书，分离两人的身份、设置、设计和存档。按 [survival_drive.gd](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/tests/survival_drive.gd) 的做法，初始化后复核窗口不可聚焦（旧用例等 5 帧），仅注入应用内虚拟输入，分开模拟逻辑焦点和捕获，断言从未取得、隐藏或移动桌面指针。覆盖首击、失焦、重新点击、缩放、最小化恢复和关窗。分别保留两端窗口图、请求号和回执、权威状态、退出日志及停服重读差异。无头结果不能证明窗口、画面或听感。

下列是 **R7 历史证据**，路径相对交接机 `exa-r7-frontier/target/`，各目录以 `report.md` 为索引。按同一玩家动作和结果复验，帧时、ACK 数值及截图仅作当次记录。

| 可重走的路径 | R7 已验证及原生应核对的关键结果 |
| --- | --- |
| 默认种子 12345 新生存 → 采松木、挖石块和铁矿、开通道 → 制板、锤、车架、双轴、座 → V 装配驾驶 | `r7-final-acceptance/drive-final.engine.log` 和 `drive-final/`。源码 Forward+ 与独立服，8 次制作、6 笔车辆成功回执，石锤耐久 31，脚踏前进 1.245 米，驾驶员与角色位置一致。矿脉位置事先已知。 |
| [双端驾驶与委托](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/tests/frontier.gd) → [维修交易与翻页](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot/tests/workshop.gd) | `r7-godot-validation/gfx4/`、`r7-godot-vehicle-ui-validation/gfx2/` 为夹具图形对照。旁观无重影，缺料拒绝，交两份水后声望加一，另测 3 木板换 1 绷带、17 项翻成 16+1、另一人 0 项、带油拒拆和货箱存取。最终 `frontier.log`、`workshop-live.log` 是无头复跑。 |
| [分页中断与重连](../../crates/client/tests/frontier_ground.rs) → 大批显示 → 单击 G 跨阈值 | `r7-v37-integration-validation/` 验十万行整批发布及断流隔离，`r7-ground-budget-validation/` 验同类批绘和释放。`r7-final-acceptance/final-mixed.engine.log`、`final-edge.engine.log` 和 `authority.log` 验两套独立样本。1026→1025 从 4 批变 3 批，1025→1024 从 4 批切逐件。重连和停服复读均仅移除 ID 1，绷带 2→3。 |
| 打包后分别联独立服，再断开退出 | `r7-final-acceptance/play-debug/`、`play-release/` 只验登录、392 段、1026 件 4 批和退出，远景完整根均 0/81，未在包内拾取。 |

**仍需原生实窗验收**　启动两个独立客户端进程连同一独立服。由 [多人用例](../../crates/client/tests/multiplayer.rs) 延伸到实际界面，互看移动纠正、聊天、近战、丧尸攻击、拾取、编辑和死亡继任。双方依据同一份旧快照争最后一件箱货、同一车座或货格、同一委托、最后一批水。逐案确认只有一次成功入账，另一端拒绝或目标失效，公有状态收敛、私有状态隔离。断线后同身份重连，再正常停服重开复核上述台账。单人另验进入中取消、保存失败和再次进入，排查旧任务、资源及锁残留。

历史同进程双场景不能替代双进程实窗竞争。真人键鼠、系统焦点与 DPI、音频听感、自然寻找居民与动力机、长途驾驶、完整远景、弱网、十万件异构持续拾取和发布包性能均不能从这些专项推出。
