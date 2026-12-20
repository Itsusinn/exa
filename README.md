# exa — Rust + wgpu

Windows 与 Linux 桌面第一人称多人方块游戏。探索六类生态、洞穴、村庄、城堡与小镇，采集方块、建造、战斗。在生存模式中可制作设备，用木料或煤矿石发电，接线驱动泵、取水机和净水器，批量领取随身饮用水。沙盒提供测试动力和工业指令。客户端使用 winit、wgpu 和 egui，单人和多人共用 Rust 权威服务端。

[从源码运行](#从源码运行) · [操作](#操作) · [生存供电与双罐净水](#生存供电与双罐净水) · [沙盒工业](#沙盒工业) · [联机开服](#联机开服) · [存档与备份](#存档与备份) · [验证](#验证) · [架构与验收进度](PLAN.md)

## 快速开始

完整解压[原生 Windows 包](docs/r10/windows.md)，在可写目录运行 `exa.exe`。需要 Windows x86-64、支持 Vulkan 的显卡驱动和中文字体。单人游戏自带服务端，联机开服使用 `exa-server.exe`。

本分支已切换入口，Windows 实机与独立包验收仍在进行。切换前请备份存档、身份、设置与设计文件。[历史发布包](https://github.com/Itsusinn/exa/releases)可能仍使用 Godot，请保留原包配套的 PCK 和 DLL，分目录解压。

| 单人世界 | 默认存档 | 可用指令 |
| --- | --- | --- |
| 沙盒 | `save/world3d.bin` | `/help`、`/spawn`、`/tp`、`/fly`、`/industry` |
| 生存 | `save/survival/world3d.bin` | `/help`、`/spawn` |

首次进入创建世界，之后读取存档中的模式。沙盒死亡后自动复活并保留背包。生存模式下角色永久死亡，世界继续保留。新世界从第 1 天 08:00 开始，30 个模拟步推进一秒。打开菜单或背包时世界继续运行，最后一人离线后时间、NPC 和工业暂停，重连时继续。生存模式须补充食物和水，尚无游泳。仅在生存模式下，可按 Tab 打开背包，再按 C 进入[随身制作](#随身制作与职业)。

## 从源码运行

在 Windows 上安装 Rust stable、MSVC C++ 构建工具、Windows SDK 和 `just`。在仓库根目录打开 PowerShell。游戏使用 stable，开发联机和打包脚本另需 nightly。

在 Linux 上安装 Rust stable、just、C/C++ 构建工具、pkg-config 和 ALSA 开发包。运行客户端需要 X11 或 XWayland、Vulkan 驱动、fontconfig（含 `fc-match`）和简体中文字体（如 Noto Sans CJK SC）。在仓库根目录运行 `just build` 生成 `exa` 和 `exa-server`，或安装 nightly 后运行 `just dev` 自动开服联机。Linux 剪贴板目前仅在游戏内共享。

Windows x64 MSVC 构建通过 [Cargo 配置](.cargo/config.toml) 使用 Rust 工具链自带的 `rust-lld`。仍需安装 Visual Studio C++ 构建工具和 Windows SDK。排查链接问题时，可在当前 PowerShell 会话设置 `$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER = 'link.exe'` 切回 MSVC，验证后用 `Remove-Item Env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER` 恢复项目默认值。

开发和测试默认只为工作区成员启用增量编译。如果本机 Cargo 配置用 `build.incremental = false` 强制关闭，可运行 `cargo exa-dev build --workspace --jobs 2` 或 `cargo exa-dev test -p exa-server --lib --jobs 2`。这个别名只在本次调用中强制开启增量编译。当前全部本地依赖均为工作区成员，来自 crates.io 的依赖仍使用常规缓存。若以后引入工作区外的路径依赖，别名也会为它们开启增量编译。发布构建沿用普通 `cargo build --release --jobs 2`。

```powershell
just client
```

| 命令 | 用途 |
| --- | --- |
| `just client` | 构建并运行 [exa-desktop](native-desktop/README.md) 的 `exa`，打开中文首页 |
| `just demo` | 离线漫游 |
| `just build` | 依次构建原生客户端与独立服，输出在 Cargo 目标目录的 `debug/` |
| `just server` | 仅启动独立 Rust 服务端 |
| `just dev` | 构建、启动独立服并使用当前证书自动连接，退出客户端后保存停服 |
| `just export-debug`、`just export-release` | 在 Windows 的 `target/native-package/` 的独立时间戳目录生成 ZIP、摘要与回执 |

首次使用脚本前运行 `rustup toolchain install nightly --profile minimal --component rustfmt --component clippy`。打包使用离线构建，先执行 `cargo +stable fetch --locked`。直接进入生存世界可用 `cargo +stable run --locked --jobs 2 -p exa-desktop --features desktop --bin exa -- --singleplayer --survival`。解压后直接运行 `.\exa.exe --singleplayer --survival`，用 `.\exa.exe --version` 可在不开窗的情况下检查程序版本。

## 操作

主菜单的河谷场景独立展示，不会启动单人服或加载存档。用方向键或 Tab 选择菜单项，Enter 确认，Esc 返回。游戏中按 Esc 打开菜单时，世界仍在运行。

进入世界后鼠标默认自由。左键点击游戏画面开始控制视角，这次点击不会破坏方块。打开菜单、背包或切换窗口会释放鼠标，返回游戏后再次左键点击画面即可继续。

在「设置 → 界面缩放」选择自动、100%、110% 或 125%。自动档在小窗口里将界面最多放大到 125%，大窗口沿用原始比例。缩放随本机设置保存，不改变视野或鼠标转向灵敏度。视野、灵敏度和世界音量也可直接输入数值，按 Enter 确认。

「设置 → 界面反馈」可分别关闭动效和界面音效。菜单、物品槽和交互提示短暂淡入，受伤时屏幕两侧短暂泛红，低血量时保持淡红。关闭动效后仍显示生命读数和文字警告。界面音效独立于世界静音，失焦时停止。

快捷栏用黄铜色标记当前数字键。切换时短暂显示物品名，工具耐久剩余 20% 或更少时持续显示红色读数。准星中心圆点用于瞄准，出现交互提示时展开，无法建造时显示红叉。左下角显示生命值，受到伤害时短暂提醒，生命值不高于 30 时持续警告。生存模式同时突出最多两条警告。能致死的扣血倒计时、流血和生命垂危优先。打开背包、箱子、行动记录或设备面板时，屏幕上方仍显示生命值和警告。按 Tab 后按 B 可查看六处伤势、食水、体温、庇护、疲劳和近战间隔。

| 按键 | 动作 |
| --- | --- |
| 鼠标、WASD / 方向键、Space | 转向、移动、跳跃 |
| 左键 / 右键 | 破坏方块或拆除空设备并收回 / 放置当前快捷栏物品 |
| F / G / E | 近战 / 拾取 / 打开箱子或设备面板，生存中可在对应设备装燃料、启停或领取饮用水 |
| U / H / K（仅生存） | 使用当前快捷栏食水 / 瞄准近处水面直饮或草地、树叶采果 / 在出生区领取应急食水和绷带 |
| Tab 后按 B（仅生存） | 在背包和身体页间切换，方向键选择部位，Enter 包扎或取消 |
| Tab 后按 C（仅生存） | 在背包和制作页间切换，可制作、拆解、修理或查看职业与技能 |
| Z（仅生存） | 原地短休，再按一次结束 |
| V（仅生存） | 控制视角时打开车辆、居民与委托追踪面板。V 或 Esc 返回，左键重新控制视角 |
| Tab | 打开或关闭背包，点「行动记录与聊天」查看日志并输入消息，点「返回背包」切回 |
| 1–9 / 滚轮 | 选择快捷栏槽位 |
| 物品栏左键或拖动 | 移动、合并或整组交换 |
| 物品栏右键 | 取半组或放入单个 |
| Shift + 点击 | 快速转移或存取 |
| 背包或箱子中的方向键、Enter、空格 | 方向键从当前快捷格开始选择，Enter 对应左键，空格对应右键，Shift + Enter 快速转移 |
| R / P / B / J | 切换设备朝向 / 两点铺管 / 罐塔规格 / 蒸馏设计器 |
| PgUp / PgDn | 在设置、行动记录、设备检查或蒸馏设计器中翻页，查看记录时保留聊天草稿 |
| F6 / Shift + F6 | 在建造规格和蒸馏设计器中切换到下一项 / 上一项，Tab 仍切到背包 |
| 设备检查中的 Tab / Shift + Tab | 前后切换控件。阀门的勾号标记已生效的开度，金框标记焦点 |
| `/`、Enter、Esc | 输入指令、发送消息、取消选择或返回菜单 |

### 车辆与居民

从零制作一辆脚踏车，先采集 3 块原木、2 块石块和 7 块铁矿石。用原木制出 12 块木板，再制作石锤、车架、两根轮轴和驾驶座。装好后即可脚踏行驶，剩余 2 块木板。动力机和货箱可后装。

在生存模式下，随身携带车架，左键进入视角控制，瞄准附近留有足够空间的平地，按 V 核对放置坐标和背包来源格，选择「放置车架」。对已有车辆，靠近并瞄准后按 V 选择「检查车辆」。面板显示车辆编号、车辆版本和背包版本。序号从 1 起算，背包前 9 格是快捷栏。等待服务端回执后再进行下一步，目标或物品有变化时请重新核对。

- **装配与维护**　选择注明来源格的按钮，装上前后轴、车座、动力机和货箱。受损部件先用对应材料维修，完好的部件可拆回背包。加燃料每次消耗一件木板、原木或煤矿石。拆动力机前须用完燃料，或再次确认丢弃全部余量。拆空后可收回车架。
- **货箱**　选择货箱格，再从指定背包格存入，或取回背包自动归位。可转移一件或整叠。拆货箱前须清空。
- **驾驶**　装好车座和前后轴后，先「检查车辆」，等服务器确认后再选「上车」。按 Esc 返回并左键恢复控制，W / S 前进或倒车，A / D 转向。松键停稳后按 V 选择「下车」。等待座位确认时暂停移动输入。

瞄准附近居民按 V，选择「与居民交谈」。面板列出可用交易、求援所需物资和报酬，可接受委托并在备齐物资后回来交付。无需瞄准居民也能按 V 查看本人正在追踪的委托、坐标和剩余时间。选择「刷新首页」或「下一页」获取对应页面。交易、交付和上下车均以服务端回执为准。

### 随身制作与职业

在生存世界按 Tab，点击「制作」或按 C。选中配方后，右侧显示随身材料的已有量和需求量、工具磨损、产物、耗时与技能要求。滚轮可分别滚动列表和详情。F6 / Shift + F6 切换控件，PgUp / PgDn 翻动当前列表或详情。

- **制作**　徒手采集树干和石块。按手里的原木、白桦原木或松木选择对应木板配方，再用木板和石块制作石刀、石锤。用石刀和布料做绷带，用石锤加工家具。备齐 2 块木板和 3 份废金属，还能用石锤制作撬棍。仍可徒手采掘。
- **拆解**　先把储物家具清空，左键破坏并收回背包。选中随身目标格，每次拆一件。按家具种类回收木板、布料或废金属。
- **修理**　准备石锤和废金属，选择撬棍小修（+8 耐久）或常修（+24 耐久，机械 1 级解锁）。按所在格、耐久和编号区分同名工具。修理不能超出耐久上限。

点「准备」核对操作，再点「开始」。只使用快捷栏和背包中的物品，附近箱子不会供料。完成时才消耗材料、磨损工具并获得经验。移动、离地、攻击或受伤会打断行动。按 Tab 或 Esc 收起界面后仍会继续，左上角显示倒计时和结果。要取消，按 Tab 再按 C，点「取消行动」。失焦或离开制作页会撤销尚未提交的确认。

「职业与技能」显示本代木工、急救和机械的等级与经验。可先练习再选职业。木匠、医护员和机械师各给对应技能增加初始经验，不发装备。确认后本代不能更换。技能提升会缩短耗时并解锁进阶配方，继任者重新选择和练习。

### 生存食水

每代新角色的快捷栏第 2、3 格各有两份口粮和饮用水。按数字键选中后按 **U**，或按 Tab 打开背包，点选随身物品后按「食用一份」或「饮用一份」。口粮恢复 45% 饱食，野果恢复 15% 饱食，饮用水恢复 50% 水分。满值时不会消耗物品，原有野外补给与补给品保持原用途。重连和旧角色升级不会补发。

- **出生区**　可用 `/spawn` 返回，在出生中心 12 米内按 K 领取口粮和饮用水各一份、绷带两件。每个 UUID 独立计算，间隔 30 个世界分钟，换代或重开不会刷新。背包装不下整份时可以腾出空间再领。
- **野外**　瞄准 3 米内没有遮挡的水面按 H 补满水分。瞄准草方块或树叶按 H 采一份野果，不破坏地形。每人间隔 5 分钟，每片 8×8 米区域供所有人共享，10 分钟后再生。拆放方块不重置计时。
- **出发前备水**　按 Tab 再按 C 制作设备，照[双罐净水图](#生存供电与双罐净水)建站。对准净水器按 E 整批领取饮用水，每格最多 64 份。H 直饮不装瓶，K 应急补给仍可单独领取。
- **警告**　打开菜单或背包时继续消耗，个人离线或死亡后停止。持续移动约 20 分钟出现口渴、33 分钟出现饥饿，约 50 和 83 分钟分别耗尽。任一项归零后有 60 秒补救时间，之后每 5 秒扣 2 HP，直至两项都恢复到零以上。两项同时为零只扣一次，致死时记为脱水。

### 疲劳与短休

左下角显示疲劳值。持续走动约 30 分钟会达到 60%，跳跃、挖到方块和近战命中会加快积累。疲劳达到 60% 和 90% 时，近战间隔从 0.4 秒依次增加到 0.6 秒和 0.8 秒。达到上限仍能移动、跳跃和战斗。

落地站稳后按 **Z**，短休最多 3 分钟。30 秒减轻 18 个百分点，60 秒减轻 36 个百分点，从满疲劳到清零约需 167 秒。没有流血和头躯干伤、体温正常、饱食和水分都高于 60% 时，每累计休息 5 秒恢复 1 HP，并让每处损伤减少 4 点。满血也能恢复伤势。饥饿或口渴会暂停回血，仍能消除疲劳。短休期间食水照常消耗，敌人仍会靠近和攻击，先找安全位置。

移动、跳跃、攻击、采掘、放置、受伤、传回出生点或再按 **Z** 都会结束短休。聊天、打开背包或菜单不会暂停计时，也不会跳过夜晚。离线或死亡后身体停止结算。重连保留疲劳和已累计的回血时间，需要重新按 Z 开始短休。下一代从零疲劳开始，领取和采果冷却照旧。

### 体温与庇护

仅生存角色需要保暖。每代从 **36.80°C** 开始，左下角箭头显示最近一秒的变化。脚边有雪冰，或脚下高度达到 65 格时，露天会持续降温，夜间（19:00 至次日 06:00）更快。持续移动能减缓降温。没有雪冰的普通低地，白天会回暖，夜间露天静止最低降到 35.50°C。画面中的雨雪、远景和 `EXA_V7` 开关都不影响体温。

| 体温 | 影响 |
| --- | --- |
| 35°C 至不足 36°C | 寒冷，短休回血速度减半 |
| 33°C 至不足 35°C | 失温，暂停回血，近战间隔额外增加 0.2 秒 |
| 低于 33°C | 严重失温，保留失温影响，每持续 5 秒再扣 2 HP，受伤打断短休，可能死亡 |

**先找遮顶，再补三面墙。** 树冠或单独屋顶能减轻寒区暴露，但静止时仍可能失温。用普通方块在脚下往上第 2 至 9 格搭顶，在前后左右任意三个方向的 5 格内建墙，墙要挡住头部高度。也可进入符合条件的洞穴。等左下角显示「庇护」，站着每秒回暖 0.02°C，按 **Z** 短休每秒回暖 0.05°C，最高恢复到 36.80°C。严重失温时即使短休被打断，留在庇护处仍能回暖。不需要制造物品或热源。回到 35°C 可继续累计回血，仍须满足食水条件。传回出生点保留体温，离线不补算。

### 受伤与包扎

**流血时先脱离战斗，再按 Tab → 身体。** 每代新角色的快捷栏第 9 格有两件绷带，旧角色可回出生区按 K 领取。点击流血部位后点「包扎」，也可在背包按 B 进入身体页，用方向键选择、Enter 确认。站稳 3 秒后消耗一件绷带，只止住所选部位的血。再次受击可能撕开已包扎的伤口。

包扎中点「取消包扎」或再按 Enter 可取消。移动、跳跃、攻击、采掘、放置、传回出生点、受到外伤或饥渴失温伤害、背包物品变化、断线和死亡都会中断，不扣绷带。流血仍会扣 HP，单纯失血不会打断自救。包扎和短休不能同时进行，关闭背包后世界继续运行。

敌人每次命中扣 4 HP，另使六处之一增加 16 点损伤，最高 100。损伤达到 32、64 时流血从 1 级升到 2、3 级。每级每 5 秒失去 1 HP，合计最多每秒失去 1 HP。全身 100 HP 耗尽才死亡，饥渴和失温不会造成外伤。

- **双腿**　步速最低为原来的 40%，起跳速度最低为 88%。
- **双臂**　近战间隔最多增加 10 个模拟步，叠加最高疲劳和失温时合计 40 步（约 1.33 秒）。
- **头或躯干**　短休恢复间隔延长到 10 秒，叠加寒冷时为 15 秒。先止住全部流血，再补足食水、回暖到至少 35°C 后按 Z 恢复。

### 生存角色与遗物

生存角色死亡后，只有本人能看到死因、时间、坐标及最后的食水、疲劳、体温和流血情况。重开仍会显示，继任后清除。旧档死者显示「死因未知」。同一模拟步依次结算坠出世界、脱水或饥饿、失温、失血、战斗，首次使 HP 归零的事件决定死因。坠出世界时使用遗物安置的有效坐标。可选择「返回主菜单」或「创建下一代角色」。退出后重连仍需确认，不会复活旧角色。新一代从出生区出发，保留原世界的地形、箱子、设备、敌人状态和日历。同一玩家 UUID 的世代从 1 开始，昵称变化不影响世代。沙盒沿用原复活规则。

背包和快捷栏中的物品会在死亡地点留下**公共遗物包**。任何玩家都能靠近到 2 米内，视线无遮挡时按 G 收取。遗物包优先于散落物，能装多少取多少，余下的留在原地。物品实例和耐久保持不变。空背包不会生成包，取空后包消失。水中遗物包在水面显示，交互仍按实际位置计算。

每代新建的生存角色在快捷栏第 1 格获得一把撬棍。选中后按 F，命中敌人消耗 1 点耐久。初始耐久 60，耗尽后撬棍损坏并移除，仍可徒手攻击。挥空、破坏方块和攻击冷却期间不消耗耐久。旧存档升级和同一角色重连不会补发。撬棍沿用徒手伤害，可在耗尽前通过「制作 → 修理」恢复耐久。

按 Tab 查看背包、快捷栏各自的空位。右侧默认显示当前快捷栏物品，悬停或用方向键查看整组数量、重量、体积和工具耐久。选中后详情固定，按 Esc 取消选择，再按一次关闭。按方块、设备、工具、补给或可堆叠分类高亮时，所有槽位仍可操作。已知物品按 ID 显示中文，未识别的物品沿用原名。

随身统计包括背包和快捷栏，不计箱内物品。重量和体积以 kg、L 显示，保留到克和毫升，省略末尾的零。缺少数据时只统计已知值并提示件数。数值不限制移动或拾取。存入箱子时同类物品自动合并，详情分别列出箱内数量和单次可取数量。

背包 27 格，快捷栏 9 格。方块交互距离 4.5 米，箱子打开距离 3.5 米。背包满时无法收取方块，非空箱子和设备须先清空。水和世界底层不可破坏。

游戏中或背包里按 `/` 直接打开聊天输入指令，按 Enter 或点「发送」。离线漫游只能查看行动记录。`/spawn` 返回出生区。沙盒中用 `/tp 28.5 20 32.5` 传送至指定坐标，`/tp ~ ~5 ~` 向上移动 5 米。`/fly` 切换飞行，Space 上升、Shift 下降、Ctrl 三倍加速，松键悬停。飞行保留碰撞，复活或重连后关闭。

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
3. 也可运行 `.\exa.exe --connect --server 192.168.1.10:9876 --name Alex --cert C:\Games\exa\server.cert.der`，按实际地址和路径替换。服务端按 Ctrl+C 保存并退出。

**协议 37** 要求客户端和服务端同时更新，旧协议登录会被拒绝。沿用 4 字节大端长度和 MessagePack 正文。单条消息的正文最多 1 MiB，帧头另计。两端都在写入帧头前检查上限。

单人服和独立服登录时依次发送 `Welcome3d`、`ClockSync` 和 `ItemCatalog`（[63 项物品](server/assets/items/README.md)）。仅生存模式随后发送一次 `RecipeCatalog`，包含 38 条配方（28 条制作、8 条拆解、2 条修理）及相应练习规则。客户端使用本次登录的物品定义校验配方。职业、经验、制作进度和结果随本人世代、背包一起进入 `World3d` 快照，其他玩家看不到这些记录。

地面物品超过 1024 件时，登录基线先用 `GroundPage` 分页传输。客户端收到对应 `World3d` 并完成校验后才一起发布，后续大集合按移除记录更新。车辆操作、居民交互和委托翻页各自等待本人的回执，断线、死亡和继任时清空私人面板。

超过 1024 件的地面物品按模型批量显示，每件仍有独立 ID 和位置。同一批物品一起旋转、浮动，并按整批包围盒剔除，材质可能与单件略有差异。降到 1024 件及以下时恢复逐件显示。拾取顺序、距离和遮挡仍由服务端判定。

原生[随身制作页](#随身制作与职业)通过 [Rust 会话](client/src/session/crafting.rs)预检配方、选择职业、开始和取消行动。服务端按模拟步计时，完成时才结算物品和经验。提交后先等待服务端确认，背包或角色状态变化时需重新确认。

丧尸按最近的在线存活玩家调度。16 米内每秒更新 30 次，16 米外至 32 米每秒更新 5 次，每次仍只走一个模拟步。更远处休眠，靠近后从原处继续，不补走或补打。休眠期间仍占位，传送、建造和铺管不能穿过它们。每人只接收相对自己 X、Z 两轴偏移都不超过 48 米的丧尸，其他玩家和地面物品的同步规则不变。存档保留休眠丧尸，已击杀的丧尸不会因离开或重开而复生。

丧尸会追逐直线距离小于 13 米、视线无遮挡的最近玩家，背后也能被发现。墙体、楼板、家具和设备能挡住视线。藏起来或跑出视距后，丧尸最多再用 4 秒走向最后看见你的位置，抵达或超时就停下。它不会隔墙攻击或跟随你在墙后的移动。途中看见其他玩家就能转向追击。死亡、成功传送、离线或重开世界会让旧追踪失效。

追击和调查途中，丧尸能绕墙、穿过敞开的门洞、上下道路半格台阶。封住前路后它会尝试改道，拥挤时会停下来等。它不会跳崖、破门、挖墙或游泳。寻路只看附近的已知地形，障碍过大、道路太复杂或同时找路的丧尸太多时，它可能来不及抵达。

附近丧尸也能听见动作。贴地每走约 1.05 米发出一次脚步，近战成功出手时命中和挥空一样响。破坏或放置方块、建拆设备、整批铺管成功时各响一次。开阔地沿单轴最远分别传 6、14、20 格，斜向和上下楼要合计各轴格数。声音能绕过墙角，穿过实墙衰减更多。设备目前只挡视线。多人同时发声或丧尸过密时，服务端轮流处理，部分声音可能漏听。

丧尸优先追可见玩家，其次调查最后目击点，这期间听见的声音会被丢弃。否则它会寻找通往最近一次听见的发声地点的路，最多调查 32 秒，走到附近就停。声音不会暴露玩家之后的位置，也不能让丧尸隔墙攻击。服务端独立计算听觉，关闭世界音量、设置 `EXA_V7=0` 或改变画面帧率都不会让角色更安静。

`EXA_GAME_MODE` 只决定新建独立服的模式，默认 `sandbox`。`EXA_SAVE_PATH` 覆盖独立服及两个单人入口的默认路径，同一存档不能同时打开。`EXA_CERT_PATH` 指定独立服证书输出位置。环境变量优先读取 `EXA_*`，兼容旧 `CDDA_*`。

## 存档与备份

- **备份世界**　每 30 秒及断线时请求保存，正常退出会等待写盘。停服后一起复制 `world3d.bin` 和同目录的 `world3d.chunks/`、`world3d.players/`、`world3d.entities/`、`world3d.industry/`、`world3d.frontier/`。恢复时使用同一套文件，区块目录须包含区域文件。
- **升级与回退**　旧版 `DNG3D001` 世界 v1–28 先完整校验，再备份清单和当时已有的归档目录，下次成功保存时升级。v1–15 按沙盒迁移，v16 起由存档决定模式。回退时停服，在空目录中把同一组备份如 `world3d.v27.bak` 还原为 `world3d.bin`，把 `world3d.v27.bak.chunks` 还原为 `world3d.chunks`，其余目录同理。重名时备份带序号，须成套恢复。归档缺失、损坏、混版或账目不平会阻止加载。二维 `save/world.bin` 不自动迁移或覆盖。
- **[世界 v29](server/src/voxel/regions.rs)**　区块 v3、玩家 v1、实体 v2、[工业 v8](server/src/industry_data.rs)（`DNGIND08`）及[车辆和居民归档 v1](server/src/frontier_data.rs)（`DNGFRT01`）。工业归档保存设备编号与下一编号、规格、控制、物料、内能、燃料余额、成品和交换账目。接线和仪表读数会重新计算。网络使用[协议 37](#联机开服)，操作回执和进行中的制作不入档。
- **[工业旧档](server/src/voxel/industry.rs)**　世界 v1–7 无工业归档，v8–13 依次读取工业 v1–6，v14–27 读取工业 v7。升级保留已有设备、控制、物料、内能与旧账，不补发新设备，新增燃料、耗电和饮用水账从零开始。历史泵功含测试动力，不能折算成生存耗电。旧「测试泵」仍是同一件「泵」，生存模式下要接电。
- **职业与道路**　沿用 v27 的生存角色世代、职业和木工、急救、机械经验，按玩家 UUID 保存。v26 及更早的生存角色保留原物资和世代，从未选职业、零经验开始，不补发装备。死亡后保留到成功继任，新一代重新开始。沙盒不保存这些记录。v26、v27 已选的[道路规则](#小镇村庄城堡与地表细节)随档保留。
- **历史版本**　R3-E 的协议 32 新增道路台阶和半板，登录时下发[物品定义](server/assets/items/README.md)。当时的世界 v26 在小镇记录内追加道路规则、升级前的探索列及其校验值。升级 v25 保留已固定的规划和存量，旧列不补路、不加台阶。道路避开与旧列相交的聚落。世界 v25 在 v24 清单末尾追加小镇规则与结构资源标识、升级时冻结的旧探索列和已开始的布局。区块仍为 v3，工业仍为 v7。v1–24 存档升级时，任何旧列与小镇范围相交都会取消该镇，后续探索不扩大这条边界。损坏或不兼容的规划和资源标识会阻止读档。旧程序不能识别新增的道路方块和物品，若需回退请先备份整个存档目录。世界 v24 在 v23 生存清单末尾追加当前死者的 UUID、世代与死因，旧档保留既有伤势与结算进度。世界 v23 在 v22 生存清单末尾按 UUID 追加世代、六处损伤与流血及包扎状态、下次命中部位序号和失血余量。v22 及更早的角色保留原 HP，从无外伤开始，不补发绷带。世界 v22 在 v21 生存清单末尾按 UUID 追加世代、体温、秒内累计步数、活动步数和低温扣血进度。旧档升级时只初始化缺少的事实，原角色从 36.80°C 开始，保留 v21 疲劳及回血余量。环境取样与趋势不入档。v20 及更早角色从零疲劳和零回血进度开始，保留 v20 的饱食水分、消耗和扣血余量、领取与采果记录、HP、物品实例、世代、死亡时间和遗物。短休和包扎动作不入档，重连不会自动继续。
- **早期存档**　v19 升级保留 HP、世代、死亡与遗物，旧角色从满饱食、满水分开始。升级 v16–18 的生存存档时老角色归为第一代，保留原背包与已记录的工具 UUID 和耐久。v1–16 的已知旧名按表转换，未知名称保留原文，可转移但不能放置。升级前请确认磁盘能容纳完整备份。
- **保留角色**　换电脑时复制 `%APPDATA%\exa\client.uuid`，也可用 `EXA_IDENTITY_PATH` 指定。改昵称不换角色，同一 UUID 不能同时登录。仅有旧 `Dungeon3D\client.uuid` 时继续使用。UUID 不提供账号认证。
- **设置与设计**　`settings.cfg` 和 `column-design.json` 位于 `%APPDATA%\Godot\app_userdata\exa\`。新文件不存在时沿用旧 `Dungeon 3D` 目录中的对应文件。

## 工业设备、相平衡与换热

按 Tab 打开背包，将设备拖到快捷栏，用 1–9 或滚轮选中。持罐按 B 选直径 2–6 格、高度 3–12 格，建成后规格固定。

建造预览保留设备材质，底框标出落点，接口短线指向外侧。圆环表示可建造，受阻时接口改为菱形，底框加叉。准星附近依次显示目标、可用按键、规格与用料，受阻原因单列。按右键提交，实际建造和扣料以服务端确认为准。

### 生存供电与双罐净水

**备料与练级**　先在水边找平地。左键采集原木 4、石块 4、铁矿石 12、铜矿石 4、煤矿石 1。再去城堡主楼一楼找工具箱，按 E 取空后左键收回。拆解一只工具箱得废金属 2、木板 2。拆橱柜或医疗柜也各能得废金属 1。

1. 按 Tab 再按 C 进入[随身制作](#随身制作与职业)，逐批点「准备」「开始」。用三根原木做三批木板，做一把石锤，再到「拆解」选工具箱所在格。留一根原木和煤矿石作燃料。
2. 用石锤做两批储罐、一批管道。加上做锤和拆工具箱，五次各得 2 点机械经验，未选职业也达到机械 1 级。
3. 再做一批阀门、两批电缆，泵、燃料发电机、取水机、净水器各一批。共得两只常压储罐、8 段管、24 段电缆，其余五种各一件。图中只用 1 段管、7 段电缆。各批用料和磨损见[八种设备配方](server/assets/recipes/README.md#供电与供水配方)。

**照图搭建**　俯视图中每个符号占一格，向右为 +X，向下为 +Z。数字是示例场地的坐标，找水岸按相对位置平移即可。所有设备底层同高（示例 Y=48）。把设备拖到快捷栏，选中后瞄准地面顶面，看预览提示「右键建造」再逐件放置。

```text
 Z\X  24 25 26 27 28 29 30 31 32 33   +X ->
  37   .  .  .  .  .  .  G  .  .  .
  38   .  .  .  c  c  c  c  c  c  .
  39   ~  ~  ~  I  .  c  .  .  Q  .
  40   ~  ~  ~  A  A  >  V  -  B  B
  41   .  .  .  A  A  .  .  .  B  B
  +Z
   v
```

- **水路**　`A`、`B` 各为一只默认储罐（X×Y×Z 为 2×3×2），各瞄准占地左上格。先从图下方沿第 40 行依次放左罐、泵 `>`、阀门 `V`、直管 `-`、右罐。用 R 调到 X 轴，泵箭头朝右。左罐 +X 口和右罐 −X 口相对，四处接点在 X=29、30、31、32，均为 Y=48.5、Z=40.5。
- **水源**　从右侧绕到图上方，沿第 39 行依次放取水机 `I`、泵旁的一段电缆 `c`、净水器 `Q`。两台水机各贴一只常压罐的底层侧面，水平四邻不能同时贴两罐，斜角不算。`.` 留空，`~` 表示下一层的水方块。保持 (26,48,39) 为空气且无设备，取水机就能用下方 (26,47,39) 的水。它依次查正下方、同层四邻、空闲空气邻格的下方，不消耗水方块。净水器只取相邻罐内的原水。
- **电路**　沿第 38 行从 X=27 到 32 连放六段主缆，接上泵的 −Z 侧支缆 (X=29，Z=39)，最后放发电机 `G`。电缆六面相邻即连通，发电机和三台用电设备都要直接贴线。设备不能代替电缆接通两网，同时贴到两个独立电网时无法供电或用电。

**开机和取水**　靠近并瞄准对应设备按 E，每次操作等服务端确认。Esc 退出，重新点击画面后继续瞄准。

1. 在发电机面板选随身燃料格，点「装入第 … 格 × 1」，一次装一件，运行中也可添料。原木、白桦原木、松木每件 240 kJ，木板 60 kJ，煤矿石 960 kJ。最多存 3840 kJ，放不下整件就不扣。点「启动」，再分别启动取水机和净水器。要关机时点「停机」。
2. 阀门先选「全关」，在泵面板核对泵向 +X，点「启动泵」。等左罐积到约 1350 升再把阀门调到「全开」。泵只能抽走高于出水口的水，默认罐出水口高 0.5 米，约 **1272 升** 以下抽不走。看泵的正流量和右罐进水，再看净水器库存。
3. 每份饮用水用 0.5 升原水，机内最多存 64 份。用「单份」、±1、±10 或「64 份」选数量，再点「整批领取」。例如要领 11 份，先点「单份」再点 +10。运行或停机时都能领 1–64 份，缺货或背包装不下整批时一份也不取。拖到快捷栏选中，按 U 喝一份，恢复 50% 水分。仍可用 [H 直饮和 K 应急补给](#生存食水)。

**开着却没产水时**

- **先看读数**　开关只表示允许运行。近区接线提示只看已知设备，实际供电看服务端状态。检查燃料、断缆、跨网、泵向、阀门、左罐液位和右罐余量。罐流量合计管道和水机的净变化。「未测」时不能判断罐空或流量为零。取水机还要检查水面是否被遮住，净水器缺半升或成品已满都会停产。
- **核对用电**　每 0.2 秒尝试结算一次，上一轮未完成时跳过。每台开启的发电机每轮最多供 800 J（4 kW），受燃料余额限制。无独立电池，按实际使用扣能，空载不耗燃料。取水每轮最多 10 升，每升 20 J。净水每轮最多一份，耗 300 J。
- **检查供电顺序**　先按管组最小设备编号从小到大结算泵功，供电不足的组整组暂停，不扣这笔电。取水机和净水器再按设备编号从小到大用余电。补料或复接后，开关仍开且条件满足就会恢复。空服停产，离线时间不补算。详见[供电与供水规则](STATE_MACHINES.md#生存供电与供水)。
- **多人共用**　设备、燃料和成品由大家共享。别人先装料或领取后，旧操作可能被拒绝。收到「设备已变化」或结果不明时，先核对最新库存和背包再试。

**拆机前先停产**　有原水、余燃料或成品的设备不能拆。先领完饮用水，尽量用完燃料。净水器能取用出水口以下的水，剩余不足 0.5 升时不能再做一份。确实不要时，在常压罐点「排空原水…」或在已停机的发电机点「弃置燃料…」，核对余量后再点「确认排空」或「确认弃置」。**全部丢弃且不可撤销，不获得饮用水，也不退燃料。** 确认失效时重新检查，清空后左键拆回设备。

### 沙盒工业

沙盒输入 `/industry kit` 领取原有十二类测试设备，背包空间不足时整份拒绝。补给不含发电机、电缆、取水机或净水器。泵用测试动力，记录泵功，无需接线或燃料。沙盒不运行生存取水和净水，生存禁用所有 `/industry` 指令。

**搭建水回路**

1. 放置两个同高常压罐，在相对的 X 轴接口间布置泵和阀门。按 R 调整轴向，黄色箭头表示泵送方向。
2. 持管按 P，瞄准空闲接口的白色圆环，右键选定起点。黄铜色菱形标出已确认的起点。瞄准另一个接口，核对弯头、管道用量和持有数量，右键提交。每次最多新铺 32 段，起点保留范围 32 米，终点交互距离 4.5 米。按 P 或 Esc 取消草稿，已提交的管路仍以服务端结果为准。
3. 按 E 查看源罐 ID，近处瞄准它输入 `/industry fill 1 3000 293.15`，注入 3000 升、293.15 K 的水。将示例中的 `1` 换成实际 ID。打开阀门、启动泵，观察流量与两罐液位。`/industry drain 1` 排空指定罐。

**换热与蒸馏**

- 空密闭罐或再沸器可用 `/industry charge 1 1500 1500 330` 装入正丁烷和正戊烷（mol、mol、K）。`/industry heat 1 100000` 输入热量（J），负值冷却。注排、热量和泵功分别记账。
- 双流换热器只交换热量。再沸器、冷凝器各需独立的供水罐、泵阀和回水罐。按 E 逐台启用同组单元，泵阀另控。冷凝可能不完全，三通仅支持单入口双出口液体分流。停用单元或物性超出范围时整组暂停并保留库存。

### 蒸馏设计器

- 进入世界后按 J 打开正丁烷 / 正戊烷稳态设计器。设计计算不取用世界物料，也不会发放设备。设定 2–12 块理想板、进料和分离参数后点击「计算设计」。点击塔板、温度或组成曲线查看该级读数，再用 ↑ ↓ 切换。塔板从上往下编号，再沸器另列。「逐级数据与复核」可查看流量、组成和残差。
- 结果列出馏出液正丁烷纯度、塔底液正戊烷纯度和冷热负荷。修改工艺参数后，标题栏标明图表仍显示上次结果，重新计算可更新。塔径只影响建造。保存和「用于建造」采用当前参数，导入可恢复已保存的参数，均无需求解成功。持塔按 B 确认规格。两种塔均可检查接管，含塔管组仍暂停，尚不支持连续蒸馏。

## 昼夜、天气与世界音频

原生客户端默认随世界日历改变日月、阴影、云层和环境反射。每六个游戏小时有一轮晴雨变化。附近已知地表的雪和冰覆盖达到 18% 时改为降雪。近处屋顶和树冠遮挡降水，雨停后湿润逐渐消退。天气只影响表现，不积雪、不改变移动和物料。演示和首次时钟同步前固定在 08:00。

设置中的世界音量和静音控制风、水流、树冠、雨、鸟鸣、本人脚步和附近丧尸的脚步。失焦时停声，死亡页保留环境声并停止两类脚步。启动前设置 `EXA_V7=0` 并重启可恢复 V6 静态日光、静态云和无世界音频，移除变量后重启恢复默认。

丧尸移动时交替发出沉重的落脚声和拖步声。听声可辨方向，越远越轻，距相机 15 米起无声。客户端按快照位移估算步距，不判断追击意图，也不模拟墙体对这些脚步的衰减。密集时最多跟踪 16 只，同时播放 3 声，有些脚步会漏听。

V9 默认开启。林下和洞内用附近已知地表估计天光遮挡，叠加低强度漫反射并保留暗部纹理。曝光固定。阴影高、极高两档分别计算近处 38、58 米内的体积光，中低档关闭体积光，低档仍使用直射回退。远景按距离逐渐染上天色，加载未完成时仍会看到边界。启动前设置 `EXA_V9=0` 可对照 V8 光照，`EXA_V7=0` 同时关闭 V9。

近处水面按不透明河床的视线深度改变透光率，波纹只改变法线。侧壁保持不透明，远处渐变回粗网格水色。没有水下视效、动态流体或游泳。

水面、金属和光照的实现与验收记录见[原生渲染器](native-renderer/README.md)。旧版 Forward+ 与 SDFGI 结果仅供对照。

## 小镇、村庄、城堡与地表细节

沙盒和生存模式里，首次探索村庄、城堡和小镇时，屋内可能有 30 HP 的丧尸。先看门后和储物区，靠近后对准躯干按 F，命中三次可击杀。挥空也会引来附近的丧尸。出生地周围水平 18 米内不会生成聚落丧尸，原有初始敌人仍会移动。旧区域不补生，玩家放箱子或反复开箱也不会刷怪。

默认种子的新沙盒可用 `/tp -370.5 34 201.5` 到城堡庭院。面向西（负 X），朝主楼敞开的门看，西墙旁有一只丧尸。先原地挥空观察它循声靠近，再向西走到门口迎战。进入主楼后向右看，西墙边有工具箱和货架。

新探索地区可遇到沿三格宽碎石街分布的 8–18 栋建筑。小镇有住宅、杂货店、诊所和仓库。仓库的深色装卸棚带两道浅色标记，里面有工具箱、两架货架和一只物资箱。朝货架或工具箱按 E，Shift + 左键取整组。物资由所有玩家共享，取完不会刷新。

默认种子的新沙盒可用 `/tp -239.5 29 -83.5` 到一座小镇的东出口。沿负 X 走，左手边先是仓库（X 约 −254）。经过 X 约 −275 的碎石台阶，再走到 X 约 −289，左转进条纹雨棚的杂货店。台阶可以双向步行，普通整格仍需跳跃。破坏台阶会收回物品，重新放置时按朝向旋转。

聚落之间可沿三格宽碎石路旅行，遇到短河走木桥。默认种子的新沙盒可用 `/tp -299.5 27 -163.5` 从这座镇的北出口向北走，到另一座小镇。未知目的地要等后台规划和附近列就绪，成功后才会收到传送确认。出生附近有合适的干地和可行路线时会出现碎石引路，默认种子出生地没有直通聚落的路。河面过宽、山坡过陡、旧探索或搜索预算都可能阻止连接。

世界 v29 沿用 v26–28 的道路规则。新世界和从 v25 及更早版本升级的世界使用道路规则 2，出生引路单独选取目的地，聚落之间仍可互选最近两处。已使用规则 1 的世界继续依原规则生成未探索部分，保存后也保留规则 1。未知规则拒绝加载，旧版程序无法打开规则 2 的世界。

沿村口两根浅色顶木柱之间的碎石路走到井边，绕过水井，顺支路进入四间房屋。新村庄有五个共享箱子、一个橱柜、两架货架和一个医疗柜。对准柜门、架板或箱体按 E，Shift + 左键取整组。准星穿过空隙会瞄准后面的物体。

| 建筑 | 可搜刮物资与用途 |
| --- | --- |
| 条纹雨棚、大橱窗的杂货店 | 两箱和两架货架分放口粮与饮用水，每处 1–2 份。选中快捷栏物品按 U 使用。 |
| 深色十字、浅色石墙的诊所 | 药箱和带绿色十字的医疗柜各有 2–3 卷绷带。按 Tab 进入身体页，选中伤处包扎。 |
| 带烟囱的木屋 | 厨房箱可能有食水、绷带、用过的撬棍，也可能为空。橱柜另有一组食水。进门右侧靠柜台的墙角有庇护，生存模式下可按 Z 短休。 |
| 横向屋脊、带小山墙的会堂住宅 | 床边箱有一组口粮或饮用水。屋内有床、桌椅。 |
| 城堡主楼 | 一楼仓储区有货架和工具箱，可找到食水与用过的撬棍。楼上设有床铺。 |

床、桌、椅和四种储物家具各占一格。左键拆回背包，选中快捷栏物品右键放置，正面朝向玩家。储物家具和箱子须先取空，拆后重放为空，读档和回访也不会补货。已探索列不补家具。床不跳过时间，仍按 Z 短休。治疗和包扎规则不变。

出发前留足返程饮水。每家完整、未搜过的杂货店有口粮和饮用水各 2–4 份，每家诊所有绷带 4–6 卷。多人共用库存。一直走路半小时会消耗约 60% 水分，K 每半小时提供的一份水只能恢复 50%，途中可用 H 喝水、采果。回到出生区后若 K 仍在冷却，重连或换代也不会提前刷新。

默认种子的新沙盒玩家可用 `/tp 916.5 36 -1443.5` 到村口，朝正 X 方向沿路进村，或用 `/tp 945.5 36 -1458.5` 进入厨房，朝负 Z 方向稍向下看。

新探索的村庄有带石脚和挑檐的门廊，木屋可看见烟囱，会堂有横向屋脊和小山墙。城门上方加了有顶木廊，沿城墙可见扶壁、垛口和木铺面。墙体和屋面仍为可采掘的普通方块，门窗留空。旧存档已探索的部分保留原样，跨探索边界的建筑可能混有两代外观。要看完整的新样式，请去未探索区域或另开世界。

近看可见沙上的干草、黏土与水岸的灯心草、雪地露出的岩块，以及林下散落的枯叶和碎石。它们根据客户端已知的方块和邻水情况分布，也会出现在材料相同的人造地面。小物仅供显示，沿用 `EXA_VEGETATION=0` 总开关，关闭后建筑不变。

## 验证

串行执行 `just check`、`just test` 和 `just scripts-test`。Windows 和 Linux 默认检查和测试均包含桌面特性。Linux 另有 X11 窗口联机与 Vulkan 回读记录，Windows GNU 交叉包只用于静态复核。详见 [R7 行为验收矩阵](docs/r10/test-matrix.md#r7-行为验收矩阵)和[独立包验收](docs/r10/native-package.md)。旧档测试只用隔离副本。

[手动发布流程](.github/workflows/release.yml)生成原生 Release 包，校验解压内容、客户端版本和独立服启动保存。GPU、输入、双窗口和成品联机仍需在 Windows 桌面单独验证。

## 旧版回归与对照

以下保留历史版本的 Rust 专项和 Godot 复现步骤。仅对照时安装 Godot 4.7.2 并设置 `GODOT_BIN`，用 `just godot-build` 安装扩展，`just godot-client` 或 `just godot-demo` 打开旧版。旧扩展单独运行 `cargo test -p exa-godot --jobs 2`。

**R7 从采集到驾驶**　使用空的隔离目录，给独立服务端设置 `EXA_GAME_MODE=survival`、独立的 `EXA_BIND` 回环地址及 `EXA_SAVE_PATH`、`EXA_CERT_PATH`。启动服务端后，客户端将 `EXA_TEST_ADDRESS` 设为同一地址，沿用该证书路径，另设隔离的 `EXA_IDENTITY_PATH` 和 `EXA_SETTINGS_PATH`。安装 Debug 扩展并导入工程后运行 `godot --headless --path godot --audio-driver Dummy --max-fps 60 --script res://tests/survival_drive.gd`。脚本用虚拟输入从默认种子出生点走到松树和铁矿，开挖试车通道，制作并装配脚踏车，核对服务端驾驶确认。检查退出码 0、日志无脚本错误且包含 `R7_SURVIVAL_DRIVE_RESULT=PASS`。每次复跑都用新世界，结束后关闭独立服。

**R6 生存供电与供水**　在仓库根目录串行运行以下三项，逐条确认退出码和实际执行数。依次检查[设备配方与练级](server/tests/recipe_progression/industry.rs)、[旧档升级与坏档保护](server/src/voxel/survival/utility_tests.rs)、[真实 QUIC 操作与争用](client/tests/multiplayer/utility.rs)。

```powershell
cargo test -p exa-server --test recipe_progression --jobs 2 industry::
cargo test -p exa-server --lib --jobs 2 voxel::survival::utility_tests::
cargo test -p exa-client --test multiplayer --jobs 2 utility:: -- --test-threads=1
```

按[生存供电与供水验收手册](godot/tests/UTILITIES.md)准备隔离档，用虚拟输入运行源码工程的图形测试。[单人建站](godot/tests/utility_construction.gd)从预置原料和无敌人的水岸开始，完成 15 次制作与拆解、15 次放置并重开。[运行测试](godot/tests/utility_operation.gd)接续停服副本，检查装料、断缆复接、整批领 11 份、U/H/K 和重开，再[核对停服存档](server/src/voxel/utility_graphics/audit.rs)。[独立服双窗口](client/tests/multiplayer/utility/peer/graphics.rs)另用预置设备争抢装料和成品。[沙盒回归](godot/tests/utility_sandbox.gd)检查旧测试动力、补给、注排、泵阀和重开。这些专项未覆盖从野外采齐原料到建站的全过程、实体键鼠或 R6 导出包。

**R5 随身制作**　按[随身制作验收](godot/tests/CRAFTING.md)运行 Rust、真实 QUIC 和 Godot 源码测试。无头检查桥接、制作页和生存新档。Forward+ 用虚拟输入从出生点采木石、做工具和家具，再分别用预置检查点验证城堡拆解与修理、双端争抢与继任。配方、练习和测试数据的区别见[配方说明](server/assets/recipes/README.md)。

**默认忽略项**　`just test` 默认忽略 15 项。R6 七项分别用于 R5 旧档副本回放、单人起点准备、停服核账、桥接起点准备、双端起点准备、双端停服核账和双窗口实测，须按各入口准备独立数据或图形环境。R5 新增的三项是城堡检查点准备、停服回读和双端制作，命令见上方验收说明。其余五项沿用 R4 及更早的复跑入口。用 `cargo test -p exa-server --lib --jobs 2 network::distant::tests::cold_preview_256_columns -- --ignored --exact --nocapture` 测 256 列冷预览吞吐。另四项见下方城堡遭遇起点、生存远行流送、双窗口城堡和双窗口争抢。逐条核对 `1 passed`、`0 ignored`。起点测试只写检查点，须继续跑同编号的 `zombie_encounter.gd`。冷预览和跨镇流送都未计入真实网络与绘制。

**聚落丧尸**　运行 `cargo test -p exa-server --lib --jobs 2 -- population:: keep_preview warehouse_fight expedition_density expedition_village_and_castle_density --nocapture --test-threads=1`，检查首次探索、身份与占位冲突、满载、跨列追击、重开后搜刮和多镇负载。`just test-multiplayer` 另验两端命中同步、离开返回、重连和重启。下方双窗口争抢的检查点由先行访客通过正常近战击杀仓库守卫后建立，保留两名参赛者的原始物资和脱水条件。

**冷启动与城堡遭遇**　在单独的 PowerShell 窗口完成 `just godot-build`、`just godot-smoke` 后执行。每个图形进程使用全新用户目录。生存起点只调整新角色脚位，主楼守卫由首次探索生成。静态沙盒仅在起点用一次 `/tp`。两条路线都用虚拟输入挥空引敌、步行脱离、迎战、取走工具并重开。Dummy 仅验证软件混音。

```powershell
$env:CARGO_TARGET_DIR = "$PWD\target"
$id = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_KEEP_FIXTURE = $id
cargo test -p exa-server --lib --jobs 2 voxel::population::authority::keep_graphics_start -- --ignored --exact
if ($LASTEXITCODE) { throw 'Checkpoint creation failed' }
Remove-Item Env:EXA_KEEP_FIXTURE
$g = $env:GODOT_BIN.Replace('.exe','_console.exe')
$opts = @('--path', "$PWD\godot", '--rendering-method', 'forward_plus', '--audio-driver', 'Dummy', '--disable-vsync', '--max-fps', '60', '--resolution', '1280x800')
foreach ($case in 'immediate','menu','cancel','cli','town','survival','static') {
    $d = "$PWD\target\r4-f2\cold\$id-$case"
    New-Item -ItemType Directory -Path $d -ErrorAction Stop | Out-Null
    $env:APPDATA = $env:LOCALAPPDATA = $env:USERPROFILE = $env:HOME = $env:TEMP = $env:TMP = $env:DOTNET_CLI_HOME = $d
    $env:EXA_SETTINGS_PATH = "$d\settings.cfg"
    $env:EXA_SAVE_PATH = "$d\world3d.bin"
    $env:EXA_IDENTITY_PATH = "$d\client.uuid"
    $env:EXA_CERT_PATH = "$d\server.cert.der"
    $env:EXA_V7 = '1'
    if ($case -eq 'cli') {
        & $g @opts -- --singleplayer --capture "$d\entry.png" --capture-frames 300
        if (!(Test-Path "$d\entry.png")) { throw 'Missing world screenshot' }
    } elseif ($case -eq 'town') {
        & $g @opts --script res://tests/town.gd
    } elseif ($case -in 'survival','static') {
        if ($case -eq 'survival') { $env:EXA_KEEP_FIXTURE = $id }
        else { Remove-Item Env:EXA_KEEP_FIXTURE; $env:EXA_V7 = '0' }
        & $g @opts --script res://tests/zombie_encounter.gd
    } else {
        & $g @opts --script res://tests/startup.gd -- "--$case"
    }
    if ($LASTEXITCODE) { throw "$case failed" }
}
```

核对退出码、控制台有无错误和 `STARTUP_RESULT=PASS`、`ENCOUNTER_RESULT=PASS`。命令行直入核对 `CAPTURE_DISTANT` 中 392 段近区及 `entry.png`。遭遇截图和存档见 `ENCOUNTER_EVIDENCE`。首次图形启动可能在菜单绘制时停顿，单人和联机请求会等窗口与背景绘制后再发起。

**丧尸感知、寻路与调度**　运行 `cargo test -p exa-server --lib --jobs 2 -- navigation:: acoustics npc committed_edits cross_chunk_build_remove configure_revision routed_build rejected_route signed_columns expedition_bridge_survival pursuit --nocapture --test-threads=1` 检查视线、动作发声、三维传播、调查、绕障与改道、生命切换、搜索预算、局部负载和种子 200 生存往返。`just test-multiplayer` 检查两名 QUIC 客户端是否连续六次收到相同的丧尸追击或视距外循声状态。

**生存远行与持久化**　在仓库根目录运行。第一条验证四个种子的实际库存、R2 食水消耗和带敌人的生存往返。第二条用两名分离的沙盒角色连续传送到不同小镇，按 30 Hz 调度，使用远景工作线程和后台存档，输出 tick 分位与缓存峰值。本机含读档约需 96 秒，使用有界消息接收器，不计网络与绘制时间。

```powershell
cargo test -p exa-server --lib --jobs 2 expedition -- --nocapture --test-threads=1
cargo test -p exa-server --lib --jobs 2 network::expedition::expedition_streaming -- --exact --ignored --nocapture
```

**双窗口城堡遭遇**　在 Windows 图形桌面将 `GODOT_BIN` 设为 Godot 4.7.2 主程序绝对路径（不用 `_console.exe` 包装器），关闭占用扩展的实例。测试在两个独立用户目录冷启动正式工程，用 `--connect` 连接新建沙盒独立服。双端均使用虚拟输入、Forward+ 和 Dummy 声音。

```powershell
$env:CARGO_TARGET_DIR = "$PWD\target"
just godot-build
just godot-smoke
cargo test -p exa-server --lib --jobs 2 voxel::zombie_tests::zombie_graphics -- --ignored --exact --nocapture
```

核对实际执行一项且输出 `ZOMBIE_AUDIT=PASS`。在 `ZOMBIE_EVIDENCE` 指向的 `target/r4-g1/` 子目录核对四份客户端日志的 `ZOMBIE_PEER_RESULT=PASS`、截图、六份位置和背包记录以及两轮服务端日志。覆盖 48/49 米同步、14 米挥空引敌、跨列近战、搜刮、逐人重连和独立服重开。

**双窗口争抢与继任**　沿用上述运行环境，在当前工作树执行以下命令。测试从仓库过道内的独立生存检查点开始，两人均为 2 HP、水分耗尽并有 60 秒宽限。两个真实 Forward+ 进程通过虚拟输入争抢同一件工具。失败方喝水并取回胜者的遗物。脚本随后验证继任、重连及停服重开。在 `EXPEDITION_EVIDENCE` 所示的 `target/r3f/` 子目录核对四份客户端日志的 `EXPEDITION_RESULT=PASS`、截图和两轮独立服日志。Rust 测试须实际执行一项并输出 `EXPEDITION_AUDIT=PASS`。

```powershell
just godot-build
just godot-smoke
cargo test -p exa-server --lib --jobs 2 voxel::expedition_tests::expedition_graphics -- --ignored --exact --nocapture
```

**道路**　运行 `cargo test -p exa-server --lib --jobs 2 road -- --nocapture --test-threads=1`，另用 `just test-multiplayer` 核对过桥、上台阶与另一名玩家看到的终点。图形专项用种子 200 的隔离存档，从出生点步行往返过桥。为排除敌人阻挡，只有图形测试存档清除了敌人。先完成 `just godot-build`，每次用新编号。结束后清除变量再做小镇专项。

```powershell
$env:EXA_ROAD_FIXTURE = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo test -p exa-server --lib --jobs 2 road_bridge_trip
& ($env:GODOT_BIN.Replace('.exe','_console.exe')) --path (Resolve-Path godot) --rendering-method forward_plus --audio-driver Dummy --disable-vsync --max-fps 60 --resolution 1280x800 --script res://tests/town.gd
Remove-Item Env:EXA_ROAD_FIXTURE
```

**小镇**　运行 `cargo test -p exa-server --lib --jobs 2 town -- --nocapture` 和 `just test-multiplayer`。构建安装本工作树的 debug 扩展后运行下方图形测试。用虚拟输入从东出口步行搜刮两家店，重开后核对库存，最后单独飞到上空检查街区。日志中的 `TOWN_EVIDENCE` 指向本轮 `target/r3d/` 下的隔离目录。核对退出码、`TOWN_RESULT=PASS` 和脚本错误。

```powershell
& ($env:GODOT_BIN.Replace('.exe','_console.exe')) --path (Resolve-Path godot) --rendering-method forward_plus --audio-driver Dummy --disable-vsync --max-fps 60 --resolution 1280x800 --script res://tests/town.gd
```

**Rust 形式化验证**　安装[指定版本的 Verus](verification/README.md) 后，在仓库根目录运行 `just verus`。当前覆盖世界时钟、日历换算、背包操作、箱子双向转移、地面与遗物拾取、生存死亡结算、下一代创建，区块数值调色板编解码和内存压缩读写、输入确认和重放、[铺管事务与工业组提交](verification/README.md#v6-工业铺管与后台提交)，以及[存档调度和蒸馏任务](verification/README.md#v7-地形与调度)。另运行 `just vest` 验证[存档公共文件头](verification/README.md#v8-存档公共文件头)、[网络帧](verification/README.md#v9-网络帧)、[区块坐标、远景覆盖与网格槽位](verification/README.md#v7-地形与调度)、[远景瓦片载荷和接收条件](verification/README.md#v10-远景瓦片载荷)以及[区块调色板位布局与逐字往返](verification/README.md#v11-区块调色板位布局)。普通构建、`just check` 和 `just test` 继续使用原有工具链，Cargo 自动编译 Vest 和 vstd，无需安装 Verus。

**V12 界面与操作提示**　在干净的 PowerShell 中使用已安装的扩展，先运行下方[界面回归](#界面回归)。图形短测在新建的隔离单人世界读取游戏视口，仅使用虚拟输入。逐次检查日志与退出码，遇设备丢失或驱动错误立即停止。

```powershell
godot --path godot --resolution 1280x800 --audio-driver Dummy --disable-vsync --max-fps 60 --script res://tests/review_v12.gd
```

`V12_PATH` 指向 `target/v12/` 内的本次输出。依次拍摄 1280×800 / 100%、1280×720 / 110%、800×500 / 125%，宽屏画布为 1152×720。自由鼠标、昼夜储罐预览、背包、行动记录和蒸馏计算使用实际单人会话，阀门读数与冲突提示由脚本注入。三行 `V12_TIME` 依次为固定储罐机位的视口 GPU、渲染 CPU 与帧间隔毫秒 p50 / p95。详见 [PLAN](PLAN.md#验证记录)。

**V11 角色与第一人称动作**　默认启用。近看玩家戴黄铜色工帽，敌人穿暗红兜帽。移动时肘膝弯曲，转向时头部先于躯干，掉血时上身后仰。挥击、采掘、放置和拾取手势只表示操作意图，命中看战斗记录。放置扬尘和拾取亮屑沿用 V6 的状态核对。启动前设 `EXA_V11=0` 可对照 V6 造型与动作，`EXA_V6=0` 同时移除两代手部和动作特效。开关独立于设置里的界面动效。

运行 `just godot-build`、`godot --headless --path godot --import` 和下方 V6 无窗口专项，另测 `res://tests/render_update_cache.gd`。在干净的 PowerShell 中逐条执行以下短测，逐次检查退出码和日志，遇设备丢失或驱动错误立即停止。脚本用虚拟输入，在 `target/v11/` 下单独创建世界、身份、证书路径和设置。

```powershell
$view = @('--path','godot','--rendering-method','forward_plus','--audio-driver','Dummy','--disable-vsync','--max-fps','60','--resolution','1280x800')
$env:EXA_V11='0'
godot @view --script res://tests/review_v11.gd
Remove-Item Env:EXA_V11
godot @view --script res://tests/review_v11.gd
```

`V11_PATH` 指向本轮截图目录，`V11_COST` 和 `V11_TIME` 分别报告几何计数和耗时。采掘、回填、拾取、拒绝和储罐预览走真实单人服。双角色、步态、受击、持物连续帧、贴墙与远距用同机位合成快照，详见 [V11 验证记录](PLAN.md#验证记录)。

**V10 建筑与地表**　在 Windows 按上文安装 Godot，执行 `just check`、`just test`、`just godot-build` 和 `godot --headless --path godot --import`。结构回归使用 `res://tests/structures.gd`。植被缓存、着色器和占地回归分别用下方的图形参数运行 `vegetation.gd`、`vegetation_shader.gd` 和 `vegetation_world.gd -- --tank-only`，缓存测试的 MultiMesh 变换读回需要图形驱动。下面的实景短测独立创建世界和设置，使用默认种子、V9 高档与固定早晨光照。逐条运行并检查日志，如出现设备丢失或驱动错误立即停止。

```powershell
$view = @('--path','godot','--audio-driver','Dummy','--disable-vsync','--max-fps','60','--accurate-breadcrumbs','--resolution','1280x800')
godot @view --script res://tests/review_v10.gd -- --sites
godot @view --script res://tests/review_v10.gd
```

`V10_PATH` 指向 `target/v10/` 下本次村庄与城堡或四种地表的截图目录。`V10_COST` 分列当前近区主体网格和驻留植被的三角形数、植被批次和实例数。对照旧版时在旧源码中使用同一份测试脚本，分别构建对应的扩展，不能复用已探索世界。

**V9 光影短测**　在 Windows 桌面完成 `just godot-build` 和 `godot --headless --path godot --import`，使用干净的 EXA/CDDA 环境。下列命令逐条运行，逐次检查退出码和日志，出现设备丢失或驱动错误立即停止。把 `EXA_V9` 改为 `0` 后重复前两项，比较同机位 PNG、GPU 耗时和河面逐帧 `river.csv`。每次在 `target/v9/` 创建独立世界、身份、证书和设置。最后一项沿用 V8 的输出目录、采样帧数与断言，仅显式选择诊断限帧。

```powershell
$env:EXA_V7 = '1'
$env:EXA_V9 = '1'
$view = @('--path','godot','--audio-driver','Dummy','--disable-vsync','--max-fps','60','--accurate-breadcrumbs','--resolution','1280x800')
godot @view --script res://tests/review_v9.gd
godot @view --script res://tests/review_v9.gd -- --river
godot @view --script res://tests/quality_gi.gd -- --diagnostic-60
```

**V13 流送与 V8 基准**　2026-12-19 在 RX 7900 XTX 上以 120 FPS 上限运行场景测试曾发生 Vulkan 设备丢失。后续地形和 GI 短测未复现，原因仍待查。使用 Windows 桌面的独立 PowerShell，确保 .NET SDK 8 优先，关闭占用扩展 DLL 的实例，保持游戏窗口前台。使用干净的 EXA/CDDA 环境，逐次检查日志和 JSON，出现设备丢失或驱动错误时立即停止后续图形测试并保留现场。下列命令逐条串行执行，先看短测日志再跑完整远景与双会话。Godot 会过滤引擎参数，基准还需要 `--` 后的 `--diagnostic-60`，确认日志中的 `BENCHMARK_CAP`、`HORIZON_CAP` 或 `STABILITY_CAP` 为 60。旧配方可能使用 120 帧，在这台机器上请直接用下方命令。

```powershell
just godot-build
godot --headless --path godot --import
$env:EXA_V7 = '1'
$view = @('--path','godot','--rendering-method','forward_plus','--audio-driver','Dummy','--disable-vsync','--max-fps','60','--resolution','1280x800','--accurate-breadcrumbs')
$env:EXA_PERF_LABEL = 'stream1'
godot @view --script res://tests/streaming_performance.gd -- --diagnostic-60
$env:EXA_PERF_LABEL = 'stream2'
godot @view --script res://tests/streaming_performance.gd -- --diagnostic-60
$env:EXA_PERF_LABEL = 'scene'
godot @view --script res://tests/scene_performance.gd -- --diagnostic-60
```

单独排查传送时的地形释放和 SDFGI，可在上面的构建、导入完成后运行一次短测。测试在远眺点守卫就绪后再观察 480 帧，断开后检查网格引用清理。每次的独立世界和逐帧 `frames.csv` 位于 `target/terrain-gi/`。

```powershell
$env:EXA_PROBE_MODE = 'normal'
godot --path godot --audio-driver Dummy --disable-vsync --max-fps 60 --accurate-breadcrumbs --resolution 1280x800 --script res://tests/terrain_gi_probe.gd
```

游戏在首载、重连和单帧位移至少 16 米时检查目的地。近区未齐时暂用直接光照，49 列 392 段就绪且上传排空后按当前设置启用 SDFGI，保留 36 个绘制帧的渐退补光。持续移动可能推迟首次启用。菜单和存盘仍显示玩家的选择。近区已齐的垂直传送、普通步行和跨列不会主动重启 GI。

每次只选一档。`normal` 使用游戏路径（兼容旧测试名 `delayed`），`legacy` 在传送时保持 GI，加载完成后再停用一帧，`off` 全程关闭，`continuous` 全程开启。`paced` 和 `flora` 在新路径上分别对退出的地形 Mesh、植被 MultiMesh 多持有一份引用，每帧最多放掉四份。节点仍正常移除。本机使用 60 帧上限。试验开关仅在这个测试脚本内生效。基准的 `gi_resets` 现统计地形就绪后实际恢复 GI 的次数。

每次在 `target/v8-final/<标签>-<时间>-<PID>/` 写入 `metrics.json`、截图和独立世界，隔离设置、身份和证书路径。内置服使用回环随机端口、默认种子 12345 和真实同步时钟。使用 dev 扩展、Forward+、SDFGI 和 MSAA 4×。流送和场景测试固定高档，另有独立的四档对照。三项测试均保持地形流送，检查断开、重连和退出。流送测试依次传送四次，向右加速飞行 7 秒。场景测试在 (64.5,110,32.5) 远眺，依次展示 24 台工业模型、32 个移动角色，再到 (-191.5,37,11.5) 观察植被。每景预热 120 帧，取样 360 帧。合成负载只测显示，不运行工业过程或多人 AI。快速守卫就绪仍可能看见远景截断。

将上面的场景脚本换成 `quality_performance.gd` 可在同一林地依次测试低、中、高、极高，再反向测试一轮。首尾各加一次高档观察。在 `--diagnostic-60` 后追加 `--hold-high` 在同一路径全程保持高档，便于核对切档前后的林下明暗。每档保持相同的视角、植被实例数和预热、采样帧数。晴天的结果不代表满负载雨雪成本。用同样的限帧、窗口参数执行 `quality_gi.gd`，对照林地初到、保持、GI 开关和低档折返高档的亮度。`reset_*.png` 捕捉 GI 重建过渡，读回会扰动耗时，单独测试。设置持久化另用 `quality_settings.gd` 在 `EXA_V7=1` 和 `0` 各跑一次。

`phases` 分阶段统计毫秒分位数和长帧。`frame` 含限帧等待，`cpu` 是主场景单次处理耗时，子节点和合成角色驱动另计在帧间隔内。`terrain` 包括主线程近远区处理，`upload` 仅取生成非空 ArrayMesh 的帧，`upload_over_2ms_fraction` 用这些帧作分母，`mesh` 只计其中的网格构造。新增 `terrain_*` 和 `nonempty_*` 分别统计所有帧和非空网格帧中的脏段收集、选段、几何生成、近区网格、节点、远景同步、远景上传、设备刷新和处理总耗时。`drain_ms` 从阶段开始到最后一次近区更新后 392 段齐备且队列为空，-1 表示无更新或尚未排空。视口 CPU/GPU 计时可能延后，显存为 Godot 报告的字节数。首帧、缓存、截图后的调度、随机身份、异步生成和覆盖进度都会影响测量，固定镜头之间不能直接相减归因。

V13 中，已派发的近区段仍算待处理，只有主线程交接或卸载才出队。每帧近远合计至多两次，2 ms 为软预算。近区 `geometry` 现在计主线程领取和转换，`select` 含选段与快照。按提交结果分别报告 `near_queue`（派发后排队）、`near_work`（后台计算）、`near_ready_wait`（完成后等待主线程），不能加到帧时间。会话累计 `near_worker.work_us` 包含已计算但作废的结果，`reused` 记录未变空气段跳过的重复通知。对照时同时核对位移、上传量、峰值积压、排空、守卫和回退过期。远景 `vertices` 沿用展开计数，实际每面使用四个顶点与六个索引。

**V8 长时探索**　在上述构建与导入后依次执行。每次确认退出码为零、日志无脚本或设备错误且有 `STABILITY_RESULT=PASS` 再继续。设备丢失时保留日志和最后一条阶段记录，停止图形复跑。

```powershell
godot @view --script res://tests/stability_v8.gd -- --diagnostic-60 --smoke
godot @view --script res://tests/stability_v8.gd -- --diagnostic-60
```

默认两次会话各飞行 10 × 30 秒，短档各 2 × 5 秒。测试逐帧注入加速横移，检查实际位移、跨区、河岸折返、近区排空、精细守卫恢复、断开清理和新会话代次。不会验证真实键鼠焦点行为或要求 2 公里远景全部就绪。`target/v8-stability/<时间>-<PID>/` 中 `events.jsonl` 每阶段及每 5 秒刷新，最多 1024 条，`metrics.json` 记录各阶段分位数和峰值。静态内存和视频内存来自 Godot，不等于进程总内存和整卡显存。

**V8 完整远景**　在同一 PowerShell 中运行以下命令。保留原有森林冷加载 1800 秒与全程 2400 秒上限，默认不允许用部分加载代替全覆盖。临时快速回归可另设 `EXA_HORIZON_QUICK=1`，只等近区和精细守卫。此处上限 60 FPS，实际帧率还受同步和加载影响。

```powershell
Remove-Item Env:EXA_HORIZON_QUICK -ErrorAction SilentlyContinue
$env:EXA_VISUAL_PATH="$PWD\target\v13\horizon-$(Get-Date -Format yyyyMMdd-HHmmss)"
cargo test -p exa-server --jobs 2 ecology_sites_cover_materials_and_emit_graphics_fixture
godot @view --script res://tests/distant.gd -- --diagnostic-60
```

该测试在 target 下另建世界与身份。查看 `progress.json`、`metrics.json` 和无雾对照图。实际呈现使用增量桥接，测试额外拉取全量状态审计上限，不能把诊断帧率当作正常游玩性能。原始缓存和顶点数分别检查，Godot 视频内存读数不代表整卡占用。

**V7 实景对照**　在仓库根目录执行 `just godot-build` 后，使用安装 .NET SDK 8 的 Godot 4.7.2。以下 PowerShell 命令使用独立设置。图形测试需要 Windows 桌面，Dummy 只检查混音信号。

```powershell
$env:PATH="C:\Apps\dotnet;$env:PATH"
New-Item -Force -ItemType Directory target/v7e
$env:EXA_SETTINGS_PATH="$PWD\target\v7e\settings.cfg"
godot --headless --path godot --import
godot --headless --path godot --script res://tests/weather_driver.gd
godot --headless --audio-driver Dummy --path godot --script res://tests/world_audio.gd -- --wav
godot --headless --audio-driver Dummy --path godot --script res://tests/zombie_audio.gd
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
| 格式、严格 Clippy、Rust 测试、构建 | `just check`、`just test`、`just godot-build` |
| 真实 QUIC、扩展加载、双桥接实例 | `just test-multiplayer`、`just godot-smoke`、`just godot-multiplayer` |
| 生存领取、饮食、采果、体温、受伤、包扎、短休与打断、死亡、重开、创建下一代、取回遗物 | `just godot-survival`、`just godot-survival-graphics` |
| 箱子、编辑、指令 | `just godot-containers`、`just godot-editing`、`just godot-commands` |
| 工业回路、换热、单元运行 | `just godot-industry-flow`、`just godot-industry-thermal`、`just godot-industry-units`，追加 `-graphics` 做图形检查 |
| 画面、2 公里远景、短程流送 | `just godot-visuals`、`just godot-distant`、`just godot-streaming-perf` |

生存图形测试使用虚拟输入，截图目录见 `SURVIVAL_EVIDENCE`。`just test-multiplayer` 覆盖真实 QUIC 下单人休息、另一人活动、过期取消、腿伤预测和纠正、包扎去重、断线重连和双人共用庇护拆墙。另验同服失温死亡、第二人只取一份口粮、继任拒绝旧世代输入和操作、取回余物与停服重开后两人背包逐槽一致。用 `cargo test -p exa-server --lib --jobs 2 -- voxel::injury:: voxel::thermal:: voxel::recovery:: voxel::needs:: voxel::survival:: voxel::editing::` 检查体温阈值、负坐标和未知地形、疲劳、同一步受伤与回血、存档迁移和坏档保护。

在 PowerShell 里运行村庄生存回归。隔离存档中的角色空手、左腿受伤且需要食水，从村口步行去诊所和杂货店，包扎、饮食、取空医疗柜，验证货架非空禁拆及取空后拆放。进屋短休后撤回村口，重开再走回三只箱子、医疗柜和货架检查库存。测试使用虚拟输入，截图路径见 `VILLAGE_EVIDENCE`。

```powershell
just godot-build
$env:EXA_VILLAGE_FIXTURE = Get-Date -Format yyyyMMddHHmmssfff
cargo test -p exa-server --lib --jobs 2 -- village_survival_walk_fixture_and_kitchen_shelter
& $env:GODOT_BIN --path (Resolve-Path godot) --audio-driver Dummy --resolution 1280x800 --script res://tests/village.gd
Remove-Item Env:EXA_VILLAGE_FIXTURE
```

用以下 PowerShell 命令在独立测试世界通过虚拟输入补屋顶、短休回暖再拆顶。每次生成新的目录，避免复用已编辑的世界。

```powershell
just godot-build
foreach ($mode in 1,0) {
    $env:EXA_V7 = "$mode"
    $env:EXA_THERMAL_FIXTURE = Get-Date -Format yyyyMMddHHmmssfff
    cargo test -p exa-server --lib --jobs 2 -- cold_shelter_graphics_fixture
    godot --audio-driver Dummy --max-fps 60 --resolution 800x500 --path godot --script res://tests/survival.gd
}
Remove-Item Env:EXA_THERMAL_FIXTURE, Env:EXA_V7
```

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

在仓库根目录运行 `just godot-build` 后，用 PowerShell 复现。Godot .NET 编辑器若提示缺 SDK，先将安装了 SDK 8 的目录放到 PATH 首位。

```powershell
godot --headless --path godot --editor --import --quit
foreach ($test in 'actor_visual','item_visual_v6','first_person_view','action_effects','wiring_v6') {
    godot --headless --path godot --script "res://tests/$test.gd"
}
$env:EXA_V11='0'
$env:EXA_V6='0'
godot --path godot --resolution 1280x800 --disable-vsync --audio-driver Dummy --max-fps 60 --script res://tests/review_v6.gd
$env:EXA_V6='1'
godot --path godot --resolution 1280x800 --disable-vsync --audio-driver Dummy --max-fps 60 --script res://tests/review_v6.gd
Remove-Item Env:EXA_V6, Env:EXA_V11
just godot-survival-graphics
just godot-industry-graphics
just godot-industry-route-graphics
```

`target/v6e/` 保存两档的采掘、掉落、拾取和同机位对照图。前三组用隔离单人服，`pair` 及后续用冻结的实景和合成角色、物品、姿态与贴墙平面。控制台三行计时依次为视口 GPU、渲染 CPU、帧间隔（毫秒，p50 / p95）。生存和工业专项的截图目录见各自输出。

**V5 工业设备** 默认开启。设置 `$env:EXA_V5='0'` 后重新启动可回退工业模型、材质、仪表和检查面板，`Remove-Item Env:EXA_V5` 后重启恢复默认。地表开关独立。近看设备编号，罐体液量表示液体体积占可用容量的比例，绝压条按读数自动调整显示范围。两者均不提供实测液面高度或额定压力。仪表显示距离 14 米，带 1 米滞回。

按 E 查看设备，顶部铭牌显示编号和运行状态。按 Tab 或 Shift + Tab 切换控件，滚轮或 Page Up / Page Down 翻看报告，Esc 返回游戏。展开设备明细可查位置、物料和拆除条件。

泵向和阀门开度是设定值。实测流量带正负号，「未测」表示没有当前读数。泵已开启时管路仍可能没有流量。反向按钮标出切换后的泵向。等待服务端确认期间，相关操作暂时锁定。生存面板分开显示开关、库存和运行状态。常压罐的实测液量最多显示三位小数，正值不足 0.001 升显示为 `<0.001`，拆除前仍须清空。切回旧版面板也可操作生存设备。

换热设备按流道显示温度和流量。手动模式调换热比例，温控模式调目标温度，按「应用热控设定」提交。版本变化时保留草稿并暂停提交，「读取当前设置」会替换草稿。暂停或缺测时不沿用旧读数。组装检查只核对连接和部件，规划塔不运行。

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

### 生存双窗口复测

完成 `just godot-build` 和导入后，在 PowerShell 中准备一个新的数字编号。下列测试把两名角色放在同一雪地平台，第一名角色濒临失温，第二名只能再装一份口粮。每次复测使用新目录。

```powershell
$env:EXA_RESCUE_FIXTURE = (Get-Date -Format yyyyMMddHHmmss)
cargo test -p exa-client --test multiplayer --jobs 2 survival_partial_remains
$dir = (Resolve-Path "target/rescue-quic/$env:EXA_RESCUE_FIXTURE").Path
Remove-Item Env:EXA_RESCUE_FIXTURE
$env:EXA_SAVE_PATH = "$dir/world3d.bin"
$env:EXA_CERT_PATH = "$dir/server.cert.der"
$env:EXA_BIND = '127.0.0.1:29641'
$env:EXA_TEST_ADDRESS = $env:EXA_BIND
```

在上述终端运行 `just server`。另开两个终端，设置相同的 `EXA_CERT_PATH` 和 `EXA_TEST_ADDRESS`，先后把 `EXA_RESCUE_ROLE` 设为 `2`、`1`，各自运行 `godot --path godot --audio-driver Dummy --max-fps 60 --resolution 800x500 --script res://tests/survival_peer.gd`。脚本使用各自的身份与设置、虚拟输入和同一证书。两端都应输出 `GODOT_SURVIVAL_RESULT=PASS`，目录下可查看三张截图。按 Ctrl+C 停服。

### 界面回归

在源码目录使用已安装的扩展，运行 `godot --headless --audio-driver Dummy --path godot --script res://tests/interface_feedback.gd`。脚本在 `target/` 隔离配置和单人世界，串联菜单、HUD、箱子、设备、蒸馏与重连，检查反馈开关和 Dummy 混音。确认日志无错误、退出码为零且有 `INTERFACE_FEEDBACK=PASS`。无窗口运行不会占用桌面鼠标。

替换为 `res://tests/menu.gd` 检查菜单布局、数字输入、键盘焦点、展示场景隔离和反复进出，`res://tests/interface_scale.gd` 检查缩放、旧配置和转向。`just godot-containers` 生成出生点数据并检查拖放、分堆、键盘转移、箱子重开和聊天焦点。

在源码目录用同一无窗口命令运行 `res://tests/hud.gd`，检查准星、生命提示、耐久阈值、面板避让、物品中文名、分类、缺失数据和图标绘制路径。`res://tests/item_visual_v6.gd` 另外检查手持与掉落物的三维模型。

运行 `godot --headless --audio-driver Dummy --path godot --script res://tests/industry_preview.gd` 检查接口方向、材质隔离、提示优先级与缩放布局。用 `just godot-industry` 和 `just godot-industry-route` 检查单人建拆、两点铺管、取消和重开。透明排序、轮廓辨识度与手部遮挡留给图形验收。

生存专项用[桥接](godot/tests/utility_bridge.gd)、[接线预览](godot/tests/utility_preview.gd)和[设备操作](godot/tests/utility_ui.gd)分别检查请求回执、近区提示、余量与损失确认。每次须单独运行 `cargo test -p exa-client --test multiplayer --jobs 2 utility::utility_bridge_fixture -- --ignored --exact --nocapture`，确认执行一项，将新输出的 UUID 设为 `EXA_UTILITY_FIXTURE`，再用上述无窗口命令替换脚本路径。每份起点只用一次。无窗口检查不覆盖实际绘制。

运行 `godot --headless --audio-driver Dummy --path godot --script res://tests/distillation.gd` 检查稳态求解、图表联动、导入、缩放、取消及范围外诊断。用 `just godot-column` 和 `just godot-column-loop` 分别准备隔离测试数据并检查两种塔的建造与接管。

图形检查需要实际 GPU 会话。箱子截图可用 `godot --path godot --resolution 1280x800 --audio-driver Dummy --disable-vsync --max-fps 60 --script res://tests/containers.gd`。脚本模拟游戏控制，不捕获系统鼠标。测试切换 1280×720 和 800×500，将 HUD、背包、箱子及日志的游戏画面保存到 `CONTAINER_CAPTURE_DIR`。宽屏截图为 1152×720，不含窗口两侧的黑边。

远景检查可用 `EXA_VISUAL_PATH` 指定截图目录。完整远景验收需取消 `EXA_HORIZON_QUICK`，设为 `1` 只检查近区和保护圈。实机键鼠、DPI 和双窗口验收进度见 [PLAN.md](PLAN.md)。

## 旧版 Godot 导出与编辑器

- **无图形打包检查**　`just scripts-check` 和 `just scripts-test` 检查脚本、运行资源和错误日志处理。两个导出配方在导入与打包时均使用 `--headless --audio-driver Dummy`，不运行导出的客户端。暂存包含 `godot/audio/`，任一阶段输出 `ERROR:` 即失败。验包时另核对 PCK 的 `audio/*.wav.import` 和对应的 `.sample`、模板及扩展 DLL。成功打包不能替代单人重开、TLS 联机和实际音画验收。
- **Windows 导出**　安装 Godot 4.7.2 标准版 x86_64 模板至 `%APPDATA%\Godot\export_templates\4.7.2.stable\`。关闭占用 DLL 的编辑器和游戏，串行运行 `just godot-export-debug`、`just godot-export-release`。产物在 Cargo 目标目录的 `export-debug/` 和 `export-release/`，配置全局缓存时用 `(cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).target_directory` 定位。各包保留配套 EXE、PCK 和 DLL，勿混用。使用独立设置、身份、存档和当前证书，在其他目录启动 EXE，按上文单人或联机参数追加 `--capture 截图绝对路径 --capture-frames 360`，可等待世界就绪、截图并正常退出。单人重开复用同一身份和存档。检查退出码、截图、服务端登录日志和 DLL 哈希，截图不代表远景已齐。
- **导出复跑**　打包后再为每个图形进程指定各自全新的 `APPDATA` 和 `LOCALAPPDATA`，以免打包时找不到模板。每档从独立目录运行 `.\exa.exe --rendering-method forward_plus --audio-driver Dummy --disable-vsync --max-fps 60 --resolution 960x600 -- --singleplayer --survival --capture <截图绝对路径> --capture-frames 360` 两次，使用不同截图名，复用显式的 `EXA_SAVE_PATH`、`EXA_IDENTITY_PATH` 和 `EXA_SETTINGS_PATH`。第三次改用独立世界，把 `--singleplayer --survival` 换成[联机开服](#联机开服)中的连接参数。检查 `CAPTURE_DISTANT` 的 `loaded_sections` 为 392，远景覆盖另看 `coverage_ratio` 及 `roots_covered` / `roots_total`。`ready` 只表示有远景网格可领取。Dummy 仅检查软件音频，丧尸脚步专项见上方 `zombie_audio.gd`。
- **发布**　[Windows 发布工作流](.github/workflows/release.yml) 仅手动触发。选择分支、填写指向构建提交的标签，默认直接发布 ZIP 和 `SHA256SUMS.txt`。勾选 `draft` 可保留为草稿，已有 Release 不覆盖。
- **编辑器**　`just editor` 打开对照项目。可选 MCP 需要 Godot 4.7.2 .NET、.NET SDK 8 和 `godot-cli@0.33.0`。先 `just godot-build`，再 `just godot-mcp`。操作前查询 `editor | select projectPath, editedScene` 确认指向本仓库 `godot/`。暂存项目排除 MCP 插件及编辑器 .NET 配置。Mono 编辑器可能在打包时写入默认程序集名 `exa`，当前标准模板包内无托管程序集。

## 资源与参考

历史版本的参数表、存档布局和图形测试细节见 [R1-A 完整说明](https://github.com/Itsusinn/exa/blob/0d52dae735977d994f4d7b26c5d1539a49a37fa2/README.md)。

[结构模板](server/assets/structures/README.md) · [工业模型](art/industry/README.md) · [热物性数据与数值限制](server/assets/thermo/README.md) · [IChemE 许可](server/assets/thermo/LICENSE-IChemE) · [Poly Haven 纹理许可](godot/materials/textures/LICENSE.md) · [素材来源与校验值](godot/materials/textures/sources.json)
