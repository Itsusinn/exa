# exa 原生客户端运行核心

本包提供原生游戏控制器和会话接口。[原生桌面程序](../native-desktop/README.md)已接入控制器和 wgpu 地形绘制，通过 `just client` 启动。

## 窗口接入

设置文件读取、解析和保存的错误诊断使用英文，并保留文件路径。菜单保存失败时用 `settings::save_feedback` 生成玩家提示。若文件在别处被修改，提示重新打开设置，并保留磁盘上的修改。

从 `Startup::from_process()` 读取启动参数，正式桌面用 [`Controller::open_with_launcher(&start, mode, exa_local_server::start)`](src/controller/startup.rs) 得到控制器和设置文件。[单人服](../local-server/src/lib.rs)在选定世界后才启动，保存结束前不能切换世界。仅需远程联机或离线漫游时使用 `Controller::open(&start, mode)`，此时请求单人会返回中文提示。默认首页不启动服务器。菜单选择世界或重连调用 `start`，单人和多人首次进入前需在菜单及背景完成两次绘制时各调用一次 `menu_presented`。离线漫游直接使用 `--yaw`，在线就绪后采用服务器给出的朝向。更改视野或灵敏度后调用 `apply_settings`，确认保存时再调用设置文件的 `save`。读取、连接和保存失败要向玩家展示原因。

- 按顺序调用 `focus`、`event` 和 `set_ui`。即使界面已消费按键，也传入释放事件。每次先处理返回的 `Effects` 再分发下一事件。窗口按请求号执行 `Cursor` 并用 `capture_result` 回报，丢失捕获调用 `release`。回放使用 `input::Mode::Virtual`，`--capture` 强制虚拟模式，两者都不请求桌面光标。
- 左击画面开始控制，第二次左击采掘，右击放置。切换窗口或打开菜单后需重新点击。每显示帧仅调用一次 `Controller::tick`，传入秒数。控制器把按键、即时朝向和 F/G 边沿交给内部 `Host`。用 `camera()` 取得插值眼位、弧度朝向和角度制视野。
- 采掘、放置、快捷格选择、设备姿态和两点铺管由控制器直接处理。`cancel_route` 只通知界面清除提示，不用再发取消。其余操作见 `Effects::intent`，按当时的作用域和视角交给对应模块。确认面板实际打开后才同步 `Ui`。例如聊天框收到 `SubmitChat` 时用 `dispatch(intent.scope, Command::Chat(text))` 提交草稿，死亡页用显示时的作用域提交 `Command::NewCharacter`。提交结果仅表示本地处理情况，后续权威快照、回执和错误才是操作结果。这里尚未实现面板、截图或操作系统窗口。
- 在 `tick` 后调用一次 `Controller::take_gesture()`，为第一人称动作取走本帧最后一个意图。挖掘和放置取自方块编辑命令，近战和拾取取自世界输入，同时按下 F 和 G 时优先拾取。首击捕获、释放控制、离线漫游都不发动作。此信号不能用于确认命中、扣料或入包。

- 同一帧用 `Controller::take_feedback()` 取走[动作反馈](src/controller/feedback.rs)。只在人物存活且控制视角时观察。客户端没有方块编辑回执，反馈是保守的显示判断。只认原目标或点击时为空的六邻格之一，要求背包修订恰增一、物品数量变动一件及方块变化匹配。区块和背包可先后到达。本人拾取须在两米内最多 16 个候选中同时满足原 ID 消失、入包和对应本人日志增加，且只匹配一件。连击会把无法区分结果的时段延至末次操作后 850 毫秒。丢失区块覆盖、换人、断线、失焦、位置跳变、报错或超时会丢弃本次观察。
- [单元测试](src/controller/feedback/tests.rs)覆盖负坐标、乱序、拒绝、丢块重载、多个目标、受伤和失效边界。实际单人拾取、拒绝和连续操作的离屏检查见[渲染器说明](../native-renderer/README.md#动作粒子)。

## 物品、容器与生存

以下操作已接入原生控制器和会话。窗口已转发部分生存快捷键，面板操作仍待接入和实窗验收。

- Tab 打开背包。9 个快捷格和 27 个背包格保留空位。左键选一叠再点击目标格，也可拖放。右键取半叠，奇数向上取整，已有选择时右键放一个。Shift 点击在快捷栏与背包间快移，开箱时改为存取。方向键选格，Enter、空格和 Shift+Enter 对应上述三种点击，Esc 先取消选择。
- E 先检查设备，再打开瞄准的箱子或储物家具。存入由服务端合并，取出可指定随身格。箱内大叠每次最多取一组随身上限。失焦、离开箱子页、失去访问或切换角色会清掉选择和访问。
- 生存时 U 使用当前快捷格，H 瞄水饮用或瞄草地、树叶采果，K 在出生区领补给，Z 开始或结束短休。Tab 后按 B 查看六处伤势，方向键选择部位，Enter 用第一格可用绷带包扎或取消正在进行的包扎。

### 面板接入

1. 用 `Controller::inventory()` 借阅本帧。通过 `player()`、`storage()`、`selected()` 和 `load()` 读取格子、快捷格及负重。未知名称保留原文，未测重量和体积为 `None`。工具实例和耐久在 `Stack.entry.instance`，`worn()` 提示剩余 20% 及以下。`body().needs` 提供伤势、体温、庇护、食水、疲劳、倒计时及本人反馈。
2. 面板打开或切换后同步 `set_ui`。键盘事件若有 `intent.inventory`，只处理一次。对 `Shortcut::Submit(action)` 调用 `dispatch(intent.scope, Command::Inventory(action))`，继续处理返回的光标与提交结果。`Inspect` 留给工业面板，连同当时视角和作用域保留设备 ID 与修订。`Unavailable` 表示当前无可提交动作。快捷格选择仍由控制器直接提交。
3. 鼠标按钮在绘制时绑定 `click`、`use_stack` 或 `treat` 等生成的动作和当时的 `scope()`。拖动时保存来源 `drag`，松开用 `drop_on` 校验。键盘焦点见 `cursor()`，选择见 `held()`。失效后刷新界面，勿按原格号重新生成并重发。
4. 按 `chest()` 从 `Waiting` 切换到 `Open`，只有新发布且坐标匹配的快照可展示。超过 3 秒仍未匹配、已开箱后丢失或坐标改变都会关闭。等待和已开箱分别使用 `RequestingChest`、`Chest`，关闭按钮提交显示时的 `close()`。只把 `dispatch` 成功视作本地处理。存取需核对后续双方修订、格子和 `error()`，生存操作看 `needs.request_id`、`feedback` 和实际状态变化。

隔离回归运行 `cargo +stable test --locked --jobs 2 -p exa-native-client --test inventory -- --test-threads=1 --nocapture`。使用虚拟输入和真实单人 TLS QUIC，核对采果、饮用、补给、短休、分叠、失焦、切页、开箱存取以及同身份重开。包扎、死亡切换与设备优先级另由模型测试覆盖。

## 渲染视图

每次控制器变更后可调用 `Controller::render()`，借用一个只读 `render::View`。它按 `Source { generation, connection, player, life }` 绑定角色、地面和设备投影，来源失效或地面基线尚未完整时返回空的对应投影。渲染器只接收这个视图，不读取网络状态、私有回执或整份 `Client3d`。`Actors` 保留步行者、居民、车辆和本地预测姿态，`Ground` 保留地面戳、遗物和物品注册表，`Facility` 只暴露设备表及三个修订号。

远景网格由 `TerrainMesh` 分开保存 `solid` 与 `water` 顶点。两类顶点共享同一张票据和预算，材质分类在远景生成时确定，上传和离线回放不再按 RGB 或图案猜测水面。

## 会话与关停

控制器中的 `Host` 沿用现有 UUID 路径规则。隔离测试可在首次菜单绘制前指定身份路径。单人通过回环 TLS QUIC 登录，已有存档的模式优先。离线漫游只演示移动与碰撞。

- [帧输入](src/input.rs)沿用 `FrameInput` 名称，直接导出共享的 [`PlayerInput`](../model/src/player.rs)。控制器将它和采样时的 `Frame.scope` 一起交给宿主，攻击和拾取只传按下边沿。失焦或打开面板时立即清空按键和未进入固定步的动作，保持中性输入。
- 用 `frame()` 借阅本帧。相机按 `render_position` 和[模拟层视点](../simulation/src/targeting.rs)计算眼睛位置，朝向取 `rotation`。预测身体见 `world.body`，在线权威身体见 `world.authoritative_body()`。首次就绪或复活按出生朝向和 `world.inventory.selected` 初始化。地面物品借用 `world.ground_items()`，同一来源以 `ground_changed_at()` 判断变化。
- [命令分发](src/controller/commands.rs)使用按钮绘制时的作用域。快捷键操作和不可用提示取自同一次背包查询。车辆、居民和追踪操作统一交给下文的 `Frontier`，由它保留当时的来源和原始意图，并独占读取 `Controller::take_frontier_events`。角色或会话失效时丢弃旧界面。
- 取消或返回首页用 `disconnect`，换世界可直接 `start`，关窗用 `request_exit`。在 `Stopping` 继续逐帧轮询，等到 `Exited` 再退出进程。若保存失败会返回 `Home`，显示 `status` 并等待玩家再次选择。

从仓库根运行 `cargo +stable test --locked --jobs 2 -p exa-native-client --all-features -- --test-threads=1`。测试使用独立的临时世界、身份、证书和 IPv4 回环随机端口，仅验证运行逻辑与网络。测试中的绘制回执和鼠标事件均由用例注入，未验证实窗和 GPU。

## 车辆、居民与委托追踪

生存模式下，控制视角时按 V。瞄准平地可按背包来源格放置车架，瞄准车辆可检查、上车或维护。货箱九格保留空位，可存取一件或整叠。弃油会清空整车燃料，请核对车辆和余额后再次确认。驾驶时先停稳再下车。瞄准居民可交谈、交易、接取或交付委托。无需瞄准也能看两派声望、刷新首页和翻页。V 或 Esc 收起面板，左击恢复视角。原生操作模型已接入，桌面控件、驾驶画面和实窗交互另验。

窗口为每个控制器保留一个 `frontier::Frontier::default()` 实例，以下记作 `v`。

1. 每帧处理完 `game.tick` 的效果后调用 `v.observe(&mut game)`，随即调用一次 `let events = v.take_events()`。逐一处理 `events.vehicle`、`events.resident` 和 `events.page`，三者可在同一帧完成。即使面板已收起或本帧跳过绘制也要执行这一步，未读取的回执会阻止该路再次提交。HUD 从 `v.feedback()` 读取各路最近状态，从 `frontier::hint(&game.frame())` 读取准星目标。
2. 收到 `Open(Panel::Frontier)`，先同步 `game.set_ui`，再按 `v.panel(&game.frame())` 绘制。用 `subject`、`tab` 和 `description` 展示当前对象，`actions` 与 `pages` 分组。用 `scores`、`tracking` 或已排好的 `summary` 展示声望和委托。若返回 `None`，关闭本地界面。
3. 每个按钮保存显示时的 `button.ticket`，样式判断用 `button.action()`。点击时只调用一次 `v.press(&mut game, ticket)`，立即处理返回的 `Effects`。本地切页无提交，过期或未发送时提示重选，入队后等相应回执。换座等待期间继续 tick，不补发移动。不要用文案、当前目标或新游标重建旧操作。
4. V、Esc、失焦或离页时调用 `v.close()`、丢弃按钮并同步新的 `Ui`，继续每帧观察和取回执。只有点击「结束检查」或「结束对话」才向服务端发送关闭请求。

在本树 `target` 下为 `EXA_HOST_TEST_DIR` 指定全新目录，独占回环时运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-client --all-features --lib frontier::tests::online::survival_tracking_reconnect -- --exact --ignored --test-threads=1 --nocapture`。此项用虚拟输入检查单人生存 TLS QUIC 首帧、收起后首页回执、重连和旧票据。车辆与居民的其他操作由模型测试覆盖，真实车辆装拆、居民交换及双端争用仍需专门场景。

## 随身制作与职业

生存模式下，Tab 打开背包后按 C 切换到制作页。可选择木匠、医护员或机械师，每代一次，也可以先练习。制作只使用随身物品，拆解和修理要选定具体格子。先准备，再核对材料、工具磨损、技能与耗时，确认后开始。收起页面仍继续计时，重新打开可以取消。移动、离地、攻击或受伤会打断行动，只有完成时才结算物品和经验。原生控制器已支持这些操作，桌面面板与 HUD 绘制仍待接入和实窗验收。

1. 打开页面时同步 `Panel::Craft`。用 `Controller::craft_state()` 读取本人的职业、技能和行动。选择职业时先提示本代不能更换，确认后提交对应的 `skills[i].select`。按钮均保存绘制时的 `scope` 和 `Action`，经 `dispatch(scope, Command::Craft(action))` 提交。若返回 `Stale`，刷新并让玩家重选。
2. 需要配方时读取 `craft_catalog()`。物品名称用 `frame().world.item_label`。目录按预检输入缓存，倒计时变化不会重新预检。普通制作使用行内 `prepare`，修理或拆解使用 `targets` 中对应格的 `prepare`，不可用时显示整行或该格原因。准备仅生成本地 `selection`。用它的 `start` 确认，用 `clear` 撤销。离页或失焦会撤销未提交的选择。
3. HUD 只需读取 `craft_state()`。`pending_id` 表示等待回执，`owner.active` 给出服务端进度，按每秒 30 步显示。`cancel` 可取消已排队或进行中的制作。按 `owner.result.request_id` 和 `event` 一起识别反馈，开工和完成会复用同一个编号。最新事件可能是较早行动的结果，勿用最高已处理编号代替。

给 `EXA_HOST_TEST_DIR` 指定本树 `target` 下的全新目录，运行 `cargo +stable test --locked --jobs 2 -p exa-native-client --lib host::crafting -- --test-threads=1 --nocapture`。隔离单人 IPv4 TLS QUIC 回归从新档采集松木和石块，选择木匠，核对取消、攻击打断、制板、制锤、做椅子、重开后按格拆解。修理使用真实登录目录和临时客户端槽位验证预检与旧票据拒绝，未验证服务端成功修理。双人争料、继任和实窗交互见[原生验收矩阵](../../docs/r10/test-matrix.md)。

## 设备建拆与两点铺管

沙盒输入 `/industry kit` 领取设备。选中设备后按 R 切换姿态，右键建造，左键拆空设备。选中管道按 P 进入铺管模式，右键选空闲接口，等服务端确认起点，再瞄准另一接口右键提交。选定起点后，离它超过 32 米会取消路线。选择终点时，眼睛到接口的距离不得超过 4.5 米。每次最多新铺 32 段。铺管时左键不采掘。Esc、P、切格、失焦或打开面板会撤销草稿，服务端已经铺好的管段会保留。

- 通过 `Controller::industry()` 读取当下的 `Build`。选格等待权威同步、死亡、换座等待和离线时返回 `None`。同批事件逐个处理，`Ui::route_active` 不会覆盖工具状态。换格未入队时返回 `CommandError::Unavailable`，滚轮和 U 键仍使用上次成功入队的格或权威选格，可重新选格。
- 打开 B 页并同步 `Panel::Build` 后，用 `tank` 和 `industry::capacity_m3` 查看尺寸与有效容量。用 `set_tank` 或 `use_column` 生成显示时的操作，提交给 `Controller::apply_build`。J 页也可应用结构合法的塔设计，工艺结果需另验。取消只丢弃页面草稿。
- 预览读取 `preview.device`、`blocked` 和 `wire_faces`，按 `industry::equipment_ports` 画接口。实物来自 `frame.world.terrain.equipment`，几何缓存核对会话和 `geometry_revision`。仪表从 `target` 借用设备、储量和读数，E 键的 `Shortcut::Inspect` 须核对设备 ID 与修订。
- 路线从 `route` 取两端、接头、拐弯、用量与库存。用 `revision` 更新管段，单独刷新端点和提示。等待 `pending` 时不重复提交。`receipt` 保留最近结束的请求编号、操作、保留起点和提示。Session 内部消费原始回执阶段，界面应回读管段位置、接头和库存变化确认结果，不能仅按提示或请求结束判定成功。

本包提供建拆和铺管的控制逻辑。规格页、预览绘制和实窗交互待单独验收。将 `EXA_HOST_TEST_DIR` 设为本树 `target` 下新建的空目录，再运行虚拟输入沙盒回环。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-native-client --lib host::industry::tests::online::sandbox_build_remove_and_pipe_route -- --exact --ignored --test-threads=1 --nocapture
```

## E 检查设备

瞄准设备按 E，可查看编号、端口、运行状态和当前设置。泵可启停和反转，阀门开度为 0–100%。热控可关闭、手动调节负荷比例或指定 250–600 K 的目标温度。目标分别为换热器 A 侧出口、冷凝器工艺出口和再沸器持液温度。冷凝器、再沸器和三通另有单元运行许可。查看接管时，换热器检查四条线路，三口塔检查外部三罐，五口塔检查九条工艺线路。结构完整也不能证明工艺可行，塔体仍未运行。

原生控制器已提供下列接口，检查页绘制和桌面接线另行验收。

- 收到 `Interact` 且 `intent.inventory` 为 `Shortcut::Inspect`，立即调用 `Controller::open_inspection(&intent)`。成功时控制器已进入 `Panel::Inspection`，窗口同步页面并处理返回的光标和铺管效果。失败时保持原页。箱子继续使用物品接口。关闭或切页调用 `set_ui`，失焦、移开瞄准、死亡或断开后丢弃旧控件，处理 `Close` 并核对 `inspection()` 是否仍存在。
- 供电供水从 `Controller::inspection_target()` 或 `Host::inspection_target(view)` 取 `Target { id, revision, scope }`，单独校验并跟踪本人请求。检查页用 `inspection()` 借阅当前设备。用 `device` 读生效配置、物料和内能，用 `ports()` 读几何接口及流道，用 `instruments()` 读实测值。保留故障原文，缺值显示「未测」，双流道分开显示，读数可在设备修订不变时刷新。
- 绘制时从该页生成 `toggle_pump()`、`reverse_pump()`、`valve(0.25)`、`toggle_unit()` 等操作。按钮不可用时返回 `None`。点击后将原票据交给 `apply_inspection(action)` 一次。按 `feedback` 区分已发送、权威修订增加且目标字段吻合、值冲突和超过两秒仍未确认。吻合不能证明操作者身份。冲突或超时请核对当前值，客户端不会自动重发。
- `edit_thermal(settings)` 只更新本地草稿，下一次取页后用 `apply_thermal()` 提交。单元许可变化获确认且热控值未变时，当前草稿随修订更新。其他操作导致版本过期时保留草稿供比对，需点 `reload_thermal()` 重新读取。
- `check_assembly()` 单独提交，等待两秒后可重查。只展示 `assembly` 给出的当前主机报告，检查 `Invalidated` 和报告中的 `Stale`、`Rejected`。关页即清理报告，重开需重新请求。

将 `EXA_HOST_TEST_DIR` 设为本树 `target` 下新建的空目录，运行虚拟输入的单人沙盒回环。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-native-client --lib host::inspection::tests::online::sandbox_inspect_pump_and_check_assembly -- --exact --ignored --test-threads=1 --nocapture
```

## 生存供电与供水

按[双罐净水图](../../README.md#生存供电与双罐净水)接好设备。瞄准发电机按 E，选择随身燃料格，一次装一件。分别启动发电机、取水机和净水器。开启只表示允许运行，实际供电和故障看服务端状态。罐表显示净流入和液量，「未测」不能当作零。每份饮用水消耗 0.5 升原水和 300 焦耳，可整批领取 1–64 份，缺货或背包装不下时一份也不取。

**弃置燃料和排空原水都会损失全部余量。** 弃置前先停发电机。核对设备编号和损耗后再次确认，燃料不返还，排水也不会获得饮用水。确认在 60 秒后失效，移开瞄准、失焦、关页或更换角色也会撤销未发送的操作。

原生控制器已接入操作模型。桌面绘制、真实双端争用和停服核账另验。

1. 建造预览先短借 `Controller::utility_preview_hints()`，再取 `industry()` 的预览、接触面和阻挡原因。近区接线推断只作提示，不能据此允许放置或认定供电成功。
2. 按 E 后沿用 `open_inspection`。每帧先取 `utility_panel()`，再借用 `inspection()`。只合并同一 `target` 的信息，设备 ID、修订和作用域都要匹配。用 `meters.stock` 读燃料毫焦或成品份数，`wire_faces` 按 −X、+X、−Y、+Y、−Z、+Z 显示接触面，`instruments` 区分状态和实测值。泵阀仍用检查页操作，电缆只读，沙盒保留测试动力。
3. 绘制时保存 `controls` 给出的 `toggle()`、`load(slot)`、`collect(n)` 或 `review_loss()` 原动作。燃料格取自 `fuels()`，从 0 开始。一次点击只调用一次 `apply_utility(action)`，再同步页面和焦点。损耗首次点击后只显示 `confirmation` 的摘要、精确余量和独立的取消与确认按钮，不能从读数重建操作。保留 `error` 的具体拒绝原因。
4. 收页用 `set_ui`，失焦立即通知 `focus(false)`。已入队操作继续由 `utility_status()` 跟踪。等待时禁用其他供水供电操作。只将 `Finished` 的本人请求号、设备编号和结果一起展示。`Superseded` 表示结果不明，请核对库存和背包，不自动重发。

离线 CPU 检查运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-client --lib host::utility:: -- --test-threads=1`。单人回环另用下列两步，串行独占本树的 `target`，每次从第一步开始，失败也保留原目录。

1. 运行 `cargo +stable test --offline --locked --jobs 2 -p exa-client --test multiplayer utility::utility_bridge_fixture -- --exact --ignored --test-threads=1 --nocapture`。确认只通过一项，把本次输出的 `UTILITY_FIXTURE` 小写 UUID 赋给 `EXA_UTILITY_FIXTURE`。将 `EXA_HOST_TEST_DIR` 设为本仓库下尚不存在的 `target/m8i1-host-<同一 UUID>` 的绝对路径。
2. 运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-client --lib host::utility::tests::online::survival_utility_tickets -- --exact --ignored --test-threads=1 --nocapture`。测试在 `target/r6-d2-validation/quic/<同一 UUID>` 独占创建 `started`，使用夹具身份和存档，经虚拟输入、检查页与单人 TLS QUIC 收取回执。

净水器缺电时不耗燃料。接通后，3.25 升原水产出六份，余下 0.25 升，燃料从 240,000,000 降到 238,200,000 毫焦。原水变化后需要重新确认排空。测试领取三份、停机、弃置余燃料，检查关页和实际等待 60 秒后的旧确认均失效，再确认排空、退出并重开核对库存。夹具只有一台发电机、一段电缆、一台净水器和一个罐，未覆盖灯具、实窗、切换玩家或双端争用。

## J 蒸馏设计与 B 页导入

原生控制器已提供操作模型，桌面界面另行接入。进入世界后用 J 设计正丁烷和正戊烷的稳态分离。理想板自上而下编号，最后一行是再沸器。改工艺参数后图表保留上次结果，塔径只影响建造。关页或失焦会取消计算，同次登录重开保留草稿，退出世界后清空。

保存、导入和「用于建造」都取当前结构。即使没有收敛报告，也可以冻结合法设计，持塔按 B 查看。塔高等于板数加二。设计计算不消耗世界物料，也不能让含塔管组连续运行。

- 将 J 事件的原始意图传给 `Controller::open_design`，立即处理返回的 `Effects`。用 `design()` 读取草稿和报告，绘制时保存 `edit`、`calculate`、`cancel` 或 `use_column` 生成的操作，交给 `apply_design` 一次。关闭时用 `set_ui`，失焦通知 `focus(false)`。
- `submitted` 固定提交时的参数，`report.result` 提供逐级温度、气液组成、流量、产品、冷热负荷和残差。用 `outdated` 标记旧图，失败时保留诊断。取消待发期间等会话重试入队，再允许重新计算。
- 文件操作执行前重验画面作用域、`Design::revision()`、输入内容和 `Paths.column_design`。J 页用 `Design::file(paths)` 冻结路径和草稿，在后台调用 `DesignFile::save` 或 `DesignFile::import`。回到原页且编辑内容未变时，才将导入返回的原操作交给 `apply_design`。B 页单独用 `design::read`、`Build::use_column` 和 `apply_build`。
- 设计文件使用 schema 1 和 65,536 字节上限，文件压力为 Pa，界面显示 kPa。原生端保存后重读保留各浮点参数的精度。读取失败保留草稿，保存失败保留原件。

离线检查用 `cargo +stable test --offline --locked --jobs 2 -p exa-native-client --lib host::design:: -- --test-threads=1`。真实单人回环须给 `EXA_HOST_TEST_DIR` 指定全新隔离目录，单独运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-client --all-features --lib host::design::tests::online::sandbox_design_cancel_recalculate_and_build -- --exact --ignored --test-threads=1 --nocapture`。

## 昼夜、天气与声音

运行核心已接通环境数据和软件混音。[桌面程序](../native-desktop/README.md)共用同一帧的环境数据驱动[天气绘制](../../docs/r10/native-weather.md)与声音。离线漫游固定在 08:00，联机跟随服务端时钟。每六个游戏小时有一轮晴雨，周围雪和冰的覆盖率达到 18% 时下雪。屋顶与树冠遮挡降水，雨停后地面逐渐变干。天气只影响表现。

世界音量控制风、水、树冠、雨、鸟鸣和脚步，界面提示音有独立开关。失焦停声，死亡页保留环境声。当前渲染器尚未实现体积雾。

诊断时可用 `Mixer::footstep(id)` 单独查看指定丧尸的脚步。`None` 表示未跟踪，`Quiet` 表示当前没有播放脚步。`Heavy` 和 `Scuff` 返回该声部接下来 256 帧双声道 PCM 的绝对峰值。采样在声部副本上执行，保留实际播放位置。设备端的响度和听感需另验。

使用 `weather::Replay` 对已发布的世界指定相机与显示时刻。回放单独持有缓存，请使用独立的混音器。时间以当天零点起的秒数传入，可跨日。它沿用实时路径的地表查询、天光、降水与声音，不修改世界日历。用法见[河谷和遮挡测试](../native-renderer/src/gpu/horizon/climate.rs)。

### 每帧接入

1. 每个控制器保留一个 `weather::Driver::default()`。在音频回调外用 `audio::Mixer::bundled` 解码内嵌的 22 份音效，或用 `audio::Mixer::load` 读取完整外部音效目录。两条路径共用 WAV 校验及解码。在 `Controller::tick` 后调用一次 `driver.present(&game, options, delta_seconds, Some(&mut mixer))`，切换和断开期间也调用。无混音器时传 `None`。用 `weather::Options` 传当前设置、窗口焦点、菜单可见性和 GI 实际就绪状态。接口只读已发布世界和相机，不推进模拟。
2. 返回的 `Projection` 借用本帧 33×33 地表。按 `sample_revision` 更新高度图，从 `surface.origin` 开始按 Z 行、X 列读取。每列必须有完整的 8 段近区数据，缺段记为 −1 并遮挡天空，远景不参与。小步移动和编辑合并到 125 毫秒，跨两格或垂直超过三格立即刷新。取 `weather`、`particles`、`weather_time` 和 `water_daylight` 驱动材质与粒子，取 `sky` 和可选的 `atmosphere` 驱动光照。返回 `None` 时清除旧高度图、降水和湿润，恢复 `Sky::default()`。
3. 同一次调用已按同一份天气、脚下材质、身体和相机更新混音器。丧尸按已发布的世界 tick 分页读取。之后可提交一次性 `cue` 并用 `mix` 生成双声道 PCM。失焦事件立即调用 `mixer.configure(false, 0., false)`，不等待下一帧。失焦、断开和换角色时还须丢弃设备队列中的旧声音。

在本树 `target` 下为 `EXA_HOST_TEST_DIR` 指定全新目录，独占回环时运行 `cargo +stable test --locked --jobs 2 -p exa-native-client --all-features --lib weather::tests::online::isolated_controller_clock_and_disconnect -- --exact --ignored --test-threads=1 --nocapture`。此项检查隔离单人服的 TLS QUIC 登录、跨秒同步、地表齐备、软件混音和退出停声。实窗画面和设备听感需另验。

## 实时地形

[地形帧](src/terrain.rs)的 `destination_ready()` 用于间接光初始化和世界截图。在线按[近区范围](../protocol/src/voxel/near.rs)检查脚下周围 7×7 列中位于世界内的部分，漫游检查固定 4×4 列。每列 8 段，允许空段，但整体必须有可绘制网格，近区无待处理任务。只有当目标、已上传网格和真实区块一致时，`section_cells(ticket)` 才返回该段的 4096 个方块，顺序从快到慢为 X、Z、Y。`near_sections()` 不含远景和卸载后暂留的网格。条件只服务于显示，不阻塞模拟或改变探索范围。

在线探索时，服务端下发近处最多 7×7 列，每列 8 段。整列上传后才遮住同位置的精细远景。移动时，旧近景最多暂留 3 秒，共用 96 段和 30 万展开顶点的上限。远景逐步覆盖 2048 米，加载期间可能看到粗层或缺口。远景只用于显示，不参与碰撞、交互和存档。离线漫游只有固定 4×4 列、128 段，不报告远景覆盖。

[近区网格任务](../client/src/presentation/near.rs)只读本段与相邻段。缺段时，目标集合中的等比例远景瓦片可提供遮蔽，不能提供可种植表面。植被向上最多探查九格树冠。设备占据的格子会阻挡相邻植被，[同步阶段](src/terrain/sync.rs)按新旧占位的对称差集重算相关段的锚点，保留原实体和水面网格。

窗口在每次 `Controller::tick` 后调用一次 [`update_terrain`](src/controller.rs)，断开后也调用以取回释放清单。直接驱动 `Host` 时同样适用。接口使用当前会话的中心、代次、远景 epoch 和修订，不推进模拟。[近远景上传](src/terrain/upload.rs)合计每帧最多尝试两次，第二次只在已用时间小于 2 ms 时尝试，远景最多一次。耗时较长的单次操作仍可能超过预算。

近区先取一次。若当前视图的 7×7 近区外有一圈精细瓦片待交接，第二个位置可供已就绪的远景结果使用，包括卡在单结果槽中、挡住外圈任务的其他瓦片。上传失败的外圈票据仍参与调度。没有待补外圈或暂留近景时，近区可连续上传两次。[双窗口实测](../../docs/r10/native-drops.md#保护圈与洞口)记录了加载过程中的取舍。

1. 回调接收 `Ticket` 与借用的 `Geometry`。近景保留逐面标签、水面及分组植被锚点。远景提供展开网格和实际步幅。空结果也要确认，清除原位置的旧几何。`Anchors` 只替换该票据的植被，成功时直接生效。
2. 只有资源已可供随后绘制使用才返回 `true`。延后、失败或取消时返回 `false` 并自行清理未接管的资源。成功提交不代表 GPU 已执行完毕。接口不接受异步补签。视图改变时，`cancelled` 撤销待交接数据，`retagged` 只重用两项修订都匹配的 CPU 网格。
3. 用 `changes.installed` 接管本帧确认的新票据，按 `visible()` 选择绘制资源，植被还需检查 `anchors_visible`。切换后只回收 `changes.released`，按图形队列完成情况安全销毁。隐藏的父层和 `unloaded` 中的临时回退可能仍有用途。
4. 设备重建前，渲染器先作废全部旧句柄、排队操作和延迟回调，清空自己的资源表，再调用 `terrain_device_lost()`。下一帧从仍驻留的会话数据重新生成网格。**票据只在同一设备生命周期内有效**，重建后可能出现相同票据值。

用 `near_current()`、`near_columns()`、`work` 和两个工作线程的错误字段观察进度。按需调用 `coverage()` 区分当前近景、精细守卫和完整覆盖。旧覆盖可维持画面，不能据此认定编辑已完成。只有 `Coverage::Full` 表示全部目标已就绪。测试中的 81 根、581 目标使用固定负坐标体积夹具和真实 CPU 网格。[隔离单人测试](src/terrain/tests/live.rs)另行检查 TLS QUIC 登录、392 段、重连及传送到世界角落后的 128 段，只要求部分远景交接。两者都不验证 GPU 或实窗。

## 失败后重连与存档保护

将 `EXA_HOST_TEST_DIR` 指向本树 `target` 下的全新隔离目录。独占本机回环，运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-client --test host_quic -- --test-threads=1`。测试保留自建世界和身份文件，不访问用户存档。

- 依次使用缺失证书、无效 DER 和另一台服务器的有效证书。每次失败都须回到首页，清空预测和私人来源。换回目标服务器证书后使用原身份登录，拒绝旧会话请求。
- 对测试生成的生存存档分别写入非 3D 标记、截断清单、尾随字节和错误工业归档标记。拒载后核所有文件的字节和修改时间，检查世界和身份两把锁可同时独占。恢复原件后以沙盒启动参数重进，核实际生存模式、原身份、工具和新来源。

## 双客户端弱网回环

设置 `EXA_HOST_TEST_DIR` 为本树 `target` 下新的隔离目录，串行运行以下命令。第一条是普通回归，第二条单独复现持续丢包，超时按失败记录。

```sh
cargo +stable test --offline --locked --jobs 2 -p exa-native-client --test host_quic -- --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-client --test host_quic impaired::sustained_loss_flight -- --ignored --exact --nocapture
```

同一进程启动两个原生 Host 和一个权威服。观察者直连，飞行者经仅绑定回环的 UDP 中转，两端使用本轮服务端证书。登录、相互可见和开启飞行后才注入故障。每个方向从第一个数据报开始每 13 个丢一个，其余至少延迟 55 毫秒。普通回归注入一秒，专项注入最长 120 秒，每个等待点限时 30 秒。数据报数随运行变化。

暂停转发并连续提交 16 步上升，核对第 17 步被拒时队列和预测身体均不变。恢复转发后等待权威确认及观察者位置一致，再按约 30 Hz 发送 24 步上升和 6 步悬停，逐条检查输入序号和内容，最终核对预测身体、权威身体及另一端看到的位置。解除故障后还要等两端各收齐 392 个近区段，飞行端远景块数量继续增加。该测试只覆盖模拟输入与真实 QUIC 回环，未覆盖双窗口、真实公网或性能目标。

调整发送节奏前的持续丢包未通过。Linux 记录位于 `target/linux-r10`。首轮 `pair-1798142018427044058` 超时时仍有 11 步待确认。`pair-1798142104594711183` 和 `pair-1798142164577397295` 均出现飞行端退回首页，观察者仍在线。末轮观察者最后看到飞行者位于 [34.5, 27.241991, 26.5]，飞行端等待期间最高确认序号仍为 0。服务端实时消息与远景共用发送流，实时队列无法整帧入队会移除慢端。这三轮未采集服务端队列。

独立诊断轮 `pair-diag-1798142222975277375` 的 `run.log` 和 `diagnostics.patch` 保留了服务端记录和临时插桩。第 78 刻，玩家 2 的实时队列可用槽为 0，整帧申请一个槽位失败。随后发送端退出，服务端本地关闭连接。观察端持续收到第 911 刻，最后看到飞行者高度为 27.241991。该轮确认了慢端移除路径，尚未分离远景、实时消息和重传各自的带宽占用。插桩已撤下，保留原队列上限和整帧入队规则。

### 地形发送节奏

服务端按连接限制地形载荷。初始可发一整列，每次成功写入世界快照后，按 Quinn 拥塞窗口除以往返时间估算每秒传输量，取三分之一分配给地形，再按 30 Hz 分摊。每次补 1 字节至 96 KiB，最多积累一列近区和 64 KiB 远景。待发近区列不足一整列时保留余额，远景块等之后重试。发送窗口限制为 128 KiB，减少突发拥塞前已经排在实时帧前面的数据量。保留默认拥塞控制、每刻快照、队列上限和慢端断开规则。对高延迟线路，完整地形加载可能更慢。估计值不保证实际吞吐，近区持续变化也可能使远景等待更久。

Linux 证据均在 `target/linux-r10`。基线 `pair-volume-1798142433189398562` 飞行端写第 31 帧前统计，含当帧在内的世界消息共 11037 字节，远景 1541434 字节，其余 922877 字节。Quinn 此时报告丢失 34848 字节，未单独测量重传量。仅改为实验性 BBR 的对照 `pair-volume-1798142473265014440` 通过一次，未采用。默认拥塞控制加地形限速的 `pair-1798142527088453649` 满队列恢复耗时 5.25 秒。再限制发送窗口后，`pair-repeat-1798142573181130939` 五轮均确认到 46，恢复耗时 0.86–1.46 秒，后续 30 步中仍有两轮达到 16 条待确认上限。

补齐恢复后地形断言的 `pacing-1798142649682192382` 中，普通回环 6 项通过，单列持续故障专项也通过。满队列恢复用时 1.09 秒，观察端推进 32 刻。解除故障后两端收齐近区，飞行端远景块从 21 增至 70。持续故障仅覆盖输入和收敛阶段，测试结束前主动解除，120 秒是注入时限。多人集成回归 34 项通过，另 5 项夹具或图形测试未执行。

### 两分钟持续丢包

复用[双客户端弱网回环](#双客户端弱网回环)的隔离环境，单独执行以下命令。仅运行短专项时，120 秒是上限，通常在确认第 46 步后就解除故障。此处从首次故障开始计满两分钟。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-native-client --test host_quic impaired::two_minute_flight -- --ignored --exact --test-threads=1 --nocapture
```

先做相同的满队列拒绝与恢复、上升和悬停检查。收到第 46 步确认后，按已入队步数每 30 步交替上升和下降。每次采样尝试提交一个固定步长，即使队列已满也继续采样。重复序号必须对应 16 条待确认输入，新序号必须连续且内容匹配，权威确认不得倒退。直连观察者看到的高度变化须超过两米。到时恢复正常链路，等最后一条输入被确认，核对预测身体、权威身体、观察者所见位置、双端近区和飞行端远景增长。

日志中的拒绝次数和最长确认间隔只统计交替飞行阶段，初始灌满队列和收尾等待另计。拒绝指该采样未进入预测队列，并非 QUIC 数据报丢失数。固定步长与真实采样频率分开，线程调度使实际采样率略低于 30 Hz。

Linux `target/linux-r10/endurance-1798143906252728675/network.log` 一轮注入 120.03 秒。首次 16 步确认耗时 2.23 秒，观察端推进 67 刻。交替飞行 3335 次采样中入队 2200 次、拒绝 1135 次（34.0%），待确认峰值 16，最长确认间隔约 1.23 秒。观察端记录的高度范围为 30.60–34.80 米。双端保持连接，最终确认序号 2246，位置一致。恢复后两端各有 392 段近区，飞行端远景块由 43 增至 44。单轮回环验证了连接和收敛，仍有明显输入停顿，未验证完整远景或公网体验。
