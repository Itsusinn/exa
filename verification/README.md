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

## 后续阶段

| 阶段 | 待验证性质 |
| --- | --- |
| V2 背包 | 插入、拆分、合并、交换和快捷转移的数量守恒、单槽上限、实例身份及失败不变性 |
| V3 物品归属 | 箱子双向提交、拾取余量、遗物仅结算一次和角色世代递增 |
| V4 区块 | 磁盘调色板编解码往返、内存压缩读写等价和索引边界。评估 [Vest](https://github.com/secure-foundations/vest) 与现有位布局的兼容性，保留既有存档格式 |
| V5 输入 | 发送成功后入队、序号和确认单调、待重放后缀和生命切换清理 |
| V6 工业 | 铺管连续且无重复、扣料与建造共同提交、拒绝过期计算结果和失败时保留物料 |
| V7 地形与调度 | 带符号坐标、远景父子覆盖、存档写入请求合并和异步结果失效 |
