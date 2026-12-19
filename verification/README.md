# exa 的 Rust 形式化验证

在仓库根目录执行 `just verus`。[入口](lib.rs) 通过 Rust 模块路径直接引入生产文件，Verus 用 `--no-cheating` 检查规格和实现。[KVerus](https://github.com/asterinas/KVerus) 可辅助编写和审查证明，运行检查只需要 Verus 和 just。

## Windows 本机

1. 运行 `rustup toolchain install 1.100.0-x86_64-pc-windows-msvc --profile minimal`。保持项目的 stable 工具链不变。
2. 下载 [Verus 0.2026.11.22.1ce6a59](https://github.com/verus-lang/verus/releases/tag/release%2F0.2026.11.22.1ce6a59) 的 `x86-win.zip`。用 `Get-FileHash` 核对 [CI](../.github/workflows/verus.yml) 中的 SHA-256，完整解压，将包含 `verus.exe`、`cargo-verus.exe` 和 `z3.exe` 的目录加入 PATH。Windows 上 `just verus` 优先使用 `%LOCALAPPDATA%\Programs\Verus\<版本>\verus-x86-win` 下的程序，找不到时使用 PATH。CI 从 [justfile](../justfile) 读取同一版本号。
3. 运行 `verus --version` 核对工具链，再执行 `just verus`。CI 在主分支推送、拉取请求和手动触发时运行同一命令。

普通 Cargo 构建不加载证明或依赖 vstd。Verus 设置 `verus_keep_ghost` 后，生产函数上的 `verus_spec` 生效。验证时可排除序列化派生和无关模块，须保留同一份执行逻辑。新增覆盖时一并更新 [入口](lib.rs)、本页的前置条件和原生回归测试。

## Vest 与工具链兼容性

后续新增或重构二进制解析与序列化时，适合用组合器表达的格式优先使用 Vest，例如固定文件头、长度字段和有界载荷。保留既有字节布局、错误语义和兼容策略。对动态位打包、原地编辑和状态转换等操作，可直接用 Verus 验证生产代码。

[Verus 自带的 vstd](https://github.com/verus-lang/verus/blob/release/0.2026.11.22.1ce6a59/source/vstd/Cargo.toml) 与 [Vest 的依赖](https://github.com/secure-foundations/vest/blob/ed481bb379a65135a14a2637b2c04d43d66bfa4b/Cargo.toml#L19-L21) 同为 `0.0.0-2026-11-22-0344`。升级时同步核对这两个版本、Rust 工具链和发行包校验值。

本机在独立 Cargo 项目中固定 `vest_lib = "=0.2.4"`、`vstd = "=0.0.0-2026-11-22-0344"`，设置 `[package.metadata.verus]` 下的 `verify = true`，使用以下命令验证。

```powershell
cargo +1.100.0 verus verify --locked --check-toolchain --fwd-verus-args-to roots --jobs 2 -- --no-cheating
cargo +1.100.0 test --locked --jobs 2
```

`--no-cheating` 只传给根包，依赖仍由 Verus 验证。把它传给 vstd 会与 `--is-vstd` 冲突。实测 vstd 2354 项、vest_lib 3279 项、示例 1 项通过。示例调用 `U64Le.theorem_serialize_parse_roundtrip` 证明任意 64 位长度值的往返，原生测试对照 `to_le_bytes` 并检查 7 字节截断输入。这些是工具链兼容测试，未计入游戏生产代码的验证数量。游戏 workspace 未新增 Vest 依赖。

## 已验证范围

### V1 世界时钟

[WorldClock](../model/src/time.rs) 保存从第 1 天 08:00 开始的整数步数。证明覆盖以下性质。

- 当步数小于 `u64::MAX` 时，`advance_tick` 精确增加一步。调用方负责保证仍有递增空间。
- `elapsed_ticks` 返回原始步数，`elapsed_seconds` 返回每 30 步一秒的向下取整值。
- 任意可表示的步数都能转换为从 1 起算的天数、0–23 时和 0–59 分，且满足 `(天数 - 1) × 1440 + 小时 × 60 + 分钟 = floor(步数 / 1800) + 480`。

`cargo test -p exa-model --jobs 2 time::tests` 覆盖开局、整秒、跨日和最后一个可递增步。空服暂停、存档恢复及超前时钟拒绝见 `cargo test -p exa-server --jobs 2 calendar_pauses_with_npcs_and_preserves_fractional_seconds`。服务端调度、Serde 编解码和网络传输尚未纳入证明。

### V2 背包

[槽位操作](../simulation/src/inventory.rs)直接使用 [InventoryEntry 和 stacks_with](../protocol/src/types.rs)、[PlayerInventory](../protocol/src/inventory.rs) 与 [ItemInstance](../model/src/item/instance.rs)。[证明](../simulation/src/inventory/proof.rs)对任意物品 ID 统计所有槽位的数量，也可按同一 ID 和完整实例（16 字节 UUID 与耐久）精确统计。

**调用方前提**　非空槽数量为 1–64，带实例的槽数量为 1。`insert` 接受任意长度的槽位切片，传入数量可大于单槽上限。`move_stack` 和 `quick_move` 要求背包恰有 36 格且传入上限不超过 64，槽号及请求数量允许越界。要保持每种物品自己的上限，调用方须传入该物品的定义上限，并保证已有槽位符合各自定义。证明不检查物品表、UUID 唯一性、耐久合法性或插入来源是否已扣除。

**已证明**

- `stacks_with` 当且仅当双方都不带实例且 ID 相同。`insert` 返回实际增加量，介于 0 与请求数量之间。其他 ID 和其他实例的总数不变。可接收的物品若有余量，目标区已没有空格或可继续合并的槽位。零上限、错误的实例数量或实例上限均拒绝插入，返回 0 时所有槽位不变。
- 插入和快捷转移先按槽号合并，再按槽号填空。增加数量的槽不超过传入上限与 64 中较小的值。实例不可拆分或合并，身份与耐久一同保留。
- 两种移动都保持各 ID、各实例的数量、背包长度、版本和选中槽。失败时所有槽位不变。普通移动只改源和目标，支持拆分、按剩余空间部分合并及整组交换。快捷转移只从源格转入另一区域（快捷栏 0–8、背包 9–35），未转入的数量留在源格。

`cargo test --locked -p exa-model -p exa-protocol -p exa-simulation --jobs 2` 包含填充次序、部分合并、极值、错误消息、实例交换和双向快捷转移回归。错误消息文本、服务端版本校验、物品归属、序列化及持久化不在 V2 证明范围内。

### V3 物品归属

服务端将世界查询与[物品归属操作](../server/src/voxel/ownership.rs)分开。验证入口直接编译生产函数和[协议事实](../protocol/src/voxel/ownership.rs)，沿用 V2 的槽位规格。[守恒证明](../server/src/voxel/ownership/proof.rs)对任意 ID 以及任意 ID、UUID、耐久组合分别计数。

**调用方前提**　背包和遗物中的非空组符合 V2 数量约束。箱子至多 24 组，每组 1–999 件，带实例的组只有一件。地面索引有效，每条地面记录代表一件。遗物至多 36 组，传入的上限列表按原始组顺序一一对应。各物品的实际堆叠上限和已有数据的合法性由物品表及外层保证。死亡与继任使用 36 格背包，等待继任者的背包必须为空。

**已证明**

- [箱子](../server/src/voxel/ownership/chest.rs)存入时合并首个兼容组或追加新组，取出时按指定目标或全背包调用 V2 的分堆算法。成功时双方总量守恒，两个版本各加一，最大可达 `i64::MAX`。版本不匹配、版本耗尽、无效数量或槽位、源数量不足和无法全额接收时，双方状态不变。合法取出请求因空间不足被拒时，证明要求存在一次未能全额插入的结果。
- [地面拾取](../server/src/voxel/ownership.rs)只在接收一件时删除对应记录，其余记录顺序不变。[遗物](../server/src/voxel/ownership/remains.rs)逐组插入，按实收数量扣减，只删除取空的组，剩余组的顺序、身份和耐久保持不变。两种拾取均在接收量为正时才加一次版本，满包或版本耗尽时原物保留。
- [生存角色](../server/src/voxel/ownership/life.rs)首次结算写入死亡时间，清空背包并重置选中槽和版本，按原槽序交出全部非空组。空包不产生遗物，重复结算无效。进入创建操作后，只有已记录死亡、请求世代匹配且世代小于 `u32::MAX` 时才能继任。成功后世代加一，清除死亡标记，只在第一个槽位放一件使用所给实例的撬棍。重复、过期或溢出的请求不会改变角色和背包。

**证明边界**　游戏模式、致死判定、可用出生点、距离与视线、物品表查询、UUID 新鲜性、遗物编号分配及世界索引更新、错误文本、网络和存档均在核心之外。世界层回归包含隔离存档重开、重复实例拒载、竞争转移、遮挡、其他玩家拾取和出生点暂不可用。运行 `cargo test --locked -p exa-server --jobs 2 -- voxel::containers:: voxel::inventory:: voxel::survival::`，跨模块测试沿用 V2 命令。运行 `cargo test --locked -p exa-client --test multiplayer --jobs 2 -- survival_tools_keep shared_chest_transfers --test-threads=1` 检查真实 QUIC 下的工具身份、共享箱子、过期请求和保存重开。

### V4 区块存档与内存压缩

验证入口编译[共享位操作](../simulation/src/palette.rs)、[磁盘数值编解码器](../server/src/chunk_data/codec.rs)和[内存段](../simulation/src/grid/section.rs)。[BlockStates](../server/src/chunk_data.rs) 在稳定名称和数值 ID 之间转换，沿用区块 v3 的 rkyv 字段和错误消息。Windows 本机 `just verus` 从 48 增至 104 项通过，零错误。计数包括循环和专用求解器产生的验证任务。

**输入与证明**

- 逻辑段固定 4096 格。打包要求调色板长度 n 为 1–256，且每个字节标签小于 n。[位运算证明](../simulation/src/palette/proof.rs)覆盖 1–8 位、每字整槽数、向上取整的字数、任意格的商余定位和移位界限。按低位优先写入，不跨 `u64`，保留此前所有槽并使剩余位为零。末字只认实际用到的槽。
- 磁盘 `pack` 保证输出表示原标签序列，`unpack` 对任意长度和内容的字切片与任意 n，成功当且仅当长度、填充和所有标签都合法。对表示任一合法序列的输入，解码必成功并逐格等于该序列。单色要求空数据，其余至少 4 位。数值 `capture` 在 ID 上限为 1–256 时精确拒绝长度或 ID 越界，输出严格递增且只含出现过的 ID。`restore` 用给定顺序还原，输出与原 4096 格相等。实际名称表只有 24 项。
- 内存要求合法段，原始段恰好 4096 字节。压缩后仍合法且[逻辑序列](../simulation/src/grid/section/proof.rs)不变，单色走常量表示，多色按首次出现顺序编号，最低 1 位。已压缩段再次压缩返回 `None`。合法下标的读取、追加和展开都按同一序列取值，追加要求原长度加 4096 不超出 `usize`。`make_raw` 返回原内容的可写切片，借用结束后原始段精确反映切片终值。vstd 的可变切片契约未单独给出终值长度，因此保持段合法的条件是终值长度仍为 4096。[Grid::set](../simulation/src/grid.rs) 使用的 `Section::set` 已证明这个条件，并证明只改变传入下标。

**原生回归与边界**　运行 `cargo test --locked -p exa-simulation --jobs 2 -- grid::` 和 `cargo test --locked -p exa-server --jobs 2 -- chunk_data:: voxel::regions::`。本机分别通过 4 和 16 项。[独立参考编码器](../server/src/chunk_data/codec_tests.rs)按基数逆序累积，覆盖 1–256 项调色板，逐字节比较旧规则生成的 rkyv 载荷，检查首尾槽、填充、越界、截断、重复与未知名称。真实 mmap 读取拒绝语义损坏但结构合法的文件，坏数据不能写出。区域回归覆盖冷却、快照、重开、旧档升级及失败保护。名称解析、错误文本、rkyv、文件系统、原始段构造、`Index` 的断言与转发、迭代器、`Arc` 写时复制和世界坐标换算属于原生边界。证明直接覆盖 `Index` 调用的 `read`。

在 `target/` 副本中单独验证 V4，基线 56 项通过。每次只改一处并复原，将写入位移从 `j * b` 改成 `j`、放过值为 1 的高位填充、放过等于 n 的标签、将任意编辑写入第 0 格，四次均为 55 项通过、1 项失败。前三次违反循环不变量，末次违反编辑后置条件。

**开销**　固定版 vstd 缺少 `into_boxed_slice` 契约，内存段保留两个 Vec，以两个字节记录布局。Windows x64 的 `Section` 新旧均为 56 字节。字数组按精确字数申请，调色板可能保留少量余量，多色压缩临时使用 4096 字节栈上标签。与 `279c748` 同进程对照，stable `rustc -O` 单独编译新旧内存段，预热 100 次，7 组各 1200 次取中位数。2、5、17、24、256 色循环输入的每段压缩用时从 6.54–8.25 µs 降至 4.24–5.29 µs，单色从 0.81 到 0.88 µs。96 段混合原始、单色与压缩表示，每 4096 次跨段读取从 5.20 到 5.03 µs。仅反复读取单色段从 2.03 到 2.28 µs。短测受编译布局和噪声影响，未测整服负载。

**Vest 取舍**　核对 [Vest ed481bb3 的位字段示例](https://github.com/secure-foundations/vest/blob/ed481bb379a65135a14a2637b2c04d43d66bfa4b/guide/src/dsl/bits.md)及[基准格式](https://github.com/secure-foundations/vest/blob/ed481bb379a65135a14a2637b2c04d43d66bfa4b/vest_bench/src/micro/bits/bits.vest)。DSL 可以表示固定 64 位整数，字段按声明顺序从高位排列，换字节序也不改变字段次序。这里处理已由 rkyv 读出的字，位宽和尾字占用随段变化。逐布局倒排字段可以表达特例，但[通用 Bits 的互逆条件](https://github.com/secure-foundations/vest/blob/ed481bb379a65135a14a2637b2c04d43d66bfa4b/vest_lib/src/combinators/bits/proof.rs#L8-L21)仍须自行证明。V4 保留对共享位操作的直接 Verus 证明，升级后仍沿用原有位布局和存档格式。

### V5 输入、确认与重放

验证入口直接编译[协议输入与容量](../protocol/src/voxel/input.rs)、[客户端输入操作](../client-core/src/voxel/inputs.rs)和[服务端输入操作](../server/src/voxel/inputs.rs)。Windows 使用 Verus 0.2026.11.22.1ce6a59 执行 `just verus`，从 104 增至 118 项通过，零错误。这里只处理解码后的输入和回调结果，沿用原有 Serde 编解码及协议格式。

**前提**　双方从空队列开始。每次操作的队列最多 16 条，序号为严格递增的正数。客户端队列内序号小于 `next_seq`，服务端队列内序号在 `(last_seq, received]` 内。客户端公开的 `pending` 由会话维护，外部不得写入破坏不变量的记录。正常同会话快照的确认号不超过最后成功发送的序号。回调须能接受传给它的参数并正常返回，发送的 `Err` 是正常返回的一种。

**已证明**

- 客户端从 `next_seq = 1`、`last_ack = 0` 开始。依次检查可玩状态、容量、输入合法性及序号可用性。只有发送回调返回成功才追加原序号与完整输入并递增一次。拒绝、发送失败和 `next_seq == u32::MAX` 保留队列与序号。传输错误原样交还调用者。
- 确认号小于上次记录时返回拒绝且输入状态不变。相等时仍接受新快照。接受后，生命变化清空队列，否则只删除序号不大于确认号的前缀，剩余每一项保留原顺序和全部字段。确认操作不持有 `next_seq` 的写权限。正常快照保持 `last_ack < next_seq` 和所有待确认序号大于 `last_ack`。**异常超前确认**仍按原逻辑接受并清理队列，不跳升发送序号，后续新输入可能小于等于记录的确认号。
- 重放从权威状态开始。证明记录每个前缀后的状态，对当前状态查询地形，未知时保持原状态，已知时用这一项的原始输入调用运动步骤。最终状态对应完整后缀。
- 服务端两计数器初始为 0。合法输入仅在序号恰为 `received + 1` 且有空间时接收，允许接收到 `u32::MAX`。非法、溢出、乱序和队满均保留整个状态。等待继任时只推进接收号。每次执行至多取一条队首，运动回调返回后用该序号更新 `last_seq`，空队列执行空闲步并保持确认号。死亡清队保留两个计数器，继任后的执行号允许跨过丢弃的序号。快照取 `last_seq`。

**原生边界**　[客户端](../client-core/src/voxel.rs)负责构造消息和处理回调错误、在拒绝快照时直接返回、比较生命、应用权威字段以及调用预测。[服务端](../server/src/voxel/mod.rs)负责每个模拟步调度、组装快照和[死亡结算](../server/src/voxel/survival.rs)。回调结果与队列操作的关系已验证。网络投递、回调内部行为、浮点合法性与碰撞、已知区块查询、生命判定、动作效果及世界字段赋值由原生测试覆盖。证明没有建立跨进程消息必达性。

| Windows 回归 | 结果 |
| --- | --- |
| `cargo test --locked -p exa-protocol -p exa-client-core --jobs 2` | 协议 20 项、客户端核心 17 项通过，含发送失败、序号耗尽、同确认号纠正、过期与超前确认、未知地形和生命切换 |
| `cargo test --locked -p exa-server --jobs 2 -- voxel::tests:: voxel::survival:: voxel::commands::` | 21 项通过，含最大序号的接收与执行、空闲步、死亡丢弃和继任，跨生命快照实测确认号为 1、1、1、4 |
| `just test-multiplayer` | 真实 QUIC 11 项通过，含暂停权威端后客户端满队、恢复执行和继续发送 |

**负对照**　在 `target/` 的独立副本中仅编译上述三个生产模块，基线 14 项通过。逐次只改一处并复原。客户端分别让发送失败仍递增、入队翻转拾取标记、拒绝相等确认、保留恰好已确认的输入、反复重放首项、反转地形判定。服务端分别允许跳号、改从队尾取出、执行后确认全部已收输入、快照改发接收号、死亡重置接收号、反转等待继任判断。12 次均为 13 项通过、1 项失败。

### V6 工业铺管与后台提交

`just verus` 从 118 增至 156 项通过，零错误。计数包括循环、辅助证明和派生实现。验证入口直接编译[路线检查](../simulation/src/pipe_route/path.rs)、[铺管事务](../server/src/voxel/pipe_laying/transaction.rs)、[后台提交](../server/src/voxel/industrial_commit.rs)和[设备事实](../model/src/equipment.rs)。本阶段处理内存状态，沿用 Verus，未改协议、存档和热物性计算。

**前提**

- 共享模拟传入服务端或客户端实际解析的两个端点和 0–5 号端面。每格有一个对应的空间查询结果，越界为 `None`。背包满足 V2 槽位约束。服务器从当前玩家取得缓存及其编号，按路线顺序为每格构造并检查一台设备。
- 设备表满足 vstd 的 `btree_map_wf`。组提交使用权威端提供的不重复且都存在的成员 ID。原生代码按 ID 排序，提供在线状态、拓扑身份比较和按输入顺序对每台设备完整比较的结果。成功输入由原生审计产生，包含通过审计的账目。证明不推断浮点数相等或守恒。

**已证明**

- 路线检查成功当且仅当长度为 1–32、首尾匹配、无重复、每步沿单轴移动一格、各格进出面不同且空间允许。管架仅接受水平管。返回的每对面严格递增，恰好指向前后格或对应锚点。坐标差使用 `i64`，可检查任意 `i32` 输入。至多比较 496 对格子。
- 请求号限定在 1 至 `i64::MAX`。相同编号返回缓存引用，较小编号拒绝，只有合法新编号交出原命令。事务逐槽生成候选背包，沿用 V2 的物品计数。仅当管道足够、批次为 1–32 根管、总设备数不超过 1024、设备 ID 连续正值且未占用、设备版本匹配并且下一 ID 和两个新版本都可表示时提交。失败保留背包、设备表、下一 ID 和两个版本。成功在原表写入整批设备，保留其余键值，管道总数精确减少批次长度，其他物品逐槽不变，保留选中槽，两个版本各增一。
- 离线丢弃全部完成项。全局提交要求版本相同。按组接收要求同一拓扑、成员数量及逐项 ID 一致、全部输入比较成功，不比较无关组的版本。各项筛选只在通过时交出原结果。发布逐项检查输出 ID 与权威清单一致。版本耗尽、设备序列不匹配或诊断数量错误均拒绝且不改表、版本或账目。成功发布完整审计结果及新账目，暂停只替换成员的 `reading`，保留物料、能量、控制和原账目。两种发布都只递增一次世界工业版本，保留表的键集合和组外全部记录。

**原生边界**　[路线与空间](../simulation/src/pipe_route.rs)、[玩家命令与回复](../server/src/voxel/pipe_laying.rs)、[组调度](../server/src/voxel/industrial_runtime.rs)和[守恒审计](../server/src/voxel/industry.rs)负责连接上述内核。射线、距离、未知区块、角色碰撞、持有物与版本重验、设备构造及空间索引、回复更新与传输、`Arc::ptr_eq`、完整设备相等、稳态休眠、诊断文案、浮点审计与账目计算由原生回归覆盖。设备表通过可变借用使空间缓存失效。按组比较临时存储每台设备的比较结果，发布前只在浮点求和完成后排序。未测整服负载。原子性针对单一世界所有者的正常返回，不涵盖进程崩溃。

| Windows 回归 | 结果 |
| --- | --- |
| `cargo test --locked --jobs 2 -p exa-model -p exa-protocol -p exa-simulation -p exa-process` | 3、20、47、41 项通过，含 7 项路线回归、六向端口对照、非局部重复和极端坐标 |
| `cargo test --locked --jobs 2 -p exa-server -- voxel::pipe_laying:: voxel::industrial_runtime:: voxel::industry::` | 40 项通过，含末段角色阻挡、跨槽扣管、回放缓存、编号和版本边界、替换拓扑、伪造输入、非有限功和带料暂停 |
| `cargo test --locked -p exa-client --jobs 2 --test industry --test industry_units -- --test-threads=1` | 真实 QUIC 5 + 1 项通过，含双客户端铺管竞争、保存重开、流动及换热 |

**负对照**　在 `target/` 的生产源码副本上使用相同验证入口和 `--no-cheating`。每次仅改变一处执行逻辑再复原。以下 20 次各为 155 项通过、1 项失败。

- 路线 5 次。改变正 Y 面编号、反转起点比较、跳过首格查重、反转折返判定、反向排序。另试过仅跳过紧邻前一格，156 项仍通过，因为同格相邻已被六向步进检查拒绝。
- 铺管 7 次。将较小编号当作缓存命中、扣料后保留原数量、允许少一根、重复写入起始 ID、下一 ID 只加一、背包版本不变、分配时忽略批次长度上限。
- 后台 8 次。反转在线状态、接受旧全局版本、反转拓扑判定、只读首个设备比较结果、统一写入 ID 0、丢弃新账目、暂停清空物料、放过耗尽的版本。

## 后续阶段

| 阶段 | 待验证性质 |
| --- | --- |
| V7 地形与调度 | 带符号坐标、远景父子覆盖、存档写入请求合并和异步结果失效 |
