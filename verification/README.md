# exa 的 Rust 形式化验证

**当前验证**　协议 37、世界清单 v29、区块 v3。Linux 下 `just verus` 通过 190 项，`just vest` 根包通过 128 项，均为零错误，启用 `--no-cheating`。两个入口共用[位操作](../crates/model/src/palette.rs)与[区块数值编解码](../crates/codec/src/section.rs)，验证项有重叠。下文旧版计数保留各阶段的实测环境。

**R3-E**　当时协议为 32，世界清单为 v26。调色板与远景方块 ID 合法范围已更新到 0–56。小镇和道路规划、台阶通行、结构裁剪、库存生成与清单恢复由原生测试覆盖，尚未形式化证明。下文 V8–V11 所述的协议 25 和世界 v19 是各阶段验证时的版本。R2 扩展了消息与生存记录，继续使用已验证的帧、归档公共头、区块调色板和远景载荷逻辑。

在仓库根目录依次执行 `just verus` 和 `just vest`。前者通过[模块入口](lib.rs)直接引入生产文件，后者用 cargo-verus 验证[生产编解码包](../crates/codec/Cargo.toml)、[地形、远景接收与网格槽位](terrain.rs)及[区块调色板位布局](sections.rs)。两个入口都对项目代码使用 `--no-cheating`。[KVerus](https://github.com/asterinas/KVerus) 可辅助编写和审查证明，运行检查无需安装 KVerus。

## Windows 本机

1. 运行 `rustup toolchain install 1.100.0-x86_64-pc-windows-msvc --profile minimal`。保持项目的 stable 工具链不变。
2. 下载 [Verus 0.2026.11.22.1ce6a59](https://github.com/verus-lang/verus/releases/tag/release%2F0.2026.11.22.1ce6a59) 的 `x86-win.zip`。用 `Get-FileHash` 核对 [CI](../.github/workflows/verus.yml) 中的 SHA-256，完整解压，将包含 `verus.exe`、`cargo-verus.exe` 和 `z3.exe` 的目录加入 PATH。Windows 上 `just verus` 和 `just vest` 都优先使用 `%LOCALAPPDATA%\Programs\Verus\<版本>\verus-x86-win` 下的程序，找不到时使用 PATH。CI 从 [justfile](../justfile) 读取同一版本号。
3. 运行 `verus --version` 核对工具链，再依次执行 `just verus`、`just vest`。CI 在主分支推送、拉取请求和手动触发时分别执行这两条命令。

普通 stable 构建会编译 `exa-codec` 的 Vest 和 vstd 依赖，擦除证明，无需安装 Verus 可执行文件。Verus 设置 `verus_keep_ghost` 后，生产函数上的 `verus_spec` 生效。验证时可排除序列化派生和无关模块，须保留同一份执行逻辑。新增覆盖时一并更新相应入口、本页的前置条件和原生回归测试。

## Vest 与工具链兼容性

后续新增或重构二进制解析与序列化时，适合用组合器表达的格式优先使用 Vest，例如固定文件头、长度字段和有界载荷。保留既有字节布局、错误语义和兼容策略。对动态位打包、原地编辑和状态转换等操作，可直接用 Verus 验证生产代码。

[Verus 自带的 vstd](https://github.com/verus-lang/verus/blob/release/0.2026.11.22.1ce6a59/source/vstd/Cargo.toml) 与 [Vest 的依赖](https://github.com/secure-foundations/vest/blob/ed481bb379a65135a14a2637b2c04d43d66bfa4b/Cargo.toml#L19-L21) 同为 `0.0.0-2026-11-22-0344`。升级时同步核对这两个版本、Rust 工具链和发行包校验值。

`exa-codec` 固定 `vest_lib = "=0.2.4"`、`vstd = "=0.0.0-2026-11-22-0344"`，在 `[package.metadata.verus]` 下设置 `verify = true`。`just vest` 使用单独的构建目录，首次执行会验证依赖，后续 Cargo 可复用未改动的结果。

```powershell
cargo +1.100.0 verus verify --locked -p exa-codec --target-dir target/vest-0.2026.11.22.1ce6a59 --check-toolchain --fwd-verus-args-to roots --jobs 2 -- --no-cheating
```

`roots` 只向根包传递 `--no-cheating`，避免与 vstd 的 `--is-vstd` 冲突。Windows 首次验证依赖时 vstd 2354 项、vest_lib 3279 项通过，单独计数。上游仍有可信契约，包括 vstd 对标准库的规格、Vest 的序列到数组公理（`combinators/bytes/spec.rs`）和整数大小端转换包装（`combinators/uints/exec.rs`）。依赖验证通过不消除这些信任前提。

## 已验证范围

### V1 世界时钟

[WorldClock](../crates/model/src/time.rs) 保存从第 1 天 08:00 开始的整数步数。证明覆盖以下性质。

- 当步数小于 `u64::MAX` 时，`advance_tick` 精确增加一步。调用方负责保证仍有递增空间。
- `elapsed_ticks` 返回原始步数，`elapsed_seconds` 返回每 30 步一秒的向下取整值。
- 任意可表示的步数都能转换为从 1 起算的天数、0–23 时和 0–59 分，且满足 `(天数 - 1) × 1440 + 小时 × 60 + 分钟 = floor(步数 / 1800) + 480`。

`cargo test -p exa-model --jobs 2 time::tests` 覆盖开局、整秒、跨日和最后一个可递增步。空服暂停、存档恢复及超前时钟拒绝见 `cargo test -p exa-server --jobs 2 calendar_pauses_with_npcs_and_preserves_fractional_seconds`。服务端调度、Serde 编解码和网络传输尚未纳入证明。

### V2 背包

[槽位操作](../crates/simulation/src/inventory.rs)直接使用 [InventoryEntry、stacks_with 和 PlayerInventory](../crates/model/src/inventory.rs) 与 [ItemInstance](../crates/model/src/item/instance.rs)。[证明](../crates/simulation/src/inventory/proof.rs)对任意物品 ID 统计所有槽位的数量，也可按同一 ID 和完整实例（16 字节 UUID 与耐久）精确统计。

**调用方前提**　非空槽数量为 1–64，带实例的槽数量为 1。`insert` 接受任意长度的槽位切片，传入数量可大于单槽上限。`move_stack` 和 `quick_move` 要求背包恰有 36 格且传入上限不超过 64，槽号及请求数量允许越界。要保持每种物品自己的上限，调用方须传入该物品的定义上限，并保证已有槽位符合各自定义。证明不检查物品表、UUID 唯一性、耐久合法性或插入来源是否已扣除。

**已证明**

- `stacks_with` 当且仅当双方都不带实例且 ID 相同。`insert` 返回实际增加量，介于 0 与请求数量之间。其他 ID 和其他实例的总数不变。可接收的物品若有余量，目标区已没有空格或可继续合并的槽位。零上限、错误的实例数量或实例上限均拒绝插入，返回 0 时所有槽位不变。
- 插入和快捷转移先按槽号合并，再按槽号填空。增加数量的槽不超过传入上限与 64 中较小的值。实例不可拆分或合并，身份与耐久一同保留。
- 两种移动都保持各 ID、各实例的数量、背包长度、版本和选中槽。失败时所有槽位不变。普通移动只改源和目标，支持拆分、按剩余空间部分合并及整组交换。快捷转移只从源格转入另一区域（快捷栏 0–8、背包 9–35），未转入的数量留在源格。

`cargo test --locked -p exa-model -p exa-protocol -p exa-simulation --jobs 2` 包含填充次序、部分合并、极值、错误消息、实例交换和双向快捷转移回归。错误消息文本、服务端版本校验、物品归属、序列化及持久化不在 V2 证明范围内。

### V3 物品归属

服务端将世界查询与[物品归属操作](../crates/server/src/voxel/ownership.rs)分开。验证入口直接编译生产函数和[协议事实](../crates/protocol/src/voxel/ownership.rs)，沿用 V2 的槽位规格。[守恒证明](../crates/server/src/voxel/ownership/proof.rs)对任意 ID 以及任意 ID、UUID、耐久组合分别计数。

**调用方前提**　背包和遗物中的非空组符合 V2 数量约束。箱子至多 24 组，每组 1–999 件，带实例的组只有一件。地面索引有效，每条地面记录代表一件。遗物至多 36 组，传入的上限列表按原始组顺序一一对应。各物品的实际堆叠上限和已有数据的合法性由物品表及外层保证。死亡与继任使用 36 格背包，等待继任者的背包必须为空。

**已证明**

- [箱子](../crates/server/src/voxel/ownership/chest.rs)存入时合并首个兼容组或追加新组，取出时按指定目标或全背包调用 V2 的分堆算法。成功时双方总量守恒，两个版本各加一，最大可达 `i64::MAX`。版本不匹配、版本耗尽、无效数量或槽位、源数量不足和无法全额接收时，双方状态不变。合法取出请求因空间不足被拒时，证明要求存在一次未能全额插入的结果。
- [地面拾取](../crates/server/src/voxel/ownership.rs)只在接收一件时删除对应记录，其余记录顺序不变。[遗物](../crates/server/src/voxel/ownership/remains.rs)逐组插入，按实收数量扣减，只删除取空的组，剩余组的顺序、身份和耐久保持不变。两种拾取均在接收量为正时才加一次版本，满包或版本耗尽时原物保留。
- [生存角色](../crates/server/src/voxel/ownership/life.rs)首次结算写入死亡时间，清空背包并重置选中槽和版本，按原槽序交出全部非空组。空包不产生遗物，重复结算无效。进入创建操作后，只有已记录死亡、请求世代匹配且世代小于 `u32::MAX` 时才能继任。成功后世代加一，清除死亡标记，只在第一个槽位放一件使用所给实例的撬棍。重复、过期或溢出的请求不会改变角色和背包。

**R2 调用边界**　世界层在上述构造成功后另行填充口粮、饮用水和绷带，重置本代身体状态并保留个人领取和采果冷却。服务端仍调用已验证的死亡结算、继任和插入函数。生理结算、包扎、死因和跨归档提交不在 V3 的证明内，原生回归见 `cargo test -p exa-server --lib --jobs 2 -- voxel::needs:: voxel::recovery:: voxel::thermal:: voxel::injury:: voxel::survival::`。

**证明边界**　游戏模式、致死判定、可用出生点、距离与视线、物品表查询、UUID 新鲜性、遗物编号分配及世界索引更新、错误文本、网络和存档均在核心之外。世界层回归包含隔离存档重开、重复实例拒载、竞争转移、遮挡、其他玩家拾取和出生点暂不可用。运行 `cargo test --locked -p exa-server --jobs 2 -- voxel::containers:: voxel::inventory:: voxel::survival::`，跨模块测试沿用 V2 命令。运行 `cargo test --locked -p exa-client-session --test multiplayer --jobs 2 -- survival_tools_keep shared_chest_transfers --test-threads=1` 检查真实 QUIC 下的工具身份、共享箱子、过期请求和保存重开。

### V4 区块存档与内存压缩

验证入口编译[共享位操作](../crates/model/src/palette.rs)、[磁盘数值编解码器](../crates/codec/src/section.rs)和[内存段](../crates/simulation/src/grid/section.rs)。[BlockStates](../crates/server/src/chunk_data.rs) 在稳定名称和数值 ID 之间转换，沿用区块 v3 的 rkyv 字段和错误消息。Windows 本机 `just verus` 从 48 增至 104 项通过，零错误。计数包括循环和专用求解器产生的验证任务。

**输入与证明**

- 逻辑段固定 4096 格。打包要求调色板长度 n 为 1–256，且每个字节标签小于 n。[位运算证明](../crates/model/src/palette/proof.rs)覆盖 1–8 位、每字整槽数、向上取整的字数、任意格的商余定位和移位界限。按低位优先写入，不跨 `u64`，保留此前所有槽并使剩余位为零。末字只认实际用到的槽。
- 磁盘 `pack` 保证输出表示原标签序列，`unpack` 对任意长度和内容的字切片与任意 n，成功当且仅当长度、填充和所有标签都合法。对表示任一合法序列的输入，解码必成功并逐格等于该序列。单色要求空数据，其余至少 4 位。对于合法的 `SectionView` 和 1–256 的 ID 上限，`capture` 精确判定所有格子的 ID 是否在范围内，输出调色板严格递增且只含出现过的 ID。原始字节入口另检查长度。`restore` 用给定顺序还原，输出与原 4096 格相等。实际名称表有 57 项。
- 内存要求合法段，原始段恰好 4096 字节。压缩后仍合法且[逻辑序列](../crates/simulation/src/grid/section/proof.rs)不变，单色走常量表示，多色按首次出现顺序编号，最低 1 位。已压缩段再次压缩返回 `None`。合法下标的读取、追加和展开都按同一序列取值，追加要求原长度加 4096 不超出 `usize`。`make_raw` 返回原内容的可写切片，借用结束后原始段精确反映切片终值。vstd 的可变切片契约未单独给出终值长度，因此保持段合法的条件是终值长度仍为 4096。[Grid::set](../crates/simulation/src/grid.rs) 调用的 `PalettedSection::set` 已证明只改变目标下标。遇到压缩段已有的标签时，证明覆盖替换指定位域、保留其他槽位和所有高位填充、保持段合法。其余写入通过 `make_raw` 更新原始字节。
- `PalettedSection::view` 保证借用视图合法、逻辑格序不变。压缩段转存按字读取原标签，在栈上记录索引并统计实际使用的方块 ID，再映射到磁盘标签。删除某颜色的最后一格可能缩小磁盘位宽，甚至只剩一种颜色。编码后置条件覆盖三种内存表示，均可用同一个 `restore` 契约复原原始格序。

**原生回归与边界**　分别运行 `cargo test --locked -p exa-simulation --jobs 2 -- grid::`、`cargo test --locked -p exa-codec --jobs 2 -- section::` 和 `cargo test --locked -p exa-server --jobs 2 -- chunk_data:: voxel::regions::`。[独立参考编码器](../crates/codec/src/section/tests.rs)按基数逆序累积，覆盖 1–256 项调色板和反序内存标签，检查首尾槽、填充、越界与截断。[服务端回归](../crates/server/src/chunk_data/codec_tests.rs)逐字节比较旧规则生成的 rkyv 载荷，覆盖未用标签、位宽缩小、重复与未知名称。真实存档读取拒绝语义损坏但结构合法的文件，坏数据不能写出。区域回归覆盖冷却、快照、重开、旧档拒载及失败保护。名称解析、错误文本、rkyv、文件系统、原始段构造、`Index` 的断言与转发、迭代器、`Arc` 写时复制和旧版稠密布局换算属于原生边界。流式区块坐标见 V7。证明直接覆盖 `Index` 调用的 `read`。

本次在 `target/` 隔离副本中做了两次负对照。把压缩写入的保留掩码取反，验证在单格修改证明处失败。把磁盘标签映射的方块 ID 错换成内存标签，验证在索引转换循环失败。两次均使用生产源码和 `--no-cheating`，未修改生产树。

V4 最初在 `target/` 副本中单独验证，基线 56 项通过。每次只改一处并复原，将写入位移从 `j * b` 改成 `j`、放过值为 1 的高位填充、放过等于 n 的标签、将任意编辑写入第 0 格，四次均为 55 项通过、1 项失败。前三次违反循环不变量，末次违反编辑后置条件。

**开销**　固定版 vstd 缺少 `into_boxed_slice` 契约，内存段保留两个 Vec，以两个字节记录布局。Windows x64 的 `Section` 新旧均为 56 字节。字数组按精确字数申请，调色板可能保留少量余量，多色压缩临时使用 4096 字节栈上标签。与 `279c748` 同进程对照，stable `rustc -O` 单独编译新旧内存段，预热 100 次，7 组各 1200 次取中位数。2、5、17、24、256 色循环输入的每段压缩用时从 6.54–8.25 µs 降至 4.24–5.29 µs，单色从 0.81 到 0.88 µs。96 段混合原始、单色与压缩表示，每 4096 次跨段读取从 5.20 到 5.03 µs。仅反复读取单色段从 2.03 到 2.28 µs。短测受编译布局和噪声影响，未测整服负载。

**Vest 取舍**　核对 [Vest ed481bb3 的位字段示例](https://github.com/secure-foundations/vest/blob/ed481bb379a65135a14a2637b2c04d43d66bfa4b/guide/src/dsl/bits.md)及[基准格式](https://github.com/secure-foundations/vest/blob/ed481bb379a65135a14a2637b2c04d43d66bfa4b/vest_bench/src/micro/bits/bits.vest)。DSL 可以表示固定 64 位整数，字段按声明顺序从高位排列，换字节序也不改变字段次序。这里处理已由 rkyv 读出的字，位宽和尾字占用随段变化。逐布局倒排字段可以表达特例，但[通用 Bits 的互逆条件](https://github.com/secure-foundations/vest/blob/ed481bb379a65135a14a2637b2c04d43d66bfa4b/vest_lib/src/combinators/bits/proof.rs#L8-L21)仍须自行证明。V4 保留对共享位操作的直接 Verus 证明，升级后仍沿用原有位布局和存档格式。

### V5 输入、确认与重放

验证入口直接编译[玩家输入](../crates/model/src/player.rs)、[输入队列容量与顺序规格](../crates/protocol/src/voxel/input.rs)、[客户端输入操作](../crates/client-state/src/voxel/inputs.rs)和[服务端输入操作](../crates/server/src/voxel/inputs.rs)。Windows 使用 Verus 0.2026.11.22.1ce6a59 执行 `just verus`，从 104 增至 118 项通过，零错误。这里只处理解码后的输入和回调结果，沿用原有 Serde 编解码及协议格式。

**前提**　双方从空队列开始。每次操作的队列最多 16 条，序号为严格递增的正数。客户端队列内序号小于 `next_seq`，服务端队列内序号在 `(last_seq, received]` 内。客户端公开的 `pending` 由会话维护，外部不得写入破坏不变量的记录。正常同会话快照的确认号不超过最后成功发送的序号。回调须能接受传给它的参数并正常返回，发送的 `Err` 是正常返回的一种。

**已证明**

- 客户端从 `next_seq = 1`、`last_ack = 0` 开始。依次检查可玩状态、容量、输入合法性及序号可用性。只有发送回调返回成功才追加原序号与完整输入并递增一次。拒绝、发送失败和 `next_seq == u32::MAX` 保留队列与序号。传输错误原样交还调用者。
- 确认号小于上次记录时返回拒绝且输入状态不变。相等时仍接受新快照。接受后，生命变化清空队列，否则只删除序号不大于确认号的前缀，剩余每一项保留原顺序和全部字段。确认操作不持有 `next_seq` 的写权限。正常快照保持 `last_ack < next_seq` 和所有待确认序号大于 `last_ack`。**异常超前确认**仍按原逻辑接受并清理队列，不跳升发送序号，后续新输入可能小于等于记录的确认号。
- 重放从权威状态开始。证明记录每个前缀后的状态，对当前状态查询地形，未知时保持原状态，已知时用这一项的原始输入调用运动步骤。最终状态对应完整后缀。
- 服务端两计数器初始为 0。合法输入仅在序号恰为 `received + 1` 且有空间时接收，允许接收到 `u32::MAX`。非法、溢出、乱序和队满均保留整个状态。等待继任时只推进接收号。每次执行至多取一条队首，运动回调返回后用该序号更新 `last_seq`，空队列执行空闲步并保持确认号。死亡清队保留两个计数器，继任后的执行号允许跨过丢弃的序号。快照取 `last_seq`。

**原生边界**　[客户端](../crates/client-state/src/voxel.rs)负责构造消息和处理回调错误、在拒绝快照时直接返回、比较生命、应用权威字段以及调用预测。[服务端](../crates/server/src/voxel/mod.rs)负责每个模拟步调度、组装快照和[死亡结算](../crates/server/src/voxel/survival.rs)。回调结果与队列操作的关系已验证。网络投递、回调内部行为、浮点合法性与碰撞、已知区块查询、生命判定、动作效果及世界字段赋值由原生测试覆盖。证明没有建立跨进程消息必达性。

R2 的服务端在队列外核对输入世代。旧世代输入与等待继任时的输入共用只推进接收号的路径。伤腿对移动的影响由权威执行、预测和重放共用的运动函数处理。世代判定和运动参数通过 `just test-multiplayer` 等原生测试验证。

| Windows 回归 | 结果 |
| --- | --- |
| `cargo test --locked -p exa-protocol -p exa-client-state --jobs 2` | 协议 20 项、客户端核心 17 项通过，含发送失败、序号耗尽、同确认号纠正、过期与超前确认、未知地形和生命切换 |
| `cargo test --locked -p exa-server --jobs 2 -- voxel::tests:: voxel::survival:: voxel::commands::` | 21 项通过，含最大序号的接收与执行、空闲步、死亡丢弃和继任，跨生命快照实测确认号为 1、1、1、4 |
| `just test-multiplayer` | 真实 QUIC 11 项通过，含暂停权威端后客户端满队、恢复执行和继续发送 |

**负对照**　在 `target/` 的独立副本中仅编译上述三个生产模块，基线 14 项通过。逐次只改一处并复原。客户端分别让发送失败仍递增、入队翻转拾取标记、拒绝相等确认、保留恰好已确认的输入、反复重放首项、反转地形判定。服务端分别允许跳号、改从队尾取出、执行后确认全部已收输入、快照改发接收号、死亡重置接收号、反转等待继任判断。12 次均为 13 项通过、1 项失败。

### V6 工业铺管与后台提交

`just verus` 从 118 增至 156 项通过，零错误。计数包括循环、辅助证明和派生实现。验证入口直接编译[路线检查](../crates/simulation/src/pipe_route/path.rs)、[铺管事务](../crates/server/src/voxel/pipe_laying/transaction.rs)、[后台提交](../crates/server/src/voxel/industrial_commit.rs)和[设备事实](../crates/model/src/equipment.rs)。本阶段处理内存状态，沿用 Verus，未改协议、存档和热物性计算。

**前提**

- 共享模拟传入服务端或客户端实际解析的两个端点和 0–5 号端面。每格有一个对应的空间查询结果，越界为 `None`。背包满足 V2 槽位约束。服务器从当前玩家取得缓存及其编号，按路线顺序为每格构造并检查一台设备。
- 设备表满足 vstd 的 `btree_map_wf`。组提交使用权威端提供的不重复且都存在的成员 ID。原生代码按 ID 排序，提供在线状态、拓扑身份比较和按输入顺序对每台设备完整比较的结果。成功输入由原生审计产生，包含通过审计的账目。证明不推断浮点数相等或守恒。

**已证明**

- 路线检查成功当且仅当长度为 1–32、首尾匹配、无重复、每步沿单轴移动一格、各格进出面不同且空间允许。管架仅接受水平管。返回的每对面严格递增，恰好指向前后格或对应锚点。坐标差使用 `i64`，可检查任意 `i32` 输入。至多比较 496 对格子。
- 请求号限定在 1 至 `i64::MAX`。相同编号返回缓存引用，较小编号拒绝，只有合法新编号交出原命令。事务逐槽生成候选背包，沿用 V2 的物品计数。仅当管道足够、批次为 1–32 根管、总设备数不超过 1024、设备 ID 连续正值且未占用、设备版本匹配并且下一 ID 和两个新版本都可表示时提交。失败保留背包、设备表、下一 ID 和两个版本。成功在原表写入整批设备，保留其余键值，管道总数精确减少批次长度，其他物品逐槽不变，保留选中槽，两个版本各增一。
- 离线丢弃全部完成项。全局提交要求版本相同。按组接收要求同一拓扑、成员数量及逐项 ID 一致、全部输入比较成功，不比较无关组的版本。各项筛选只在通过时交出原结果。发布逐项检查输出 ID 与权威清单一致。版本耗尽、设备序列不匹配或诊断数量错误均拒绝且不改表、版本或账目。成功发布完整审计结果及新账目，暂停只替换成员的 `reading`，保留物料、能量、控制和原账目。两种发布都只递增一次世界工业版本，保留表的键集合和组外全部记录。

**原生边界**　[路线与空间](../crates/simulation/src/pipe_route.rs)、[玩家命令与回复](../crates/server/src/voxel/pipe_laying.rs)、[组调度](../crates/server/src/voxel/industrial_runtime.rs)和[守恒审计](../crates/server/src/voxel/industry/flow/audit.rs)负责连接上述内核。射线、距离、未知区块、角色碰撞、持有物与版本重验、设备构造及空间索引、回复更新与传输、`Arc::ptr_eq`、完整设备相等、稳态休眠、诊断文案、浮点审计与账目计算由原生回归覆盖。设备表通过可变借用使空间缓存失效。按组比较临时存储每台设备的比较结果，发布前只在浮点求和完成后排序。未测整服负载。原子性针对单一世界所有者的正常返回，不涵盖进程崩溃。

| Windows 回归 | 结果 |
| --- | --- |
| `cargo test --locked --jobs 2 -p exa-model -p exa-protocol -p exa-simulation -p exa-industry` | 3、20、47、41 项通过，含 7 项路线回归、六向端口对照、非局部重复和极端坐标 |
| `cargo test --locked --jobs 2 -p exa-server -- voxel::pipe_laying:: voxel::industrial_runtime:: voxel::industry::` | 40 项通过，含末段角色阻挡、跨槽扣管、回放缓存、编号和版本边界、替换拓扑、伪造输入、非有限功和带料暂停 |
| `cargo test --locked -p exa-client-session --jobs 2 --test industry -- --test-threads=1` | 真实 QUIC 5 + 1 项通过，含双客户端铺管竞争、保存重开、流动及换热 |

**负对照**　在 `target/` 的生产源码副本上使用相同验证入口和 `--no-cheating`。每次仅改变一处执行逻辑再复原。以下 20 次各为 155 项通过、1 项失败。

- 路线 5 次。改变正 Y 面编号、反转起点比较、跳过首格查重、反转折返判定、反向排序。另试过仅跳过紧邻前一格，156 项仍通过，因为同格相邻已被六向步进检查拒绝。
- 铺管 7 次。将较小编号当作缓存命中、扣料后保留原数量、允许少一根、重复写入起始 ID、下一 ID 只加一、背包版本不变、分配时忽略批次长度上限。
- 后台 8 次。反转在线状态、接受旧全局版本、反转拓扑判定、只读首个设备比较结果、统一写入 ID 0、丢弃新账目、暂停清空物料、放过耗尽的版本。

### V7 地形与调度

V7 当时在 Windows 使用固定版 Verus 和 Rust 1.100.0 执行 `just verus`，从 156 增至 199 项通过，零错误。其中 33 项在 [V10](#v10-远景瓦片载荷) 移至 `just vest`。计数包括辅助证明、常量和循环。本阶段直接验证生产几何与状态转换，继续使用原有协议和存档布局，未新增编解码或依赖。

**区块和远景**

- [Grid 调用的坐标内核](../crates/simulation/src/grid/coordinates.rs)对任意三个 `i32` 分量成立，包括两端极值。每轴先平移到非负区间再取余，平移量是 16 的倍数。证明无溢出，原点等于向下取整商乘 16，局部值在 0–15，二者相加恢复原坐标。索引 `x + 16 × (z + 16 × y)` 在 0–4095，原点和索引同时相等蕴含三轴全相等。
- [列边界](../crates/model/src/column.rs)和[瓦片布局](../crates/protocol/src/distant/layout.rs)使用真实的世界常量和方块表。合法层级为 1、2、4、8、16、32，两轴按跨度对齐，半开范围在 `[-32768, 32768)` 内。体积数据依层级要求 32768、16384 或 8192 字节，所有 ID 小于 57。非法键和最细层没有子键。其余合法键按 X 先变、Z 后变生成四个合法半跨度子键。对任意列，四个子键包含它的次数之和恰好等于父键的包含次数，因而没有重叠或空缺。
- 对合法键、合法中心和传入的距离，单步细分严格使用保护圈相交或距离小于两倍跨度的条件。只要父键覆盖中心正负 4 列方形内的任一列且可细分，就一定返回四子键。根列表、距离计算、递归遍历及预算由原生测试覆盖。几何划分不保证子网格已就绪或原生渲染器已上传和选用这些网格。

**存档**

- [调度状态](../crates/server/src/network/checkpoint/state.rs)直接持有唯一写入者，生产类型为 `JoinSet<Result<()>>`。请求保留原写入者并置位一次待办，重复请求保持同一状态。只有无写入者且有待办时才调用一次启动回调，消耗待办并保存其返回的写入者。无路径或取快照失败时回调返回 `None`，回到空闲。借出写入者不改变待办。任务完成后释放写入者，待办状态保持不变，成功、写入错误和任务错误共用该转换。
- 前提是世界单所有者串行调用，回调正常返回且每次至多启动一项，收到完成事件后才执行完成转换。[关服代码](../crates/server/src/network/mod.rs)仍先排空命令、等待连接和当前写入，再按需启动并等待最后一次写入。[提交锁内的序号检查](../crates/server/src/voxel/regions/sequence.rs)拒绝小于或等于已提交序号的快照，不依赖路径相同。原子计数器分配须有递增空间。Tokio、锁、文件写入和恢复、关服顺序与崩溃行为未作形式化证明。

**异步结果**

- [客户端接收](../crates/client-state/src/distant/receive.rs)只对合法中心且严格更新的视图调用规划器并更新视图号、中心和时钟。瓦片要求非零当前视图、当前需要该键、载荷合法，已有同键记录时还须严格更新来源版本。首次接收允许版本 0。成功交出原消息和加一后的网格版本，拒绝不推进时钟。时钟须有递增空间，规划回调须正常返回。
- [网格槽位](../crates/client-session/src/distant/slot.rs)只接收与在建任务完全一致的回复，包括原视图号。当前仍需且驻留同键、连接代次和两个版本均匹配时，普通视图变化允许复用。取出再次核对，只将视图号更新为当前值，保留完整网格和有效步幅。重置把在途任务转为取消中，已就绪结果清空。即使全部键值复用，取消中的旧回复也只能腾空槽位。假定单工作线程对每个任务只回一条消息，重建会话按原流程重置。
- [蒸馏任务](../crates/server/src/network/distillation/delivery.rs)按玩家和可选请求号取消，关服可无条件取消。匹配时通知原令牌并撤销发布资格。只有未撤销、仍有对应玩家会话且最近同号请求状态为运行中，才能交出原计算结果或错误。假定[原生层](../crates/server/src/network/distillation.rs)按玩家查当前会话，注销时先撤销旧任务再复用身份。[计算槽](../crates/server/src/network/distillation/worker.rs)的释放时机、工作线程调度以及[会话重放](../crates/server/src/network/distillation/session.rs)由[原生测试](../crates/server/src/network/distillation/tests.rs)覆盖。
- 上述接收依赖原生层提供准确的缓存查找、目标集合、版本、会话和任务结果。容器修改、线程与原子信号、求解器、结果数值审计和 QUIC 投递不在证明范围内。

**Windows 回归**

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked --jobs 2 -p exa-simulation -p exa-protocol -p exa-client-state -p exa-client-session -p exa-server --lib -- grid:: distant:: network::checkpoint:: network::distillation:: voxel::regions:: --test-threads=1` | 50 项通过，默认忽略 1 项冷启动吞吐采样。覆盖极值和整段逐格差分、全部 256 个步幅值、错误与中止写入、重复序号、同键重新驻留、重置和错配会话 |
| `cargo test --locked --jobs 2 -p exa-client-session --test distant --test distillation --test multiplayer -- --test-threads=1` | 4 + 3 + 11 项通过，含真实 QUIC 的远景编辑与重连、蒸馏取消与断线、多人同步和错误证书拒绝 |

**负对照**　在 `target/` 的生产源码副本中使用同一入口和 `--no-cheating`，每次只改一处并复原，16 次均为 198 项通过、1 项失败。分别交换 Y/Z 索引、重复子键、把保护或距离改成两者同时满足、包含右边界，反转启动和完成条件、接受相等存档序号，接受相等视图、反转瓦片视图比较、接受相等来源版本，反转网格版本比较、重置时提前释放在途槽位、交付时误用连接代次作为视图号，反转蒸馏取消请求号、发布玩家和发布请求号比较。

### V8 存档公共文件头

`just vest` 中的[归档模块](../crates/codec/src/archive.rs)通过 7 项，含常量和辅助证明，零错误。V8 时 `just verus` 保持 199 项。[服务端](../crates/server/src/archive_io.rs)的 `write_new`、`MappedArchive::open` 直接调用已验证的 `encode`、`valid_length` 和 `decode`。编解码共用 Vest 的 `Pair(Fixed::<8>, U64Le)`，与基于 vstd 小端字节规格的独立布局对照。

- 任意 8 字节魔数和 64 位声明长度组成 16 字节文件头，前 8 字节原样保留，后 8 字节按小端序写入。组合器恰好消费 16 字节，读回原值。
- 编码仅接受 0 到 67,108,848 字节的载荷，先判上限再加 16，返回准确的整文件长度。读取先检查整文件在 16 字节至 64 MiB 之间，再检查魔数，最后要求声明长度等于整文件长度减 16。任意实际载荷缺字节或多字节均拒绝，不对不可信声明做加法。
- 文件层在创建或映射前先判大小。编码仅额外生成 16 字节，解码借用映射，载荷仍从偏移 16 开始。文件操作及其顺序、错误文本、映射生命周期、rkyv 载荷、恢复和备份由原生测试覆盖，未做形式化证明。协议、存档版本和迁移策略不变。

**Windows 回归**

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked -p exa-codec --test archive --jobs 2` | [2 项](../crates/codec/tests/archive.rs)通过，独立参考字节、合法边界、短头、逐字节损坏、错误顺序、极值和超限 |
| `cargo test --locked -p exa-server --lib --jobs 2 -- archive_io:: chunk_data:: industry_data:: player_data:: entity_data:: voxel::regions::` | 23 项通过，含 [3 项文件层测试](../crates/server/src/archive_io/tests.rs)，覆盖空载荷、最大文件、对齐、映射期间禁止写入及删除、关闭后释放、不覆盖与失败保护 |
| `cargo test --locked -p exa-server --lib --jobs 2 -- voxel::industry::` | 现行设备与账目往返、损坏拒载。旧版拒载见 `voxel::survival::utility_tests::`，备份见 `voxel::versions::` |

**负对照**　在 `target/` 的独立源码副本中使用同一组验证参数，每次只改一处。写入或读取改用大端、反转魔数判断、放行多字节或少字节、读或写排除上限、拒绝空载荷、先加后判上限，共 9 次各 6 项通过、1 项失败。最后一项报告整数溢出风险，复原后 7 项通过。

### V9 网络帧

V9 时 `just vest` 验证项目代码共 17 项，含 V8 的 7 项和[网络帧](../crates/codec/src/frame.rs)的 10 项（含常量与辅助证明），零错误。依赖单独计数，见[工具链兼容性](#vest-与工具链兼容性)。`just verus` 仍为 199 项。

- 独立字节规格用移位和掩码描述旧版大端 `u32`。`U32Be` 对任意 32 位值写出相同字节。输入不足 4 字节时拒绝，否则恰好消费前 4 字节。声明值超过 1,048,576 时保留原值报错。合法长度包含 0 和上界，4 字节头另计。
- `encode` 先检查实际切片长度再转为 `u32`，返回帧头和原切片。帧头解出长度等于该正文的长度。`decode` 只为合法长度返回 `Body`，其 `buffer` 创建等长接收区。`finish` 用 `Varied` 校验整个接收区，恰好等长才返回原字节，短体或多字节均拒绝。往返证明允许任意后缀，第二次解析恰好消费当前正文，后缀保持不变。

[客户端](../crates/client-session/src/network_client.rs)的 `write_message`、`read_message` 和[服务端](../crates/server/src/network/mod.rs)的 `write_frame`、`read_frame` 通过[协议入口](../crates/protocol/src/wire.rs)共用以上执行代码，覆盖登录、登录错误、常规消息、远景和心跳。服务端写入原先直接把长度转为 `u32`，现与客户端一致，在超限时返回 `message too large`，不写帧头。合法字节、协议 25、消息结构和 `rmp_serde` 编码均不变。空正文能通过帧层，随后由消息层拒绝。

**流边界**　适配器先精确读头，检查超限后才分配并精确读正文。缓冲区等长不能证明网络已经填满它，实际短读由 Quinn 的 `read_exact` 报错。连续帧按声明划分，发送方声明错误且后续字节足够时，帧层无法推断原始消息边界。两次读写的顺序、错误上下文、单读者、取消、背压、超时、TLS、QUIC 和 MessagePack 均在纯编解码证明之外。

**Windows 回归**

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked -p exa-codec --jobs 2` | 归档 2 项和[帧测试](../crates/codec/tests/frame.rs) 3 项通过，覆盖独立旧版字节、缓冲区复用、边界、短头、长短正文、畸形长度和连续帧 |
| `cargo test --locked --jobs 2 -p exa-client-session -p exa-server --lib -- network_client:: network::` | 客户端 1 项、服务端 9 项通过，默认忽略 1 项冷启动吞吐采样。[服务端 QUIC 回归](../crates/server/src/network/frame_tests.rs)核对超限拒绝顺序、空帧、最大正文、短读上下文和原始字节 |
| `just test-multiplayer` | [12 项](../crates/client-session/tests/multiplayer.rs)通过，含客户端与手写旧格式对端、双客户端同步、背压、断线重连、旧协议和错误证书 |
| `cargo test --locked -p exa-client-session --jobs 2 --test distant --test distillation -- --test-threads=1` | 远景 4 项和蒸馏会话 3 项通过，含真实 QUIC 远景流送与 Ping/Pong |

**负对照**　在 `target/` 独立副本中，用同一组严格参数逐次改动一处。读或写改小端、读或写排除上界、写前先缩窄长度、读端放宽一字节、拒绝空正文、缩小接收区、接受短体、接受多余字节、替换接收或发送正文、误报短头，共 13 次各 16 项通过、1 项失败。复原后 17 项通过。

### V10 远景瓦片载荷

**验证入口**　Windows 上用 Verus 0.2026.11.22.1ce6a59 和 Rust 1.100.0。V9 两个入口合计 199 + 17 = 216 项。[地形入口](terrain.rs)将 V7 的世界边界与方块表、列、区块坐标、远景布局、接收、网格类型和槽位共 33 项随生产调用链迁至 `just vest`。原有逐字节循环移入 Vest 谓词，新增谓词方法和精确消费检查。V10 时 `just verus` 166 项，`just vest` 52 项，合计 218 项，净增 2 项，零错误。旧入口不再重复引入这些文件。两入口均保留 `--no-cheating`，不计依赖。

**生产路径与证明**

- [协议校验](../crates/protocol/src/distant/layout.rs)对任意键和字节切片返回真，当且仅当步幅为 1、2、4、8、16、32 之一，X/Z 原点均按 `16 × stride` 对齐且整个瓦片落在 `[-32768, 32768)`，长度按步幅 1、2、其余合法层分别为 32768、16384、8192 字节，并且每个字节都小于 57。R3-C 和 R3-E 同步扩展 `payload` 规格的 ID 上限，几何划分不变。
- [载荷校验](../crates/codec/src/distant.rs)先拒绝长度不符的切片，再用 `Refined(Varied(expected), BlockIds)` 解析，检查消费量等于输入长度。`Varied` 单独使用允许后缀。谓词借用原切片，单次扫描，遇非法 ID 即返回，调用[模型的 valid_block](../crates/model/src/block.rs)。证明把 `BLOCK_IDS.len()` 与独立规格中的 57 联系起来。普通依赖方向为 `exa-protocol → exa-codec → exa-model`。验证时直接引入同一份模型源码，并在编译期核对原生模型的 ID 表长度。
- [Incoming::accept](../crates/client-state/src/distant/receive.rs)直接校验所持消息的键和字节，保留 [V7 接收契约](#v7-地形与调度)。给定有递增空间的逻辑时钟，只有视图号非零且匹配、当前需要该键、载荷合法、无旧版本或来源版本严格更新时才返回原消息并将时钟加一。拒绝保留时钟。
- 验证始于已经解出的 `blocks` 字节。协议 25、消息、存档和缓存策略不变。MessagePack 解码、网络投递、[Client3d::apply](../crates/client-state/src/voxel.rs)、[缓存](../crates/client-state/src/distant.rs)的目标集合和版本查询、安装与淘汰、近区重画通知由原生测试覆盖。

**Windows 回归**

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked --jobs 2 -p exa-codec -p exa-protocol -p exa-client-state` | 7、23、19 项通过。[字节测试](../crates/codec/tests/distant.rs)遍历全部 ID，[独立旧规则](../crates/protocol/tests/distant_payload.rs)对照所有步幅、双轴边界与错位、截断、尾随、首中末非法值。客户端经真实消息入口拒绝坏更新，保留原缓存、时钟和重画队列，随后接受同版本的合法重发 |
| `cargo test --locked --jobs 2 -p exa-client-session -p exa-server --lib -- distant::` | 各 12 项通过，默认忽略服务端冷启动吞吐采样 1 项 |
| `cargo test --locked --jobs 2 -p exa-client-session --test distant -- --test-threads=1` 和 `just test-multiplayer` | 真实 QUIC 远景 4 项、多人 12 项通过 |

**负对照**　在 `target/` 的独立副本中逐次只改一处。放行短体、放行尾随、漏查末字节、允许 ID 24、改错第二层长度、放行非法键、用输入长度代替期望长度、绕过谓词、接受旧视图、反转目标判定、允许相同版本、跳过载荷检查、拒绝时推进时钟、返回篡改过的版本，共 14 次均为 51 项通过、1 项失败。复原后 52 项通过。

**热路径小样本**　Windows、Ryzen 9 7900X、Rust 1.100.0，分别链接 `27f0235` 和 V10 的 release 协议库。相同驱动以 `black_box` 传入键和热切片并消费返回值，原点为 `[-512, 0]`，合法 ID 循环 0–23。每组预热 128 次，合法或中末字节改为 24 时每轮 4096 次，首字节改为 24 或长度差一字节时每轮 100 万次。交替先后运行五轮，取每轮平均耗时的中位数。

| 合法步幅 | 旧版 µs/次 | V10 µs/次 |
| --- | ---: | ---: |
| 1 | 9.385 | 9.386 |
| 2 | 4.672 | 4.666 |
| 4 / 8 / 16 / 32 | 2.355 / 2.350 / 2.355 / 2.363 | 2.342 / 2.340 / 2.345 / 2.356 |

初测内联谓词时，步幅 1 合法载荷约 12.22 µs。保留独立扫描函数后该项接近旧版。六层首字节非法时从 2.37–2.39 增至 3.47–3.49 ns，长短差一字节从 2.22–2.26 增至 2.27–2.31 ns。只测 `valid_distant_tile`，不含分配、解码、缓存、QUIC 或渲染，不能推算端到端性能。

### V11 区块调色板位布局

**结论**　用 [Vest Bits](sections.rs) 验证磁盘字布局，执行仍走 [V4 的真实编解码器](../crates/codec/src/section.rs)与[共享内核](../crates/model/src/palette.rs)。`BlockStates.data` 经 rkyv 解出后已经是 `Vec<u64>`。[Bits](https://github.com/secure-foundations/vest/blob/2c7a32e304d7b1bfd8a93fa0dd48367b3f3126bc/vest_lib/src/combinators/bits/mod.rs) 在 0.2.4 中提供规格与证明，直接用其整数解析器处理这些字要再构造字节。这里仅在规格中使用小端字节视图。普通构建没有第二次解析、复制、分配或新增依赖。内存段压缩时使用单色或按首次出现顺序分配的 1–8 位标签，后续单格编辑可保留原标签顺序。

**严格验证**　Windows x64、Verus 0.2026.11.22.1ce6a59、Rust 1.100.0。运行 `just verus` 和 `just vest`，均保留 `--no-cheating`，零错误。冷构建另验 vstd 2354 项、vest_lib 3279 项。Vest 的 `combinators/length.rs` 声明 8 字节 `usize`。试将整个 V4 移入 Vest 时增加 52 项，独立 V4 有 56 项，故保留原入口，不用依赖的目标约束缩减原有验证范围。

| 入口 | 项目通过数 | 计数方法 |
| --- | ---: | --- |
| `just verus` | 166 | 保留完整 V4 的 56 项和其他 110 项 |
| `just vest` | 119 | V10 的 52 项，加上直接引入磁盘与共享源码后的 41 项，再加 V11 的 26 项 |
| 扣除重复 | 244 | 166 + 119 − 41，较 V10 的 218 项净增 26 项，含专用求解器与辅助证明 |

在隔离副本中复核计数时，先让 `sections.rs` 只引入 V4 的 `codec.rs` 和 `palette.rs`，Vest 入口从 52 项增至 93 项。恢复完整文件后通过 119 项。两次均对项目使用 `--no-cheating`。

**R6-G1 复跑**　Windows x64 沿用上述工具链与严格选项。`just verus` 167 项、`just vest` 根包 119 项，均为 0 错误。共用的 `codec.rs` 与 `palette.rs` 未变，沿用 V11 口径扣除 41 项，合计 245 项。另计依赖 vstd 2354 项、vest_lib 3279 项。对照 R5 源码和本次 Verus 的 AIR 日志，多出的 1 项检查 [`UtilityInventory`](../crates/model/src/equipment.rs) 派生的 `clone` 返回值等于原值。供电分配、燃料与成品结算、取净水和工业 v8 恢复由原生测试覆盖，未作形式化证明。

**从字到整段**

- 每个字的格式是 `Bits<U64Le, (Seq<u8>, u64), Seq<u8>>`。位宽 b 由 n 确定，槽数 c 取 `min(64 / b, 4096 − w × (64 / b))`，除法向下取整。槽 j 从低位偏移 `j × b` 取值，字间不借位。拆分时保留全部高位，先证明任意字拆后重组不变，再用 refinement 要求高位零、恰好 c 个槽、每槽小于 n。直接丢掉高位会丧失对非法字的互逆性。
- `populate` 使用生产打包所用的 `append` 证明槽前缀。对合法字段证明装后再拆不变，并满足 Vest 的 `unambiguous` 和 `nonmal_inv`。调用 `theorem_serialize_parse_roundtrip` 和 `lemma_parse_non_malleable`，得到合法字恰好消费 8 字节、相同槽序列只能对应同一组字节。再由 `U64Le` 的往返恢复字值。
- `acceptance` 证明对任意 n 和字序列，生产 `valid` 当且仅当整段长度和每个 Vest 格式均通过。n 超出 1–256 必拒，n = 1 仅接受空数据，其余按下表。字数、任一字填充或索引错误均拒绝。[同一回归函数](../crates/codec/src/section/tests/repack.rs)在原生测试和验证中调用生产 `unpack` 再 `pack`，证明成功条件精确且成功时逐字等于输入。仅测试执行这个往返。
- 保持 n 和调色板顺序不变是重编码结论的边界。允许有未引用的条目。[BlockStates](../crates/server/src/chunk_data.rs) 写出时按 ID 排序去重，读取按档中名称顺序，因此把旧档还原成方块再重新建表可能改变字序列。名称解析、rkyv、mmap、错误类型、优先级及文本由原生测试覆盖。协议 25、世界 v19、区块 v3 与存档字段均未改变。

| n | 位宽 | 每字槽数 | 字数 | 末字有效槽 | 普通字 / 末字高位零位数 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2–16 | 4 | 16 | 256 | 16 | 0 / 0 |
| 17–32 | 5 | 12 | 342 | 4 | 4 / 44 |
| 33–64 | 6 | 10 | 410 | 6 | 4 / 28 |
| 65–128 | 7 | 9 | 456 | 1 | 1 / 57 |
| 129–256 | 8 | 8 | 512 | 8 | 0 / 0 |

**Windows 回归**　`just check` 通过。`just test` 全工作区通过 400 项，默认忽略 1 项冷启动吞吐采样。下列定向测试使用 stable 与隔离数据。

| 命令 | 结果 |
| --- | --- |
| `cargo test --locked -p exa-codec --jobs 2` | 7 项通过，含文件头、网络帧和远景 |
| `cargo test --locked -p exa-simulation --lib --jobs 2 -- grid::` | 5 项通过，含 1–256 色首现顺序、随机访问、展开与单格修改 |
| `cargo test --locked -p exa-server --lib --jobs 2 -- archive_io:: chunk_data:: voxel::regions::` | 21 项通过。[独立旧布局与 mmap 对照](../crates/server/src/chunk_data/codec_tests.rs)覆盖全 n、24 种正式名称、旧字节、未用条目与复合错误。先判 n、单色和长度，逐字先查填充再查索引，早字索引错误优先于后字填充错误，保留零起算字序号，拒写且坏档读取后内容不变 |

**单点负对照**　在 `target/` 独立副本中每次只改一处，以相同 cargo-verus 参数重验。反转拆槽顺序得到 116 通过、3 失败。取消填充约束、拆分时抹去高位、少装末槽各得到 117 通过、2 失败。把尾字按整字解析、放宽字数、生产路径放过填充值 1、放过等于 n 的索引、单色允许一个字、写入位移改成 j、往返回传空向量各得到 118 通过、1 失败。复原后 119 通过。

**release 小样本**　Windows x64、Ryzen 9 7900X。对 `75e5c5b` 和 V11 分别用相同临时驱动直接引入 `palette.rs`、当时的 `chunk_data/codec.rs` 和 `grid/section.rs`，在各自目录执行 `rustc +1.100.0 --edition 2021 -O --emit=asm,link bench.rs`。取 4096 格 `(i × 257 + 13) % n`，数值 capture 上限 256，restore 用其返回表。用 `black_box` 传参并消费结果，各项预热 128 次，每轮 1200 次，交替先后运行 7 轮。表内为每段平均耗时的中位数，单位 µs，左 V10、右 V11。读取用 `(i × 2017 + 73) % 4096` 遍访整段求和，编辑含克隆冷段、展开和写一个格。当时正式表最多 24 项，33、65、256 是合成输入。两份驱动生成的汇编 SHA-256 相同，微小时间差随采样波动。未测名称转换、rkyv、文件 I/O 或整服吞吐。

| n | pack | unpack | capture | restore | 压缩 | 4096 次读 | 展开 | 编辑 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1 | 0.001 / 0.001 | 0.101 / 0.101 | 1.558 / 1.561 | 1.184 / 1.161 | 0.796 / 0.776 | 1.539 / 1.542 | 0.051 / 0.050 | 0.064 / 0.062 |
| 2 | 1.753 / 1.753 | 2.507 / 2.534 | 3.326 / 3.321 | 3.604 / 3.607 | 3.359 / 3.355 | 3.135 / 3.142 | 4.612 / 4.597 | 4.711 / 4.721 |
| 4 | 1.704 / 1.701 | 2.517 / 2.505 | 3.301 / 3.281 | 3.619 / 3.599 | 3.383 / 3.383 | 3.144 / 3.140 | 4.603 / 4.610 | 4.719 / 4.718 |
| 8 | 1.700 / 1.701 | 2.509 / 2.506 | 3.281 / 3.286 | 3.604 / 3.613 | 3.412 / 3.409 | 3.148 / 3.150 | 4.612 / 4.630 | 4.722 / 4.725 |
| 16 | 1.706 / 1.703 | 2.509 / 2.504 | 3.323 / 3.319 | 3.597 / 3.600 | 3.388 / 3.387 | 3.139 / 3.150 | 4.623 / 4.633 | 4.692 / 4.685 |
| 24 | 1.756 / 1.756 | 2.598 / 2.595 | 3.388 / 3.387 | 3.700 / 3.704 | 3.440 / 3.432 | 3.154 / 3.146 | 4.621 / 4.614 | 4.694 / 4.697 |
| 33 | 1.743 / 1.752 | 3.869 / 3.866 | 3.407 / 3.405 | 4.951 / 4.958 | 3.469 / 3.471 | 3.147 / 3.141 | 4.618 / 4.618 | 4.696 / 4.698 |
| 65 | 1.751 / 1.751 | 2.695 / 2.690 | 3.518 / 3.514 | 3.801 / 3.777 | 3.539 / 3.534 | 3.154 / 3.143 | 4.620 / 4.616 | 4.710 / 4.705 |
| 256 | 1.710 / 1.703 | 2.689 / 2.681 | 3.579 / 3.568 | 3.773 / 3.773 | 3.643 / 3.640 | 3.126 / 3.187 | 4.625 / 4.621 | 4.707 / 4.707 |
