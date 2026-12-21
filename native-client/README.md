# exa 原生客户端运行核心

目前只提供 Rust 库。玩家仍可按[主说明](../README.md)启动 Godot 对照版。原生窗口、首击捕获、wgpu 绘制、声音和各领域面板尚待接入，本步没有可执行文件。

窗口持有一个 `Host`。在首页配置身份路径，或沿用现有 UUID 路径规则。用 `enter` 选择离线漫游、单人存档或多人地址和证书。单人通过回环 TLS QUIC 登录，已有存档的模式优先。离线漫游只演示移动与碰撞。

- 每显示帧调用一次 `tick`，时间单位为秒。用采样当时的 `Frame.scope` 搭配 `PlayerInput`，攻击和拾取只传按下边沿。失焦或打开面板时立即 `release_controls`，清空窗口按键并传 `None`。恢复时等待主动捕获，首次点击只做捕获。
- 用 `frame()` 借阅本帧。相机使用 `render_position` 和 `rotation`，预测身体见 `world.body`，在线权威身体见 `world.authoritative_body()`。首次就绪或复活按出生朝向和 `world.inventory.selected` 初始化。地面物品借用 `world.ground_items()`，同一来源以 `ground_changed_at()` 判断变化。
- `dispatch` 使用按钮绘制时的作用域，车辆、居民和分页还要保留当时的 `frontier_source` 和原始意图。每帧通过 `take_frontier_events` 取走三路完成事件。同一路有未读回执时先消费再提交。角色或会话失效时丢弃旧界面。
- 取消或返回首页用 `disconnect`，换世界可直接 `enter`，关窗用 `request_exit`。在 `Stopping` 继续逐帧轮询，等到 `Exited` 再退出进程。若保存失败会返回 `Home`，显示 `status` 并等待玩家再次选择。

从仓库根运行 `cargo +stable test --locked --jobs 2 -p exa-native-client --lib --test host --test host_quic -- --test-threads=1`。测试使用独立的临时世界、身份、证书和 IPv4 回环随机端口，仅验证运行逻辑与网络。
