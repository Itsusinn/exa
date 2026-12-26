# exa-terrain-display 地形显示

[原生客户端](../native-client/src/terrain.rs)和[离线场景编译器](../render-scene/src/compiler/mod.rs)共用 [Display](src/coverage/mod.rs)。它根据协议中的目标视图和资源票据选择要显示的地形。宿主管理网格、GPU 资源、时钟和网络。

1. 每步用 `sync` 同步完整快照。只为当前会话和修订生成上传票据。
2. 用 `stage` 登记已生成的网格，按 `uploads` 的顺序交接。可绘制后才调用 `complete`，空网格也需要完成通知。
3. 按 `visible` 切换显示集合，再处理 `released`。退出会话时调用 `close`，下次使用更高的会话号。

`Coverage` 依次表示近区就绪、精细保护圈就绪和完整覆盖。回放工具通过[检查点](../render-replay/README.md#调度与覆盖)消费相同的等级。正式客户端使用[帧预算](../native-client/src/terrain/upload.rs)控制上传。

## 验证

[原生测试](tests/coverage.rs) 使用生产计划和可控的完成通知。运行 `cargo +stable test --locked -p exa-terrain-display --jobs 2`。显示驻留最多 1536 块，展开顶点上限为细块 24576、粗块 4096、总计 1536 × 24576。回退最多 96 段、300000 顶点，超过 3000 ms 才过期。原始体积另按协议 1536 块、48 MiB 校验，库不持有体积字节。

- [快照同步](src/coverage/sync.rs)先校验视图、近段坐标、原始瓦片和总字节数。新会话通过校验才释放原会话。只有远景变化时，若视图相同、近段集合未变且无脏段，沿用近段票据。视图换代时仍检查全部待交接票据。
- 视图换代时全树重选，视图内按新修订、近段撤换和本批交接涉及的 512 m 根局部重选。没有受影响的根仍检查回退过期时间。保留全表筛选和面积核算。[逐步对照](src/coverage/selection/incremental.rs)用每次变更前的可见集合全量重算，核对完整根、覆盖列、活动集合和驻留时间戳。[实测](../../docs/r10/native-horizon.md#增量交接复验)另列 CPU 样例和联网回读。
- [上传确认](src/coverage/upload.rs)只接受与当前原始数据一致的新交接。瓦片退出原始缓存且不再驻留时，删除该瓦片的修订记录。已驻留结果可领先后到的较旧元数据。近段脏通知生成新票据，隐藏列等编辑完成才接手。越出新根集合的回退立即释放。
- 满槽用多次合法移动填充，池满后同原点经近段重新交接再卸载。实际渲染和资源释放另由[原生渲染器](../native-renderer/README.md)验收。
