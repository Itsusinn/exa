# exa-render-replay 轨迹 v1 / v2 / v3

本库交付同一条观察轨迹和同一批有序世界事实。历史 Godot 回放和 wgpu 回放分别使用独立的 `Playback`，共享 Rust 采样、列坐标、方块 ID 和远景计划。库只依赖纯 Rust 的 `exa-protocol`、`serde` 和 `serde_json`，不接管正式客户端、服务端、生成器、存档、传输或 GPU。

```powershell
cargo +stable test -p exa-render-replay --jobs 2
cargo +stable clippy -p exa-render-replay --all-targets --jobs 2 -- -D warnings
cargo +stable fmt -p exa-render-replay -- --check
cargo +stable run -p exa-render-replay --jobs 2 --example trace
```

[trace](examples/trace.rs) 默认读内嵌的 [r6.json](examples/r6.json)，也可在命令末尾加 `-- <文件路径>`。它模拟就绪回执，打印切换、事件和检查点。内嵌轨迹应输出 121 个模拟步采样点。**本例没有运行世界，没有实测覆盖率、帧率或画面。**

## 数据与时序

UTF-8 JSON 字段见 [Recording](src/lib.rs)，版本反例见[身份测试](tests/replay.rs)。`version` 是轨迹格式，`protocol` 是录制协议。离线读取不发起登录。[生产登录](../server/src/network/mod.rs)只接受[协议 37](../protocol/src/messages.rs)，[联机测试](../client/tests/multiplayer.rs)覆盖拒绝 35、36、38。

| 格式 | 来源 | 协议 | 身份字段 |
| --- | --- | --- | --- |
| v1 | R6 合成样例或历史实录，A2 只读 | 35 | 固定 `commit` 为 `272f2f876c93a743db2b90626e43be11a85e5a2f`（当时世界 v28、工业 v8），禁止 `collector_sha256`。单读轨迹允许 `example` 或 `capture`、两种模式、任意 u64 种子，ID 去空白后须非空。 |
| v2 | 历史 A2，只读 | 36 | 仅 `capture`、沙盒、种子 12345。必须有 `collector_sha256`，禁止 `commit`。 |
| v3 | R7 [A2 新采集](../render-capture/README.md)，可读写 | 37 | 与 v2 同样的来源和摘要约束，必须配协议 37。 |

v2、v3 的程序摘要为 64 位小写十六进制，快照 ID 为同格式摘要加 `sha256-` 前缀，两者均拒绝全零。三版均固定 30 Hz、近区半径 3、精细圈半径 4、远景 2048 米及步幅 1/2/4/8/16/32。加载另查运行时步频、世界边界、高度、区段边长、每列段数、近区段数与视距。身份字段缺失、混用、显式 null、未知字段或不支持的版本组合均拒绝。

`Replay` 只校验轨迹。序列化既有轨迹不构成新采集。三版 A2 实录均由 [Dataset::load](../render-capture/src/dataset.rs) 绑定原索引和消息，限定 `capture`、沙盒、种子 12345，另需对照可信清单并逐步 `advance`。内嵌样例只有 121 步，不能用作 133 步 A2、画廊或场景包输入。

- `snapshot` 给出 `source`（`example` 合成示例或 `capture` 实采）、外部快照唯一 `id`、`mode`（`sandbox` 或 `survival`）、种子、模拟起点、日历起点和初始权威列。种子与两个起点是规范无符号十进制 **字符串**，支持完整 u64，禁止前导零、正号和 JSON 数字。Godot 不要先转为浮点数或有符号整数。R6 默认种子为 `"12345"`。新世界起点为两个 `"0"`，对应第 1 天 08:00。迁移存档的两种时钟可以不同。
- 相对 `tick` 为 u32，从 0 到最后一个相机键，包含两端。两个起点各加相对步数，预检溢出。v1/v2 实录均以首样本 `authority_tick` 作为两个起点。v3 分别取首样本 `state.frame.tick` 和 `state.clock_sync`，允许不同，也不要求等于采样时的权威日历。回放压缩实际等待，不能用输入确认号 `snapshot.seq`、渲染帧号或逐样本实测间隔推算。另见 [B2 v1 / v2 时钟与来源校验](../render-scene/README.md#在干净工作树建立新基线)。
- `camera` 按步严格递增，首键为 0 步 `cut`。世界右手系，单位米，Y 向上，`eye` 为相机世界坐标，X/Z 在 [−32768, 32768)，相机 Y 在 [0, 32768)，允许 [R6 远景测试](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/distant.gd) 中高于地形的 163 米俯瞰机位。方块编辑 Y 仍在 [0, 128)。负坐标按向下取整换列。朝向按 [R6 相机](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/src/main.gd) 定义，弧度，yaw 零朝 −Z、正转向 +X，绝对值不超过 2π，pitch 向上为正，范围 ±1.45。Godot 旋转为 `(pitch, -yaw, 0)`。竖直视场角 `fov_y_deg` 为 55–100 度，样例默认 72 度。位置和角度读作 f32。
- 键的 `motion` 描述**进入**该键的方式。`fly` 按相邻整数键的时间比例插值位置、俯仰和视场角，yaw 走最短弧，恰好半圈时沿负方向。键处取原值。`cut` 让前一姿态保持到切换前一步，切换步重置宿主插值。相机运动本身不修改权威位置、区块、库存或会话。
- `events` 按步非递减，同步内严格使用数组顺序。`center` 为变更后的权威 X/Z 列，递增远景 epoch。`reconnect` 在同一世界原子切换会话并给出新中心，必须配合同步 `cut`。两者每步合计最多一次且先于编辑。会话和 epoch 从 1 开始，重连会话加一、epoch 重起，旧队列和上传结果由宿主丢弃。编辑事实跨会话保留。
- `edit` 记录已获授权的世界方块变化，`voxel` 为整数 XYZ，`before`、`after` 为 [R6 方块 ID](../model/src/block.rs)。坐标、ID、非空变化与同格连续性在加载时校验。宿主须逐项比对输入快照及当前事实，缺失或不符就停止并报告步号和坐标，不能把未知格当空气。回放不重放交互请求。

## 调度与覆盖

用 `Replay::from_json(&bytes)` 加载，或用 `Replay::new(recording)` 校验采集数据，`serde_json::to_vec(replay.recording())` 可写出。纯查询 `sample(tick)` 只返回相机，越界返回 `None`。按 [Playback](src/playback.rs) 的 `step()` 顺序驱动。

1. `Frame` 先应用事件，再用该步流送状态和相机展示。每步只交付一次。多次绘制同一步可复用姿态。追赶多个模拟步须逐步消费事件。
2. 可选的 `checkpoints` 数组内容按步严格递增，空数组表示无等待。遇到 `gate`，保持此步并继续处理资源队列，后续 `step()` 只给 `Waiting`。宿主把这次检查的原始令牌与实际达到的覆盖级别传给 `confirm`。旧会话、旧步、旧 epoch 或较低等级均不能放行。各次独立回放的异步回执须由宿主分开管理。超时记录部分覆盖和原因，结束该次运行，不能伪造成功。
3. 最后一步的等待也须完成，之后稳定返回 `Done`。同一快照和轨迹应得到相同的模拟步顺序、相机和事件；实际异步等待时长、渲染帧数另计。

`view` 固定 R6 近区半径 3 列、精细保护半径 4 列、远景 2048 米、水平步幅 1/2/4/8/16/32 米。使用 [distant_plan(frame.stream.center)](../protocol/src/distant.rs) 获取根、目标节点和叶，不从相机重算权威计划。R6 相机近裁剪 0.05 米，远裁剪在首个远景 epoch 到达时从 150 切至 2048 米。每一档都包含前一档，按当前编辑版本及会话判断，参考 [R6 远景验收](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/distant.gd)。

| require | 所需证据 |
| --- | --- |
| near | 目标近区已驻留并完成上传交接，包括空气段，近区无待处理项。普通内陆为 7×7 列、每列 8 段，共 392 段。 |
| guard | 当前计划的 9×9 精细圈由完整近区列或已选用的 1 米远景覆盖。外围仍可部分加载。 |
| full | 有效根全部覆盖，目标全部接收并上传，无过期项及排队、在途或待交付任务。世界边界只计合法列和计划根。 |

消费者用当前版本、上传完成通知、可见集合和队列状态判定。上级回退覆盖不能冒充子层就绪。禁回读运行时不依赖截图、像素、顶点或 GPU 缓冲读回。调度器只核对令牌与等级，无法代替宿主验证其证据。

## B1 显示交接

[R10-B2](../render-scene/README.md) 已将下述逐步调用集中到离线编译器。B3 和 B4 共读同一份场景包，按各自真实资源完成通知执行逐批交接。下文说明直接使用 B1 的接口，回放计划不能证明宿主已完成上传或显示。

两个实验宿主各持有一份 [Display](src/coverage/mod.rs)、[A2 Scene 和 Mesher](../render-capture/README.md) 及按 `Ticket` 索引的资源表。宿主在每次 `Frame` 调用一次 `scene.advance(frame.tick)` 后，按事件顺序同步。检查点等待期间只处理任务、交接和计时。下列片段使用 A2 的类型，时间取本次运行的单调毫秒，地形坐标为段的米制原点。

```rust
use exa_render_replay::coverage::{Display, Network, Snapshot, Ticket, Version, Work};

let dirty = scene.take_dirty_chunks();
let m = scene.model();
let d = &m.distant;
let changes = display.sync(Snapshot {
    network: Network { session: frame.stream.session, epoch: d.epoch },
    center: d.center,
    world_ready: m.ready,
    raw: d.tiles.iter().map(|(&k, t)| (k, Version {
        revision: t.revision, mesh_revision: t.mesh_revision,
    })).collect(),
    sections: m.terrain.blocks.keys().copied().collect(),
    dirty,
}, now_ms).unwrap();
assert_eq!(display.wanted(), &d.desired);
assert_eq!(display.leaves(), &d.leaves);
assert_eq!(display.roots(), &d.roots.iter().copied().collect());
// Process changes before dispatching new tasks.
far.set_fallback_columns(display.fallback_priority().into_iter());
let near_jobs: Vec<_> = display.pending_near().collect();
```

计划由权威 `d.center` 调生产 `distant_plan`，相机移动不改变选择。A2 首次森林的网络 epoch 为 2，回放本地 epoch 为 1。仅把原始 `gate` 传回 `Playback::confirm`。近区用 `near_jobs` 中的原点调 `exa_client::presentation::terrain_chunk`，保留任务派发时的票据，按票据去重在途工作。对当前每份网格调用 `display.stage(ticket, mesh.vertices.len())`，空结果传 0。远景票据直接取自生产结果。

```rust
if let Some(result) = scene.take_distant(&mut far) {
    let k = result.key;
    let ticket = Ticket::Far {
        network: Network { session: k.generation, epoch: k.epoch },
        tile: k.tile,
        version: Version { revision: k.revision, mesh_revision: k.mesh_revision },
    };
    match display.stage(ticket, result.mesh.vertex_count()) {
        Ok(()) => { cpu_meshes.insert(ticket, result.mesh); }
        Err(exa_render_replay::coverage::StageError::OverBudget) => panic!("mesh budget"),
        Err(_) => {} // Discard stale or duplicate results without removing the current resource for this key.
    }
}
let batch = display.uploads(2);
// Prepare resources for batch.tickets. Include only finished tickets in completed.
let delta = display.complete(completed, now_ms);
let draw: Vec<_> = display.visible().map(|r| r.ticket).collect();
let report = display.report(Work {
    near_pending: pending_near_jobs,
    far_pending: scene.model().distant.dirty.len(),
    in_flight: usize::from(far.in_flight()),
    ready: usize::from(far.ready()),
});
```

- `stage` 只登记元数据。CPU 几何由宿主保留到成功交接或取消。按需一次提交一项或一批，`complete` 对一批仅选一次。零顶点资源也需要完成通知。连续查询 `uploads` 不预留槽位，异步宿主按票据去重，检查 `delta.installed` 后再转移实际资源。每帧两项与 2 ms 软预算由宿主调度，批量离线交接另记。每帧可用 `complete([], now_ms)` 推进回退时限。
- 每次处理 `sync`、`complete`、`close` 的返回值。按 `retagged` 将仍匹配双修订的待传 CPU 网格换键重排，旧上传回调失效。丢弃 `cancelled` 的待传数据。`unloaded` 中的近段可能仍在回退池，`reclaimable()` 仅列非活动且已退出目标的候选。先切换到 `visible()` 的近段、回退、远块，再按 `released` 回收原资源，实际销毁需等宿主确认 GPU 不再引用。重连时另调 `far.reset()`、取消旧宿主任务，结束时 `display.close()`。新会话号必须严格递增。
- 当前细结果因满槽延期时，`batch.prioritize` 提示能接手的已收粗叶。A2 只公开 `take_distant`，可保留延后的 CPU 结果并继续有界领取，准备好粗叶后再次查 `uploads`。此提示不会改变生产网格器的派发顺序。粗块未完成时保持全部活动覆盖，不能提前回收。若缺少可进展的输入，超时报告部分结果。生产网格器的单就绪槽与宿主待传表分开统计。
- `report.level` 为 `Some` 且达到当前要求后，宿主才能用该级别确认检查点。计入全部外部待处理任务，检查 `far.error()`，出错或超时停止该轮。完整面积可早于全量交接，`uploaded` 含仍驻留的旧版，`outdated` 统计已收到却缺少对应双修订的目标。活跃旧版可托底，退出可见集合后水位阻止复活。回退段不计完整面积。

**验证范围。** [原生测试](tests/coverage.rs) 使用生产计划和可控的完成通知。运行 `cargo +stable test --locked -p exa-render-replay --jobs 2`。显示驻留最多 1536 块，展开顶点上限为细块 24576、粗块 4096、总计 1536 × 24576。回退最多 96 段、300000 顶点，超过 3000 ms 才过期。原始体积另按协议 1536 块、48 MiB 校验，库不持有体积字节。与 [Godot 对照](../../docs/r10/test-matrix.md) 保留以下差异。

- 接收完整快照。视图换代时全树重选，视图内按新修订、近段撤换和本批交接涉及的 512 m 根局部重选。没有受影响的根仍检查回退过期时间。保留全表筛选和面积核算，未复刻脚本的紧凑轮询或引擎节点。[逐步对照](src/coverage/selection/incremental.rs)用每次变更前的可见集合全量重算，核对完整根、覆盖列、活动集合和驻留时间戳。[实测](../../docs/r10/native-horizon.md#增量交接复验)另列 CPU 样例和联网回读。
- 只接受与当前原始数据一致的新交接。已驻留结果可领先后到的较旧元数据。近段脏通知生成新票据，隐藏列等编辑完成才接手。越出新根集合的回退立即释放。
- 满槽用多次合法移动填充，池满后同原点经近段重新交接再卸载。这里不直接注入 Godot 私有节点或未知来源版本。测试不验证 A2 实采工作负载、生产单槽调度耗时、GPU 绘制、资源物理释放或图像一致性。当前桌面入口需独立验收，原 Godot 回归仅适用于历史工程。

## 样例出处与实采缺口

[根 README](../../README.md#小镇村庄城堡与地表细节) 的城堡脚点为 (−370.5, 34, 201.5)，小镇东出口为 (−239.5, 29, −83.5)。样例按 R6 眼高加 1.58 米。城堡升空后第 61 步切到小镇，第 65 步换列，第 75、76 步在 X = −241 和 −240 两侧依次写入、还原方块，第 120 步重连。路径、时刻、两格初始空气与编辑均为合成数据，不能据此认定实际地形允许这些操作。

实采须提供不可变快照标识及外部内容校验值、实际种子和模式、两种时钟、已探索列与各次变更前后值、权威中心与会话边界、相机键和传送步。另留同一批近区段、远景瓦片及修订、实体和设备状态、材质资源、天气光照、分辨率与画质配置，以及各检查点覆盖与队列证据。三版轨迹都不嵌入世界或解析归档。
