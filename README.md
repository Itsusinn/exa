# exa — Godot + Rust

Windows 桌面第一人称多人方块游戏。探索六类生态、洞穴、村庄与城堡，采集方块、建造、战斗，也可以在沙盒里搭建工业回路。Godot 负责画面和交互，单人和多人共用 Rust 权威服务端。

[从源码运行](#从源码运行) · [操作](#操作) · [联机开服](#联机开服) · [存档与备份](#存档与备份) · [验证](#验证) · [架构与验收进度](PLAN.md)

## 快速开始

完整解压 [Windows 发布包](https://github.com/Itsusinn/exa/releases)，将 `exa.exe`、`exa.pck` 和 `exa_godot.dll` 放在一起，运行 `exa.exe`。单人游戏自带服务端，无需安装 Godot 或 .NET。早期 `v0.1.0` 发布包沿用改名前的文件名。

| 单人世界 | 默认存档 | 可用指令 |
| --- | --- | --- |
| 沙盒 | `save/world3d.bin` | `/help`、`/spawn`、`/tp`、`/fly`、`/industry` |
| 生存 | `save/survival/world3d.bin` | `/help`、`/spawn` |

首次进入创建世界，之后读取存档中的模式。沙盒死亡后自动复活并保留背包。生存模式下角色永久死亡，世界继续保留。新世界从第 1 天 08:00 开始，30 个模拟步推进一秒。打开菜单或背包时世界继续运行，最后一人离线后时间、NPC 和工业暂停，重连时继续。尚无饥饿、合成或游泳。

## 从源码运行

在仓库根目录使用 PowerShell。准备 [Rust stable](rust-toolchain.toml)、`just` 和 Godot **4.7.2**，将下方示例路径换成本机可执行文件路径。nightly 只用于 Cargo 脚本，游戏使用 stable。

```powershell
rustup toolchain install nightly --profile minimal --component rustfmt --component clippy
$env:GODOT_BIN = 'C:\Tools\Godot\Godot.exe'
just client
```

`just client` 构建并安装扩展后打开主菜单。`just dev` 同时启动独立服和自动连接的客户端，关闭客户端时保存并停服。也可在两个终端分别运行 `just server` 和 `just client`。`just demo` 仅供离线漫游。

直接进入生存世界可用 `cargo +nightly -Zscript scripts/godot.rs run --singleplayer --survival`。直接运行 Godot 或导出程序时，游戏参数放在 `--` 后，例如 `.\exa.exe -- --singleplayer`。

## 操作

| 按键 | 动作 |
| --- | --- |
| 鼠标、WASD / 方向键、Space | 转向、移动、跳跃 |
| 左键 / 右键 | 破坏方块或拆除空设备并收回 / 放置当前快捷栏物品 |
| F / G / E | 近战 / 拾取 / 打开箱子或设备面板 |
| Tab | 打开或关闭背包和聊天栏，点「行动记录」切换日志 |
| 1–9 / 滚轮 | 选择快捷栏槽位 |
| 物品栏左键或拖动 | 移动、合并或整组交换 |
| 物品栏右键 | 取半组或放入单个 |
| Shift + 点击 | 快速转移或存取 |
| R / P / B / J | 切换设备朝向 / 两点铺管 / 罐塔规格 / 蒸馏设计器 |
| `/`、Enter、Esc | 输入指令、发送消息、取消选择或返回菜单 |

### 生存角色与遗物

生存角色死亡后，界面会显示死亡时间和坐标。可选择「返回主菜单」或「创建下一代角色」。退出后重连仍需确认，不会复活旧角色。新一代从出生区出发，保留原世界的地形、箱子、设备、敌人状态和日历。同一玩家 UUID 的世代从 1 开始，昵称变化不影响世代。沙盒沿用原复活规则。

背包和快捷栏中的物品会在死亡地点留下**公共遗物包**。任何玩家都能靠近到 2 米内，视线无遮挡时按 G 收取。遗物包优先于散落物，能装多少取多少，余下的留在原地。物品实例和耐久保持不变。空背包不会生成包，取空后包消失。水中遗物包在水面显示，交互仍按实际位置计算。

每代新建的生存角色在快捷栏第 1 格获得一把撬棍。选中后按 F，命中敌人消耗 1 点耐久。初始耐久 60，耗尽后撬棍损坏并移除，仍可徒手攻击。挥空、破坏方块和攻击冷却期间不消耗耐久。旧存档升级和同一角色重连不会补发。撬棍沿用徒手伤害，暂时没有修理和制作途径。

按 Tab 查看随身重量与体积。右侧详情默认显示当前快捷栏物品，悬停可查看整组数值和工具耐久，选中后固定显示该物品，按 Esc 取消选择。分类按钮仅高亮匹配物品，所有槽位仍可操作。统计包括背包和快捷栏，箱内物品不计入。数值用于展示，不影响移动或拾取。

背包 27 格，快捷栏 9 格。方块交互距离 4.5 米，箱子打开距离 3.5 米。背包满时无法收取方块，非空箱子和设备须先清空。水和世界底层不可破坏。

按 `/` 输入指令，按 Enter 执行。`/spawn` 返回出生区。沙盒中用 `/tp 28.5 20 32.5` 传送至指定坐标，`/tp ~ ~5 ~` 向上移动 5 米。`/fly` 切换飞行，Space 上升、Shift 下降、Ctrl 三倍加速，松键悬停。飞行保留碰撞，复活或重连后关闭。

## 联机开服

独立服默认只监听 `127.0.0.1:9876`，最多 16 人。以下示例在局域网开一个独立的生存世界。源码环境可将最后一行换成 `just server`。

```powershell
$env:EXA_BIND = '0.0.0.0:9876'
$env:EXA_GAME_MODE = 'survival'
$env:EXA_SAVE_PATH = 'save/lan/world3d.bin'
.\exa-server.exe
```

1. 服务端每次启动都会生成新的 TLS 证书，默认写入 `save/server.cert.der`。将本次证书交给玩家，重启后需更新。
2. 玩家进入「多人游戏」，填写主机实际 IP 和端口、昵称、本机证书路径。两端[协议版本](protocol/src/messages.rs)须一致，QUIC 连接会校验证书。
3. 也可运行 `.\exa.exe -- --connect --server 192.168.1.10:9876 --name Alex --cert C:\Games\exa\server.cert.der`，按实际地址和路径替换。服务端按 Ctrl+C 保存并退出。

`EXA_GAME_MODE` 只决定新建独立服的模式，默认 `sandbox`。`EXA_SAVE_PATH` 覆盖独立服及两个单人入口的默认路径，同一存档不能同时打开。`EXA_CERT_PATH` 指定独立服证书输出位置。环境变量优先读取 `EXA_*`，兼容旧 `CDDA_*`。

## 存档与备份

- **备份世界**　每 30 秒及断线时请求保存，正常退出会等待写盘。停服后一起复制 `world3d.bin` 和同目录的 `world3d.chunks/`、`world3d.players/`、`world3d.entities/`、`world3d.industry/`。恢复时使用同一套文件，区块目录须包含区域文件。
- **升级旧档**　旧版 `DNG3D001` 世界先完整校验并备份清单与已有归档目录（`.vN.bak*`），下次成功保存时升级。版本 1–15 按沙盒迁移，版本 16 起由存档决定模式。回退须恢复整套旧备份。缺失或损坏的归档会阻止加载。二维 `save/world.bin` 不自动迁移或覆盖。当前[世界版本](server/src/voxel/regions.rs)见 `WORLD_VERSION`。
- **物品兼容**　协议 25 的服务端在登录时下发[物品定义](server/assets/items/README.md)。世界 v19 的生存清单同时保存角色世代、死亡时间和遗物包。升级 v16–18 的生存存档时老角色归为第一代，保留原背包与已记录的工具 UUID 和耐久。v1–16 的已知旧名按表转换，未知名称保留原文，可转移但不能放置。升级前请确认磁盘能容纳完整备份。
- **保留角色**　换电脑时复制 `%APPDATA%\exa\client.uuid`，也可用 `EXA_IDENTITY_PATH` 指定。改昵称不换角色，同一 UUID 不能同时登录。仅有旧 `Dungeon3D\client.uuid` 时继续使用。UUID 不提供账号认证。
- **设置与设计**　`settings.cfg` 和 `column-design.json` 位于 `%APPDATA%\Godot\app_userdata\exa\`。新文件不存在时沿用旧 `Dungeon 3D` 目录中的对应文件。

## 工业设备、相平衡与换热

在沙盒输入 `/industry kit` 领取测试设备，背包空间不足时整份拒绝。按 Tab 打开背包，将设备移到快捷栏。持罐按 B 选直径 2–6 格、高度 3–12 格，建成后规格固定。

**搭建水回路**

1. 放置两个同高常压罐，在相对的 X 轴接口间布置泵和阀门。按 R 调整轴向，黄色箭头表示泵送方向。
2. 持管按 P，依次右键两个可见的空闲接口。预览后提交，每次最多新铺 32 段，起点保留范围 32 米，终点交互距离 4.5 米。按 P 或 Esc 取消。
3. 按 E 查看源罐 ID，近处瞄准它输入 `/industry fill 1 3000 293.15`，注入 3000 升、293.15 K 的水。将示例中的 `1` 换成实际 ID。打开阀门、启动泵，观察流量与两罐液位。`/industry drain 1` 排空指定罐。

**换热与蒸馏**

- 空密闭罐或再沸器可用 `/industry charge 1 1500 1500 330` 装入正丁烷和正戊烷（mol、mol、K）。`/industry heat 1 100000` 输入热量（J），负值冷却。注排、热量和泵功分别记账。
- 双流换热器只交换热量。再沸器、冷凝器各需独立的供水罐、泵阀和回水罐。按 E 逐台启用同组单元，泵阀另控。冷凝可能不完全，三通仅支持单入口双出口液体分流。停用单元或物性超出范围时整组暂停并保留库存。
- 按 J 计算、保存或导入二元稳态设计，持塔按 B 确认规格。设计支持 2–12 块理想板。建塔只校验结构参数，两种塔均可检查接管，含塔管组仍暂停，尚不支持连续蒸馏。

## 昼夜、天气与世界音频

Forward+ 默认随世界日历改变日月、阴影、云层和环境反射。每六个游戏小时有一轮晴雨变化。附近已知地表的雪和冰覆盖达到 18% 时改为降雪。近处屋顶和树冠遮挡降水，雨停后湿润逐渐消退。天气只影响表现，不积雪、不改变移动和物料。演示和首次时钟同步前固定在 08:00。

设置中的世界音量和静音只控制风、水流、树冠、雨、鸟鸣及本人脚步，失焦时停止播放。启动前设置 `EXA_V7=0` 并重启可恢复 V6 静态日光、静态云和无世界音频，移除变量后重启恢复默认。

近处水面按不透明河床的视线深度改变透光率，波纹只改变法线。侧壁保持不透明，远处渐变回粗网格水色。没有水下视效、动态流体或游泳。

透明水面使用天空反射和太阳高光，没有精确的岸边倒影。工业金属保留 [Godot 屏幕空间反射](https://docs.godotengine.org/en/stable/tutorials/3d/environment_and_post_processing.html#screen-space-reflections-ssr)，只能反映屏幕内可见的不透明几何，屏外物体和透明水面不会出现在 SSR 中。

## 验证

**V7 实景对照**　在仓库根目录执行 `just build` 后，使用安装 .NET SDK 8 的 Godot 4.7.2。以下 PowerShell 命令使用独立设置。图形测试需要 Windows 桌面，Dummy 只检查混音信号。

```powershell
$env:PATH="C:\Apps\dotnet;$env:PATH"
New-Item -Force -ItemType Directory target/v7e
$env:EXA_SETTINGS_PATH="$PWD\target\v7e\settings.cfg"
godot --headless --path godot --import
godot --headless --path godot --script res://tests/weather_driver.gd
godot --headless --audio-driver Dummy --path godot --script res://tests/world_audio.gd -- --wav
godot --path godot --script res://tests/sky_cycle.gd
godot --path godot --script res://tests/weather_surface.gd
foreach ($mode in 1,0) {
    $env:EXA_V7="$mode"
    godot --path godot --audio-driver Dummy --disable-vsync --script res://tests/review_v7.gd
}
Remove-Item Env:EXA_V7, Env:EXA_SETTINGS_PATH
```

`target/v7e/` 保留两档截图、测试混音 `mix.wav` 和实景河岸总线录音 `river.wav`。实景脚本先等正常时钟同步，再暂停主场景处理，以指定秒数驱动画面。08:00 晴、11:36 降水、13:06 消退。切换时间不修改服务器。联机对照运行 `just godot-multiplayer`。

运行 `just` 查看全部命令。大型 Cargo 操作串行执行并使用 `--jobs 2`，不检查 WASM。测试请使用 `target/` 下的独立存档、证书、身份文件和独立端口。

| 范围 | 命令 |
| --- | --- |
| 格式、严格 Clippy、Rust 测试、构建 | `just check`、`just test`、`just build` |
| 真实 QUIC、扩展加载、双桥接实例 | `just test-multiplayer`、`just godot-smoke`、`just godot-multiplayer` |
| 生存死亡、重开、创建下一代、取回遗物 | `just godot-survival`、`just godot-survival-graphics` |
| 箱子、编辑、指令 | `just godot-containers`、`just godot-editing`、`just godot-commands` |
| 工业回路、换热、单元运行 | `just godot-industry-flow`、`just godot-industry-thermal`、`just godot-industry-units`，追加 `-graphics` 做图形检查 |
| 画面、2 公里远景、短程流送 | `just godot-visuals`、`just godot-distant`、`just godot-streaming-perf` |

在 Windows 图形桌面依次执行以下命令。先运行 `just test` 或 `just godot-ecology` 生成生态点文件。

```powershell
just godot-smoke
godot --path godot --script res://tests/water.gd
just godot-lighting
godot --path godot --script res://tests/river.gd
godot --path godot --script res://tests/vegetation.gd
godot --path godot --script res://tests/vegetation_shader.gd
godot --path godot --script res://tests/vegetation_world.gd
godot --path godot --script res://tests/surface_v4.gd
godot --path godot --script res://tests/vegetation_world.gd -- --v4
```

**V6 角色、持物与动作** 默认开启。启动前设置 `$env:EXA_V6='0'` 可恢复 V5 角色和统一掉落箱，移除手部和动作粒子。用 `Remove-Item Env:EXA_V6` 后重启恢复默认。工业和地表开关独立。1–9 或滚轮切换持物，左键采掘、右键放置、G 拾取、F 挥击。手势表示操作意图，命中看战斗记录。短时内背包和地形变化相符才显示编辑碎屑，拾取还需本人的拾取记录和掉落消失。快速重叠或延迟过长可能没有粒子。

在仓库根目录运行 `just build` 后，用 PowerShell 复现。Godot .NET 编辑器若提示缺 SDK，先将安装了 SDK 8 的目录放到 PATH 首位。

```powershell
godot --headless --path godot --editor --import --quit
foreach ($test in 'actor_visual','item_visual_v6','first_person_view','action_effects','wiring_v6') {
    godot --headless --path godot --script "res://tests/$test.gd"
}
foreach ($mode in '0','1') {
    $env:EXA_V6=$mode
    godot --path godot --resolution 1280x800 --disable-vsync --script res://tests/review_v6.gd
}
Remove-Item Env:EXA_V6
just godot-survival-graphics
just godot-industry-graphics
just godot-industry-route-graphics
```

`target/v6e/` 保存两档的采掘、掉落、拾取和同机位对照图。前三组用隔离单人服，`pair` 及后续用冻结的实景和合成角色、物品、姿态与贴墙平面。控制台三行计时依次为视口 GPU、渲染 CPU、帧间隔（毫秒，p50 / p95）。生存和工业专项的截图目录见各自输出。

**V5 工业设备** 默认开启。设置 `$env:EXA_V5='0'` 后重新启动可回退工业模型、材质、仪表和检查面板，`Remove-Item Env:EXA_V5` 后重启恢复默认。地表开关独立。近看设备编号，罐体液量表示液体体积占可用容量的比例，绝压条按读数自动调整显示范围。两者均不提供实测液面高度或额定压力。仪表显示距离 14 米，带 1 米滞回。

按 E 查看设备。滚动或用 Tab 聚焦控件，在下方展开设备明细。泵阀设置与实际流量分列，等待服务端确认后再操作。热控版本变化时保留草稿，可用“读取当前设置”重新载入。缺测和暂停时不沿用旧读数，规划塔只展示设计与接管信息。

在仓库根目录运行以下对照。每个脚本独立启动，图集、仪表近景和两种窗口的面板截图写入 `target/v5e/`。图集使用固定测试读数，日志依次输出视口 GPU、渲染 CPU、帧间隔 p50 / p95。纹理加载计时每档重复五次。

```powershell
foreach ($version in 4,5) {
    if ($version -eq 4) { $env:EXA_V5='0' } else { Remove-Item Env:EXA_V5 }
    foreach ($test in 'models_v5','materials_v5','instruments') {
        godot --headless --path godot --script "res://tests/industry_$test.gd"
    }
    1..5 | ForEach-Object { godot --headless --path godot --script res://tests/industry_texture_cost.gd }
    godot --path godot --script res://tests/industry_dashboard_v5.gd
    godot --path godot --script res://tests/industry_models.gd -- --gallery --profile
}
foreach ($test in 'industry-models','industry','industry-flow','industry-thermal','industry-units','industry-route','industry-design','distillation','column','column-loop') {
    just "godot-$test-graphics"
}
```

**V4 近景地表与树冠** 默认开启。草土分层、岸边湿痕、苔石过渡、外棱和接触阴影只影响显示。湿痕来自同高度四邻的水，冰不提供湿痕。设置 `$env:EXA_V4='0'` 后启动可回到 V3 外观，`Remove-Item Env:EXA_V4` 恢复默认。运行中用 `scene.set_v4_enabled(false)` 和 `scene.set_v4_enabled(true)` 切换。两档共用带邻接标记的网格，植被总开关独立。

`surface_v4.gd` 在固定光照下检查各项像素差异与回退，截图目录见 `SURFACE_V4_OUTPUT`。真实世界对照使用最后一条命令，保持植被开启。日志中的 `V4_OUTPUT` 指向同机位的 `*-V3.png`、`*-V4.png` 和林下折返序列。`V4_TIMES` 依次记录视口 GPU、渲染 CPU 和帧间隔的 p50 / p95（毫秒）。测试停下地形上传后采样，不覆盖持续流送。相关回归运行 `just godot-surface-details`、`just godot-weathering`、`just godot-ecology`，再设 `$env:EXA_HORIZON_QUICK='1'` 运行 `just godot-distant`，结束后 `Remove-Item Env:EXA_HORIZON_QUICK`。

近景植被默认开启。设置 `$env:EXA_VEGETATION='0'` 后启动可关闭树冠细节和地表装饰，恢复默认用 `Remove-Item Env:EXA_VEGETATION`。装饰不参与碰撞、采集或存档。三个植被专项依次检查开关与缓存、风动与距离渐隐、真实单人世界的六类生态与河岸。最后一项追加 `-- --tank-only` 可单测跨段储罐建拆、采掘和重连。控制台的 `V3_OUTPUT` 指向 `target/vegetation-*/`，其中 `*-V2.png` 关闭植被，`*-V3.png` 开启。计时见 `V3_TIMES`。

默认截图位于 `target/{water,lighting,river}-review/`。水面专项检查浅滩、侧壁与天空反射，光照专项对照静态云层、阴影和设备高光。河道专项固定同一批区块与 HUD，比较 `*-v1.png` 和 `*-v2.png`，并将计时写入 `metrics.json`。V1 对照恢复旧材质与日光，仍沿用拆分后的网格。单独设置 `EXA_WATER=0` 只关闭新水面。

图形检查需要实际 GPU 会话。执行 `just godot-containers` 生成出生点数据后，可运行 `& $env:GODOT_BIN --path godot --script res://tests/containers.gd`。保持窗口在前台且无遮挡，测试会切换 1280×720 和 800×500，检查拖放、详情和聊天焦点，将 HUD、背包、箱子及日志截图保存到输出的 `CONTAINER_CAPTURE_DIR`。宽屏截图包含窗口两侧的黑边。

远景检查可用 `EXA_VISUAL_PATH` 指定截图目录。完整远景验收需取消 `EXA_HORIZON_QUICK`，设为 `1` 只检查近区和保护圈。实机键鼠、DPI 和双窗口验收进度见 [PLAN.md](PLAN.md)。

## 导出与编辑器

- **Windows 导出**　安装 Godot 4.7.2 标准版 x86_64 模板至 `%APPDATA%\Godot\export_templates\4.7.2.stable\`。关闭占用 DLL 的编辑器和游戏，运行 `just export-debug` 或 `just export-release`。产物在 `target/export-debug/` 或 `target/export-release/`，不要混用两种 DLL。
- **发布**　[Windows 发布工作流](.github/workflows/release.yml) 仅手动触发。选择分支、填写指向构建提交的标签，默认直接发布 ZIP 和 `SHA256SUMS.txt`。勾选 `draft` 可保留为草稿，已有 Release 不覆盖。
- **编辑器**　`just editor` 打开正式项目。可选 MCP 需要 Godot 4.7.2 .NET、.NET SDK 8 和 `godot-cli@0.33.0`。先 `just build`，再 `just godot-mcp`。操作前查询 `editor | select projectPath, editedScene` 确认指向本仓库 `godot/`。导出包不含 MCP 插件或 .NET 配置。

## 资源与参考

历史版本的参数表、存档布局和图形测试细节见 [R1-A 完整说明](https://github.com/Itsusinn/exa/blob/0d52dae735977d994f4d7b26c5d1539a49a37fa2/README.md)。

[结构模板](server/assets/structures/README.md) · [工业模型](art/industry/README.md) · [热物性数据与数值限制](server/assets/thermo/README.md) · [IChemE 许可](server/assets/thermo/LICENSE-IChemE) · [Poly Haven 纹理许可](godot/materials/textures/LICENSE.md) · [素材来源与校验值](godot/materials/textures/sources.json)
