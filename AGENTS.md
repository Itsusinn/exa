# 项目协作约定与开发手册

## 开始工作

- 项目名为 `exa`，GitHub 仓库为 `Itsusinn/exa`；可执行文件、发布包与 Cargo 包使用 exa 名称，环境变量只使用 `EXA_*`。改名不改变协议和存档格式，不重置既有 UUID、设置或设计文件。
- 本文件适用于整个仓库；修改子目录前，检查是否有更具体的 `AGENTS.md` 或 `LLM.md`。
- 先阅读本文件（`AGENTS.md`）了解开发环境、构建、运行、调试开关与验证方式，阅读 `PLAN.md` 了解架构与验收进度；需要核对玩家操作与终端用户口径时查阅 `README.md`。根目录当前没有 `LLM.md`；若以后添加，应一并阅读。
- **`README.md` 面向终端用户（玩家与局域网开服者），不应涉及技术细节**：不得在 `README.md` 中写入源码构建、工具链与链接器配置、Cargo/just/验证脚本命令、调试环境变量、协议帧格式与内部版本号、存档二进制字段布局或渲染/着色器实现细节。此类面向代理与开发者的内容统一维护在 `AGENTS.md`，架构与验收记录维护在 `PLAN.md`。
- 先检查 Git 状态，保留已有修改，包括未跟踪的项目文件。不要擅自重置、丢弃或覆盖；迁移相关代码时应保留这些改动的行为。用户明确要求提交全部修改时，应包含已有的项目改动。
- 并行开发按可独立交付的模块分工，同一模块的实现、精简测试和专项验证交给同一负责人。小改动和整合复核由当前代理直接完成，避免按文件或函数反复启动子代理。
- 使用中文沟通，提交信息使用英文并遵循 Conventional Commits，标题采用 `type(scope): description`，作用域可省略。仅在用户授权时提交或推送；提交授权不等于推送授权。
- 代码注释、变量名和调试信息只用英文。面向玩家的中文提示与调试输出分开处理，验证本地化的测试保留真实界面文案。
- `scripts/` 下的所有可执行脚本统一使用 `cargo script`（`cargo +nightly -Zscript scripts/<name>.rs`），不新增 PowerShell、Python 或 Shell 脚本入口；可复用 Rust 辅助代码放在 `scripts/support/`。脚本调用项目 Cargo 时使用仓库 stable 工具链，大型构建仍串行且 `--jobs 2`。
- 架构已全面切换为原生 Rust + wgpu 桌面端，旧版 Godot 工程与 GDExtension 桥接已移除。工作区成员统一放在 `crates/<职责名>/`，Cargo 包名为 `exa-<职责名>`。例如 `crates/client-session/` 对应包 `exa-client-session`，Rust 代码中用 `exa_client_session` 引用。共享音频、模型和材质原件统一存放在 `assets/`。其他影响架构、依赖体系或玩法范围的选择，应先说明取舍并询问；常规实现细节自行处理。

## 本轮范围与已确认方向

- **唯一客户端入口为原生 Rust + wgpu（winit + wgpu + egui）**，单人和多人共用独立 Rust 权威服务端（`crates/server/`），Windows 与 Linux 桌面并行维护。
- 保留 Rust stable、Cargo workspace、`just`、服务端 `hecs` 与经过 TLS 验证的 Quinn/QUIC。独立服务端不依赖窗口系统、GPU 或动态库。
- 保留并扩展现有玩法：连续移动、跳跃、碰撞、近战、敌人、拾取、背包、聊天、死亡复活、多人同步、生存生理（食水、疲劳、体温、受伤与包扎、遗物与世代）、随身制作与职业、生存供电与双罐净水、车辆与居民委托、沙盒工业与蒸馏设计器。
- 昼夜、天气与世界音频使用唯一默认表现路径。沿用服务端日历与时间尺度，客户端按同步时刻和已知地表呈现日月、云、雨雪、湿润、水面、环境声和本人脚步。仅调节独立世界音量，不改变系统音量或 Master，不增加天气玩法、协议字段或存档事实。
- 用户已追加授权生存式方块编辑：左键破坏并获得对应方块，右键消耗当前快捷栏方块，F 保留近战；非空箱子禁止破坏。服务端校验并同步，地形和物品沿用现有存档共同保存。
- 用户已追加授权按需持续扩展世界：X/Z 支持正负坐标，高度 128，仅保留技术坐标上限。使用稀疏区块，以玩家权威位置提前生成/发送附近区块，显式卸载远处客户端区块；保存已探索区域，迁移先验证并保留旧存档备份。
- 用户已追加授权出生区域自动生成：新世界统一使用自然地形与结构生成，按实际地表选择安全出生点、箱子、补给和敌人位置；已有存档不回填，默认种子保持不变。
- 用户已追加授权六类自然生态与 15 种方块、山脊河谷和多层洞穴；旧已探索地形保留，上方补空气。
- 用户已选择数据驱动结构定义与可复用建筑模板，覆盖村庄、城堡与小镇及碎石道路。服务端按种子、生态和间距生成，使用现有方块与区块存档，只写未探索区块。定义与模板位于 `crates/server/assets/structures/`，变更时验证跨区块、负坐标、保存重开与既有方块保护。
- 用户已追加授权所有玩家在单人和多人中使用 `/tp`、`/fly` 指令（仅沙盒）；飞行按 Space 上升、Shift 下降、Ctrl 加速、松键悬停。由服务端执行并同步，保留碰撞和坐标边界；飞行模式仅在当前生命/会话有效，不扩展账号权限或存档格式。
- 工业设备阶段演进（均已授权）：
  - 第一至三阶段：储罐、三轴管道、泵、阀门、密闭罐、双流换热器、内置仪表调节、原生 Rust 真实物性与气液平衡（正丁烷/正戊烷 PR78）、物料与能量交换记账、冷热流道隔离。
  - 4A/4B：三维两口弯管、两点自动铺管（最多 32 段、起点保留 32 m）、单层单管支架、参数化竖直罐（直径 2–6、高 3–12）与换热接管检查报告。
  - 5A/5B/5C/5D：二元蒸馏设计器（2–12 块理想板，独立有界后台任务）、三口/五口塔、四口冷凝器、五口再沸器、12 姿态三通、固定 2 m³ 持液再沸与零持液部分冷凝、单入口双出口三通分流。
  - 远景体积流：独立只读多级远景体积流与显示缓存（至少 2 公里，逐方块生成与归约，参考 `refs/voxy` 提交 `5bf33350` 通用思路独立实现，严禁复制分发代码/着色器/资源）。[近区](crates/protocol/src/voxel/near.rs)以玩家所在列为中心，最多 49 列 / 392 段，在世界边界按合法列裁剪。保持原碰撞和交互范围，未知空间仍阻挡移动，未知列临时预览不写探索事实或存档。

## 目标模块边界

| 模块 | 职责与约束 |
| --- | --- |
| `crates/model/` | 玩家输入、运动与伤势、背包、世界坐标、车辆动作、工业设备事实、设计、几何、成长与物性输入类型。独立于协议消息、模拟引擎和网络。 |
| `crates/item-catalog/` | 编译并校验物品表，供权威服、离线漫游和中文名称显示共用。在线物品属性来自本次登录。 |
| `crates/industry/` | 纯 Rust 工业过程、电网、物性与设计求解；仅处理输入数据，不访问世界。服务端负责调度和提交。 |
| `crates/protocol/` | 消息、协议版本、序列化适配和共享领域类型的兼容导出。设备网络记录与领域事实之间显式转换，车辆请求校验后只将视角和动作交给模拟。不依赖窗口、GPU 或网络运行时。 |
| `crates/codec/` | Vest 验证的二进制编码/解码组合器与调色板位布局。 |
| `crates/simulation/` | 客户端与服务端共用的固定步长运动、体素和实体碰撞、网格查询、制作试算、供水与视线规则。保持纯 Rust，工作区生产依赖限于 `exa-model`。 |
| `crates/client-state/` | 状态、输入队列、预测、权威快照协调和未确认输入重放；不依赖窗口、GPU 或 Tokio。 |
| `crates/client-session/` | 可复用会话和 Quinn/QUIC 传输；管理后台任务、有界队列和连接生命周期。只持有单人启动接口与非阻塞控制句柄。 |
| `crates/client-runtime/` | 控制器与宿主，负责输入和焦点、固定步调度、场景切换与渲染视图。[地形覆盖](crates/client-runtime/src/terrain/coverage.rs)只用协议类型和标准库选择近远景，管理上传票据、驻留与回退。宿主管理网格和 GPU 资源。 |
| `crates/local-server/` | 由桌面注入单人启动函数，在工作线程中锁定存档、监听回环 QUIC、运行同一权威服并在停服后保存。 |
| `crates/desktop/`、`crates/renderer/`、`crates/ui/` | 正式桌面入口、wgpu 渲染器与 egui 界面。 |
| [industry-fixtures](crates/industry-fixtures/)、[snapshot-fixtures](crates/snapshot-fixtures/)、[host-fixtures](crates/host-fixtures/) | 只作开发依赖。分别提供工业布局和设计报告样本、客户端协议快照、原生回环服和隔离存档。 |
| `assets/` | 编译期嵌入与打包共享原件：22 份原始 WAV（`assets/audio/`）、工业设备 GLB（`assets/industry/chemical_equipment.glb`）与 Poly Haven 纹理及许可（`assets/textures/`）。 |
| `crates/server/` | 独立权威服务端：世界、ECS、AI、战斗、生存、工业、车辆与居民、可见性、存档和网络。 |

避免把项目创建在只用于安装验证的外部沙盒中；正式项目和可复现的构建配置应属于本仓库。

### 依赖检查

- [层级规则](scripts/layers.json)按 Cargo 包名列出允许的工作区直接依赖。新成员须归层，依赖只能指向[检查器](scripts/check_layers.rs)中排在前面的层。普通、可选、构建、可选构建依赖分别用 `normal`、`optional`、`build`、`optional_build`。所有平台的声明都要检查，开发依赖只用于测试等开发目标。
- `just layers` 通过 `cargo_metadata` 解析 stable Cargo 的锁定元数据检查所有特性，拒绝未列明的依赖、未使用的许可和未归类的本地生产依赖。`just check` 自动执行。用 `just layers --base origin/main` 复核合并基线，已有包不能换层或扩大依赖许可。检查器先按改名表对齐基线中的包名及其依赖，再比较仍在工作区的包。基线尚无规则文件时只校验当前规则。[CI](.github/workflows/verus.yml) 对推送和拉取请求执行基线比较及分包构建。
- `State`、`Session`、`Controller` 和 `View` 各层的生产依赖树均须与权威服和单人适配层隔离。共享测试包归入 `TestSupport` 层，其他包只能在 `[dev-dependencies]` 中引用，检查器同时检查间接依赖与构建依赖。
- `cargo tree --locked -p exa-simulation -e normal` 列出的工作区依赖应只有 `exa-model`。共享模拟使用模型定义，禁止经直接或间接生产依赖引入 `exa-protocol`。
- `exa-client-state`、`exa-client-session`、`exa-client-runtime`、`exa-ui`、`exa-renderer` 的生产依赖树均不得引入 `exa-server` 或 `exa-local-server`。真实单人服测试用开发依赖。正式桌面启用 `desktop`，由 [main](crates/desktop/src/main.rs) 装配。分包验证命令见[原生回归](docs/r10/acceptance.md#原生回归)。

## 线程边界

- 主线程负责窗口、事件循环、UI 与渲染资源操作。后台网络及计算任务只交换纯数据，不跨线程访问窗口或 GPU 对象。
- 不在主线程阻塞等待 Tokio、网络、磁盘或任务结束；网络运行时和任务由会话层统一拥有，不能在每帧重复创建。
- 退出、切换场景、断线和关闭应用时，取消相应任务、释放资源并使旧事件失效，避免旧连接数据污染新会话。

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
- 默认保留现有协议和序列化格式。确需修改消息时，同步处理协议版本（见 `crates/protocol/src/messages.rs`）、两端实现和序列化测试，并明确旧客户端兼容策略。
- **协议 37 细节**：
  - 要求客户端和服务端同时更新，旧协议登录会被拒绝。沿用 4 字节大端长度前缀与 MessagePack 正文，单条消息正文上限 1 MiB（帧头另计），两端均在写入帧头前校验上限。
  - 登录时依次发送 `Welcome3d`、`ClockSync` 和 `ItemCatalog`（[63 项物品](crates/item-catalog/items/README.md)）。仅生存模式随后发送一次 `RecipeCatalog`（38 条配方：28 制作、8 拆解、2 修理及练习规则），客户端用本次登录的物品定义校验配方。职业、经验、制作进度和结果随本人世代、背包一起进入 `World3d` 快照，其他玩家不可见。
  - 地面物品超过 1024 件时，登录基线先用 `GroundPage` 分页传输，客户端收到对应 `World3d` 并完成校验后一起发布，后续大集合按移除记录更新。车辆操作、居民交互和委托翻页各自等待本人回执，断线、死亡和继任清空私人面板。
  - 原生随身制作页通过 [Rust 会话](crates/client-session/src/session/crafting.rs)预检配方、选择职业、开始和取消行动；服务端按模拟步计时，完成时才结算物品和经验。
  - 丧尸按最近在线存活玩家调度：≤16 m 每秒 30 次，16–32 m 每秒 5 次，更远休眠；每名玩家仅同步相对自身 X/Z 偏移 ≤48 m 的丧尸。寻路与听觉由服务端独立计算（开阔地单轴最远传 6/14/20 格），关闭世界音量或改变帧率不影响听觉。

## 渲染、画面、场景与 UI

- 静态地形按区块组织网格，保留隐藏面剔除与增量更新，静态地形与动态实体分开更新，明确资源所有权、复用与释放时机。
- 超过 1024 件的地面物品按模型批量显示（每件仍有独立 ID 和位置，按整批包围盒剔除，材质可能与单件略有差异）；降到 1024 件及以下时恢复逐件显示。
- 自然写实方向：真实石材、木材和柔和日光，简洁低干扰 UI；第三方素材随仓库保留来源、许可和校验信息（[assets/textures/](assets/textures/)）。
- 原生渲染器（wgpu）的水面、金属、阴影和光照实现与验收记录见[原生渲染器说明](crates/renderer/README.md)。
- **画面表现**：客户端使用当前原生渲染路径，包含动态天气与昼夜、天光估计、远景大气、水面、植被、工业设备与手持表现。画质选项仅调节质量参数，不切换历史实现。
  - 建筑边界行为：旧存档已探索区域保留原样，跨探索边界的村庄/城堡可能混有两代外观；检查完整新样式须去未探索区域或新建世界。

## 存档与仓库安全

- 保留三维地图存档 `DNG3D001` 标记与默认 `save/world3d.bin` 路径，继续使用 rkyv + memmap2、客户端持久 UUID。用户设置和设计使用当前 `exa/` 用户目录，身份使用当前 `exa/client.uuid`。不自动搜索已移除的 Godot 或旧身份目录。
- **[世界 v29](crates/server/src/voxel/regions.rs)**：清单共同提交区块 v3（引用不可变区域文件）、玩家 v1、实体 v2、[工业 v8](crates/server/src/industry_data.rs)（`DNGIND08`）及[车辆和居民归档 v1](crates/server/src/frontier_data.rs)（`DNGFRT01`）。工业归档保存设备编号与下一编号、规格、控制、物料、内能、燃料余额、成品和交换账目；接线、读数、操作回执和进行中的制作不入档。
- **版本边界与升级基础设施**：世界只接受 v29，工业只接受 v8（`DNGIND08`）。旧版世界与工业归档明确拒绝加载，不执行旧物品名转换或字段迁移。保留版本识别、完整性校验、归档一致性检查与通用成套备份基础设施，供未来显式批准的格式升级使用。归档缺失、损坏、混版或账目不平必须拒绝加载，严禁静默覆盖原存档。
- 旧二维 `save/world.bin` 不自动迁移或覆盖。再次保存时保留尚未加载的区域。
- 不用真实 `save/` 做破坏性测试。验证通过 `EXA_SAVE_PATH`、`EXA_CERT_PATH` 和独立端口使用 `target/` 下的隔离目录，检查旧存档使用副本。
- 不提交存档、证书、日志、生成的动态库、构建输出或导出产物。

## 开发环境、构建与运行

### 工具链与链接器

- **Windows**：安装 [Rust stable](rust-toolchain.toml)、Visual Studio C++ 构建工具、Windows SDK 和 `just`，在仓库根目录使用 PowerShell。游戏使用 stable，开发联机和打包脚本另需 nightly（首次使用脚本前运行 `rustup toolchain install nightly --profile minimal --component rustfmt --component clippy`）。
- **Linux**：安装 Rust stable、`just`、C/C++ 构建工具、`cmake`、`pkg-config` 和 ALSA 开发包。运行客户端需要 X11 或 XWayland、Vulkan 驱动、`fontconfig`（含 `fc-match`）和简体中文字体（如 Noto Sans CJK SC）。Linux 剪贴板目前仅在游戏内共享。使用 Nix 时可在仓库根目录运行 `nix develop`（定义见 [flake.nix](flake.nix)）自动配置上述原生与图形依赖。
- **Cargo 配置（[.cargo/config.toml](.cargo/config.toml)）**：
  - 默认 `target-dir = "target/cargo"`。
  - Windows x64 MSVC 构建默认使用 Rust 工具链自带的 `rust-lld`（仍需 VS C++ 构建工具与 Windows SDK）。排查链接问题时可在当前 PowerShell 会话设 `$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = 'link.exe'` 切回 MSVC，验证后 `Remove-Item Env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER` 恢复默认。
  - 开发和测试默认仅为工作区成员启用增量编译。若本机 Cargo 配置用 `build.incremental = false` 强制关闭，可运行 `cargo exa-dev build --workspace --jobs 2` 或 `cargo exa-dev test -p exa-server --lib --jobs 2` 临时启用工作区增量编译。发布构建沿用普通 `cargo build --release --jobs 2`。
- 大型 Cargo 操作串行运行并使用 `--jobs 2`；不执行 WASM 检查。

### 本地启动命令

正常启动时用 `directories` 获取用户数据目录，保留 Windows 的 `APPDATA` 重定向、既有身份路径优先级和显式路径覆盖。音频通过 `hound` 读写，内嵌素材仍要求 22050 Hz 单声道 PCM16。打包脚本通过 `walkdir` 收集许可文件，不跟随子目录符号链接。

客户端、分层检查、打包和 MCP 验收脚本使用 `clap` 解析参数。客户端通过 `Launch::parse` 返回错误，参数值与选项分开传入。脚本可用 `--help` 查看用法，`just scripts-test` 覆盖打包与验收模式解析。

| 命令 | 用途 |
| --- | --- |
| `just client` | 构建并运行 [exa-desktop](crates/desktop/README.md) 的 `exa`，打开中文首页 |
| `just demo` | 离线漫游 |
| `just build` | 依次构建原生客户端与独立服，输出在 Cargo 目标目录的 `debug/` |
| `just server` | 仅启动独立 Rust 服务端 |
| `just dev` | 构建、启动独立服并使用当前证书自动连接，退出客户端后保存停服 |
| `just export-debug`、`just export-release` | 在 Windows 的 `target/native-package/` 的独立时间戳目录生成 ZIP、摘要与回执 |

- 直接进入生存世界：`cargo +stable run --locked --jobs 2 -p exa-desktop --features desktop --bin exa -- --singleplayer --survival`。
- 离线打包前先执行 `cargo +stable fetch --locked`。

### 常用环境变量

只读取 `EXA_*` 环境变量，不再读取旧 `CDDA_*` 名称。

- 服务与路径：`EXA_BIND`、`EXA_GAME_MODE`（新建独立服模式，默认 `sandbox`）、`EXA_SAVE_PATH`、`EXA_CERT_PATH`、`EXA_IDENTITY_PATH`、`EXA_SETTINGS_PATH`、`EXA_TEST_ADDRESS`。
- 画面与音频诊断：`EXA_PROBE_MODE`。
- 专项测试与基线：`EXA_HORIZON_QUICK`、`EXA_VISUAL_PATH`、`EXA_PERF_LABEL`、`EXA_ROAD_FIXTURE`、`EXA_VILLAGE_FIXTURE`、`EXA_RESCUE_FIXTURE`、`EXA_RESCUE_ROLE`、`EXA_UTILITY_FIXTURE`。

### 导出与发布

- **原生发布流程**：[手动发布工作流](.github/workflows/release.yml)生成原生 Release 包（ZIP 和 `SHA256SUMS.txt`），校验解压内容、客户端版本和独立服启动保存；勾选 `draft` 可保留草稿，已有 Release 不覆盖。GPU、输入、双窗口和成品联机仍需在 Windows 桌面单独验证。详见[独立包验收](docs/r10/native-package.md)。
- **打包检查**：`just scripts-check` 和 `just scripts-test` 检查依赖规则、脚本、包清单、通知和错误日志处理。

## 后续工作

- 按 `PLAN.md` 与 `docs/r10/` 补齐 Windows 实机输入、窗口、双客户端交互及独立包验收，保持每项结果可验证。
- 修改模块时保留仍需使用的逻辑和测试，不以空场景、静态演示或只有移动的原型代替完整玩法。
- 同步维护构建、测试、导出与文档口径，避免保留失效命令。

## 验证与完成标准

- 形式化验证沿用 [Verus 工具链与验证入口](verification/README.md)。后续二进制解析与序列化适合使用组合器时优先使用 Vest，保留既有协议和存档兼容性。验证生产逻辑，区分已证明性质与原生测试覆盖。
- 串行运行 `just check`、`just test` 和 `just scripts-test`。Windows 和 Linux 默认检查和测试均包含桌面特性。修改网络会话时运行 `just test-multiplayer` 的真实 QUIC 集成测试。
- 画面、输入、窗口及 GPU 效果必须在实际图形会话或原生 Vulkan 回读路径中验证。
- 功能验收至少包含：离线漫游；走路、跳跃和碰撞；鼠标与 UI 焦点；两客户端连接、移动同步及纠正；近战、敌人攻击、拾取、背包、聊天、复活/继任；断线、重连和退出清理；地图存档兼容、坏档保护与 TLS 失败行为（隔离目录）。
- 重构先复用既有测试。修复缺陷或补足关键边界时，优先在原用例中添加必要断言。重复的准备步骤可提取到就近的测试模块，场景差异和预期结果留在用例中。随机战斗等逻辑使用可控输入，避免概率性断言。
- 仅修改文档时无需运行全量构建；检查 Markdown、链接、差异及 `git diff --check`。提交前检查暂存范围与 `git diff --cached --check`；交付时准确说明完成范围、验证结果和限制。

### 测试分工

- 重构优先复用已有回归和数据表。单列新用例要能捕获独立故障。大批量新旧版本对照、临时计数和计时留在 `target/`。物品表从 `exa-item-catalog` 取得，按需覆盖场景特有的限制。
- 按[当前回归分工](docs/r10/test-matrix.md#当前回归分工)在规则所属层枚举边界。双端、重开或窗口用例应指出只有跨层才能检测的故障。工业双端测试统一用 `cargo test --locked --jobs 2 -p exa-client-session --test industry`。单包测试夹具放在本包测试目录。跨包复用工业布局、设计报告样本、客户端快照或原生回环环境时，使用对应的测试包，避免通过 `#[path]` 引用其他包的私有测试文件。原生测试共用的 `EXA_HOST_TEST_DIR` 指向本树 `target/` 下的绝对路径。
- Linux 构建与验证可用 `nix develop --command bash -lc 'just check && just test && just scripts-test && just test-multiplayer'`，包含 pkg-config 和 ALSA。桌面专项用 `cargo test --locked --jobs 2 -p exa-desktop --features window-check`，默认只跑无需窗口的用例。
- [本地 MCP](docs/r10/local-mcp.md) 只在开发构建中显式启用。Linux 在独立 Xvfb 上串行执行 `just mcp-test smoke` 和 `just mcp-test multi`，Windows 使用[隔离启动器](docs/r10/native-window.md)运行漫游、菜单、生存 UI 回环、工业、双窗口拾取和远景。真实 Vulkan、隔离双窗口和长时负载按场景单独启动。不要对全仓库批量使用 `--ignored`，需要分阶段运行的夹具必须按文档使用全新编号和隔离路径。

### 常用验证入口与形式化验证

- **原生与跨平台检查**：串行执行 `just check`、`just test` 和 `just scripts-test`。Linux 另有 X11 窗口联机与 Vulkan 回读记录，Windows GNU 交叉包只用于静态复核。详见 [R7 行为验收矩阵](docs/r10/test-matrix.md#r7-行为验收矩阵)和[独立包验收](docs/r10/native-package.md)。旧档测试只用隔离副本。
- **Rust 形式化验证**：安装[指定版本的 Verus](verification/README.md) 后，在仓库根目录运行 `just verus`（覆盖世界时钟、日历换算、背包操作、箱子双向转移、地面与遗物拾取、生存死亡结算、下一代创建、区块调色板编解码和内存压缩读写、输入确认与重放、[铺管事务与工业组提交](verification/README.md#v6-工业铺管与后台提交)、[存档调度和蒸馏任务](verification/README.md#v7-地形与调度)）。另运行 `just vest` 验证[存档公共文件头](verification/README.md#v8-存档公共文件头)、[网络帧](verification/README.md#v9-网络帧)、[区块坐标、远景覆盖与网格槽位](verification/README.md#v7-地形与调度)、[远景瓦片载荷和接收条件](verification/README.md#v10-远景瓦片载荷)及[区块调色板位布局与逐字往返](verification/README.md#v11-区块调色板位布局)。普通 `just check` / `just test` 无需安装 Verus。
- **常用快捷配方**（运行 `just` 查看全部命令）：

| 范围 | 命令 |
| --- | --- |
| 格式、依赖边界、严格 Clippy、脚本检查 | `just check`、`just layers`、`just scripts-check` |
| 全工作区 Rust 测试、脚本测试、真实 QUIC 联机测试 | `just test`、`just scripts-test`、`just test-multiplayer` |
| 构建原生客户端与独立服、Windows 打包 | `just build`、`just export-debug`、`just export-release` |
| Rust 专项（供电/供水、聚落丧尸、感知寻路、远行、道路与小镇、生存模块） | 分别运行 `cargo test -p exa-server ...` 与 `cargo test -p exa-client-session --test multiplayer ...` |

### 专项 Rust 回归入口

- **R6 生存供电与供水**：
  ```powershell
  cargo test -p exa-server --test recipe_progression --jobs 2 industry::
  cargo test -p exa-server --lib --jobs 2 voxel::survival::utility_tests::
  cargo test -p exa-client-session --test multiplayer --jobs 2 utility:: -- --test-threads=1
  ```
- **聚落丧尸、感知寻路与调度**：
  ```powershell
  cargo test -p exa-server --lib --jobs 2 -- population:: keep_preview warehouse_fight expedition_density expedition_village_and_castle_density --nocapture --test-threads=1
  cargo test -p exa-server --lib --jobs 2 -- navigation:: acoustics npc committed_edits cross_chunk_build_remove configure_revision routed_build rejected_route signed_columns expedition_bridge_survival pursuit --nocapture --test-threads=1
  ```
- **生存生理、远行持久化、道路与小镇**：
  ```powershell
  cargo test -p exa-server --lib --jobs 2 -- voxel::injury:: voxel::thermal:: voxel::recovery:: voxel::needs:: voxel::survival:: voxel::editing::
  cargo test -p exa-server --lib --jobs 2 expedition -- --nocapture --test-threads=1
  cargo test -p exa-server --lib --jobs 2 network::expedition::expedition_streaming -- --exact --ignored --nocapture
  cargo test -p exa-server --lib --jobs 2 road -- --nocapture --test-threads=1
  cargo test -p exa-server --lib --jobs 2 town -- --nocapture
  ```
- **远景冷预览吞吐**：
  ```powershell
  cargo test -p exa-server --lib --jobs 2 network::distant::tests::cold_preview_256_columns -- --ignored --exact --nocapture
  ```

## 内部文档与资产参考

- [架构与验收进度](PLAN.md) · [运行时状态机索引](STATE_MACHINES.md) · [原生桌面端](crates/desktop/README.md) · [原生渲染器](crates/renderer/README.md) · [R7 行为验收矩阵](docs/r10/test-matrix.md) · [独立包验收](docs/r10/native-package.md) · [Windows 原生包说明](docs/r10/windows.md) · [形式化验证](verification/README.md)
- [物品定义](crates/item-catalog/items/README.md) · [配方定义](crates/server/assets/recipes/README.md) · [结构模板](crates/server/assets/structures/README.md) · [工业模型](art/industry/README.md) · [热物性数据与数值限制](crates/industry/assets/thermo/README.md) · [IChemE 许可](crates/industry/assets/thermo/LICENSE-IChemE) · [Poly Haven 纹理许可](assets/textures/LICENSE.md) · [素材来源与校验值](assets/textures/sources.json)
- 历史参考：[R1-A 完整说明](https://github.com/Itsusinn/exa/blob/0d52dae735977d994f4d7b26c5d1539a49a37fa2/README.md)
