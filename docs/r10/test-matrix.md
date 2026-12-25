# R10 测试行为对照表

**正式迁移从 [R7 行为验收矩阵](#r7-行为验收矩阵) 开始。** 唯一正式客户端是[原生 Rust + wgpu 桌面程序](../../crates/native-desktop/README.md)。旧 Godot 工程和桥接已移除，历史断言仍按行为逐项对照，缺少等价证据的项目保持待验。下方 A1 至静态对账为 R6 历史，随后是 R10 实验及 F1 历史。这些计划、选型和通过数仅适用于各自基线。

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

## A1 静态盘点

基线为 `Itsusinn/exa-r6-industry` 的 `272f2f876c93a743db2b90626e43be11a85e5a2f`，协议 35、世界 v28、工业 v8。**本次只做静态盘点，未执行测试、构建、导出或图形验收。** 「现有」描述源码检查的条件，历史结果单列。目标列是 R10 后继测试计划，按职责描述，不指定新框架或新命令。现有测试全部保留。以后只有另获授权，且逐项验证行为等价或确认职责确已消失，才可退役。迁移时保留输入、失败反例、可观察结果和运行环境，不能用无头通过抵扣图形或人工验收。

## 使用方法

- [本地启动命令](../../AGENTS.md#本地启动命令)及[旧版回归与对照](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#旧版回归与对照)给出完整步骤。Windows，Godot 4.7.2，正式 [godot 工程](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/project.godot) 与本树匹配的 [GDExtension](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/exa.gdextension)。先关闭占用 DLL 的实例，`just build` 后导入。大型 Cargo 操作串行、`--jobs 2`，不用 WASM。使用 `target/` 下独立世界、证书、身份、设置与独立端口，按手册隔离用户目录，绝不复用真实存档。
- 下表的 **H** 表示无头检查，**G** 表示实际图形会话，按相应步骤使用 Forward+。小写配方名按 `just godot-` 加该名称执行，例如 `H smoke` 对应 `just godot-smoke`。工业表运行列标为 H／G 的配方分别用原名与追加 `-graphics` 的名称，只有小写配方名遵循此规则。远景三项共用 `just godot-distant`，顺序见下文。核对 [justfile](../../justfile) 与[启动器分派](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/scripts/godot.rs)，不能按任意脚本名推断有对应配方。
- 中文主题和 V 版号指向上述 `AGENTS.md`「旧版回归与对照」内的同名主题或对照说明。[界面](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#界面回归)、[生存双窗口](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#生存双窗口复测)、[制作](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/CRAFTING.md)、[供水](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/UTILITIES.md)有专门步骤。独立 H 入口按 `godot --headless --audio-driver Dummy --path godot --script res://tests/distant_incremental.gd` 这一形式替换文件名。G 入口依手册传参和准备夹具，不能只去掉 `--headless`。图形自动化只用虚拟输入，不锁定、移动或隐藏桌面鼠标。
- 核对退出码、无脚本错误和资源泄漏、对应终态或实际断言与产物。读回图像要核尺寸、机位、覆盖状态和像素条件。仅写 PNG 的场景须另做目视比较。计时、字节和截图数量均不代表测试项数。Dummy 只验软件混音。遇设备丢失或驱动错误保留日志和阶段记录，停止图形复跑。
- 每个脚本只在入口表登记一次。继承或预加载会共享方法，派生脚本可覆盖 `run`，不会自动覆盖基类全部断言。89 个同名 `.gd.uid` 是资源身份，跟随对应脚本保留，无独立测试。两个 Markdown 文件是操作手册。图集、站点 JSON、起点档和截图不属于这里的 180 个跟踪文件。

## Rust 与宿主边界

| 现有入口 | 保留行为 | R10 计划与证据边界 |
| --- | --- | --- |
| [工作区](../../Cargo.toml) 的 `just check`、`just test` | 格式、严格 Clippy、脚本检查与九个成员原生回归。保留 model 与 process 的设备、物性、物料及能量审计，simulation 的固定步长、碰撞、未知阻挡、射线和库存事务 | 继续用 Rust 权威结果核对画面与交互，重放不能另算一套玩法 |
| [协议](../../crates/protocol)与[编解码](../../crates/codec)，[预测](../../crates/client-core)及[会话](../../crates/client/src) | 消息版本与往返、帧和载荷拒绝、输入入队、确认、纠正与重放、断线取消和过期代次 | 保留原生反例，另核宿主插值、传送清空、失焦清输入 |
| [服务端](../../crates/server/src)及[配方集成](../../crates/server/tests) | 世界生成、区域流送、AI、战斗、生存、配方、工业调度、空服暂停、存盘与恢复。保留旧版迁移、完整备份、缺失或损坏拒载且不覆盖、UUID 与交换账目 | 继续停服后按清单用生产读档核事实。按[存档与备份](../../README.md#存档与备份)验证副本，截图不能代替 |
| [客户端集成](../../crates/client/tests) 与 `just test-multiplayer` | 保留 singleplayer、multiplayer、distant、industry、industry_units、distillation、column、column_loop。真实回环 QUIC 覆盖错误证书、旧协议、背压、同步与纠正、争用、私有回执、重连和重启 | 继续用[多人入口](../../crates/client/tests/multiplayer.rs)及其子模块对照宿主。网络改动单跑，已含于工作区的通过项不重复计 |
| [形式化入口与范围](../../verification/README.md) 的 `just verus`、`just vest` | 保留生产规格及 `--no-cheating`，涉及时间、归属、输入确认、调色板、铺管、提交、调度、存档头、网络帧和远景载荷 | 证明、原生执行与端到端证据分列。不能推出完整恢复、浮点守恒、供水业务、网络投递、线程调度或 GPU 上传正确 |
| [GameBridge](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot-extension/src/lib.rs)、[快照](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot-extension/src/snapshot.rs)、[设备](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot-extension/src/equipment.rs) | `just test` 覆盖 exa-godot，设备 1 项检查 UI ID 顺序。会话、输入、背包、制作、工业、蒸馏、供水和提示通过实际 DLL 与下表脚本联测 | 保留真实加载、主线程资源创建与退出、旧会话隔离，不能把所有桥接 API 算作独立 Rust 测试 |
| [terrain](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot-extension/src/terrain.rs) 6 项和 [near](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot-extension/src/terrain/near.rs) 4 项 | 远景索引展开、绕序、UV、标签及不透明默认、正负邻接编辑、水与固体拆分、河床与箱扣。近区合并请求、距离与有界性、空结果复用、邻域卸载／设备／换世界撤销、失败跨代重启 | 保留逐面属性和工作结果比对，新增计划以真实上传及回读验索引、背面、接缝和空段 |
| [vegetation](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot-extension/src/terrain/vegetation.rs) 5 项与 [weather](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot-extension/src/terrain/weather.rs) 2 项 | 锚点、树冠、岸边、未知遮挡、限额与遍历顺序、九区块地表参考及带符号编辑。合计 18 个桥接 crate 原生测试属性 | 保留与全量参考的对照，另验着色、风动、降水与遮蔽 |

## Godot 入口表

目标层按断言拆分。同一旧脚本可同时保留在多层，尤其是兼有数据显示、真实输入和服务端写入的场景。

| R10 目标层（计划） | 从下表提取的测试 | 仍须另验 |
| --- | --- | --- |
| Rust 原生与离线回放 | 用固定的快照、相机、地形变更和会话事件对照候选键、上传、可见集合、资源回收与几何属性。记录逐步差异和首次不一致帧 | 回放无法证明真实网络时序、窗口交互或像素正确 |
| 渲染与 GPU 回读 | 同机位、分辨率、时间、质量与覆盖状态下，核对网格、材质、光照、动画、天气、性能和销毁。无头夹具的断言与 GPU 图像分别留证 | 保留运动目视、实际硬件计时与多设备复测 |
| Godot 正式宿主与桥接 | 保留窗口、输入、相机、菜单、HUD、库存、工业、制作、音频和扩展生命周期，真实控件注入后核提示与权威反馈 | 操作系统焦点、实体输入与硬件听感须人工验 |
| 独立服端到端与交付 | 重跑双进程争用、身份与 TLS、停服按清单回读、双档导出及发布检查 | 不能用画面回放或离线夹具替代 |

### 正式场景、输入与生存

| 旧脚本 | 运行 | 现有检查或证据 | 目标层与后继测试计划、限制 |
| --- | --- | --- | --- |
| [smoke.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/smoke.gd) | H smoke | 导入、扩展加载、离线场景、EXA 优先兼容、首击、近区顺序、离开清理 | 宿主重演冷启与重进，记录焦点和资源，仍需窗口实测 |
| [startup.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/startup.gd) | G 冷启动 | 立即、菜单、取消三路，首绘前推迟入场，近区齐、GI 开、存盘 | 宿主逐帧查取消与首绘顺序，换全新用户目录 |
| [multiplayer.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/multiplayer.gd) | H multiplayer | 独立服加同进程两桥，TLS、天气一致、拾取、移动跳跃互见、聊天、近战日志、离线移除、重连新 ID、卸载前收尾 | 保留桥接集成，另测两进程窗口、独立焦点 |
| [commands.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/commands.gd) | H commands | 聊天输指令、传送、飞行升降与加速、输入隔离 | 宿主重放按键并比权威状态，截图分支另跑 |
| [editing.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/editing.gd) | H editing | 破坏入栏、消耗放置、再采、面板拦截与重开 | 宿主核对方块、库存与近区脏段，补遮挡截图 |
| [containers.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/containers.gd) | H containers，G 界面 | 出生点夹具、悬停、拖放分堆、键盘、聊天焦点、箱子重开 | 保留真实控件命中，按尺寸核对截图与库存 |
| [menu.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/menu.gd) | H 界面 | 独立背景、地址数字输入、焦点、退出重进 | 宿主重放菜单和异常连接，补系统失焦 |
| [interface_scale.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/interface_scale.gd) | H／G 界面 | 旧设置、缩放、检查页翻页、转向、画布 | 宿主比布局和旋转量，补跨 DPI 实窗 |
| [hud.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/hud.gd) | H 界面 | 准星、伤情和恢复、耐久阈值、中文分类、图标绘制路径及避让 | 保留控件断言，补实际字体和遮挡回读 |
| [interface_feedback.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/interface_feedback.gd) | H 界面 | 菜单到 HUD、箱子、工业、蒸馏、重连，回执匹配和反馈开关、Dummy 总线 | 宿主查提示去重和声音触发，另听硬件 |
| [review_v12.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/review_v12.gd) | G V12 | 虚拟输入、三尺寸、准星与建造预览、报告布局、截图尺寸 | 宿主回读并目视，1280×720 的游戏画布为 1152×720 |
| [survival.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/survival.gd) | H survival，G survival-graphics | 领取、饮食采果、短休打断、受伤包扎、死亡、继任、遗物只取一次 | 保留权威交互和 UI，另按冷区夹具开关 V7 补拆屋顶、回暖 |
| [survival_peer.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/survival_peer.gd) | G 生存双窗口 | 手工编排两进程，死因私有、他人取一份、继任取余物并同步 | 沿用救援夹具核两端，不充当自动重启审计 |
| [village.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/village.gd) | G 村庄 | 伤腿空手起点、诊所与商店、医疗柜与货架、非空保护、短休重开 | 保留步行和容器核对，起点按文档另生成 |
| [town.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/town.gd) | G 小镇、道路 | 店铺与仓库、重开、俯视，另一路台阶和过桥 | 宿主记录行走和近区，清敌道路夹具不能说明敌群行为 |
| [expedition_peer.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/expedition_peer.gd) | G 双窗口争抢 | 仓库唯一工具、脱水继任、遗物救援、重连重开 | 双端对账，见下文独立服 |
| [zombie_encounter.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/zombie_encounter.gd) | G 冷启动与城堡 | 生存检查点或沙盒传送，脚步、失焦静音、挥空引敌、脱离、迎战、工具箱与重开 | 保留感知与音画联动，另听空间方向 |
| [zombie_peer.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/zombie_peer.gd) | G 双窗口城堡 | 边界、双方同遇守卫、攻击、搜刮、断线重连 | 双端核位置、互见和持久事实，不能覆盖所有多人交互 |

### 制作与供水

| 旧脚本 | 运行 | 现有检查或证据 | 目标层与后继测试计划、限制 |
| --- | --- | --- | --- |
| [crafting_bridge.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/crafting_bridge.gd) | H 制作 | 目录和职业、无效选择、确认、取消、重连撤销、完成 | 桥接对照权威目录、票据与库存，未过 GUI |
| [crafting_ui.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/crafting_ui.gd) | H 制作，G 需隐藏父窗 | 目录详情、滚动布局、失效选择、工作态互斥、显示样本 | 宿主核按钮可达性和实际制作，样本仅验显示 |
| [crafting_survival.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/crafting_survival.gd) | H／G 制作 | 徒手木石、练习解锁、工具 UUID、箱内材料排除、非空保护、按格拆解和重开 | 保留新档正式页流程，核截图及物品身份 |
| [crafting_salvage.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/crafting_salvage.gd) | G 制作 | 清敌城堡，两身份先后搜刮、拆床制绷带、取消与修理 | 保留停服回读，撬棍 35→59，原件 60，非双端并发 |
| [crafting_peer.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/crafting_peer.gd) | G 制作 | 争箱内石块、断线制作、并行制修、继任 | 独立服核唯一胜者、重叠时段和磁盘 |
| [utility_bridge.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/utility_bridge.gd) | H 供水 | 畸形请求、原水变化撤票、可选真实 60 秒过期、重连失效、排空保存 | 桥接重放本人票据生命周期，过期须显式开启 |
| [utility_preview.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/utility_preview.gd) | H／G 供水 | 候选格和邻接提示、清除与布局，取水净水有显示样本 | 宿主比接线预览与准星，未提交放置 |
| [utility_ui.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/utility_ui.gd) | H／G 供水 | 第 12 格煤、开关、批领、弃料排空确认、八次私人回执和重开 | 保留新旧面板和多尺寸，取水机样本不证明生产 |
| [utility_journey.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/utility_journey.gd) | 辅助，供水 | RefCounted，供建站及其派生流程复用聚焦、选槽、瞄准、右键、行走到位检查 | 由调用者验收，无独立脚本终态 |
| [utility_construction.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/utility_construction.gd) | G 供水 | 无敌水岸预置原料、工具箱，从零经验 15 次制拆、15 次放置、重开 | 宿主核预览、修订 1–30、锤身份耐久和经验，缺野外采齐 |
| [utility_operation.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/utility_operation.gd) | G 供水 | 接建站停服副本，木煤、空载、阀泵、断缆复接、批领 11、U/H/K、重开 | 核 9 条设备及 3 条生存回执，按本次时间线做水和能量审计 |
| [utility_peer.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/utility_peer.gd) | G 供水 | 冷登录、同修订装料和领取、私人反馈、生产与重开 | 独立服双端核账，预置设备不能替代建站 |
| [utility_sandbox.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/utility_sandbox.gd) | H／G 供水 | 复制 industry 流量夹具，校验世界与边档，补给、注排、泵阀、无电线测试动力、重开 | 保留沙盒回归，换新运行 UUID，区分帧和快照 |

### 工业模型、面板与回路

下列十对配方中，建拆、模型、稳态蒸馏直接运行。另七对各先命中一条 Rust 测试并产出夹具。流量、换热、铺管、参数罐分别来自 [industry](../../crates/client/tests/industry.rs)，另三项来自 [industry_units](../../crates/client/tests/industry_units.rs)、[column](../../crates/client/tests/column.rs) 和 [column_loop](../../crates/client/tests/column_loop.rs)。检查实际命中一项，再核 GDScript 结果。模型图形配方先跑无头检查，再用 `--gallery` 另开图集，`--profile` 另按 V5 手册追加。

| 旧脚本 | 运行 | 现有检查或证据 | 目标层与后继测试计划、限制 |
| --- | --- | --- | --- |
| [industry.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry.gd) | H／G industry | 预览、旋转、建拆、碰撞、检查、重开和注册表 | 宿主对照权威占位和节点增删，图形看手部遮挡 |
| [industry_models.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_models.gd) | H／G industry-models | 导入模型规格、端口、碰撞、PBR、图集，另加 `--profile` 仪表近景 | 几何对照加图集回读，固定样本不代表运行负载 |
| [industry_models_v5.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_models_v5.gd) | H 供水 | 继承模型检查，比较两档三角增量、材质面数，沿用父终态 | 保留几何预算及 16 类覆盖 |
| [industry_materials_v5.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_materials_v5.gd) | H V5 | 三平面映射、粗糙度与材质状态 | 资源参数对照，补实景反射 |
| [industry_texture_cost.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_texture_cost.gd) | H V5 | 独立进程加载噪声纹理，10 秒超时报错，输出同步、就绪时间和图像字节 | 保留每档五次测量，无性能及显存阈值 |
| [industry_instruments.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_instruments.gd) | H 供水 | 小储量、显示刻度、同 ID 变形、清理和旧档无仪表 | 保留读数与销毁断言，核非零检查数 |
| [industry_dashboard_v5.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_dashboard_v5.gd) | H／G 供水、V5 | 固定样本检查设备字段、流道、状态、面板尺寸和截图 | 宿主比读数与布局，真实操作另验 |
| [industry_preview.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_preview.gd) | H 界面 | 接口方向、材质隔离、错误优先级和缩放 | 预览数据加透明排序实拍 |
| [industry_wiring.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_wiring.gd) | H／G 供水 | 真实布局加合成设备，六面连线、泵不桥接、拆线、预览和共享网格 | 查 12 次几何修订及截图，供电另核 |
| [industry_flow.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_flow.gd) | H／G industry-flow | 流量、泵向和阀门控制、库存和温度重开 | 保留 QUIC 夹具和实时仪表比对 |
| [industry_thermal.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_thermal.gd) | H／G industry-thermal | 密闭罐组分相态、冷热流道、热控和重开 | 保留双流数据和面板核对 |
| [industry_units.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_units.gd) | H／G industry-units | 再沸持液、冷凝、有限水换热、三通、启停和重开 | 核流向、物料与许可，未验证整塔动态分离 |
| [industry_route.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_route.gd) | H／G industry-route | 两点预览、弯头、取消、整批铺设、跨高和同格管架重开 | 核权威扣料和幽灵清除 |
| [industry_design.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/industry_design.gd) | H／G industry-design | 变径罐容量、大罐重开、泵向、换热总成诊断失效 | 比规格与报告，派生报告不落盘 |
| [distillation.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/distillation.gd) | H／G distillation | 稳态计算、图表联动、导入、缩放、取消及越界 | 保留会话求解与面板，未取世界物料 |
| [column.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/column.gd) | H／G column | 设计保存、坏导入保草稿、建塔、三罐接管 | 比参数、端口和重开，结构合法不保证收敛 |
| [column_loop.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/column_loop.gd) | H／G column-loop | 回流塔、冷凝再沸、三通姿态、九路检查与报告失效 | 保留实体与外接检查，未验证实际分离 |

### 近区、远景与性能

生态、风化与远景配方先生成 `target/ecology-sites.json`，河面、植被实景直接运行也要有该文件。结构配方生成 `target/structure-sites.json`。箱子配方用 `natural_spawn_is_safe_seeded_and_supports_sixteen_players` 生成 `target/spawn-site.json`。负坐标流送配方从多人测试的 `STREAMING_TEST_SAVE` 取路径。站点文件、启动存档与后续引擎断言分别核对。

| 旧脚本 | 运行 | 现有检查或证据 | 目标层与后继测试计划、限制 |
| --- | --- | --- | --- |
| [natural_spawn.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/natural_spawn.gd) | G natural-spawn | 自然出生、走动确认、返回和保存 | 核权威落点、重开和网格 |
| [streaming.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/streaming.gd) | G streaming | 真实 QUIC 先产负坐标存档，入场走过区界，旧边移除、新边可见 | 比已知区与显示寿命，核 392 上限和停服 |
| [ecology.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/ecology.gd) | G ecology | 六生态站点、128 高、材质、卸载、保存重开 | 保留生成点和实景对照，另查接缝 |
| [structures.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/structures.gd) | G structures | 结构站点、正负坐标、储藏及工具箱、重开 | 保留跨区事实和截图，另查遮挡 |
| [distant_coverage.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/distant_coverage.gd) | H distant | 覆盖选择纯夹具 | 重放父子、守卫、负坐标与互斥集合 |
| [distant_handoff.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/distant_handoff.gd) | H distant | 假桥和空网格，满槽、优先、旧版本 | 比较每一步选中集合与回收，详见下表 |
| [distant_incremental.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/distant_incremental.gd) | H 单跑 | 派生假桥，紧凑轮询、局部更新、近区空段和回退池 | 另跑四组状态，不能只跑父脚本 |
| [distant.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/distant.gd) | G distant | 真实生态和增量扩展、森林全覆盖、荒漠、边界、传送、重连 | 保留全量审计、视锥证据和同机位图像，区分快速版 |
| [streaming_performance.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/streaming_performance.gd) | G streaming-perf | 传送、加速飞行、近远队列、排空、守卫、清理重连 | 采每阶段分位、峰值和位移，不要求全景 |
| [scene_performance.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/scene_performance.gd) | G V13 | 远眺、24 设备、32 角色、林地，近区守卫与非零 GPU 样本 | 固定预热和测量，合成显示无工业求解和 AI |
| [quality_settings.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/quality_settings.gd) | H V8 | 预设持久化、天气预算、目的地替换、GI 等待和取消、断开解绑 | 宿主比设置和回调，V7 开关各跑，不判像素 |
| [quality_performance.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/quality_performance.gd) | G V8 | 林地四档往返或保持高档，阴影、AA、粒子、GI、植被数 | 同景比耗时，另测降水和长期负载 |
| [quality_gi.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/quality_gi.gd) | G V8 | 林地初到、切档、GI 关开、传送重连、补光停止、亮度收敛 | 宿主加 GPU 逐帧亮度，回读耗时另计 |
| [terrain_gi_probe.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/terrain_gi_probe.gd) | G V8 探针 | 切换 GI 与 Mesh／MultiMesh 延迟释放策略，恢复次数、引用排空 | 保留每档 frames.csv，释放时点需另看驱动 |
| [stability_v8.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/stability_v8.gd) | G V8 长时 | 两会话真实位移、折返、守卫恢复、节点与资源 ID 清理 | 先短测再长测，保留事件时间线，不能排除泄漏 |

### 材质、植被、光照与世界音频

| 旧脚本 | 运行 | 现有检查或证据 | 目标层与后继测试计划、限制 |
| --- | --- | --- | --- |
| [visuals.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/visuals.gd) | G visuals | 离线去重复、法线差异、抗锯齿截图和计时 | 保留像素差断言，人工比纹理与边缘 |
| [lighting.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/lighting.gd) | G lighting | 固定曝光、日光阴影、云、真实金属、边缘运动 | 同机位回读与计时，目视反射和闪烁 |
| [surface_details.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/surface_details.gd) | G surface-details | 近远石木与工业微细节、纹理就绪、原材质不变 | 保留源资源不变与差分图 |
| [weathering.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/weathering.gd) | G weathering | 样块风化、共面保护、生态点空气透视、运动 | 比开关、雾与权威区段，非完整远景 |
| [water.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/water.gd) | G 验证 | 固定浅滩、侧壁、天空反射和混合段 | 对照水面像素，非流体模拟 |
| [river.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/river.gd) | G 验证 | 复用远景场景与生态夹具，混合段两材质、392 段、河面 V1/V2 | 同帧景和 HUD 对照，不要求森林全覆盖 |
| [surface_v4.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/surface_v4.gd) | G V4 | 固定光照、邻接标签外观变化与恢复旧像素 | 回读湿痕、分层、接触和回退 |
| [vegetation.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/vegetation.gd) | G 验证 | 构造段、开关、队列、树冠、边界刷新、回退仅留地形 | 保留实例状态检查，非视觉判定 |
| [vegetation_shader.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/vegetation_shader.gd) | G 验证 | 正交透明视口，风动像素和草、松不同距离及相位的覆盖 | 回读 alpha 面积，按退出码判定 |
| [vegetation_world.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/vegetation_world.gd) | G V3／V4 | 生态点与河岸、邻接标记、跨段罐建拆采掘重连，另有 tank-only、v4 | 实景截图与计时，停止上传采样不代表持续流送 |
| [review_v10.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/review_v10.gd) | G V10 | 站点和地表两路、到位与植被排空、截图 | 目视建筑、地表与穿插，保存图片不足以判质量 |
| [weather_driver.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/weather_driver.gd) | H V7 | 午夜平滑、重连、雨雪和残湿、负坐标屋顶、未知与缓存失效 | 重放同步时刻与地表变化，另验画面 |
| [sky_cycle.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/sky_cycle.gd) | G V7 | 固定时刻、日月方向、水面端点与天空亮度 | 视口回读，另验连续运动 |
| [weather_surface.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/weather_surface.gd) | G V7 | 合成场景的雨、水面、遮蔽、余波与像素差 | 保留小场景回读，另查正式世界 |
| [review_v7.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/review_v7.gd) | G V7 | 同步后暂停主处理驱动指定时刻，雨雪、消退、河面亮度和河岸混音 | 比 V7 开关、原图与 WAV，未改变权威时钟 |
| [review_v9.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/review_v9.gd) | G V9 | 林地、洞口及夜间亮度、河面过渡峰值与 GPU 样本 | 比两档及 river 分支，另看连续画面 |
| [world_audio.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/world_audio.gd) | H V7 | 环境声、昼夜、本人步声、瞬移重连、混音峰值与可选 WAV | 保留 Dummy 信号，人工核音色与音量 |
| [zombie_audio.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/zombie_audio.gd) | H V7 | 模拟轨迹、脚步间隔、左右声道、衰减、复活和密集混音 | 保留软件采样与语音池边界，另验实听 |

### 角色、持物与反馈

| 旧脚本 | 运行 | 现有检查或证据 | 目标层与后继测试计划、限制 |
| --- | --- | --- | --- |
| [actor_visual.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/actor_visual.gd) | H V6 | 骨架重建、步态、受击与远近切换 | 核姿态和关节复用，另看穿插 |
| [item_visual_v6.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/item_visual_v6.gd) | H V6 | 58 种物品造型、持握掉落、朝向与准星避让 | 核模型和姿态，再看第一人称截图 |
| [first_person_view.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/first_person_view.gd) | H V6 | 手部动作阶段、移动、落地、宽窄视角投影 | 重放动作和 FOV，补真实窗口 |
| [action_effects.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/action_effects.gd) | H V6 | 背包与格变化确认、重叠和超时、拾取日志与掉落移除 | 重放拒绝及乱序，手势不作命中证据 |
| [wiring_v6.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/wiring_v6.gd) | H V6 | 角色物品复用、开关回退、传送换人及开背包清瞬态 | 保留正式场景连接与会话清理 |
| [render_update_cache.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/render_update_cache.gd) | H V11 | 跳过不变姿态、同修订仪表变化、植被上传前缀和折返 | 核缓存命中及失效，不推导 GPU 收益 |
| [review_v6.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/review_v6.gd) | G V6 | 采掘、放置、拾取与拒绝，再冻结场景看合成姿态 | 关闭 V11 比 V6 两档，保留图集和计时 |
| [review_v11.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/review_v11.gd) | G V11 | 近远角色、第一人称、真实储罐预览与 HUD | 同景比 V11 开关，目视动作、遮挡和耗时 |

## 远景交接与实景证据

### 从权威事实到可见集合

`just godot-distant` 依次跑 [client/tests/distant.rs](../../crates/client/tests/distant.rs)、生态点生成测试、正式工程导入、无头覆盖与交接、图形 distant。**不含 distant_incremental**，须用前述 H 命令另跑。另保留 `just test` 下各模块的原生测试及[状态机索引](../../STATE_MACHINES.md)。后继测试计划用相同事件序列分别比对每步的键集合、代次、修订、面积和所有权，不能只比最后的节点数。

| 层与可达入口 | 现有条件和观察结果 | 计划保留的判据与缺口 |
| --- | --- | --- |
| [协议布局](../../crates/protocol/src/distant/layout.rs)、[载荷兼容](../../crates/protocol/tests/distant_payload.rs)、[编解码](../../crates/codec/tests/distant.rs)、[服务端来源](../../crates/server/src/voxel/distant.rs)及[调度](../../crates/server/src/network/distant.rs) | 已探索列优先，未知逐块预览不写探索、库存或守卫，允许子先到和空结果。编辑只使有关祖先失效，近区及实时消息优先，批次取消释放占用 | 继续查布局、拒绝畸形载荷、真实 QUIC 收发、重开与存档范围。远景不增加碰撞、交互和探索 |
| [接收缓存](../../crates/client-core/src/distant.rs)和[网格任务](../../crates/client/src/distant.rs) | 目标、原始驻留、待重建、在途、就绪、已领取分开。旧视图中仍有效的驻留可复用，过期代次、编辑、驱逐和错任务不能发布。空块是完成，窥看不消费，优先换粗后细块可再生成 | 重放 [MeshSlot](../../crates/client/src/distant/slot.rs) 空闲、构建、就绪、取消等待、失败与复位，核相邻分辨率封边、悬空体、带符号对齐及超预算粗化。原生网格未上屏 |
| distant_coverage → [选择器](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/src/distant_coverage.gd) | 区分可用、选中和完整覆盖。四子含空结果未齐时留父，齐时同次替换。无父缺一子只显三子，不报整根。粗块不能穿入 1 m 守卫，负坐标祖先向下对齐，八段近区接手 | 维持固定种子 256 组到达／缺失组合、父子不重叠、会话清空，覆盖按实际可用集合计算 |
| distant_handoff → [显示缓存](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/src/distant_view.gd) 满槽 | 1536 个槽全活动，唯一就绪细块先延后，不吞结果、不删覆盖。提高可用粗叶优先级，原子撤下 256 个细后代并加入 1 个粗块，面积不变，再取延后细块 | 断言优先请求、领取顺序、节点差额和前进性。复填非活动细块，淘汰一个后根桶无悬挂，活动集合与面积等于全量重算 |
| distant_handoff 的旧版集合 | epoch 不变而原始修订变新也须重选。已知过期且不活动的父不能替代更新子，已活动旧父可暂托底。从未有原始元数据的历史网格仍可用。原始淘汰不能抹掉较新水位或复活旧父 | 比较已知最大网格修订、驻留版和活动集合，允许网格版领先周期元数据，清会话后水位归零。FakeBridge、空 ArrayMesh 和人为设定场景状态只验逻辑 |
| distant_incremental 的 compact、LOD | 负坐标、超过 32 位的戳、回退按最老列去重。预测位置偏差不持续重拉，无变化复用行，同键改动不污染旧快照，等量换出保留水位，折返更新目标，换代接受新低戳 | 比较局部与全量选择，父先上传，第四子到才切为四子，根数为 1、面积 1024 列，不能重算两次 |
| 同脚本的 sections | 两个不相交根，空远块可选，覆盖 1025/2048。七段加重复编辑及新节点不能抢显，第八个空段到位才接管。总数相同的静默卸载也须检出，未过期细块恢复 | 再次卸载时若非活动细块已旧，不能复活，近区残段仍可见但完整面积仅 1/2。复位清已上传段、根桶与面积 |
| 同脚本的 pool | 96 个三顶点段，拒绝第 97 个且调用者仍持有，满池同键可替换。守卫内禁用粗块不能驱逐，离开后选中祖先只释放四列，余 64 段、192 顶点 | 人工回拨创建时间 3001 ms 检查未替代项全过期，余量归零。未压满真实 30 万顶点或测驱动释放时刻 |

### 图形、回读与计时

1. **就绪分层。** `loaded_sections` 为 392 只说明近区 49 列已加载。守卫要求世界 ready、近区待处理为空、epoch 有效，中心 ±4 列的 9×9 区域都有 1 m 覆盖。近区列须八段同时存在且已交接，含空段。测试用实际可见远景节点与完整近列自底向上四合一，排除父子重叠、越根和侵入守卫的粗块。不能用 `ready`、请求数、原始缓存或截图代替覆盖率。
2. **完整森林。** 默认未设 `EXA_HORIZON_QUICK`，森林冷加载限 1800 秒，全程 2400 秒。验证 81 个独立 512 m 根按 9×9 排列、X/Z 覆盖玩家 ±2048 m。首度根齐与全部目标收敛分别记时。后者还要求目标集合非空，全部目标（含零顶点的空结果）已收到并完成上传交接，过期、待处理、在途、就绪未取均为零。完整验收另查回退为空。快速档设为 `1`，与荒漠、负向跨界、连续 A/B/A 折返及重连只要求各自的近区和守卫恢复，另报面积与根数。检查 epoch 推进、换代、退出后近区／远景／回退／任务清空。
3. **实景证据。** 同机位远景开关、带大气和无雾对照，保持 ACES、曝光、天空与 MSAA 4×，每组至少 16 个样本变化。完整森林另抬高相机 110 m，无雾检查实际变换后的索引几何，视锥内须有水平距离超过 1536 m 且三维距离不超过 2048 m 的顶点。视锥查询未测遮挡，根齐和整图有差异也不能证明最远顶点实际贡献像素。后继 GPU 测试计划在同机位回读颜色并关联深度或可见对象，逐帧看接缝、孔洞、重复绘制、粗化跳变、透明排序和运动闪烁。保留原图、`progress.json`、`metrics.json` 与日志。
4. **预算与持续性。** 实景采样核原始缓存 ≤1536 块且 ≤48 MiB、目标 ≤1024、待处理 ≤1536、在途和就绪各 ≤1，显示 ≤1536 节点、展开顶点 ≤1536×24576，回退 ≤96 段且 ≤300000 顶点。每帧近远合计至多两次上传，2 ms 为软预算，另报超时帧。区分近区排队、后台计算、完成待取、主线程转换、帧间隔、视口 CPU/GPU、Godot 内存与整卡显存。分位数不能相加，诊断全量拉取与截图读回会扰动结果。
5. **可比复跑。** [AGENTS.md 验证步骤](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#旧版回归与对照)的 V13、V8 步骤使用 `--diagnostic-60` 与 Dummy，相应配方默认路径有 120 FPS 上限，记录分辨率、驱动、冷暖缓存、档位、实际位移、排空、首次守卫和全覆盖时间。固定场景预热 120 帧取 360 帧。长测两会话各 10×30 秒，`--smoke` 各 2×5 秒。探针按 `EXA_PROBE_MODE` 分开跑 normal、legacy、off、continuous、paced、flora，保留补光过渡和卸载结果。还需多显卡、不同分辨率、双端、满回退、持续全景与工业负载。历史 AMD Vulkan 设备丢失原因仍未确认。

## 默认忽略项与跨进程验收

以下 15 项均有 `#[ignore]`。服务端 11 项用 `cargo test -p exa-server --lib --jobs 2`，客户端 4 项用 `cargo test -p exa-client --test multiplayer --jobs 2`，接表中全名及 `-- --ignored --exact --nocapture`。按[验证步骤](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#旧版回归与对照)、[制作手册](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/CRAFTING.md)或[供水手册](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/UTILITIES.md)设置前置数据和环境。每次确认实际命中 1 项、0 忽略。四项标「启动」的 Rust 测试会拉起正式图形进程。其余为原生检查、准备或回读。

| 包与用途 | 全名及源码 | 输入、证据和限制 |
| --- | --- | --- |
| 服，计时 | [`network::distant::tests::cold_preview_256_columns`](../../crates/server/src/network/distant.rs) | 256 列冷预览墙钟吞吐，不计传输绘制 |
| 服，流送 | [`network::expedition::expedition_streaming`](../../crates/server/src/network/expedition.rs) | 两名沙盒角色跨镇，30 Hz、后台预览存盘、有界接收，无真实网络绘制 |
| 服，准备 | [`voxel::population::authority::keep_graphics_start`](../../crates/server/src/voxel/population/authority.rs) | 新城堡起点，按同一 EXA_KEEP_FIXTURE 接遭遇脚本，准备本身未打仗 |
| 服，启动 | [`voxel::expedition_tests::expedition_graphics`](../../crates/server/src/voxel/expedition_tests.rs) | 仓库争用，核 EXPEDITION_EVIDENCE 与两轮角色记录 |
| 服，启动 | [`voxel::zombie_tests::zombie_graphics`](../../crates/server/src/voxel/zombie_tests.rs) | 城堡遭遇，共用上项 round，核 ZOMBIE_EVIDENCE 与回读 |
| 服，准备 | [`voxel::salvage_tests::salvage_start`](../../crates/server/src/voxel/salvage_tests.rs) | 新 EXA_SALVAGE_RUN，城堡搜刮仅用一次 |
| 服，回读 | [`voxel::salvage_tests::salvage_audit`](../../crates/server/src/voxel/salvage_tests.rs) | 同号正式脚本结束后核两身份物品与耐久 |
| 服，启动 | [`voxel::crafting_peer_tests::crafting_graphics`](../../crates/server/src/voxel/crafting_peer_tests.rs) | 两个 EXA_CRAFT_WID，核 CRAFTING_EVIDENCE、动作重叠和审计终态 |
| 服，迁移 | [`voxel::survival::utility_tests::replay_r5_graphics_v27_checkpoint`](../../crates/server/src/voxel/survival/utility_tests.rs) | R5 双人 v27 停服世界和四类边档完整副本，核 v28、备份、重开和回退。缺原样本标未验 |
| 服，准备 | [`voxel::utility_graphics::utility_start`](../../crates/server/src/voxel/utility_graphics.rs) | 新 EXA_UTILITY_RUN，产 F0，先建站后运行，阶段间核哈希并另复制 |
| 服，回读 | [`voxel::utility_graphics::audit::stopped_station`](../../crates/server/src/voxel/utility_graphics/audit.rs) | 指向完整 F1b 停服结果，核时间线、七项账、文件不变及内存反例 |
| 客，准备 | [`utility::utility_bridge_fixture`](../../crates/client/tests/multiplayer/utility.rs) | 每次给 bridge、preview 或 ui 之一新 UUID，设 EXA_UTILITY_FIXTURE。手册整组十次十份，失败也不复用 |
| 客，准备 | [`utility::peer::prepare_peer`](../../crates/client/tests/multiplayer/utility/peer.rs) | 核独立双人起点和零生产，保持未用。图形入口自行创建另一新档 |
| 客，启动 | [`utility::peer::graphics::utility_graphics`](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/client/tests/multiplayer/utility/peer/graphics.rs) | 两个 EXA_UTILITY_WID，核 UTILITY_EVIDENCE 和两轮 DISK |
| 客，回读 | [`utility::peer::verify_peer`](../../crates/client/tests/multiplayer/utility/peer.rs) | 图形入口输出的 UUID 设 EXA_UTILITY_PEER，停服后独立核账，文件哈希与时间不变 |

### 真实 UI 与双端核账

- **分清路径。** 无头 multiplayer 是独立服加一个 Godot 进程中的两个 GameBridge。救援另按 [AGENTS.md 双窗口步骤](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/AGENTS.md#生存双窗口复测)由 `survival_partial_remains` 生成带号档，独立服与两端分终端，角色 2 先启动再到 1，核两端 PASS 和三张图，正常停服。真正自动拉起两个独立客户端的四条路径如下。后继验收须继续经过正式 UI、真实 TLS/QUIC 和磁盘，不能只回放场景数据。
- **隔离与退出。** 两套启动器使用匹配的本树 debug 独立服、已安装扩展和 `GODOT_BIN` 主程序。检查其实际寻找的 `target/debug/exa-server.exe`，全局 Cargo 输出目录可能不同。每组新目录，每轮分配回环端口和新证书，客户端只信本轮证书，两角色 UUID、设置和用户目录分离。重连和 reopen 按角色复用 UUID，不能把会话玩家 ID 当持久身份。每轮核一服两端日志、退出码、无队列溢出或异常断流，等两端退出，关闭服的标准输入，等停服存盘，回读后同档重开再核。两轮共六次正常进程退出。
- **远行和城堡。** [round](../../crates/server/src/voxel/expedition_tests.rs) 使用 960×600。远行预置仓库、低生命和脱水宽限，两端开箱后屏障冻结轮询，同修订触发槽位激活信号。两端都见箱空，仅一人库存修订增加，另一人收到内容已变。核胜者死亡继任、另一人饮水救援和遗物归属。直接发控件信号未覆盖鼠标命中。城堡为独立沙盒，双方核互见、守卫、拾取和重连，按两端 JSON 比对坐标、角色、箱空且修订 1、工具只归一号。
- **制作。** [共享启动器](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/tests/support/peer_launch.rs)用于制作和供水，分别传两个不同的隐藏父窗口句柄，1280×800、Forward+、Dummy。制作在可见槽中心经视口注入 Shift 点击，`EXA_CRAFT_FIRST` 只影响先后。两份 settled 恰一人 won，只有胜方制成石刀。中途断线不扣料，以多次世界秒和剩余步约束证明制撬棍与小修区间相交。核脱水继任、另一人保留修理、一包遗物和七件不同工具身份。起点预置材料且移除 NPC。
- **供水。** 双端通过 boot 屏障同期冷登录。正式设备面板选燃料槽或调批量至 3，两端同设备、同修订、停机状态确认后，滚动到可见且启用的按钮中心，通过视口注入虚拟点击，两端都入队前不推进场景。每次只发一个请求，无补发。核待处理到完成的会话代次、玩家、生命世代、模式、设备 ID、本人请求号、可见反馈与回执。装料和领取各恰一胜，失败方显示“设备已变化，请重试。”并恢复控件可用状态。两场胜者可不同。Alice 共 6 次含四次开关，Bob 2 次，重开清零、无旧回执，设备关闭、修订保持。
- **核账分支。** 双端预置 3.25 L，仅装料胜方扣一件原木，断电不产，通电耗 1800000 mJ、余 238200000 mJ，原水余 0.25 L，制 6 份，领取胜方得 3 份、机内余 3。核 UI、双方库存、两轮 DISK、`UTILITY_PEER_AUDIT=PASS` 与独立 `UTILITY_PEER_VERIFIED` 的 UUID 和胜方一致，换新档复跑。单人另核 `F1C_AUDIT=PASS`、12 文件不变及 3 个反例拒绝。取水量等于两罐余量加每份成品 0.5 L 的消耗，生产减领取等于机内余量，燃料扣弃置和泵、取水、净水耗能后等于余额，查有效时间、泵功取整、物质的量与能量残差。U 消耗一份、H 不入包、K 补一份，最终随身 11 份。

## 宿主、导出和发布继续验收

| 入口及环境 | 保留行为与证据 | 缺口与后继计划 |
| --- | --- | --- |
| [正式场景](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/src/main.gd)，`just demo`、`just client`、`just dev` 或 `just server` 加客户端 | 保留离线、单人、独立服与 CLI 直入截图分支。真人另验走跳碰撞、FOV、默认光标自由、主动首击只捕获、Esc／背包／聊天／失焦清按键、恢复不自动捕获、最小化、缩放、DPI、返回与退出 | 对照[待验收](../../PLAN.md#待验收)继续核双端移动纠正、近战和敌击、拾取背包、共享箱、方块、聊天、死亡复活和重连。实听天气、脚步、UI 与世界音量隔离，不动系统或 Master。隐藏父窗与虚拟输入无法覆盖真人操作 |
| [脚本](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/scripts/godot.rs)及[共享辅助](../../scripts/support/mod.rs)，`just scripts-check`、`just scripts-test` | 保留四个 Cargo script 的格式与 Clippy。脚本测试四项分别查编辑器配置剥离、Unicode 复制与同长 DLL 差异、世界音频暂存、打包日志报错拒绝 | 不把脚本单测当作导出运行。可选 `just editor`、`just godot-mcp` 只作编辑器辅助，另核正式项目根目录与工具隔离 |
| [导出说明](../../AGENTS.md#导出与发布)及[预设](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/export_presets.cfg)，`just export-debug` 后 `just export-release` | Windows x86_64 标准模板、运行文件白名单、移除编辑器配置、无头 Dummy 导入打包，日志含 ERROR 即失败。另验各档 EXE、PCK 和 exa_godot.dll 哈希及模板匹配，主场景、扩展、脚本、模型、音频映射与非空采样，排除测试、插件、托管程序集、MCP、凭据和存档 | 配方不启动成品。关闭编辑器及 MCP 后按档在独立目录用原版入口做新建、同身份重开、当前证书独立服登录、停服供水站整档副本写回。逐场验 DLL、退出码、HUD、CAPTURE_DISTANT、日志、清单与事实，不能向发布模板注入测试脚本 |
| [形式化 CI](../../.github/workflows/verus.yml) | main 推送、PR、手动触发。Verus、Vest 及选定 stable 测试，含 codec、model、protocol、simulation、client-core、服务端库存存档与命令、帧与两项多人互操作、工业、调度、远景及蒸馏 | 保留过滤范围并核实际命中数，不能推断完整工作区或图形已过 |
| [发布 CI](../../.github/workflows/release.yml) | 仅手动。检查标签、下载校验、`just check`、`just test`、脚本单测、冒烟、工业模型、双桥、Release 独立服和导出。核 DLL 哈希、原版无头 demo 与独立服登录、初始化、错误日志、超时、存盘退出 | 保留 ZIP 白名单、客户端三件套、独立服、README、许可与构建信息、SHA256SUMS、标签提交一致及不覆盖已有发布。默认发布，可选草稿。无 Debug 实跑、双窗口或 GPU 证据。本次未触发 |

## 历史记录与限制

只引用 [PLAN 的验证记录](../../PLAN.md#历史验证记录)，未重取当时的二进制、截图或本地 target 产物。以下均非本步结果。

- **R6-G1 至 G2c，2026-12-20。** G1 工作区 840 通过、15 默认忽略。按全名分批补 4、6、1、4 后记录为 855，含准备与回读。多人 33 通过、4 忽略已在工作区内。脚本单测 4 项另列。Verus 167、Vest 根包 119，扣 41 重复为 245，不能加到原生计数。
- **正式源码。** G2a 导入和冒烟各有一次可选 MCP 缺失提示，五项配方、九项无头及早期图形专项不代表所有脚本复跑。G2b 的十次桥接准备只算一个忽略项。G2c 单人记录 1790 L、产 41 份、领 11 份，产量受时序影响。预置双端跨两次构建各两个新档，每档两场争用各一胜。均用虚拟输入与 Dummy，未覆盖真人、野外采齐、长负载。
- **R6-G3。** 两档各四场，PCK 各 201 项、44 份编译脚本、22 份音频映射。化工导入场景的压缩摘要差异未验解压语义。八场近区各 392 段，远景仅部分，截图只见站点局部。站点回读保留 15 件设备、下一 ID 17、锤耐久 13、随身 11 份、机内 30 份与七项账。未在导出包重新建站争用。
- **更早的 V13，2026-12-19。** 森林首度全覆盖 268.613 秒，目标收敛 268.619 秒，81/81 根、581/581 目标，其中 239 个按预算粗化。最远视锥水平距离约 2045.639 m。不能据此认定 R6 已复测全景、全路线无缝或稳定帧率。

## 静态对账

以基线的 Git 跟踪文件为准。180 文件 = 89 脚本 + 89 UID + 2 手册。按[启动器](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/scripts/godot.rs)显式分派计，37 个测试配方去掉 11 个同脚本图形变体，再加远景的两个前置脚本，共 28 个不同脚本。另有 4 个 Rust 双端脚本、56 个其余独立脚本和 1 个辅助类。分类只按主入口，不把继承或预加载重复计入。以下 PowerShell 在仓库根目录复核，差集和重复应无输出。

```powershell
$r6 = '272f2f876c93a743db2b90626e43be11a85e5a2f'
$all = @(git ls-tree -r --name-only $r6 -- godot/tests)
$all | Group-Object { [IO.Path]::GetExtension($_) } | Select-Object Name, Count
$gd = @($all | Where-Object { $_ -like '*.gd' })
$text = Get-Content -Raw -Encoding UTF8 docs/r10/test-matrix.md
$doc = ($text -split '(?m)^## A1 静态盘点\r?$')[1] -split '(?m)^## R10 实验历史\r?$' | Select-Object -First 1
$rows = @([regex]::Matches($doc, '/(godot/tests/\w+\.gd)\)') | ForEach-Object { $_.Groups[1].Value })
Compare-Object $gd $rows -CaseSensitive
$rows | Group-Object | Where-Object Count -ne 1
Compare-Object ($gd | ForEach-Object { "$_.uid" }) ($all | Where-Object { $_ -like '*.uid' }) -CaseSensitive
$recipes = @(git show "${r6}:justfile" | Where-Object { $_ -match '^godot-.*:' } | ForEach-Object { $_ -replace '^godot-|:$','' } | Where-Object { $_ -ne 'mcp' })
$direct = @($recipes | ForEach-Object {
    ($_ -replace '-graphics$','' -replace 'streaming-perf$','streaming-performance').Replace('-','_')
} | Sort-Object -Unique) + @('distant_coverage','distant_handoff')
$peers = @('expedition_peer','zombie_peer','crafting_peer','utility_peer')
$known = $direct + $peers + 'utility_journey'
$known | Where-Object { "godot/tests/$_.gd" -notin $rows }
$other = @($gd | Where-Object { [IO.Path]::GetFileNameWithoutExtension($_) -notin $known })
$recipes.Count, $direct.Count, $peers.Count, $other.Count
git grep -n -F '#[ignore' $r6 -- client server
git grep -n -F '#[test]' $r6 -- godot-extension/src
$links = [regex]::Matches($doc, '\[[^\]]+\]\(([^)]+)\)')
$links.Count
foreach ($link in $links) {
    $parts = $link.Groups[1].Value -split '#'
    if ($parts[0] -match '^https://github\.com/Itsusinn/exa/(?:blob|tree)/([0-9a-f]{40})/(.+)$') {
        $object = $Matches[1] + ':' + $Matches[2]
        git cat-file -e $object
        if ($LASTEXITCODE -ne 0) { throw "Missing Git object $object" }
        if ($parts.Count -gt 1 -and !(git show $object | Select-String -Pattern ('^#+ ' + [regex]::Escape($parts[1]) + '$') -Quiet)) { throw $link.Value }
        continue
    }
    $file = Join-Path 'docs/r10' $parts[0]
    if (!(Test-Path -LiteralPath $file)) { throw "Missing file $file" }
    if ($parts.Count -gt 1) {
        $heading = '^#+ ' + [regex]::Escape($parts[1]) + '$'
        if (!(Select-String -LiteralPath $file -Encoding UTF8 -Pattern $heading -Quiet)) { throw $link.Value }
    }
}
$width = 0
$tables = 0
foreach ($line in ($doc -split '\r?\n')) {
    if (!$line.StartsWith('|')) { $width = 0; continue }
    $pipes = [regex]::Matches($line, '\|').Count
    if (!$width) { $width = $pipes; $tables++ }
    if ($width -ne $pipes -or !$line.EndsWith('|')) { throw $line }
}
$tables
git diff --check -- docs/r10/test-matrix.md
git -c core.whitespace=blank-at-eol,blank-at-eof diff --no-index --check -- /dev/null docs/r10/test-matrix.md
```

本表 165 处相对链接（含 11 处标题锚点）均可达，11 张表列数一致。标题检查限本文引用的简单标题，不模拟完整 Markdown 渲染。最后一项覆盖未跟踪新文件，按空白诊断判断，无差异检查报错时仍可能因存在新增内容返回 1。静态对账只核路径、数量与入口，未检查运行时资源解析或断言能否在本机通过。

## R10 实验历史

2026-12-21，对照上述 A1 目标层。以下链接指向各阶段实现和当时的本机记录。重跑命令、环境及输入关系统一见[分层验收](acceptance.md)。R6 协议 35、世界 v28、工业 v8、Godot 正式入口和原验收责任均保留。

| A1 目标与对应旧行为 | R10 新增入口和可定位证据 | 覆盖缺口和保留项 |
| --- | --- | --- |
| Rust 原生，真实消息、确认、重连 | [replay](../../crates/render-replay/README.md) 的 Playback、[采集器](../../crates/render-capture/README.md) 的 capture/verify。内嵌轨迹 121 步，完整回环实录 133 步，按 index.json 的累计边界重放 messages.rmp，核对 capture.json、门槛、相机、跨列编辑与会话 | 内嵌 trace 模拟回执。A2 用单个内存世界，保留上文真实 QUIC 多人、背压、错误证书、旧协议、预测纠正与保存重开测试 |
| Rust 原生，近远交接、空段、旧代次与回收 | [B1 用例](../../crates/render-replay/tests/coverage.rs)、[B2 编译与核验](../../crates/render-scene/README.md)。scene.json、geometry.bin、cpu.json 对应逐批上传、选择、释放、几何及工作记录。固定包 288 批，比较实际列覆盖、守卫、根齐和全就绪 | B2 交接计划不能证明实机帧预算。保留 distant_coverage、distant_handoff、distant_incremental、远景满槽及折返等原脚本。[A1b 原版实测](r6-baseline.md)森林已收敛，其他站点仍有缺口 |
| GPU，工业、地形、接缝、编辑、遮挡 | [A3 画廊](../../crates/render-capture/README.md#复跑与验收)导出六种静态网格，B2 展开 24 实例。[Godot B3](godot-replay.md)、[wgpu B4](../../crates/render-wgpu/README.md) 同包同机位，[C1a](gpu-probes.md) 记录颜色、深度、ID 与 CPU 参考，[C1b](replay-comparison.md) 留 comparison.json、draws.json 和差图 | 公共档水不透明，剔除和绘制工作量分列。探针只在 wgpu，边缘不确定样本单列。保留工业模型、仪表、真实操作、透明排序、天气、风动、角色和运动闪烁检查 |
| Windows 实窗、尺寸与呈现 | [C2b](wgpu-window.md) 的 replay_pair 核独立桌面、Job、窗口 PID、设备、run.json 与成对审计。wgpu window-check 另有缩放、复原、三帧回读及 CPU 投影 | 无桌面输入，未验 Godot 同步缩放、物理扫描、真人键鼠、DPI、最小化和焦点。保留正式 UI 及宿主检查 |
| 性能、预算和资源 | [四遍计时](replay-benchmark.md)、[进程采样](process-sampling.md)、[复算](bench-report.md)、[D2a](common-quality-benchmark.md)。[E1a](terrain-buffers.md)与 [E1b](terrain-buffer-benchmark.md) 分开审计 split/packed 的写入、驻留、重连释放及清理。按每布局 plain 和八组原件定位 verified、recheck | 主机时段、资源采样、GPU 完成各有边界。无采样与有采样分列，保留非合格轮和补跑顺序。缺测不填零，同机原型差异不能推算正式客户端收益 |
| Godot 正式画质、光照与材质 | [D2b1](godot-quality-replay.md) 和 [D2b2](godot-quality-benchmark.md) 的 r6-daylight-v1 只验 Godot，核对资源、阴影、SDFGI、空绘和单端报告 | 固定太阳，未等 GI 收敛，缺方块标签、倒角、额外植被、实体、UI 和天气循环。保留 V7 开关、天空水面、动态补光及世界音频原用例 |
| 正式游戏、权威编辑与读档 | [短程](godot-live.md)、[长程](godot-live-long.md) 和[四轮无回读报告](godot-live-report.md)。正式主场景和单人权威服，用虚拟左键采掘 X=15/16，核对 frames.jsonl、实际上传、重开身份、背包及停服两段。森林覆盖与飞行恢复分列 | 实时世界画廊坐标没有 A3 设备。飞行和重开仍可见截断。首次长程 capture 在洞穴丢失 Vulkan 设备，整轮失败，后续成功无法判定根因。保留独立服双端及真人验收 |
| 服务端、回环和客户端分项 | [D2c1](server-cpu.md) 森林生成及调度、[D2c2](loopback.md) 编解码与 TLS 回环、[D2c3](mesh-cpu.md) 网格及交接。分别查 R10_CPU、固定流与 diagnose 实录、cpu.json 和独立 jobs 对照 | 不同进程、时钟和任务范围，不能相加解释某帧。单独保留 Verus、Vest、原生和真实端到端检查 |
| 正式 UI、双端与交付 | 沿用上文全部脚本、Rust 双端驱动、[制作](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/CRAFTING.md)、[供水](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/UTILITIES.md)、[发布与导出](../../AGENTS.md#导出与发布) | 菜单、聊天、背包、HUD、交互焦点、实体和持物、音频及听感、双客户端同步与争用、停服核账、Debug/Release 导出、PCK 与 MCP 排除均未由回放替代 |

### 驱动与辅助资源

相对 R6，`godot/tests/` 原 180 文件无修改，新增 18 文件。现有 97 个 .gd、1 个 .gdshader、98 个配对 UID 和 2 份手册。新增三个 SceneTree 驱动，通过下列流程调用，未新增 just 配方。辅助文件不单计为用例。

| 新驱动 | 入口与同目录辅助 |
| --- | --- |
| [r10_gallery.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_gallery.gd) | 无头导出，复用 industry_models.gd，输出 gallery.json 及摘要 |
| [r10_replay.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_replay.gd) | replay_pair 普通、画质与基准模式。r10_replay_data.gd 解码、r10_replay_cut.gd 核对选择、r10_replay_quality.gd 提供固定日照、r10_replay.gdshader 为公共着色器 |
| [r10_live.gd](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_live.gd) | replay_pair --live 使用正式主场景。r10_live_tour.gd 驱动长程，r10_live_cut.gd 记录覆盖集合 |

按实验交付点静查 `git diff --name-status 272f2f87 dcf585d -- godot/tests` 仅有新增，`git ls-tree -r --name-only dcf585d -- godot/tests` 中每份脚本或着色器有同名 .uid，值不重复。正式工程在 tests 外无 `res://tests/` 直接引用，[导出预设](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/export_presets.cfg)仍排除 `tests/*`。这不验证实际资源导入、加载和导出包内容。

### 新增忽略项

原 15 项继续按 A1 各自前置运行。R10 另有以下 9 个测试函数。默认工作区不执行需要 pair 的 example，四包全特性不包含 client/server 自己的测试。准备可信实录时用绝对路径，只选所需名称，检查确实执行一项。

| 入口 | 忽略函数 | 附加条件 |
| --- | --- | --- |
| [capture](../../crates/render-capture/src/gallery/tests.rs)、[scene](../../crates/render-scene/src/tests.rs) | accepts_r6_export、actual_handoffs_and_corrupt_references | EXA_CAPTURE + EXA_GALLERY、EXA_SCENE，另用外部指纹 verify |
| [replay_pair](../../crates/render-wgpu/examples/replay_pair) | recorded_rejections、long_recorded、long_identity_rejections、interrupted_cuts | 依[长程报告的原件索引](godot-live-report.md#验证和本机索引)选短程同路线双记录、成功长程、带采样长程及失败目录。最后一项只诊断截断记录 |
| [server](../../crates/server/src/network/distant/r10.rs) 与 [stats](../../crates/server/src/network/distant/r10/stats.rs) | forest、stats::report | 长时生成与已有 R10_CPU 目录复算分开，跨 A2 比对只接受原组 |
| [client](../../crates/client/src/distant/r10.rs) | replay_build | 同组 A2 消息与编译器导出的 jobs.txt，单线程重建 |

### F1 本树原生复核

2026-12-21，起点 `b0b17798ab8ea30426c65021eba814324fff14ac`，已核含 A1 的 R6 基线。Windows x86_64 MSVC，stable 1.100.1、nightly 1.102.0、just 1.47.1。本机日志根 `target/r10-f1-24030d2b06a4/`，见 steps.txt、versions.txt、inputs.txt、totals.txt 与各同名日志。离线依赖、工作树 target、空 RUSTC_WRAPPER、构建 jobs 2，原生测试单线程。按[原生回归](acceptance.md#原生回归)执行加锁等价命令，脚本沿用原配方。

| 本轮实跑 | 通过 | 默认忽略 | 失败 | 核验 |
| --- | ---: | ---: | ---: | --- |
| 工作区默认，46 组含文档测试 | 884 | 20 | 0 | workspace.log，含原 15 个忽略项和新增 client、server、capture、scene 共 5 个 |
| 其中真实 QUIC 多人 | 33 | 4 | 0 | 同一日志的 multiplayer.rs，含旧协议和错误证书拒绝 |
| 四个 exa-render-* 包全特性全目标，16 组 | 149 | 6 | 0 | render-tests.log，含两个实物和四个 pair 忽略项，与默认组有重叠 |
| nightly 脚本单测 | 4 | 0 | 0 | scripts-test.log，验证构建与导出助手 |

工作区及 verification 格式、两组严格 Clippy、四份 nightly 脚本格式与严格 Clippy 均通过。`exa-server.log`、`exa-godot.log`、`exa-client.log` 无实验包或 wgpu，独立服无 Godot。默认 scene 无 compiler 依赖，默认工作区、pair、compare 均未启用 wgpu。`tree-window.log` 中 wgpu 31.0.1 的唯一直接使用者为 exa-render-wgpu。

- `a2.log`、`trace.log`、`gallery.log`、`b2.log` 只读复核[固定组](acceptance.md#获取同一组输入)。完整 133 步，森林收到 81 根、581 个目标，重连时 392 段、0 根、95 个目标。画廊 24 实例，B2 外部指纹及几何核验通过，288 批共 5,489 个上传 ID，含 2,535 个空结果，释放 5,002 个、关闭 487 个。
- `hashes.txt` 核对 `target/r10-live-report-9b038081e38240a386e452b594cc293b` 三份文件与文档一致，`target/r10-e1b-69ee5a92-c71b/{split,packed}/` 内 verified 与 recheck 的报告、逐批和两份 baseline 文件分别同哈希。这里只核对已有输出，未重做报告。
- `selected.txt` 记录按全名另跑 6 个忽略函数、7 次执行，7 通过、0 失败。除画廊及场景外，按 `target/r10-live-` 后的 ID 定位短程 5058259e 与 10590ade、成功长程 8421e7cf 与 d31d0b26（long_recorded 各一次），采样身份负例用后者。a4553724 仅诊断末行截断，**原图形轮仍失败**。完整路径与参数见 inputs.txt 和 steps.txt。

本轮未重采、重编场景、运行 Godot、GPU、实窗、UI、导出、长程或重型基准，未运行 Verus、Vest、CI 或其余忽略项。正式玩法、画质、输入、音频和双端验收继续沿用上文入口。

## R7 行为验收矩阵

对照基线固定为 R7 `5f33eebcdb612e9b7b1365004b01b7a28abb7824`，协议 37、世界 v29、工业 v8。M1a 只静查 Git 树、五份交接报告和文档结构。[实验决策](decision.md)记录当时首次采掘长帧、远景交接和原型覆盖不足。下表记录后续原生验证。旧入口从固定提交查阅，R8/R9 暂停。

### 已有原生证据与缺项

Windows 本机测试使用隔离目录、虚拟输入和串行构建。下列提交对应各自实测时的代码，后续改动仍需回归。按[原生桌面手册](../../crates/native-desktop/README.md)的同名小节设置新编号，具体测试名、命令和检查顺序见各节。证据目录均相对于本树 `target/`，不随 Git 分发。以下每行只覆盖列出的行为，没有一行据此批准旧脚本退役。

| 范围与版本 | 已观察到的行为 | 证据与未覆盖部分 |
| --- | --- | --- |
| 单人实窗至 `2b2f0025` | [漫游](native-window.md)、[菜单](native-menu.md)、[生存重开](native-world.md)、[仪表与设计](native-industry.md)、[供水供电](native-utility.md)、[从原料建站](native-station.md)、[投产和停服审计](native-operation.md) | 各报告有独立编号、截图范围和错误轮次。不能推出双实窗、全部尺寸或独立发布成品通过 |
| 测试动力和供水争用 `d63dae9`、`89f4aad` | 沙盒逆压输送、调阀和重开，独立服下两名用户分别装料和领取，停服核账 | `m8k1-sandbox-1797882796384`、`m8k2-utility-peers-1797883446683`。缺双实窗及完整工艺链 |
| 人物、车辆、手持与粒子 `2dc48b3` 至 `4efac6e` | [原生渲染](../../crates/native-renderer/README.md)分项验证人物关节、座位、第一人称手和世界事件触发 | `m9a-actors-1797883865486`、`m9b-fleet-1797884606661`、`m9c-hand-1797885126784`、`m9d-feedback-1797885996365`。离屏 GPU 不覆盖长时实窗帧率、实体遮挡全景或听感 |
| 自然驾驶、工坊、货格、委托 `007ccf7` 至 `12e9d28` | 采掘、制作、驾驶，随后分档核维修交易、同修订争用和私人委托 | [桌面路线](../../crates/native-desktop/README.md#从自然出生到脚踏驾驶)列出四组编号。CPU 布局和回环，缺双实窗、弱网、长时补给 |
| 救援、仓库和城堡 `fdff13c` 至 `5bc9b94` | 两个客户端进程与独立服，核失温死亡和拾取、共享容器冲突、继任重开、守卫追逐与战利品 | `m9j-rescue-1797888606228`、`m9k-warehouse-1797888989242`、`m9l-keep-1797889303257`。[M12e 双窗口救援](native-rescue.md)补失温死亡、他人取一份、满包拒绝、重连继任、遗物清空和两端停服背包。仓库及城堡双实窗和全部村镇内容待验 |
| 争料、修理和新档制作 `98669fe` 至 `aa96a66` | 两名胜者分轮争用、断线取消及并行制修。另档核先后搜刮、储物和拆解 | `m9m-bench-1797889777936`、`m9n-salvage-1797890456462`、`m9o-skill-1797890959671`。先后搜刮未验证同时在线，均缺实窗 |
| [生存脚本](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/survival.gd) 98–178 行，`a01b9c1` | [natural_provisions](../../crates/native-desktop/src/ui/world/tests/station/drive/provisions.rs) 核 K、U、背包点击、两种 H、Z、菜单拦截和跳跃。停服后核库存与冷却 | `m9p-needs-1797891641203`。背包和暂停菜单关闭后均要求首击重新捕获。未复现原截图及后续战斗 |
| 同脚本 179–203 行，`704d7a9` | [cold_shelter](../../crates/native-desktop/src/ui/world/tests/station/drive/provisions/shelter.rs) 核雪地封顶、受寒、回血与拆顶。V7 开关分档。两轮分别用[停服审计](../../crates/server/src/voxel/personal/tests/workshop/audit.rs)复读 | `m9q-thermal-1797891928593`。原三面墙布置，原生档另用新身份和默认扩展种子。未验实窗天气 |
| 同脚本 235–390 行，`3e2fb8f` 和 `48195cb` | [急救](../../crates/native-desktop/src/ui/world/tests/station/drive/provisions/aid.rs)核敌人伤害、取消、跳跃打断、单份耗材和恢复。[继任](../../crates/native-desktop/src/ui/world/tests/station/drive/provisions/aid/legacy.rs)核死亡后重开、旧追踪票据失效、重复确认、回程近战磨损和遗物取回 | `m9r-aid-1797892255204`、`m9s-succession-1797892607276`。单人虚拟输入和存档。M12a [继任音画检查](../../crates/native-desktop/src/ui/world/tests/station/life.rs)和 `m12a-succession-1797911119746` 补受伤双边、粒子、手持、虚拟混音与地面遗物清理。M12b [实窗继任](native-life.md)补受伤、日志草稿、两次死亡卡片、第二代和遗物回收八图。缺实际音频输出 |
| R7 地面物品，`122b47a` | [两端回环](../../crates/native-desktop/src/ui/world/tests/station/workshop/drops.rs)逐项核权威发布、分组、单件索引和两人背包。1026 → 1025 → 1024、十万 → 99999，各含重连、独立服重启及两次[停服审计](../../crates/server/src/voxel/personal/tests/workshop/drops.rs) | `m9t-drops-1797892905265`。四高度、两旧名、最大 u32 编号。CPU 投影与本机网络，不覆盖真实 GPU 上传、帧率和弱网 |
| R7 地面物品双实窗，`452d330`、`7aed0a8` | [隔离 Vulkan 窗口及独立服](native-drops.md)逐帧审核两档拾取、零行与单行更新、重建与重连、双身份背包、停服世界和 18 张图。1024 件仍合并为三次绘制 | `m9u-drops-1797893415225`、`m9v-pair-1797893415225`。十万件密排，不能逐件判遮挡。全景墙沿短亮线，未测显存释放、弱网和持续性能 |
| 地面物品、远近交接，`1ff54d1`、`a6e5635` | [洞口双窗回归](native-drops.md)逐帧定位保护圈迟到。给细层远景保留上传机会，两档场景重跑，核 392 段、目标列、重连与停服 | `m9w-wall-1797894331389`、`m9x-guard-1797894737318`。1026 件场景复测两端四张图洞口天空色像素为零。远景迟到仍可能露空 |
| distant 系列，`42b62f4` 至 `1d20e23`、`bd5c20e` | [远景](native-horizon.md)核部分与完整覆盖、增量重选、雾化、跨列、传送折返与重开。实窗 v2 加入植被队列、提交和同帧截图核验 | `m10a-horizon-1797895027609`、`m10b-incremental-1797895795955`、`m10c-atmosphere-1797896094107`、`m10d-window-1797896497808`、`m10j-foliage-window-1797900285834`。未验长程稳定性和弱网 |
| sky_cycle、weather_surface、water、river、world_audio，`6a21064` 至 `a6bf552` | [世界环境](native-weather.md)核日夜、雨雪、屋顶遮挡、地表受潮、反向深度水面、河床与 V7 回退。软件混音核失焦静音，实窗与离屏分列 | `m10e-sky-1797897408811`、`m10f-rain-1797897811641`、`m10g-water-1797898128044`、`m10h-river-1797898553163`。未覆盖全部实窗天气切换、声卡或全局光照 |
| vegetation 系列、surface_v4，`a977e74`、`177263e` 至 `45d93b4` | [植被](native-vegetation.md)核八处生态点、树冠与地表、风动、跨段罐体建拆、采掘、顶点标签与静动计时。[材质墙](../../crates/native-renderer/README.md)分离邻接与倒角效果 | `m10i-vegetation-1797899579777`、`m10k-anchors-1797900495809`、`m10l-tags-1797900723370`、`m10m-surface-1797900870372`、`m10n-vegetation-timing-1797900992701`。离屏计时不含呈现，未验多人同步建拆与完整 R7 画质对照 |
| 画质和动态阴影，`4faf799` 至 `a191d93` | [世界画面抗锯齿](../../crates/native-renderer/README.md#世界画面抗锯齿)分别核 FXAA、2× 与 4× MSAA、TAA 重投影和反向深度。[投影](../../crates/native-renderer/README.md#世界方向光阴影)核日月、四档距离、视锥外人物、载具、物品、风动叶片和设备 | `m10p-msaa-1797901571526`、`m10q-temporal-1797902028976`、`m10r-shadows-1797902417707`、`m10t-dynamic-1797903171903`、`m10u-wind-1797903480682`。Vulkan 离屏和工业实窗，未验全部组合的性能。十万件投影另见[七段对照](native-quality.md#十万件地面物品) `m11d-drops-1797905925841` |
| quality_gi 与远景，`cdaac1e` 至 `9dcfa90` | [森林过渡](../../crates/native-renderer/README.md#森林过渡)按原取样区检查四组亮度曲线、失焦和重连。[远景实窗](native-horizon.md#近区光照与远景切换)逐帧检查切换和跨列历史，[工业实窗](native-industry.md#间接光启用后回归)检查仪表读数 | `m10w-indirect-1797903909663`、`m10x-forest-gi-1797904268704`、`m10y-light-window-1797904663662`、`m10z-industry-1797904884417`。仅近区地形参与反弹，非原 SDFGI。设置页操作、长程性能和画质取舍仍需核对 |
| 画质与分场景计时 | [预设往返、全高对照、完整覆盖及四段场景](native-quality.md)。逐帧 GPU 时间戳与 CPU 计时，设备和人物使用独立显示夹具，真实单人服和远景流持续运行 | `m11a-quality-1797904981150`、`m11b-msaa-warm-1797905262145`、`m11c-scenes-1797905688288`。仅离屏，未含显示刷新、界面和多人负载 |
| 流式加载与双会话飞行 | [飞行、急返与重开](native-quality.md#飞行急返与重开)核四次传送和两次登录共 600 秒加速飞行、移动中换向、回到观察点、释放与重建 | `m11e-flight-1797906103872`。长程两次观察末均完整，移动中有局部缺口。离屏 60 Hz 限速，未验长程实窗或显存回收 |
| quality_settings | [暂停页画质设置](native-quality.md#暂停页画质设置)核旧配置、设置焦点、天气开关和重开 | `m11f-menu-1797907239668`。生产 egui CPU 布局与环境投影。[实窗切换画质](native-quality.md#实窗切换画质)核四档、恢复自定义、GI 与抗锯齿逐帧切换，`m11n-preferences-1797910343302`。[中断光照与重连](native-quality.md#中断光照与重连)核目的地等待、两种天气设置下撤销及重开，`m11o-cancel-1797910820135`。联网实窗切档和完整设置组合另验 |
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
| [区域归档](../../crates/server/src/voxel/regions/v29.rs) | `recovery-iG3CgKXv` 的 v29 过滤组 5 项通过，含 v28 备份回退、损坏拒载和发布失败清理 | 指定 R6 停产站旧档专项忽略 |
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
| [自然急救](../../crates/native-ui/README.md#自然受伤与包扎回环) | `aid-xizGotm0` 自然受伤、同点操作、六笔请求、取消与移动中断、短休及同身份重开，精确一项通过。`aid-uZA7tbAL` 补七组连续两帧字框。`aid-audit-7gYJePJa` 核合成双会话与反例。`aid-decode-ed674GW3` [停服复读](native-life.md#急救停服归档)核四格物品、左腿损伤 12 和 HP 97 | [急救实窗](native-life.md#单人急救实窗)已交叉检查，日志输入、九图读回和同号复审待 Windows 实测 |

### 仍需逐项对照

已核对[双窗口救援](native-rescue.md)、[掉落物回归](native-drops.md)及[两档 Windows 成品](native-package.md)。后续要核对受伤包扎实窗、更多多人窗口同步场景、远景与持续拾取性能、画质与长帧、旧档和证书失败、工程外运行与构建发布。验收层与未列明的旧断言仍按下方完整清单执行。

### 如何判定一项可退役

以下是 R7 迁移时的原始验收要求。旧入口只在历史提交中保留，删除旧工程不表示相应行为已通过验证。

1. 以下表文件名为键，联读 A1 同名行的运行方式、每条正反断言与限制，以及实验驱动表。每一行内的各脚本、参数分支、尺寸、开关、失败路径分别核销。下文只展开增量和易漏条件。旧手册里的 35／36、v28 和文件数不能套给 R7。历史源码按固定提交读。
2. 每个断言登记旧入口及行号、夹具指纹、操作和预期、对应新测试全名及可复跑命令、双方提交与环境、实测差异、原始证据路径和结论。独立核对用例命中、退出码、错误日志和清理，零命中、忽略、空截图、异常后仍打印 PASS 均不通过。原断言、负例或所需硬件有一项缺证即保留旧入口。辅助、UID、启动器与打包检查须等全部调用方和替代流程同时通过再退役。
3. Windows 上隔离身份、设置、存档、证书、用户目录与端口。保留 EXA 优先、旧 CDDA 回退、UUID、原设置及 TLS 校验。自动化只用虚拟输入，禁用桌面指针操作。实窗记录系统、GPU、驱动、后端、尺寸、DPI、质量档、帧限和冷暖状态。保留失败轮和缺测原因，设备丢失停测。人工键鼠、系统焦点、跨屏、最小化恢复、声音听感及跨硬件结果另列。

| 层 | 必须交付的行为证据 |
| --- | --- |
| 核 | 沿用 Rust 原生测试、共享模拟和生产会话。记录逐步输入、快照、回执及拒绝前后状态。30 Hz，成功入队才预测，按本人 seq 纠正并重放后缀，未知阻挡，传送、换代清插值 |
| 放 | 共享回放固定输入、相机、时钟、资源、代次，比较逐帧可见键、几何、上传、释放与首个分歧。缺实体、UI 或事件的旧轨迹须补相应数据或用实际宿主重演 |
| 图 | 离屏真实 GPU，保存同视点颜色、深度、ID、差图、像素判据或人工判读记录。运动看连续帧，区分 CPU 提交、GPU 完成、读回及资源寿命 |
| 窗 | 正式客户端实窗、虚拟输入，核控件命中、焦点、相机、实际呈现、帧间隔、音频事件与退出。无头只保留逻辑断言，Dummy 只验混音 |
| 联 | 独立权威服和真实 TLS/QUIC，保留原单端、同进程双会话等拓扑，涉及双人另做两个独立客户端，双方日志核可见性、私有性、争用和重连 |
| 档 | 隔离副本，正常停服后用生产加载器核清单、各档事实与身份，再启动验证。拒载核原件未变，迁移核完整备份与回退 |
| 包 | Windows Debug、Release 分别从工程外启动成品，核输入清单、哈希、运行资源、登录、写回、重开与退出。产物检查和使用成品实跑分列 |

### 逐脚本归属

每个文件只在第一列出现一次，层可叠加。第二列是迁移验收责任，包含原入口无法独自提供的证据。第三列与历史原行共同构成判据。

| godot/tests 下的脚本 | 目标层 | 需比对的结果及拒绝路径 |
| --- | --- | --- |
| `smoke.gd` `startup.gd` | 核 窗 档 包 | 离线、立即进入、菜单、取消、首绘、重进，首击只捕获，退出无残留 |
| `multiplayer.gd` `commands.gd` | 核 窗 联 | 同进程双桥互见、移动纠正、战斗、聊天、退出，新连接不串旧结果。飞行、传送及私有反馈，输入与聊天互斥 |
| `editing.gd` `containers.gd` | 核 放 图 窗 联 档 | 采掘入栏、放置扣料、脏段、面板拦截，箱子拖放拆堆、非空保护、重开 |
| `menu.gd` `interface_scale.gd` `hud.gd` `interface_feedback.gd` `review_v12.gd` | 核 图 窗 | 地址、旧设置、FOV、缩放翻页、准星、中文提示、回执去重与反馈开关，检查多尺寸裁切和焦点恢复 |
| `survival.gd` `survival_peer.gd` | 核 窗 联 档 | 冷区庇护、食水、休息、伤情与死亡。重开仍死亡，死因私有、他人救援、双确认仅一代、遗物只领一次，旧私人视图、按钮和反馈失效 |
| `village.gd` `town.gd` `expedition_peer.gd` | 核 放 图 窗 联 档 | 医疗搜刮、道路桥阶、共享仓库同修订争抢、死亡救援、同档重开 |
| `zombie_encounter.gd` `zombie_peer.gd` | 核 放 图 窗 联 档 | 目击、听觉、追击、守卫与战利品，两端核击杀缺席和工具归属 |
| `crafting_bridge.gd` `crafting_ui.gd` | 核 图 窗 档 | 职业、目录、技能门槛、票据、取消和重开。另跑部件成功与经验不足两路 |
| `crafting_survival.gd` `crafting_salvage.gd` `crafting_peer.gd` | 核 窗 联 档 | 自采、拆解、工具身份、两人先后搜刮与并发争料分别核账，断线不扣料 |
| `utility_bridge.gd` `utility_preview.gd` `utility_ui.gd` | 核 放 图 窗 档 | 畸形、变更撤票和真实过期，六面预览、弃料确认、批领与私人回执，显示样本不算生产 |
| `utility_journey.gd` `utility_construction.gd` `utility_operation.gd` `utility_sandbox.gd` `utility_peer.gd` | 核 图 窗 联 档 | journey 辅助随调用者验瞄准、选槽与行走。建站、断电复接、U/H/K、测试动力、两端装料与领取、停服七项账 |
| `industry.gd` `industry_preview.gd` `industry_wiring.gd` | 核 放 图 窗 档 | 旋转碰撞、接头、错误优先级与幽灵清理，拆线、泵不桥接、共享网格和重开 |
| `industry_models.gd` `industry_models_v5.gd` `industry_materials_v5.gd` `industry_texture_cost.gd` | 核 放 图 窗 | 规格端口、碰撞、图集、PBR、两档面数，仪表近景与纹理加载超时、图像字节独立核 |
| `industry_instruments.gd` `industry_dashboard_v5.gd` | 核 放 图 窗 | 刻度、同 ID 变形、无仪表旧档、流道、字段、布局和资源释放 |
| `industry_flow.gd` `industry_thermal.gd` `industry_units.gd` | 核 窗 联 档 | 泵阀方向、冷热隔离、再沸持液、部分冷凝、三通分流、许可与暂停，重开核物料、能量和交换账 |
| `industry_route.gd` `industry_design.gd` | 核 放 图 窗 联 档 | 弯头管架、取消、批铺全成或全拒、变径罐容量与压头、诊断随修订失效 |
| `distillation.gd` `column.gd` `column_loop.gd` | 核 图 窗 联 档 | 设计求解、取消和过期结果、坏导入保草稿、两种塔与三罐或九路检查，结构诊断不证明分离 |
| `natural_spawn.gd` `streaming.gd` `ecology.gd` `structures.gd` | 核 放 图 窗 档 | 出生安全、跨正负坐标流送、六生态和跨列结构，已探索保护与重开 |
| `distant_coverage.gd` `distant_handoff.gd` `distant_incremental.gd` `distant.gd` | 核 放 图 窗 | 逐条继承 A1 交接表。未就绪保父覆盖，空段、邻接编辑、满槽、折返、传送、断线拒旧结果，部分与完整分报 |
| `streaming_performance.gd` `scene_performance.gd` `quality_settings.gd` `quality_performance.gd` `quality_gi.gd` `terrain_gi_probe.gd` `stability_v8.gd` | 核 放 图 窗 | 各档预算、GI、清空延迟、峰值与长时稳定，区分就绪前后、空绘与上传，缺计时不填零 |
| `visuals.gd` `lighting.gd` `surface_details.gd` `weathering.gd` `water.gd` `river.gd` `surface_v4.gd` | 放 图 窗 | 同光照、表面细节与材质开关，湿润、水面透明排序、岸线河床和运动接缝 |
| `vegetation.gd` `vegetation_shader.gd` `vegetation_world.gd` `review_v10.gd` | 核 放 图 窗 | 锚点、限额、缓存、风动、距离渐隐、实景遮挡与版本对照 |
| `weather_driver.gd` `sky_cycle.gd` `weather_surface.gd` `review_v7.gd` `review_v9.gd` | 核 放 图 窗 | 权威时钟、日月云雨雪、遮蔽、天气切换及回退，动态效果须看连续帧 |
| `world_audio.gd` `zombie_audio.gd` | 核 放 窗 | 脚步、空间定位、天气混音、静音与重连不重播，世界音量独立，保持系统及 Master 不变 |
| `actor_visual.gd` `item_visual_v6.gd` `first_person_view.gd` `action_effects.gd` `wiring_v6.gd` `render_update_cache.gd` `review_v6.gd` `review_v11.gd` | 核 放 图 窗 | 姿态、贴墙、手持、动作拒绝、拾取确认、开关与缓存。合成与实际世界分别取证 |
| `r10_gallery.gd` | 核 放 图 | 保留六类设备导出及摘要、24 实例几何与机位核验，静态画廊不能替代设备操作 |
| `r10_replay.gd` `r10_replay_data.gd` `r10_replay_cut.gd` `r10_replay_quality.gd` | 核 放 图 窗 | 驱动加解码、选择和固定日照辅助。连同 `r10_replay.gdshader` 对照普通、画质、基准和空绘，公共档不透明水单列 |
| `r10_live.gd` `r10_live_tour.gd` `r10_live_cut.gd` | 核 放 图 窗 档 | 主场景短长程，tour 与 cut 随驱动验路线、覆盖集合、跨列首击、清理重启及失败记录 |
| `vehicle_visual.gd` | 核 放 图 窗 | 五槽组合、支架轮胎着地、损伤、转向、换轴和瞬移，非法 ID、耐久、角度、缺槽整组拒绝，断开释放 |
| `driver_visual.gd` | 核 放 图 窗 | 继承车辆夹具，单验驾驶员绑定、本地隐藏与旁观、坐姿手脚接触、踏板相位、换人和缓存无增长 |
| `survivor_visual.gd` | 核 放 图 窗 | 双派系衣着、巡逻迎客、近远迟滞、纠正与重连重置，坏样本不得部分改姿态 |
| `frontier.gd` | 核 放 图 窗 联 | 双主场景，拒绝缺料交易、接单交付、声望、驾驶与上下车、旁观、失焦、重连清理 |
| `workshop.gd` | 核 图 窗 联 档 | 继承 frontier 另跑预置部件、交易成功、分页、车架、装拆、燃料、维修、货箱和拒绝回执 |
| `survival_drive.gd` | 核 图 窗 联 | 继承自然制作，真实新生存档从徒手采掘至脚踏行驶，不能用已备料、已有车或传送替代 |

### R7 增量和跨层验收

从实验交付 `dcf585d423539f2972bba7e42fd93ab619cf9acc` 到 R7，上表最后六个脚本及 UID 新增，均直接按 `--script res://tests/<文件名>` 运行，无新增 just 配方。另改 10 个旧脚本及 [UTILITIES](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/UTILITIES.md)，未删除旧脚本。前三个模型脚本分别跑无头与非聚焦 Forward+ 图集（`EXA_AUDIT_PARENT`，1280×800／800×500），核近远、无效样本和最后持有者释放；后三个用隔离独立服、匹配身份和证书，无头与图形分别跑，后文列出所需的外部起点。

| 链路与入口 | 必须保留的观察与反例 |
| --- | --- |
| 改动 1–4，crafting_bridge、crafting_ui、hud、item_visual_v6 | 38 个唯一配方与练习逐一配对，28 个制作，保留原八项供水翻页和新增五部件材料、工具、磨损、技能及拒绝原因。`EXA_PARTS_RUN` 独立 F0 做 11 次修订，双轴同栈，重开经验 16。另开 `EXA_PARTS_GATE=1`，材料和工具齐备但经验仅为 4 时，动力机制作按钮禁用，无启动票据或待处理请求。63 种图标与模型，部件堆叠 64，无耐久或食用，背包、箱和快捷栏按稳定 ID 显示，未知 ID 不借图标。28／40 像素轮廓互异、覆盖率大于 12%，另核两档照明掉落实图、模型几何和手持避让 |
| 改动 5–7，utility_construction、utility_operation、utility_sandbox | v29 增加 frontier。建站前 8 件、运行前及 F1C 审计 13 件，沙盒从本轮 industry 的 `INDUSTRY_FLOW_FIXTURE` 取 10 件。核紧凑头、模式、同代索引、区域引用、身份、哈希、长度和独占启动，拒旧副本、链接和缺档。沿用 A1 的 15 次制拆、15 次放置、停服账目与三项拒绝，12 件只适用历史 |
| 改动 8–10，survival、action_effects、wiring_v6 | 生前可追踪、死后关闭、继任无旧回执。拾取用精确 ID 消失、本人日志与入账确认；同坐标不合并身份，切档材质正确，复用存活批、及时隐藏释放空批，回到逐件显示。候选过多停粒子不影响真实拾取 |
| [三流](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot-extension/src/frontier.rs)及[会话](../../crates/client/src/session/online.rs) | 车辆、居民、追踪各自编号，绑定显示时来源、玩家、生命、动作、修订和排他游标。无回执不可当确认，重复、同号异义、过期按钮、队列满、换连接及继任均核不重复提交或扣料。V 释放控制，失焦关闭，恢复不自动捕获。座位等待不补发移动和一次性动作，上下车镜头无拖影，驾驶 ACK 增长、pending 清零、两端车位差小于 0.01 m，远端司机不重复绘为行人 |
| [车辆](../../crates/server/src/voxel/garage)、[驾驶](../../crates/simulation/src/vehicle) | 核装配、道路与障碍、未知列、死亡断线和重启。两人同时检查仅一人能上车，提交时重验版本、视线、干地与下车通道，仅司机能下车。workshop 19 笔请求，带 60000000 mJ 拆机拒绝且两修订不变，取消弃料保余额，确认后可拆。第 9 格存二逐件取空，维修后轴 85→100，收空架。补独立进程同货格争用，旧图形轮未覆盖 |
| [居民与派系事件](../../crates/server/src/voxel/survivors/roster/notice)、[公共投影](../../crates/protocol/src/frontier/notices)、[客户端发布](../../crates/client-core/src/voxel/online.rs) | 巡逻迎客与遮挡、有限库存、声望、商队补给、等待／发布／已认领、排他期限、过期只结算一次、断线与重开保留、继任终止旧单。两端同一可见居民的公告一致且无持有人隐私。重复乱序、跨拍、公告与私有页冲突整拍拒绝。核模型与协议状态，不把 V 面板测试算作独立公告界面验收 |
| [委托](../../crates/server/src/voxel/survivors/roster/tracking) | frontier 缺 3 板拒绝不增修订，接单只本人见，刷新不吞居民回执，交付一次、河谷声望 1。workshop 3 板换 1 绷带，17 项分 16+1，尾页 X=280 无下一页，刷新回 X=24，另一人 0 项。并验游标前插入、游标项交付及陈旧页拒绝 |
| [自然路线](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/survival_drive.gd) | 种子 12345 新世界，步行采松木 3、石 10、铁矿 27，逐块核瞄准和库存。制板三次、锤、车架、双轴和座共 8 笔，余板 2、石 8、矿 20、锤耐久 31。放架、装三件、检查、上车共 6 回执，核脚踏位移、驾驶员及权威位置。未覆盖自然获得动力机、任意种子和长途 |
| [地面传输](../../crates/client/tests/frontier_ground.rs)与[队列](../../crates/server/src/voxel/live/tests.rs) | 9 项含真实 QUIC。十万件 25 页，第 24、25 页仍不可见，匹配 WorldFrame 才发布，移除上限每拍 16，1025→1024 转内联。正文上限 1 MiB，64 槽余 26 拒绝不推基线、余 27 整批准入。坏序、错拍、截断、旧裸包断开不污染重连。`max_sync_batch_reserves_exactly_twenty_seven_live_slots` 用 `EXA_EXPORT_GROUND_FIXTURE` 导出，传绝对路径 `EXA_GROUND_FIXTURE` 再验权威十万件，缺变量时该分支只验 1 件 |
| [存档](../../crates/server/src/voxel/regions/v29.rs) | 世界清单和 chunks、players、entities、industry、frontier 五类边档，核角色世代、车辆和货物、居民库存、委托、地面、工业控制及账目。保留旧版逐级样本与迁移检查，缺档、混代、损坏、尾随、计数错误拒载且无覆盖，发布失败仅撤新件，重启不复活已取物品 |
| [共享输入](../../tests/support/r10_input.rs)与[采集](../../crates/render-capture/src/dataset.rs) | 当前采写 v3/37，分开 frame.tick、clock_sync 和输入 seq。旧 v1/35、v2/36 只读与诊断，校验来源摘要、历史物品目录和字节夹具，实服拒 35、36、38。v37 采集另验页组和损坏边界。无可信旧整包和配套 jobs 时标未验，不把旧 B2、GPU 结果转记为 R7 |
| [首次采掘](godot-live-report.md)与重启 | 真实主场景区分首击捕获与实际采掘。X=15／16 各一次，分别记录输入返回、权威消失与入账、两段网格替换、首个合格后绘、远景修订及停服读档。同身份重开复查两段和背包、任务排空和旧资源失效。历史四轮首击 1.739–2.100 秒、次击 24.984–49.679 毫秒，仅作对照。冷启、稳定驻留、飞行恢复、重开分列，不能用回放或平均 FPS 抵扣 |

### 原生、双端与发布入口

当前工作区有 18 个成员。[原生回归](acceptance.md#原生回归)覆盖分层、三个客户端库独立构建和正式桌面装配。`exa-client` 有八个集成测试目标，[单人回环](../../crates/local-server/tests/singleplayer.rs)随启动实现迁至 `exa-local-server`。窗口与成品分别按[原生实窗](native-window.md)和[独立包](native-package.md)验收。

以下五项为 R7 当时的清单。成员数、测试数、导出脚本和 Godot 冒烟均以该版本为准。

- **核、档**　`just check`、`just test` 继承 A1，当时为 13 个成员。保留四实验包全特性全目标、`just test-multiplayer` 和全部 9 个 client 集成目标，按 A1 八项加 frontier_ground。继续验证 [online 辅助](../../crates/client/tests/support/online.rs)所接真实帧。独立服依赖树不得引入 GPU、窗口或 Godot。`just verus`、`just vest` 保留原证明范围与过滤条件。`exa-godot` 21 个测试属性，原 18 项须逐项移到核、放、图，另有 [garage](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/frontier/garage.rs) 两项核弃料时目标余额与背包精确匹配、同栈保留原槽空洞，[snapshot](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/godot-extension/src/snapshot.rs) 一项核高位 ID、非连续同类、未知名与删除后的坐标配对。
- **忽略项**　R7 全树 25 个属性，A1 的 15 项及实验 9 项按原表逐名保留，另加 [voxel::regions::v29::station::stopped_v28_station_upgrade_and_rollback](../../crates/server/src/voxel/regions/v29/station.rs)。同 A1 服务端全名入口，需 R6 F1b 停服 v28 完整副本，核 v29、备份与回退。A1 的 R5 v27 回读现也升至 v29。按包分 server 14、client 5、capture 与 scene 各 1、replay_pair example 4。工作区默认不含末四项；按目标和全名记录命中，不能把重复目标或准备次数加为新用例。
- **窗、联、档**　四个忽略驱动沿用 A1「真实 UI 与双端核账」的精确断言、两轮各三进程退出和磁盘审计。expedition_graphics 与 zombie_graphics 共用 round，分别核唯一胜者与内容已变、守卫和唯一工具。crafting_graphics 与 utility_graphics 共用 peer_launch，分别核制修重叠与断线无扣料、同修订装料和领取各仅一胜且失败方恢复。另保留手工编排 survival_peer。同进程双桥、frontier／workshop 的两个 Viewport 均不抵两进程。
- **驱动**　[justfile](../../justfile)、脚本、两条 CI 和导出预设相对实验点未改。`scripts/godot.rs` 负责运行、导入导出和测试分派，含 streaming 先跑真实 QUIC 取 `STREAMING_TEST_SAVE`、multiplayer 拉服、industry-models-graphics 先无头再 `--gallery` 及 distant 三段；[dev](../../scripts/dev.rs) 联启独立服并收尾，[godot-mcp](https://github.com/Itsusinn/exa/blob/5f33eebcdb612e9b7b1365004b01b7a28abb7824/scripts/godot-mcp.rs) 仅编辑器，[thermo_oracle](../../scripts/thermo_oracle.rs) 用 JDK 参考夹具。保留 scripts-check 四入口与 scripts-test 四项。图形对照另保留 [replay_pair](../../crates/render-wgpu/examples/replay_pair/launch.rs) 与 [live](../../crates/render-wgpu/examples/replay_pair/live.rs)。后者用 [live_world](../../crates/render-capture/examples/live_world.rs) 建夹具并在退出后核档，拒绝复用目录。bench_report 校验记录不算启动。
- **包**　继承 A1「宿主、导出和发布继续验收」。保留 verus.yml 过滤项和 release.yml 手动构建、三项 Godot 冒烟、独立服、Release 成品登录、超时失败、ZIP、校验和与标签保护。另验 Debug。两档均保留离线、单人新建和重开、独立服及供水站副本写回。对照版逐档核 EXE/PCK/DLL，原生包核资源可用与独立运行、无编辑器、Godot 运行时、测试、MCP、凭据和用户数据。未触发 CI 或发布。

### R7 交接实测与未入库专项

以下均为 2026-12-21 Windows **历史记录**，各轮提交、源码副本和筛选范围不同，结果不可相加。以 `C:/Users/iHsin/orca/workspaces/game/exa-r7-frontier/target/` 为根，各目录读 `report.md`、`commands.log` 和表内原件。最终交接已核 152 项证据 SHA，1031 件源码对照仅 workshop.gd 换行有别，R10 与 Git 对象一致。这里引用交接结论，未重算整套指纹。外部起点、临时测试和驱动须保留可复建输入与断言，不能只靠仓库脚本数核销。

| 证据目录 | 当时已验证及复核索引 | 缺口与需补的等价层 |
| --- | --- | --- |
| `r7-v37-integration-validation` | matrix.csv、ignored.csv、logs 下 30-final 九包 1473 通过、21 忽略。05-live、06-ground 核队列与十万件；31-full 采集及回环 133 步、两会话、两编辑 | 普通实录无 GroundPage，分页另测。未覆盖后续 UI、全工作区或图形 |
| `r7-godot-validation` | reproduction.md 中临时 r7_godot_fixture 产 seed、big。live4／gfx4 双视口，三模型无头，ground-main.gd 及 ground-final.log 为早期十万节点对照 | 保存夹具与身份。smoke-graphics 曾在并行导出时恢复点击失败，串行两次过，原因未明。补实窗焦点复测 |
| `r7-godot-vehicle-ui-validation` | 临时个人状态测试生成 workshop（18 居民、17 委托、受损车），另用 seed。frontier-gfx 59 项、gfx2 249 项为脚本内检查，核 trade、tail、refused、cargo、repaired 等截图与日志 | 预置起点、单进程两视口，缺两进程抢同一货格及弱网。夹具生成见 reproduction.md 和 report.md |
| `r7-ground-budget-validation` | 外部 probe.gd、continuous.gd、visible.gd、reconnect.gd 及 eligible.log。十万同位同类，虚拟 G 一次只删 ID 1，重连两次各 99999 再接空世界 0。逐步审计无头拾取 822679→13417 微秒，静态峰值 1037182358→153358826 字节。串行 Vulkan ready 52630、拾取 23552 微秒，见 frames.csv、summary.txt、visibility.engine.log | 基线 Vulkan 超时失败，无图形拾取基线。区分单步、连续帧、插桩和可见性差图。静态分配不等于 RSS 或显存；尚缺十万异构、持续拾取、帧率稳定及包内性能。tests.log 中桥接 21 项通过 |
| `r7-final-acceptance` 拾取 | 临时 pickup.rs 夹具、truth.csv、ground2.gd、final-mixed／final-edge 引擎日志、before／after／rejoin CSV 和图、authority.log。四高度异构，两个旧名共用 unknown，逐 ID 比类型、位置和 12 浮点变换。1026→1025 时 4→3 批，1025→1024 时 4→0 批恢复逐件。绷带 2→3，仅移除 ID 1，断开资源释放，重连逐格及停服重读一致 | 初版 ground.gd 错判跨会话背包修订，保留失败记录。本连接 0→1，重连归零。未验逐像素遮挡和显存回收 |
| `r7-final-acceptance` 游戏与交付 | drive-final.engine.log 脚踏 1.245 m，drive-headless.log 另档；frontier.log、workshop-live.log 双端无头，tests.csv、scenarios.txt 核筛选与退出。packages.log、pck-debug.txt、pck-release.txt 各档清单 216 项，play-debug、play-release 的 online.png 和日志均见 392 段、1026 件四批，正常停服重读绷带 2→2 | Godot 4.7.2，RX 7900 XTX，Vulkan Forward+，1280×800 隐藏父窗、Dummy。两包均连 Debug 服，远景 0/81，未拾取。源码路线、阈值切换、旧双端争用、单人重启和完整远景不能由包登录抵扣 |

### 固定树复算

在根目录用 PowerShell。A1 原脚本只统计两个历史标题之间的 89 个入口、165 处链接（11 个锚点）与 11 张表。下面按 Git 树独立核三期路径与 R7 归属。R7 共 210 件，103 个 gd（54 个直接 SceneTree、43 个派生、6 个辅助），1 个 gdshader，104 个同名 UID、2 份手册。按主入口分为 28 个配方脚本、4 个 Rust 双端脚本、3 个实验驱动、62 个其他独立入口与 6 个辅助。justfile 共 59 个配方，旧 37 条测试配方仍含 11 个图形变体，远景额外两项前置。

```powershell
$r6 = '272f2f876c93a743db2b90626e43be11a85e5a2f'
$exp = 'dcf585d423539f2972bba7e42fd93ab619cf9acc'
$r7 = '5f33eebcdb612e9b7b1365004b01b7a28abb7824'
foreach ($rev in $r6,$exp,$r7) {
    $files = @(git ls-tree -r --name-only $rev -- godot/tests)
    "$rev $($files.Count)"
    $files | Group-Object { [IO.Path]::GetExtension($_) } | Select-Object Name,Count
}
git diff --name-status $exp $r7 -- godot/tests
@(git show "${r7}:justfile" | Where-Object { $_ -match '^[a-z-]+:' }).Count
$resources = @($files | Where-Object { $_ -match '\.gd(shader)?$' })
Compare-Object ($resources | ForEach-Object { "$_.uid" }) ($files -like '*.uid') -CaseSensitive
$uids = @(git grep -h '^uid://' $r7 -- 'godot/tests/*.uid')
$uids.Count
$uids | Group-Object -CaseSensitive | Where-Object Count -ne 1
git grep -h '^extends ' $r7 -- 'godot/tests/*.gd' | Group-Object { ($_ -split ' ')[1] -replace '^".*','derived' } | Select-Object Name,Count
$text = Get-Content -Raw -Encoding UTF8 docs/r10/test-matrix.md
$map = ($text -split '(?m)^### 逐脚本归属\r?$')[1] -split '(?m)^### R7 增量和跨层验收\r?$' | Select-Object -First 1
$names = @([regex]::Matches($map,'\b\w+\.gd\b') | ForEach-Object { 'godot/tests/' + $_.Value })
$names.Count
Compare-Object ($resources -like '*.gd') $names -CaseSensitive
$names | Group-Object | Where-Object Count -ne 1
git grep -c -F '#[test]' $r7 -- godot-extension/src scripts
git grep -c -F '#[ignore' $r7 -- '*.rs'
git diff --check -- docs/r10/test-matrix.md
```

三树分别为 180、198、210 件。R7 名单 103、UID 值 104，差集及重复均应为空。计数只说明静态覆盖归属，实际运行仍须按目标、夹具和失败路径逐项留证。
