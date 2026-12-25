# 项目协作约定与开发手册

## 开始工作

- 项目名为 `exa`，GitHub 仓库为 `Itsusinn/exa`；可执行文件、发布包与 Cargo 包使用 exa 名称，环境变量优先 `EXA_*` 并兼容旧 `CDDA_*`。改名不改变协议和存档格式，不重置既有 UUID、设置或设计文件。
- 本文件适用于整个仓库；修改子目录前，检查是否有更具体的 `AGENTS.md` 或 `LLM.md`。
- 先阅读本文件（`AGENTS.md`）了解开发环境、构建、运行、调试开关与验证方式，阅读 `PLAN.md` 了解架构与验收进度；需要核对玩家操作与终端用户口径时查阅 `README.md`。根目录当前没有 `LLM.md`；若以后添加，应一并阅读。
- **`README.md` 面向终端用户（玩家与局域网开服者），不应涉及技术细节**：不得在 `README.md` 中写入源码构建、工具链与链接器配置、Cargo/just/验证脚本命令、调试环境变量、协议帧格式与内部版本号、存档二进制字段布局、渲染/GI/着色器实现细节或编辑器/MCP 配置。此类面向代理与开发者的内容统一维护在 `AGENTS.md`，架构与验收记录维护在 `PLAN.md`。
- 先检查 Git 状态，保留已有修改，包括未跟踪的项目文件。不要擅自重置、丢弃或覆盖；迁移相关代码时应保留这些改动的行为。用户明确要求提交全部修改时，应包含已有的项目改动。
- 使用中文沟通，提交信息使用英文。仅在用户授权时提交或推送；提交授权不等于推送授权。
- 代码注释、变量名和调试信息只用英文。面向玩家的中文提示与调试输出分开处理，验证本地化的测试保留真实界面文案。
- `scripts/` 下的所有可执行脚本统一使用 `cargo script`（`cargo +nightly -Zscript scripts/<name>.rs`），不新增 PowerShell、Python 或 Shell 脚本入口；可复用 Rust 辅助代码放在 `scripts/support/`。脚本调用项目 Cargo 时使用仓库 stable 工具链，大型构建仍串行且 `--jobs 2`。
- 架构主线已切换至原生 Rust + wgpu 桌面端（`native-desktop/`、`native-renderer/`、`native-ui/`、`native-client/`、`render-wgpu/`），旧版 Godot + Rust 工程（`godot/`、`godot-extension/`）保留作回归与对照，详见 `PLAN.md` 与 `docs/r10/`。其他影响架构、依赖体系或玩法范围的选择，应先说明取舍并询问；常规实现细节自行处理。

## 本轮范围与已确认方向

- **主客户端入口已切换至原生 Rust + wgpu（winit + wgpu + egui）**，单人和多人共用独立 Rust 权威服务端（`server/`），Windows 与 Linux 桌面并行维护；旧版 `godot/` 与 `godot-extension/` 保留作对照与历史回归。
- 保留 Rust stable、Cargo workspace、`just`、服务端 `hecs` 与经过 TLS 验证的 Quinn/QUIC。独立服务端不依赖窗口系统、GPU、Godot 编辑器或动态库。
- 保留并扩展现有玩法：连续移动、跳跃、碰撞、近战、敌人、拾取、背包、聊天、死亡复活、多人同步、生存生理（食水、疲劳、体温、受伤与包扎、遗物与世代）、随身制作与职业、生存供电与双罐净水、车辆与居民委托、沙盒工业与蒸馏设计器。
- 用户已授权 V7 昼夜、天气与世界音频表现。沿用服务端日历与时间尺度，客户端按同步时刻和已知地表呈现日月、云、雨雪、湿润、水面、环境声和本人脚步。仅调节独立世界音量，不改变系统音量或 Master。保留 `EXA_V7=0` 回退，不增加天气玩法、协议字段或存档事实。
- 用户已追加授权生存式方块编辑：左键破坏并获得对应方块，右键消耗当前快捷栏方块，F 保留近战；非空箱子禁止破坏。服务端校验并同步，地形和物品沿用现有存档共同保存。
- 用户已追加授权按需持续扩展世界：X/Z 支持正负坐标，高度 128，仅保留技术坐标上限。使用稀疏区块，以玩家权威位置提前生成/发送附近区块，显式卸载远处客户端区块；保存已探索区域，迁移先验证并保留旧存档备份。
- 用户已追加授权出生区域自动生成：新世界统一使用自然地形与结构生成，按实际地表选择安全出生点、箱子、补给和敌人位置；已有存档不回填，默认种子保持不变。
- 用户已追加授权六类自然生态与 15 种方块、山脊河谷和多层洞穴；旧已探索地形保留，上方补空气。
- 用户已选择数据驱动结构定义与可复用建筑模板，覆盖村庄、城堡与小镇及碎石道路。服务端按种子、生态和间距生成，使用现有方块与区块存档，只写未探索区块。定义与模板位于 `server/assets/structures/`，变更时验证跨区块、负坐标、保存重开与既有方块保护。
- 用户已追加授权所有玩家在单人和多人中使用 `/tp`、`/fly` 指令（仅沙盒）；飞行按 Space 上升、Shift 下降、Ctrl 加速、松键悬停。由服务端执行并同步，保留碰撞和坐标边界；飞行模式仅在当前生命/会话有效，不扩展账号权限或存档格式。
- 工业设备阶段演进（均已授权）：
  - 第一至三阶段：储罐、三轴管道、泵、阀门、密闭罐、双流换热器、内置仪表调节、原生 Rust 真实物性与气液平衡（正丁烷/正戊烷 PR78）、物料与能量交换记账、冷热流道隔离。
  - 4A/4B：三维两口弯管、两点自动铺管（最多 32 段、起点保留 32 m）、单层单管支架、参数化竖直罐（直径 2–6、高 3–12）与换热接管检查报告。
  - 5A/5B/5C/5D：二元蒸馏设计器（2–12 块理想板，独立有界后台任务）、三口/五口塔、四口冷凝器、五口再沸器、12 姿态三通、固定 2 m³ 持液再沸与零持液部分冷凝、单入口双出口三通分流。
  - 远景体积流：独立只读多级远景体积流与显示缓存（至少 2 公里，逐方块生成与归约，参考 `refs/voxy` 提交 `5bf33350` 通用思路独立实现，严禁复制分发代码/着色器/资源）。近区保持 49 列 / 392 段、原碰撞/交互范围和未知空间阻挡；未知列临时预览不写探索事实或存档。

## 目标模块边界

| 模块 | 职责与约束 |
| --- | --- |
| `model/` | 工业设备事实、设计、几何、成长与物性输入类型；不依赖协议消息、模拟引擎或网络。 |
| `process/` | 纯 Rust 工业过程、电网、物性与设计求解；仅处理输入数据，不访问世界。服务端负责调度和提交。 |
| `protocol/` | 消息、共享数据类型及协议版本；设备网络记录与领域事实之间显式转换，不依赖窗口、GPU 或网络运行时。 |
| `codec/` | Vest 验证的二进制编码/解码组合器与调色板位布局。 |
| `simulation/` | 客户端与服务端共用的固定步长运动、体素和实体碰撞、网格查询、制作试算、供水与视线规则；保持纯 Rust。 |
| `client-core/` | 状态、输入队列、预测、权威快照协调和未确认输入重放；不依赖窗口、GPU 或 Tokio。 |
| `client/` | 可复用会话和 Quinn/QUIC 传输；管理后台任务、有界队列和连接生命周期，与呈现分离。 |
| `native-desktop/`、`native-client/`、`native-renderer/`、`native-ui/`、`render-*` | 原生 Rust + wgpu 桌面客户端、渲染器、UI 与离线回放/捕获验证。 |
| `godot-extension/`、`godot/` | 保留的旧版 Godot GDExtension 桥接与项目，仅作对照和历史回归。 |
| `server/` | 独立权威服务端：世界、ECS、AI、战斗、生存、工业、车辆与居民、可见性、存档和网络。 |

避免把项目创建在只用于安装验证的外部沙盒中；正式项目和可复现的构建配置应属于本仓库。

## 线程边界与旧版 GDExtension 约束

- 主线程负责窗口、事件循环、UI 与渲染资源操作。后台网络及计算任务只交换纯数据，不跨线程访问窗口或场景对象。
- 不在主线程阻塞等待 Tokio、网络、磁盘或任务结束；网络运行时和任务由会话层统一拥有，不能在每帧重复创建。
- 退出、切换场景、断线和关闭应用时，取消相应任务、释放资源并使旧事件失效，避免旧连接数据污染新会话。
- 旧版 GDExtension 桥接沿用批量快照/区块/事件传递，禁止 panic 穿越 FFI 边界；Windows 更新已加载的扩展 DLL 前先关闭占用它的编辑器或游戏实例，不承诺热重载。

## 模拟、输入与网络不变量

- Rust 共享模拟是玩家运动与玩法碰撞的唯一规则来源；客户端只显示模拟结果。
- 保持 30 Hz 固定模拟步长。渲染帧时间仅供宿主累积调度和画面插值，不能改变服务端固定步长或作为客户端可信 dt。
- 服务端拥有最终权威；`World3d.seq` 表示该玩家最后已执行的输入序号，不是世界 tick；服务端不信任客户端位置。
- 只有输入成功进入有界发送队列后，才能更新待确认动作和本地预测；收到快照后先应用权威状态，再重放未确认输入。
- 本地预测只进入已知可通行空间，处理体素、实体与世界边界；保持未知区块阻挡。
- 保留相邻已完成预测状态间的渲染插值和即时鼠标转向。权威纠正、复活、断线重连与切换会话时重置插值，避免跨越传送位置拖影。
- 菜单、聊天、失焦或释放鼠标时清空相关按键状态；避免 UI 与世界重复响应同一次操作。
- 默认不捕获鼠标。进入世界、恢复焦点、关闭界面或重连时保持光标自由，仅在玩家主动左键点击游戏画面后捕获，首次点击不得触发世界操作。自动化测试、截图和代理验收使用虚拟输入，不得锁定、移动或隐藏用户的桌面鼠标。
- 不把 `hecs::Entity` 或宿主实例 ID 当作协议 ID；保持玩家与 NPC 的 ID 空间分离，地面物品 ID 按区域解释。
- 网络读取任务持续拥有接收流，避免发送事件取消半帧读取；队列有界，每帧消费消息有上限，慢客户端不能阻塞世界广播。
- 断开连接应释放任务并通知对端。保持 TLS 证书验证，客户端使用服务端当前证书，不能通过跳过验证修复连接问题。
- 默认保留现有协议和序列化格式。确需修改消息时，同步处理协议版本（见 `protocol/src/messages.rs`）、两端实现和序列化测试，并明确旧客户端兼容策略。
- **协议 37 细节**：
  - 要求客户端和服务端同时更新，旧协议登录会被拒绝。沿用 4 字节大端长度前缀与 MessagePack 正文，单条消息正文上限 1 MiB（帧头另计），两端均在写入帧头前校验上限。
  - 登录时依次发送 `Welcome3d`、`ClockSync` 和 `ItemCatalog`（[63 项物品](server/assets/items/README.md)）。仅生存模式随后发送一次 `RecipeCatalog`（38 条配方：28 制作、8 拆解、2 修理及练习规则），客户端用本次登录的物品定义校验配方。职业、经验、制作进度和结果随本人世代、背包一起进入 `World3d` 快照，其他玩家不可见。
  - 地面物品超过 1024 件时，登录基线先用 `GroundPage` 分页传输，客户端收到对应 `World3d` 并完成校验后一起发布，后续大集合按移除记录更新。车辆操作、居民交互和委托翻页各自等待本人回执，断线、死亡和继任清空私人面板。
  - 原生随身制作页通过 [Rust 会话](client/src/session/crafting.rs)预检配方、选择职业、开始和取消行动；服务端按模拟步计时，完成时才结算物品和经验。
  - 丧尸按最近在线存活玩家调度：≤16 m 每秒 30 次，16–32 m 每秒 5 次，更远休眠；每名玩家仅同步相对自身 X/Z 偏移 ≤48 m 的丧尸。寻路与听觉由服务端独立计算（开阔地单轴最远传 6/14/20 格），关闭世界音量、`EXA_V7=0` 或改变帧率不影响听觉。

## 渲染、画面、场景与 UI

- 静态地形按区块组织网格，保留隐藏面剔除与增量更新，静态地形与动态实体分开更新，明确资源所有权、复用与释放时机。
- 超过 1024 件的地面物品按模型批量显示（每件仍有独立 ID 和位置，按整批包围盒剔除，材质可能与单件略有差异）；降到 1024 件及以下时恢复逐件显示。
- 自然写实方向：真实石材、木材和柔和日光，简洁低干扰 UI；第三方素材随仓库保留来源、许可和校验信息。
- 原生渲染器（wgpu）的水面、金属、阴影和光照实现与验收记录见[原生渲染器说明](native-renderer/README.md)。旧版 Forward+ 与 SDFGI 结果仅供对照。
- **画面表现、延迟 GI 与回退开关**：
  - `EXA_V7=0`：恢复 V6 静态日光、静态云和无世界音频，并同时关闭 V9。
  - `EXA_V9=0`：关闭 V9 光照对照 V8。V9 默认开启：林下和洞内用附近已知地表估计天光遮挡，叠加低强度漫反射并保留暗部纹理，固定曝光；阴影高/极高两档分别计算近处 38/58 m 内体积光，中低档关闭，低档直射回退；远景按距离染上天色。
  - 水面：近处水面按不透明河床视线深度改变透光率，波纹仅改法线，侧壁保持不透明，远处渐变回粗网格水色；旧版 V9 近水按波纹方向、昼夜和云雨近似天空反射。`EXA_WATER=0` 仅关闭新水面。
  - 旧版 Godot 延迟启用 SDFGI：首载、重连和单帧位移 ≥16 m 时检查目的地；近区未齐暂用直接光照，49 列 392 段就绪且上传排空后按设置启用 SDFGI，保留 36 个绘制帧渐退补光（近区已齐的垂直传送、普通步行与跨列不重启 GI）。
  - 其他分层开关：`EXA_V11=0` 对照 V6 角色造型与动作；`EXA_V6=0` 恢复 V5 角色/掉落箱并移除 V6/V11 手部与动作特效；`EXA_V5=0` 回退 V4 工业模型、材质、仪表（14 m 显示带 1 m 滞回）和面板；`EXA_V4=0` 回到 V3 地表外观（运行中可用 `scene.set_v4_enabled(bool)` 切换）；`EXA_VEGETATION=0` 关闭树冠与地表装饰（建筑不变）。
  - 建筑边界行为：旧存档已探索区域保留原样，跨探索边界的村庄/城堡可能混有两代外观；检查完整新样式须去未探索区域或新建世界。

## MCP 与编辑器工具（旧版 Godot 对照）

- Godot MCP 仅用于检查旧版 `godot/` 场景、资源、脚本、编辑器状态及辅助验证，不能替代 Rust 测试或实际游戏验收。
- 操作前确认 MCP 连接的项目根目录属于本仓库；安装验证项目 `GodotMcpSandbox` 不能作为正式游戏的验收证据。
- 已安装的 Godot-MCP 使用 .NET 编辑器插件；C# 依赖仅用于编辑器工具，不将游戏核心改写为 C#。导出暂存自动排除 MCP 插件及编辑器 `.NET` 配置。
- 入口：`just editor` 打开对照项目。可选 MCP 需要 Godot 4.7.2 .NET、.NET SDK 8 和 `godot-cli@0.33.0`（Godot .NET 编辑器若提示缺 SDK，先将 SDK 8 目录放到 `PATH` 首位）。先运行 `just godot-build`，再运行 `just godot-mcp`；操作前查询 `editor | select projectPath, editedScene` 确认指向本仓库 `godot/`。
- 工具调用被拒绝时如实报告；不能改走 shell、HTTP 或其他路径执行同一项被拒绝的操作。

## 存档与仓库安全

- 保留三维地图存档 `DNG3D001` 标记与默认 `save/world3d.bin` 路径，继续使用 rkyv + memmap2、客户端持久 UUID。
- **[世界 v29](server/src/voxel/regions.rs)**：清单共同提交区块 v3（引用不可变区域文件）、玩家 v1、实体 v2、[工业 v8](server/src/industry_data.rs)（`DNGIND08`）及[车辆和居民归档 v1](server/src/frontier_data.rs)（`DNGFRT01`）。工业归档保存设备编号与下一编号、规格、控制、物料、内能、燃料余额、成品和交换账目；接线、读数、操作回执和进行中的制作不入档。
- **升级、兼容与旧版布局**：
  - 旧版 `DNG3D001` 世界 v1–28 先完整校验，再备份世界文件及当时存在的 `.chunks/`、`.players/`、`.entities/`、`.industry/`、`.frontier/` 目录（`.vN.bak*`），下次成功保存时升级；回退须成套恢复。v1–15 按沙盒迁移，v16 起由存档决定模式。
  - [工业旧档](server/src/voxel/industry.rs)：世界 v1–7 无工业归档，v8–13 依次读取工业 v1–6，v14–27 读取工业 v7（`DNGIND07`）。升级保留设备、控制、物料、内能与旧账，新增燃料、耗电和饮用水账从零开始；历史 `pump_work_j` 含测试动力，不能折算成生存耗电。未知物料保留并暂停；只有同格一根水平管与一架可共享占位；改变物性或能量基准必须定义迁移。
  - **职业、道路与历史版本字段**：
    - 世界 v29 沿用 v27 生存成长记录（UUID、世代、职业、木工/急救/机械经验；v26 及更早从未选职业、零经验开始）与 v26–28 道路规则（新世界及 v25 及更早升级用道路规则 2，已有规则 1 保留，未知规则拒载）。
    - 世界 v26 在小镇记录内追加道路规则、升级前探索列及校验值；v25 在 v24 清单末尾追加小镇规则、结构资源标识、冻结旧探索列与已开始布局（与旧列相交的小镇取消）。
    - 世界 v24 追加当前死者 UUID、世代与死因；v23 追加六处损伤/流血/包扎、下次命中部位序号和失血余量；v22 追加体温、秒内步数、活动步数和低温扣血进度（旧档从 36.80°C 开始）；v20 及更早从零疲劳和零回血进度开始；v19 保留 HP/世代/死亡/遗物（满食水开始）；v16–18 老角色归第一代；v1–16 旧物品名按表转换，未知保留原文可转移不可放置。
- 旧二维 `save/world.bin` 不自动迁移或覆盖。归档缺失、损坏、混版或账目不平必须拒绝加载，严禁静默覆盖原存档；再次保存时保留尚未加载的区域。
- 不用真实 `save/` 做破坏性测试。验证通过 `EXA_SAVE_PATH`、`EXA_CERT_PATH` 和独立端口使用 `target/` 下的隔离目录，检查旧存档使用副本。
- 不提交存档、证书、日志、生成的动态库、构建输出、导出产物或 `.godot/` 缓存。

## 开发环境、构建与运行

### 工具链与链接器

- **Windows**：安装 [Rust stable](rust-toolchain.toml)、Visual Studio C++ 构建工具、Windows SDK 和 `just`，在仓库根目录使用 PowerShell。游戏使用 stable，开发联机和打包脚本另需 nightly（首次使用脚本前运行 `rustup toolchain install nightly --profile minimal --component rustfmt --component clippy`）。
- **Linux**：安装 Rust stable、`just`、C/C++ 构建工具、`pkg-config` 和 ALSA 开发包。运行客户端需要 X11 或 XWayland、Vulkan 驱动、`fontconfig`（含 `fc-match`）和简体中文字体（如 Noto Sans CJK SC）。Linux 剪贴板目前仅在游戏内共享。
- **Cargo 配置（[.cargo/config.toml](.cargo/config.toml)）**：
  - 默认 `target-dir = "target/cargo"`。
  - Windows x64 MSVC 构建默认使用 Rust 工具链自带的 `rust-lld`（仍需 VS C++ 构建工具与 Windows SDK）。排查链接问题时可在当前 PowerShell 会话设 `$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = 'link.exe'` 切回 MSVC，验证后 `Remove-Item Env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER` 恢复默认。
  - 开发和测试默认仅为工作区成员启用增量编译。若本机 Cargo 配置用 `build.incremental = false` 强制关闭，可运行 `cargo exa-dev build --workspace --jobs 2` 或 `cargo exa-dev test -p exa-server --lib --jobs 2` 临时启用工作区增量编译。发布构建沿用普通 `cargo build --release --jobs 2`。
- 大型 Cargo 操作串行运行并使用 `--jobs 2`；不执行 WASM 检查。

### 本地启动命令

| 命令 | 用途 |
| --- | --- |
| `just client` | 构建并运行 [exa-desktop](native-desktop/README.md) 的 `exa`，打开中文首页 |
| `just demo` | 离线漫游 |
| `just build` | 依次构建原生客户端与独立服，输出在 Cargo 目标目录的 `debug/` |
| `just server` | 仅启动独立 Rust 服务端 |
| `just dev` | 构建、启动独立服并使用当前证书自动连接，退出客户端后保存停服 |
| `just export-debug`、`just export-release` | 在 Windows 的 `target/native-package/` 的独立时间戳目录生成 ZIP、摘要与回执 |

- 直接进入生存世界：`cargo +stable run --locked --jobs 2 -p exa-desktop --features desktop --bin exa -- --singleplayer --survival`。
- 离线打包前先执行 `cargo +stable fetch --locked`。
- 旧版 Godot 对照：安装 Godot 4.7.2 并设置 `GODOT_BIN`，使用 `just godot-build` 安装扩展，`just godot-client` 或 `just godot-demo` 打开旧版，`cargo test -p exa-godot --jobs 2` 单测旧扩展。

### 常用环境变量

环境变量优先读取 `EXA_*`，兼容旧 `CDDA_*`。

- 服务与路径：`EXA_BIND`、`EXA_GAME_MODE`（新建独立服模式，默认 `sandbox`）、`EXA_SAVE_PATH`、`EXA_CERT_PATH`、`EXA_IDENTITY_PATH`、`EXA_SETTINGS_PATH`、`EXA_TEST_ADDRESS`。
- 画面与音频调试：`EXA_V7`、`EXA_V9`、`EXA_V11`、`EXA_V6`、`EXA_V5`、`EXA_V4`、`EXA_VEGETATION`、`EXA_WATER`、`EXA_PROBE_MODE`。
- 专项测试与基线：`EXA_HORIZON_QUICK`、`EXA_VISUAL_PATH`、`EXA_PERF_LABEL`、`EXA_KEEP_FIXTURE`、`EXA_ROAD_FIXTURE`、`EXA_VILLAGE_FIXTURE`、`EXA_THERMAL_FIXTURE`、`EXA_RESCUE_FIXTURE`、`EXA_RESCUE_ROLE`、`EXA_UTILITY_FIXTURE`。

### 导出与发布

- **原生发布流程**：[手动发布工作流](.github/workflows/release.yml)生成原生 Release 包（ZIP 和 `SHA256SUMS.txt`），校验解压内容、客户端版本和独立服启动保存；勾选 `draft` 可保留草稿，已有 Release 不覆盖。GPU、输入、双窗口和成品联机仍需在 Windows 桌面单独验证。详见[独立包验收](docs/r10/native-package.md)。
- **无图形打包检查**：`just scripts-check` 和 `just scripts-test` 检查脚本、运行资源和错误日志处理。
- **旧版 Godot Windows 导出**：
  - 安装 Godot 4.7.2 标准版 x86_64 模板至 `%APPDATA%\Godot\export_templates\4.7.2.stable\`。关闭占用 DLL 的编辑器和游戏，串行运行 `just godot-export-debug`、`just godot-export-release`（均使用 `--headless --audio-driver Dummy`，暂存含 `godot/audio/`，任一阶段输出 `ERROR:` 即失败）。
  - 产物在 Cargo 目标目录的 `export-debug/` 和 `export-release/`（全局缓存时用 `(cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).target_directory` 定位）。各包保留配套 EXE、PCK 和 DLL，验包核对 PCK 的 `audio/*.wav.import` 和 `.sample`、模板及 DLL 哈希，不携带 MCP、测试或凭据。
  - **导出复跑**：打包后再为每个图形进程指定全新 `APPDATA` / `LOCALAPPDATA`。每档在独立目录运行 `.\exa.exe --rendering-method forward_plus --audio-driver Dummy --disable-vsync --max-fps 60 --resolution 960x600 -- --singleplayer --survival --capture <截图绝对路径> --capture-frames 360` 两次（复用显式 `EXA_SAVE_PATH`、`EXA_IDENTITY_PATH`、`EXA_SETTINGS_PATH`），第三次换 `--connect` 联机。核对 `CAPTURE_DISTANT` 中 `loaded_sections` 为 392 及 `coverage_ratio` / `roots_covered` / `roots_total`。

## 后续工作

- 按 `PLAN.md` 与 `docs/r10/` 补齐 Windows 实机输入、窗口、双客户端交互及独立包验收，保持每项结果可验证。
- 修改模块时保留仍需使用的逻辑和测试，不以空场景、静态演示或只有移动的原型代替完整玩法。
- 同步维护构建、测试、导出与文档口径，避免保留失效命令。

## 验证与完成标准

- 形式化验证沿用 [Verus 工具链与验证入口](verification/README.md)。后续二进制解析与序列化适合使用组合器时优先使用 Vest，保留既有协议和存档兼容性。验证生产逻辑，区分已证明性质与原生测试覆盖。
- 串行运行 `just check`、`just test` 和 `just scripts-test`。Windows 和 Linux 默认检查和测试均包含桌面特性。修改网络会话时运行 `just test-multiplayer` 的真实 QUIC 集成测试。
- Headless 可验证加载与脚本，但画面、输入、窗口及 GPU 效果必须在实际图形会话中验证。
- 功能验收至少包含：离线漫游；走路、跳跃和碰撞；鼠标与 UI 焦点；两客户端连接、移动同步及纠正；近战、敌人攻击、拾取、背包、聊天、复活/继任；断线、重连和退出清理；地图存档兼容、坏档保护与 TLS 失败行为（隔离目录）。
- 测试应验证行为和边界；随机战斗等逻辑使用可控输入，避免概率性断言。
- 仅修改文档时无需运行全量构建；检查 Markdown、链接、差异及 `git diff --check`。提交前检查暂存范围与 `git diff --cached --check`；交付时准确说明完成范围、验证结果和限制。

### 常用验证入口与形式化验证

- **原生与跨平台检查**：串行执行 `just check`、`just test` 和 `just scripts-test`。Linux 另有 X11 窗口联机与 Vulkan 回读记录，Windows GNU 交叉包只用于静态复核。详见 [R7 行为验收矩阵](docs/r10/test-matrix.md#r7-行为验收矩阵)和[独立包验收](docs/r10/native-package.md)。旧档测试只用隔离副本。
- **Rust 形式化验证**：安装[指定版本的 Verus](verification/README.md) 后，在仓库根目录运行 `just verus`（覆盖世界时钟、日历换算、背包操作、箱子双向转移、地面与遗物拾取、生存死亡结算、下一代创建、区块调色板编解码和内存压缩读写、输入确认与重放、[铺管事务与工业组提交](verification/README.md#v6-工业铺管与后台提交)、[存档调度和蒸馏任务](verification/README.md#v7-地形与调度)）。另运行 `just vest` 验证[存档公共文件头](verification/README.md#v8-存档公共文件头)、[网络帧](verification/README.md#v9-网络帧)、[区块坐标、远景覆盖与网格槽位](verification/README.md#v7-地形与调度)、[远景瓦片载荷和接收条件](verification/README.md#v10-远景瓦片载荷)及[区块调色板位布局与逐字往返](verification/README.md#v11-区块调色板位布局)。普通 `just check` / `just test` 无需安装 Verus。
- **常用快捷配方**（运行 `just` 查看全部命令）：

| 范围 | 命令 |
| --- | --- |
| 格式、严格 Clippy、Rust 测试、脚本测试、构建 | `just check`、`just test`、`just scripts-test`、`just build` |
| 真实 QUIC、旧版扩展加载、双桥接实例 | `just test-multiplayer`、`just godot-build`、`just godot-smoke`、`just godot-multiplayer` |
| 生存全流程（旧版 Godot） | `just godot-survival`、`just godot-survival-graphics` |
| 箱子、编辑、指令（旧版 Godot） | `just godot-containers`、`just godot-editing`、`just godot-commands` |
| 工业回路、换热、单元运行（旧版 Godot） | `just godot-industry-flow`、`just godot-industry-thermal`、`just godot-industry-units`（追加 `-graphics` 做图形检查） |
| 画面、2 公里远景、短程流送（旧版 Godot） | `just godot-visuals`、`just godot-distant`、`just godot-streaming-perf` |

### 旧版回归与对照

以下保留历史版本的 Rust 专项和 Godot 复现步骤（按 `just godot-build` 安装扩展，独立 `target/` 隔离目录，虚拟输入）。

- **R7 从采集到驾驶**：使用空隔离目录，独立服设 `EXA_GAME_MODE=survival` 及独立 `EXA_BIND`/`EXA_SAVE_PATH`/`EXA_CERT_PATH`；客户端设 `EXA_TEST_ADDRESS`、同证书路径及隔离 `EXA_IDENTITY_PATH`/`EXA_SETTINGS_PATH`。安装 Debug 扩展并导入工程后运行 `godot --headless --path godot --audio-driver Dummy --max-fps 60 --script res://tests/survival_drive.gd`，核对退出码 0、无脚本错误且含 `R7_SURVIVAL_DRIVE_RESULT=PASS`。
- **R6 生存供电与供水**：串行执行以下三项并核对退出码与执行数，分别检查[设备配方与练级](server/tests/recipe_progression/industry.rs)、[旧档升级与坏档保护](server/src/voxel/survival/utility_tests.rs)、[真实 QUIC 操作与争用](client/tests/multiplayer/utility.rs)：
  ```powershell
  cargo test -p exa-server --test recipe_progression --jobs 2 industry::
  cargo test -p exa-server --lib --jobs 2 voxel::survival::utility_tests::
  cargo test -p exa-client --test multiplayer --jobs 2 utility:: -- --test-threads=1
  ```
  图形专项按[生存供电与供水验收手册](godot/tests/UTILITIES.md)运行 `utility_construction.gd`、`utility_operation.gd`、`utility_sandbox.gd`、[停服账目核对](server/src/voxel/utility_graphics/audit.rs)与[独立服双窗口](client/tests/multiplayer/utility/peer/graphics.rs)。
- **R5 随身制作**：按[随身制作验收](godot/tests/CRAFTING.md)运行 Rust、真实 QUIC 和 Godot 源码测试；配方与练习说明见[配方说明](server/assets/recipes/README.md)。
- **默认忽略项（15 项）**：`just test` 默认忽略 15 项（R6 七项、R5 三项、以及冷预览/城堡起点/生存远行流送/双窗口城堡/双窗口争抢五项）。冷预览吞吐：`cargo test -p exa-server --lib --jobs 2 network::distant::tests::cold_preview_256_columns -- --ignored --exact --nocapture`。逐条核对 `1 passed`、`0 ignored`。
- **聚落丧尸**：`cargo test -p exa-server --lib --jobs 2 -- population:: keep_preview warehouse_fight expedition_density expedition_village_and_castle_density --nocapture --test-threads=1`，配合 `just test-multiplayer`。
- **冷启动与城堡遭遇**：先运行 `just godot-build`、`just godot-smoke`，每个图形进程使用独立用户目录，通过 `voxel::population::authority::keep_graphics_start -- --ignored --exact`（设 `EXA_KEEP_FIXTURE`）建检查点后逐个运行 `immediate`、`menu`、`cancel`、`cli`、`town`、`survival`、`static`（`startup.gd`、`town.gd`、`zombie_encounter.gd` 及 `--capture`），核对 `STARTUP_RESULT=PASS`、`ENCOUNTER_RESULT=PASS`、`CAPTURE_DISTANT`（392 段）和 `ENCOUNTER_EVIDENCE`。
- **丧尸感知、寻路与调度**：`cargo test -p exa-server --lib --jobs 2 -- navigation:: acoustics npc committed_edits cross_chunk_build_remove configure_revision routed_build rejected_route signed_columns expedition_bridge_survival pursuit --nocapture --test-threads=1`，另用 `just test-multiplayer` 核对双端一致状态。
- **生存远行与持久化**：
  ```powershell
  cargo test -p exa-server --lib --jobs 2 expedition -- --nocapture --test-threads=1
  cargo test -p exa-server --lib --jobs 2 network::expedition::expedition_streaming -- --exact --ignored --nocapture
  ```
- **双窗口城堡遭遇与双窗口争抢继任**：在 Windows 图形桌面将 `GODOT_BIN` 设为 Godot 4.7.2 主程序绝对路径（不用 `_console.exe`），执行 `just godot-build` 和 `just godot-smoke` 后分别运行：
  ```powershell
  cargo test -p exa-server --lib --jobs 2 voxel::zombie_tests::zombie_graphics -- --ignored --exact --nocapture
  cargo test -p exa-server --lib --jobs 2 voxel::expedition_tests::expedition_graphics -- --ignored --exact --nocapture
  ```
  核对 `ZOMBIE_AUDIT=PASS` / `ZOMBIE_PEER_RESULT=PASS`（`target/r4-g1/`）与 `EXPEDITION_AUDIT=PASS` / `EXPEDITION_RESULT=PASS`（`target/r3f/`）。
- **道路与小镇**：
  - 道路：`cargo test -p exa-server --lib --jobs 2 road -- --nocapture --test-threads=1`，图形用 `EXA_ROAD_FIXTURE` + `road_bridge_trip` 后跑 `res://tests/town.gd`（结束后清除变量）。
  - 小镇：`cargo test -p exa-server --lib --jobs 2 town -- --nocapture` + `just test-multiplayer`，图形跑 `res://tests/town.gd`，核对 `TOWN_RESULT=PASS` 与 `TOWN_EVIDENCE`（`target/r3d/`）。
- **生存服务端与村庄/寒区图形回归**：
  - 生存模块：`cargo test -p exa-server --lib --jobs 2 -- voxel::injury:: voxel::thermal:: voxel::recovery:: voxel::needs:: voxel::survival:: voxel::editing::`。
  - 村庄生存：`EXA_VILLAGE_FIXTURE` + `village_survival_walk_fixture_and_kitchen_shelter` 后运行 `res://tests/village.gd`（核对 `VILLAGE_EVIDENCE`）。
  - 寒区庇护：`EXA_V7` 取 `1`/`0`，`EXA_THERMAL_FIXTURE` + `cold_shelter_graphics_fixture` 后运行 `res://tests/survival.gd`。
- **V12 界面与操作提示**：先跑下方[界面回归](#界面回归)，再执行 `godot --path godot --resolution 1280x800 --audio-driver Dummy --disable-vsync --max-fps 60 --script res://tests/review_v12.gd`（输出 `target/v12/`，`V12_PATH` / `V12_TIME`）。
- **V11 角色与第一人称动作**：跑 `just godot-build`、导入、V6 无窗口专项与 `res://tests/render_update_cache.gd` 后串行在 `EXA_V11=0` 与默认档运行 `res://tests/review_v11.gd`（`target/v11/`，`V11_PATH` / `V11_COST` / `V11_TIME`）。
- **V10 建筑与地表**：跑 `res://tests/structures.gd` 与图形参数下的 `vegetation.gd`、`vegetation_shader.gd`、`vegetation_world.gd -- --tank-only`，再串行运行 `res://tests/review_v10.gd -- --sites` 和 `res://tests/review_v10.gd`（`target/v10/`，`V10_PATH` / `V10_COST`）。
- **V9 光影短测**：在 `EXA_V7=1` 下分别以 `EXA_V9=1` 和 `0` 运行 `res://tests/review_v9.gd`、`res://tests/review_v9.gd -- --river`，并运行 `res://tests/quality_gi.gd -- --diagnostic-60`（输出 `target/v9/` 与 `river.csv`）。
- **V13 流送、V8 基准、画质对照与 GI 探针**：
  - 使用 60 FPS 诊断上限（`--max-fps 60 --disable-vsync --accurate-breadcrumbs -- --diagnostic-60`，核对 `BENCHMARK_CAP`/`HORIZON_CAP`/`STABILITY_CAP` 为 60；遇 Vulkan 设备丢失立即停止并保留现场）：
    ```powershell
    $env:EXA_V7 = '1'
    $view = @('--path','godot','--rendering-method','forward_plus','--audio-driver','Dummy','--disable-vsync','--max-fps','60','--resolution','1280x800','--accurate-breadcrumbs')
    $env:EXA_PERF_LABEL = 'stream1'; godot @view --script res://tests/streaming_performance.gd -- --diagnostic-60
    $env:EXA_PERF_LABEL = 'stream2'; godot @view --script res://tests/streaming_performance.gd -- --diagnostic-60
    $env:EXA_PERF_LABEL = 'scene';   godot @view --script res://tests/scene_performance.gd -- --diagnostic-60
    ```
  - 输出位于 `target/v8-final/<标签>-<时间>-<PID>/`（`metrics.json`、截图与隔离世界，种子 12345）。替换为 `quality_performance.gd`（可加 `--hold-high`）测四档画质；`quality_gi.gd` 查 GI 重建亮度；`quality_settings.gd` 在 `EXA_V7=1/0` 各跑一次。
  - GI 探针（输出 `target/terrain-gi/frames.csv`）：设 `EXA_PROBE_MODE` 为 `normal`（兼容 `delayed`）、`legacy`、`off`、`continuous`、`paced` 或 `flora`，运行 `res://tests/terrain_gi_probe.gd`。基准 `gi_resets` 统计地形就绪后实际恢复 GI 的次数。
  - **指标口径**：`phases` 记录毫秒分位数与长帧；`frame` 含限帧等待，`cpu` 为主场景单次处理，`terrain` 含主线程近远区处理，`upload` 仅计非空 ArrayMesh 帧，`mesh` 仅计其中网格构造；`drain_ms` 为阶段开始至 392 段齐备且队列为空（-1 表示无更新或未排空）。V13 每帧近远合计至多两次、2 ms 软预算，`near_queue`/`near_work`/`near_ready_wait` 不可加入帧时间，`near_worker.work_us` 含作废结果，`reused` 计跳过重复通知的未变空气段；远景 `vertices` 沿用展开计数。
- **V8 长时探索**：先 `--smoke` 再完整版（两会话各 10×30 s，短档 2×5 s），核对退出码 0 与 `STABILITY_RESULT=PASS`（输出 `target/v8-stability/<时间>-<PID>/` 的 `events.jsonl` 与 `metrics.json`）：
  ```powershell
  godot @view --script res://tests/stability_v8.gd -- --diagnostic-60 --smoke
  godot @view --script res://tests/stability_v8.gd -- --diagnostic-60
  ```
- **V8 完整远景**：清除 `EXA_HORIZON_QUICK`（临时快速回归可设为 `1`），设 `EXA_VISUAL_PATH`，运行 `cargo test -p exa-server --jobs 2 ecology_sites_cover_materials_and_emit_graphics_fixture` 后跑 `godot @view --script res://tests/distant.gd -- --diagnostic-60`（核对 `progress.json`、`metrics.json` 与无雾对照图；冷加载 1800 s、全程 2400 s 上限）。
- **V7 实景对照**：在 `target/v7e/` 使用隔离 `EXA_SETTINGS_PATH`，依次运行 `weather_driver.gd`、`world_audio.gd -- --wav`、`zombie_audio.gd`、`sky_cycle.gd`、`weather_surface.gd`，再以 `EXA_V7=1/0` 跑 `review_v7.gd`（输出 `mix.wav`、`river.wav` 及 08:00/11:36/13:06 截图）。
- **V6 角色、持物与动作**：导入后无头运行 `actor_visual`、`item_visual_v6`、`first_person_view`、`action_effects`、`wiring_v6`，再以 `EXA_V11=0` + `EXA_V6=0/1` 跑 `review_v6.gd`（输出 `target/v6e/`），以及 `just godot-survival-graphics`、`just godot-industry-graphics`、`just godot-industry-route-graphics`。
- **V5 工业设备**：在 `EXA_V5=0` 与默认档分别无头运行 `industry_models_v5.gd`、`industry_materials_v5.gd`、`industry_instruments.gd`、`industry_texture_cost.gd`（5 次），图形运行 `industry_dashboard_v5.gd` 与 `industry_models.gd -- --gallery --profile`（输出 `target/v5e/`），及全套 `just godot-industry*-graphics` / `distillation` / `column` / `column-loop` 图形测试。
- **V4/V3/V2 地表、植被与水面**：先运行 `just test` 或 `just godot-ecology` 生成生态点，再运行 `just godot-smoke`、`water.gd`、`just godot-lighting`、`river.gd`、`vegetation.gd`、`vegetation_shader.gd`、`vegetation_world.gd`、`surface_v4.gd`、`vegetation_world.gd -- --v4`（相关回归 `just godot-surface-details`、`just godot-weathering`、`just godot-ecology`）。

### 生存双窗口复测

完成 `just godot-build` 和导入后，在 PowerShell 中准备独立编号目录（两名角色位于同一雪地平台，角色 1 濒临失温，角色 2 仅剩一格口粮空位）：

```powershell
$env:EXA_RESCUE_FIXTURE = (Get-Date -Format yyyyMMddHHmmss)
cargo test -p exa-client --test multiplayer --jobs 2 survival_partial_remains
$dir = (Resolve-Path "target/rescue-quic/$env:EXA_RESCUE_FIXTURE").Path
Remove-Item Env:EXA_RESCUE_FIXTURE
$env:EXA_SAVE_PATH = "$dir/world3d.bin"
$env:EXA_CERT_PATH = "$dir/server.cert.der"
$env:EXA_BIND = '127.0.0.1:29641'
$env:EXA_TEST_ADDRESS = $env:EXA_BIND
```

在当前终端运行 `just server`。另开两个终端，设置相同的 `EXA_CERT_PATH` 和 `EXA_TEST_ADDRESS`，先后将 `EXA_RESCUE_ROLE` 设为 `2`、`1`，各自运行 `godot --path godot --audio-driver Dummy --max-fps 60 --resolution 800x500 --script res://tests/survival_peer.gd`。两端均须输出 `GODOT_SURVIVAL_RESULT=PASS`，并检查目录下三张截图后按 Ctrl+C 停服。

### 界面回归

在仓库目录使用已安装的旧版扩展，无头运行 `godot --headless --audio-driver Dummy --path godot --script res://tests/<脚本>.gd`（均在 `target/` 隔离配置与世界，不占用桌面鼠标）：

- `interface_feedback.gd`：串联菜单、HUD、箱子、设备、蒸馏与重连，核对退出码 0 且含 `INTERFACE_FEEDBACK=PASS`。
- `menu.gd`（布局、数字输入、焦点、展示隔离）、`interface_scale.gd`（缩放、旧配置、转向）、`hud.gd`（准星、生命、耐久、分类与图标）、`item_visual_v6.gd`（手持与掉落物 3D 模型）。
- `industry_preview.gd`（接口方向、材质隔离、提示优先级）、`distillation.gd`（稳态求解、图表联动、导入、缩放、取消）。
- 生存供水专项：`utility_bridge.gd`、`utility_preview.gd`、`utility_ui.gd`（每次先单独运行 `cargo test -p exa-client --test multiplayer --jobs 2 utility::utility_bridge_fixture -- --ignored --exact --nocapture`，将输出 UUID 设为 `EXA_UTILITY_FIXTURE`，每份起点仅用一次）。
- 配套配方：`just godot-containers`、`just godot-industry`、`just godot-industry-route`、`just godot-column`、`just godot-column-loop`。
- 图形截图：`godot --path godot --resolution 1280x800 --audio-driver Dummy --disable-vsync --max-fps 60 --script res://tests/containers.gd`（保存至 `CONTAINER_CAPTURE_DIR`，宽屏 1152×720 无黑边）。

## 内部文档与资产参考

- [架构与验收进度](PLAN.md) · [运行时状态机索引](STATE_MACHINES.md) · [原生桌面端](native-desktop/README.md) · [原生渲染器](native-renderer/README.md) · [R7 行为验收矩阵](docs/r10/test-matrix.md) · [独立包验收](docs/r10/native-package.md) · [Windows 原生包说明](docs/r10/windows.md) · [形式化验证](verification/README.md)
- [物品定义](server/assets/items/README.md) · [配方定义](server/assets/recipes/README.md) · [结构模板](server/assets/structures/README.md) · [工业模型](art/industry/README.md) · [热物性数据与数值限制](server/assets/thermo/README.md) · [IChemE 许可](server/assets/thermo/LICENSE-IChemE) · [Poly Haven 纹理许可](godot/materials/textures/LICENSE.md) · [素材来源与校验值](godot/materials/textures/sources.json)
- 历史参考：[R1-A 完整说明](https://github.com/Itsusinn/exa/blob/0d52dae735977d994f4d7b26c5d1539a49a37fa2/README.md) · [Godot 线程安全说明](https://docs.godotengine.org/en/stable/tutorials/performance/thread_safe_apis.html)
