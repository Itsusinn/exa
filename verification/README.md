# exa 的 Rust 形式化验证

在仓库根目录执行 `just verus`。[入口](lib.rs) 通过 Rust 模块路径直接引入生产文件，Verus 用 `--no-cheating` 检查规格和实现。[KVerus](https://github.com/asterinas/KVerus) 可辅助编写和审查证明，运行检查只需要 Verus 和 just。

## Windows 本机

1. 运行 `rustup toolchain install 1.97.1-x86_64-pc-windows-msvc --profile minimal`。保持项目的 stable 工具链不变。
2. 下载 [Verus 0.2026.08.23.fbbbbcf](https://github.com/verus-lang/verus/releases/tag/release%2F0.2026.08.23.fbbbbcf) 的 `x86-win.zip`。用 `Get-FileHash` 核对 [CI](../.github/workflows/verus.yml) 中的 SHA-256，完整解压，将包含 `verus.exe` 和 `z3.exe` 的目录加入 PATH。
3. 运行 `verus --version` 核对工具链，再执行 `just verus`。CI 在主分支推送、拉取请求和手动触发时运行同一命令。

普通 Cargo 构建不加载证明或依赖 vstd。Verus 设置 `verus_keep_ghost` 后，生产函数上的 `verus_spec` 生效。验证时可排除序列化派生和无关模块，须保留同一份执行逻辑。新增覆盖时一并更新 [入口](lib.rs)、本页的前置条件和原生回归测试。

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

**R2-A 调用边界**　世界层在上述构造成功后另行填充口粮与饮用水，重置生理计时。服务端仍调用已验证的死亡结算、继任和插入函数。食水发放、效果、冷却与跨归档提交不在 V3 的证明内，原生回归见 `cargo test -p exa-server --lib --jobs 2 -- voxel::needs:: voxel::survival::`。

**证明边界**　游戏模式、致死判定、可用出生点、距离与视线、物品表查询、UUID 新鲜性、遗物编号分配及世界索引更新、错误文本、网络和存档均在核心之外。世界层回归包含隔离存档重开、重复实例拒载、竞争转移、遮挡、其他玩家拾取和出生点暂不可用。运行 `cargo test --locked -p exa-server --jobs 2 -- voxel::containers:: voxel::inventory:: voxel::survival::`，跨模块测试沿用 V2 命令。运行 `cargo test --locked -p exa-client --test multiplayer --jobs 2 -- survival_tools_keep shared_chest_transfers --test-threads=1` 检查真实 QUIC 下的工具身份、共享箱子、过期请求和保存重开。

## 后续阶段

| 阶段 | 待验证性质 |
| --- | --- |
| V4 区块 | 磁盘调色板编解码往返、内存压缩读写等价和索引边界。评估 [Vest](https://github.com/secure-foundations/vest) 与现有位布局的兼容性，保留既有存档格式 |
| V5 输入 | 发送成功后入队、序号和确认单调、待重放后缀和生命切换清理 |
| V6 工业 | 铺管连续且无重复、扣料与建造共同提交、拒绝过期计算结果和失败时保留物料 |
| V7 地形与调度 | 带符号坐标、远景父子覆盖、存档写入请求合并和异步结果失效 |
