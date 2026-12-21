# exa 原生客户端运行核心

目前只提供 Rust 库。玩家仍可按[主说明](../README.md)启动 Godot 对照版。原生窗口、wgpu 绘制、声音和各领域面板尚待接入，本步没有可执行文件。

## 窗口接入

从 `Startup::from_process()` 读取启动参数，再用 `Controller::open(&start, mode)` 得到控制器和设置文件。默认首页不启动服务器。菜单选择世界或重连调用 `start`，单人和多人首次进入前需在菜单及背景完成两次绘制时各调用一次 `menu_presented`。离线漫游直接使用 `--yaw`，在线就绪后采用服务器给出的朝向。更改视野或灵敏度后调用 `apply_settings`，确认保存时再调用设置文件的 `save`。读取、连接和保存失败要向玩家展示原因。

- 按顺序调用 `focus`、`event` 和 `set_ui`。即使界面已消费按键，也传入释放事件。每次先处理返回的 `Effects` 再分发下一事件。窗口按请求号执行 `Cursor` 并用 `capture_result` 回报，丢失捕获调用 `release`。回放使用 `input::Mode::Virtual`，`--capture` 强制虚拟模式，两者都不请求桌面光标。
- 左击画面开始控制，第二次左击采掘，右击放置。切换窗口或打开菜单后需重新点击。每显示帧仅调用一次 `Controller::tick`，传入秒数。控制器把按键、即时朝向和 F/G 边沿交给内部 `Host`。用 `camera()` 取得插值眼位、弧度朝向和角度制视野。
- 采掘、放置和快捷格选择直接交给会话。其余操作见 `Effects::intent`，先处理 `cancel_route`，按当时的作用域和视角交给对应模块。确认面板实际打开后才同步 `Ui`。例如聊天框收到 `SubmitChat` 时用 `dispatch(intent.scope, Command::Chat(text))` 提交草稿，死亡页用显示时的作用域提交 `Command::NewCharacter`。提交结果仅表示本地处理情况，后续权威快照、回执和错误才是操作结果。这里尚未实现面板、截图或操作系统窗口。

## 会话与关停

控制器中的 `Host` 沿用现有 UUID 路径规则。隔离测试可在首次菜单绘制前指定身份路径。单人通过回环 TLS QUIC 登录，已有存档的模式优先。离线漫游只演示移动与碰撞。

- 控制器用采样当时的 `Frame.scope` 搭配 `PlayerInput`，攻击和拾取只传按下边沿。失焦或打开面板时立即清空按键和未进入固定步的动作，保持中性输入。
- 用 `frame()` 借阅本帧。相机使用 `render_position` 和 `rotation`，预测身体见 `world.body`，在线权威身体见 `world.authoritative_body()`。首次就绪或复活按出生朝向和 `world.inventory.selected` 初始化。地面物品借用 `world.ground_items()`，同一来源以 `ground_changed_at()` 判断变化。
- `dispatch` 使用按钮绘制时的作用域，车辆、居民和分页还要保留当时的 `frontier_source` 和原始意图。每帧通过 `take_frontier_events` 取走三路完成事件。同一路有未读回执时先消费再提交。角色或会话失效时丢弃旧界面。
- 取消或返回首页用 `disconnect`，换世界可直接 `start`，关窗用 `request_exit`。在 `Stopping` 继续逐帧轮询，等到 `Exited` 再退出进程。若保存失败会返回 `Home`，显示 `status` 并等待玩家再次选择。

从仓库根运行 `cargo +stable test --locked --jobs 2 -p exa-native-client --all-features -- --test-threads=1`。测试使用独立的临时世界、身份、证书和 IPv4 回环随机端口，仅验证运行逻辑与网络。测试中的绘制回执和鼠标事件均由用例注入，未验证实窗和 GPU。
