# exa 原生窗口

这里是 Windows 和 Linux 原生客户端的正式入口。可以用中文首页或命令行进入世界。首页、单人、多人和设置页共用独立河谷，浏览菜单不会加载存档或开服。关闭「界面动效与受伤提示」可让首页河谷的水面静止。游戏内打开菜单和设置时，身后的世界继续运行。现在能看到步行的其他玩家、丧尸和两类居民，详见[角色绘制](../native-renderer/README.md#步行角色)。[车辆](../native-renderer/README.md#车辆与驾驶员)显示已安装的部件和损坏状态。能看到其他驾驶员握把、踩踏和转头。本人驾驶时不绘制自己的身体，低头可见车把和踏板。在仓库根目录执行 `just client` 启动，离线漫游使用 `just demo`。

## 进入游戏

Linux 构建需要 pkg-config 和 ALSA 开发文件。窗口走 X11（Wayland 桌面需 XWayland），渲染使用 Vulkan。启动时通过 fontconfig 的 `fc-match` 选择简体中文字体并检查字形。文本复制粘贴仅限进程内。用 `just dev` 测试独立服联机，或按[本地启动命令](../../AGENTS.md#本地启动命令)分别启动客户端和服务端。

在仓库根目录用 stable 工具链构建。默认特性只提供不依赖窗口和 GPU 的调度、光标及关停逻辑。普通桌面包指定 `desktop`，生成 Windows 的 `exa.exe` 或 Linux 的 `exa`。[桌面入口](src/main.rs)将[单人服启动函数](../local-server/src/lib.rs)传给控制器。单人模式使用当次证书连接回环 QUIC，退出时等待存档写完。远程联机与离线漫游均不启动单人服。不要将验收构建用于发包。在 Windows 上用 `just native-package debug` 或 `just native-package release` 串行生成[独立包](../../docs/r10/windows.md)。[打包脚本](../../scripts/native.rs)用 stable Cargo 锁定构建普通桌面和独立服，核对程序与档位，输出到本树 `target/native-package/<档位>-<时间戳>/`。ZIP 内共九项，含按两次构建记录生成的依赖许可清单，逐项读回比对。构建回执与 ZIP 校验和在包外。脚本不会启动游戏或上传产物。另见[独立包实窗验收](../../docs/r10/native-package.md)。

```text
cargo +stable build --locked --jobs 2 -p exa-desktop --features desktop --bin exa
```

| 游戏参数 | 作用 |
| --- | --- |
| `--demo` | 离线漫游，无登录、真实战斗和世界保存。可用 `--yaw 90` 设置初始朝向。 |
| `--singleplayer` | 启动本地沙盒。加 `--survival` 选择生存档。已有世界按存档模式读取。 |
| `--connect --server 127.0.0.1:9876 --name Explorer --cert save/server.cert.der` | 连接独立服并验证指定证书。 |
| `--fov 80` | 调整垂直视野。沿用旧设置、世界路径和持久身份规则。 |
| `--capture 新文件.png --capture-frames 64` | 虚拟输入。等菜单或世界达到指定呈现帧数后保存新 PNG 并退出。世界还须等近区完成，且当帧绘制了照片地表。 |

截图成功后，标准输出的 `CAPTURE_DISTANT=` 行记录截图帧的远景流、已覆盖列比例和加载段数。`in_flight` 与 `ready` 为远景网格任务在途和待取结果数，各为 0 或 1。`loaded_sections` 是已收到的近区段数，`near_current` 是已交接当前网格的段数。只有 `full=true` 表示完整覆盖，截图无需等到全覆盖。世界截图还输出 `CAPTURE_GROUND=`，其中 `published` 等于独立物品数 `individual` 与批次中实例总数 `instances` 之和。这些计数包含视野外物品。

无参数时进入首页。用鼠标点击，或按 ↑ ↓、Tab 选择，Enter 确认，Esc 逐层返回。单人可以选择沙盒或生存，多人需填写服务器地址、玩家名称和匹配的 DER 证书。单人和多人在启动页与背景至少呈现两次后才进入，连接时按 Esc 可取消。断线后回到首页查看提示。客户端需要可读的系统中文字体，缺少字体时按启动错误中的目录和字体名安装后重试。

进入世界后左击画面控制视角，首击不采掘。WASD 走动，空格跳跃，Esc 释放鼠标并打开游戏菜单。菜单内世界继续运行，可以调整设置、返回首页或退出。继续游戏和恢复焦点后都要重新左击。在线支持左右键编辑、滚轮或数字键选格、F 近战和 G 拾取。生存快捷键 U、H、K、Z 使用控制器采样时生成的操作。瞄准箱子或储物家具按 E，等待服务器确认后存取。

准星提示设备时按 **E** 查看仪表。Tab 或 Shift + Tab 切换控件，Enter 或空格操作按钮，PgUp / PgDn 翻页。Esc 收起后，左击画面重新控制视角。泵可启停或反向，阀可调开度，过程单元可切换运行许可。改热控数字后先「写入草稿」，核对后再「应用热控设定」。修订冲突时请重读设置。等待超过两秒仍未确认时，先核对生效值。接管检查只报告线路，不能证明设备正在运行。

沙盒使用测试动力。生存模式下，在发电机中选燃料格并装入一件，再启动设备。按仪表核对供电和流量，「未测」不代表零。净水器一次可领 1–64 份。停机弃燃料或排空原水会损失全部余量，请核对数字后再确认。关页或切出窗口会取消未发的确认，已发请求仍等本人回执。若结果不明，先核对设备和背包。

地上的散落物会缓慢旋转和浮动，公共遗物包保持静止。7 米内可看到朝向你的「公共遗物包」标牌，墙体会挡住文字。接近后，准星提示可拾取遗物包的格数。按 G 拾取时，服务端按实际位置和视线判定，优先收取遗物。离线漫游仅供查看。拾取普通掉落物后会出现一小簇金色亮屑。

控制视角时，画面右下角显示戴手套的手和当前快捷格的物品。切换物品、走路、起跳及落地时手臂会移动。挖掘、放置、近战和拾取动作只表示输入，结果以世界和背包为准。客户端在方块和背包变化相符后显示碎屑。短时间内多次操作、网络延迟过大或物品归属不明时会省略特效。释放视角或打开面板会收起手臂。重启前设置 `EXA_V11=0` 可切换简单手套和动作，设置 `EXA_V6=0` 会隐藏手臂、关闭动作粒子并把地上散落物换成静止的旧木箱。

控制视角时选中储罐或密闭罐，按 **B** 调整直径（2–6 米）和高度（3–12 米）。可直接输入数字，也可用加减按钮。F6、Shift + F6 切换焦点，Esc 放弃修改，Tab 转到背包。点「应用并预览」保存本次建造规格。左击画面恢复视角，核对准星提示后右击建造，成功才会扣料。三维预览显示本次建造的设备或管路，实际放置仍须通过服务端校验。

持塔按 **B** 可导入启动时指定的设计文件。导入成功会立即替换建造结构，关页后仍保留。读取失败可重试，已有规格和设计器草稿不变。读取期间关页或切出窗口会放弃这次结果。一次只读取一个文件，上次读取尚未结束时请稍后再试。塔体参数合法不代表工艺已经验证。

控制视角时按 **J** 设计正丁烷和正戊烷的稳态分离。F6 和 Shift + F6 切换焦点，数字框可直接编辑，PgUp / PgDn 翻页。点「计算设计」后可取消或重新计算。点曲线或逐级表查看各级温度、组成和流量，用上下键切换。改动工艺参数后图表会标明仍显示上次结果，塔径只影响建造。点「用于建造」固定当前结构，再持塔按 B 核对。无需先求解成功，含塔管组仍暂停运行。

「保存设计」写入点击时确认的参数，默认使用用户目录下的 `column-design.json`，也可在启动前指定 `EXA_COLUMN_DESIGN_PATH`。「导入设计」只更新 J 页草稿。导入途中继续编辑会保留新输入。Esc 返回游戏，Tab 打开背包，关页或失焦会取消计算和放弃尚未应用的导入。已受理的保存会继续，退出时等待写入结束。磁盘长时间无响应会延迟退出。

按 **R** 旋转设备或切换姿态。持管道按 **P** 开始两点铺管，右击选择起点，等待确认后瞄准终点，核对弯头和用量再右击提交。Esc 或 P 退出工具。已发出的铺设可能已由服务端处理，请核对实际设备和余料。准星上的「铺管反馈」只转述服务端消息。

画面显示生命、快捷栏、交互提示和生存警告。光标自由时，点击这些读数不会开始控制视角。**按 Tab 打开背包**。可以拖放物品，或用方向键选格，Enter 选取或放入，空格相当于右键，Shift + Enter 快移。Esc 先取消选择，再关面板。关闭后左击世界继续控制。

生存模式下，控制视角时按 **V** 打开「车辆与居民」。准星提示车辆或居民时，可检查车辆或与居民交谈。无需瞄准也能查看声望、刷新委托首页和翻页。用滚轮查看列表，Tab、Shift + Tab 或方向键移动焦点，Enter 或空格确认。车辆、居民和追踪各自显示服务器回执。上下车时请等待座位确认。

V 或 Esc 收起面板，左击画面恢复视角。切出窗口也会收起面板。想结束当前访问时，点「结束检查」或「结束对话」。已发出的请求可以在收起后完成，再次按 V 可查看结果。

生存模式下，在背包按 B 查看身体状况，方向键选部位，Enter 使用绷带处理流血或取消包扎。按 B 回到背包，再按 C 打开随身制作。用 F6 或 Shift + F6 切换焦点，PgUp / PgDn 翻页，Enter 操作。核对材料、工具和目标后再确认制作。「职业与技能」中每代只能确认一次职业。C 返回背包，Tab 或 Esc 收起制作。切出窗口会清除选择和未提交的操作，已开工的行动继续由服务器处理。

在背包或身体页点「行动记录」，可随时点「返回背包」。离线漫游的背包和记录仅供查看。单人和多人可输入消息，控制视角或查看背包、身体、制作时按 `/` 可直接输入指令。切出窗口会关闭记录并清除草稿。PgUp / PgDn 翻页，Enter 或「发送」提交。使用输入法选词后再按一次 Enter 发送。请在记录中查看服务器回显。生存角色死亡后可查看死因和遗物位置，选择创建下一代或返回首页。创建请求以服务器更新的角色世代为准。

在设置页用 ← → 切换选项，PgUp / PgDn 翻页。界面缩放、菜单动效、全屏、视野和鼠标灵敏度即时生效。改动沿用原设置文件，保存失败保留当前值，排除原因后点“重试保存”。若文件已在别处改动，请重新启动读取新版，避免覆盖。画质和声音选项会保存并传给环境与混音接口。世界天空、日月、云层与地形照明使用[同帧天气投影](../../docs/r10/native-weather.md)。关闭 V7 时回到静态早晨，并隐藏雨雪粒子和世界音量、静音选项。[画质设置回归](../../docs/r10/native-quality.md#暂停页画质设置)涵盖新旧配置与重新启用天气。雨雪和溅水使用画质设置中的粒子密度，地表受潮取决于天气与上方遮蔽。低画质或自定义 FXAA 会在世界绘制之后、仪表文字与界面之前应用[抗锯齿](../native-renderer/README.md#世界画面抗锯齿)。中画质使用 2× MSAA，高和极高使用 4× MSAA。显卡不支持所需的双采样格式时，中画质按 4× 渲染，日志提示这一变化。自定义 TAA 会合并多帧世界画面，切换视野或大幅转向时丢弃旧画面。世界[方向光阴影](../native-renderer/README.md#世界方向光阴影)按设置覆盖 48、72、100 或 144 米，随日月移动。全局光照选项控制[近区体素间接光](../native-renderer/README.md#近区体素间接光)。可用 `--lighting direct` 关闭，`--lighting gi` 沿用画质设置。进入世界和远距离传送后等目的地近区上传完毕，随后逐帧过渡。

关闭窗口会等待会话和本地服关停。保存失败回到首页，标题栏和终端保留错误，重新关闭窗口可退出。自动截图在世界未能进入、超过 120 秒、回读或保存失败时以非零状态退出。截图文件的父目录须已存在，拒绝覆盖。离线要求 16 列 128 段，在线要求 49 列 392 段，均须近区待处理数为零。远景覆盖、网格待办及地面物品记录数输出到终端。世界截图采用虚拟焦点，在地形和天空上叠加 HUD。首页截图包含界面与背景，不含系统标题栏。

## 照片地表

在线地形和水面采用[远景大气](../../docs/r10/native-horizon.md#地形大气对照)。默认从 52 米开始，保留远山轮廓。设置 `EXA_V9=0` 或关闭上游 V7 后从 320 米开始，1950 米处完全混入天空。离线漫游不启用该远景效果。

游戏世界的[水面](../../docs/r10/native-weather.md#水深与波纹)默认可见波纹、天光反射和透出的浅水河床。设 `EXA_WATER=0` 切换为不透明方块，兼容 `CDDA_WATER`。此开关与 V7 分开。

`replay_pair --native-horizon <新标识>` 使用独立桌面验收森林全覆盖、跨列飞行、荒漠与连续传送、重开落地。仅使用隔离启动器，按[远景实窗步骤](../../docs/r10/native-horizon.md#远景实窗)构建并复核。

离线漫游、单人和多人共用木板、石砖、草地和树皮照片。启动时在后台准备纹理，期间仍可操作，先用程序材质显示世界。首页的河谷独立绘制。设置 `EXA_V4=0` 后重启可关闭近景地表过渡并使用统一的植被淡出距离。`EXA_VEGETATION=0` 关闭树叶方块的明暗斑块和 [11 种近景实例](../../docs/r10/native-vegetation.md)。两者都保留照片纹理。间接光和方向光阴影跟随画质设置。

如果生成失败，终端会报告原因，游戏沿用程序材质，本次运行不重试。世界截图会报错退出，首页截图不受影响。上传或设备出错时走正常关停流程。拍摄世界时请让不透明地形进入视野，只有天空或水面的画面不会完成截图。

[桌面加载器](src/materials.rs)在 Windows 和 Linux 桌面包启用。一个后台线程读取[内嵌原图](../native-renderer/README.md#地形照片材质)，经单槽通道交付一套像素。主线程非阻塞取件，按启动设置在当前设备安装一次，安装返回即释放 CPU 像素。整套 mip 数据共 46,137,332 字节，约 44 MiB。峰值还要计入内嵌 JPEG、解码临时数据或上传期间共存的队列副本和 GPU 纹理，未测进程峰值。切换世界、调整窗口和重建表面都复用纹理。新设备可以消费仍在生成的纯数据，已释放的像素则重新生成。设备丢失时不自动重启。退出不等待线程，迟到的结果随通道释放。

实窗复核时，核对终端的后台取件耗时、程序回退状态和同帧照片与不透明绘制次数。仅 `window-check` 单人生存验收会在首次呈现世界前为材质跳过绘制，继续更新控制器和检查原 90 秒超时。这段单列的等待不计入普通游玩性能。每次成功回读世界图后，验收包在 `stdout.log` 写一行 `EXA_MATERIAL_FRAME` 加空格和 JSON。用 `present` 对齐 `events.jsonl` 的回读帧，用 `png` 核对文件名。要求当前设备已安装（`ready`）、当帧使用照片管线绘制了地形（`enabled`）且不透明地形绘制数 `solid` 为正并与该帧一致。首页无此记录。另查原图材质、遮挡、接缝和 HUD，编码次数不能证明具体像素可见或画质等价。

## 工业设备与建造预览

生存模式下，控制视角并选中泵、发电机、电缆、取水机或净水机。瞄准可建造的位置，准星下方会显示相邻电缆数和附近的接线情况。取水机和净水机还会提示接罐、水源或原水情况。即使看到同网发电机已开启且有燃料，也要等服务端确认实际供电。切换到罐、管或阀，或预览受阻时，补充读数会消失。

进入世界后可查看已同步的设备与管路。建造时的半透明预览只表示当前方案，放置结果以服务端同步为准。靠近仪表正面可查看读数。首次加载时，14 米内显示整块表盘。向外走超过 15 米时隐藏，走回 13 米内再显示，避免在边界附近反复闪动。打开暂停或游戏内设置时，背后的世界仍可显示读数。启动时设置 `EXA_V5=0` 可关闭三维仪表并对照简化外观。工业部件在后台解码，加载期间仍能看到地形和地面物件。加载或安装失败会报告原因并进入关闭流程。

[桌面场景](src/equipment.rs)在每次控制器更新后同步，包括最小化、断线和切换世界。取得窗口纹理后才交接最新发布。重建图形设备会重新安装同一份内嵌部件。[仪表文字](src/labels.rs)只在本帧设备编码成功后借用 `Renderer::equipment_labels()`，沿用同一相机、视口和深度附件。每遍布局与 HUD 共用字形图集，读数不进入 HUD 文字检查。CPU 测试使用常压罐标签样本，真实设备到字形的完整路径仍待实窗核验。

实窗复核时，在菜单检查河谷独立显示，在离线漫游检查空场景和地面物件，在单人生存检查设备、管路、预览取消与断线清理。终端会报告安装部件数和 V5 状态。世界截图帧的 `EquipmentUploads` 记录设备数、变化量和写入量，`EquipmentDraws` 分列实体与预览的编码调用和部件数。对照仪表候选行数、最后一遍排版行数与绘制器实际编码的字形四边形数，再检查截图中的朝向、可读性和遮挡。编码统计不能证明 GPU 提交成功、呈现或像素可见，截图仍沿用原有就绪条件。

## 声音

普通 Windows 桌面模式使用默认共享输出。世界音量和静音控制风、树冠、水流、雨、鸟鸣、本人和丧尸脚步。游戏菜单和死亡页保留环境声，死亡时停止脚步。设置 `EXA_V7=0` 后重启可关闭天气和世界声音。界面音效独立控制菜单点击、快捷栏切换和内容变化、受伤提示。同帧受伤优先。失焦立即停声，切换角色、重连和关停时清空待播声音。程序不使用麦克风，不改变系统或主控音量。

- 普通包使用 `desktop` 特性的 CPAL 0.17.3（Apache-2.0，关闭默认特性），Windows 通过 WASAPI 共享模式输出，Linux 使用 ALSA。跟随默认设备的 8–384 kHz、1–32 声道和 F32、I16、I32、I64 或 U8 格式。单声道取左右均值，多声道只输出前置左右。设备或素材不可用时保持静音，终端报告错误，聚焦时隔 5 秒重试。设备线程独立打开和释放输出，若驱动卡住，主循环继续且不叠加打开请求，退出时最多等待 200 毫秒。
- 优先读取 `exa.exe` 同目录的 `audio/`。目录不存在时直接解码内嵌的 [22 份原始 WAV](../../assets/audio/)，无需运行时访问项目目录。若提供外部音效包，必须包含全部文件，缺失或损坏时报告错误并静音等待重试。
- `Status::environment` 在每次控制器更新后调用一次，返回同一帧可借用的天气投影。主线程按设备速率预混最多 50 毫秒，回调只读有界队列，下溢补静音，上溢丢弃超出的新帧。已交给系统的缓冲无法撤回。伤害和快捷栏提示从同一角色的相邻快照生成，HUD 无需重复发送。背包、拖放和制作的点击提示由面板提供。点击声只说明操作已被界面接收，物品和行动结果以服务器回显为准。
- 虚拟输入、截图、`window-check` 和普通测试仅用内存输出。单独验证默认输出时，在临时进程中显式设置 `EXA_TEST_SILENT_OUTPUT=1`，执行 `cargo +stable test --locked --jobs 2 -p exa-desktop --features desktop --bin exa sound::device::silent_default_output -- --exact --ignored --nocapture`。此专项只送数字静音，检查回调推进与释放。无设备时记为未验证。内存 PCM 和静音专项均不能证明实窗听感。

## 生存供电供水检查

### 单人从原料建站

在岸边按 Tab 打开背包，按 C 进入制作页。先做三批木板和一把石锤，切到「拆解」选择背包第 5 格的工具箱。每笔都要先准备再开始，保持静止到结算。做齐双罐、管阀、水泵、电缆、发电机和两台水机后，按 Tab 收起，左键进入视角控制。选快捷栏，瞄准地面，核对「右键建造」和接线提示。取水机应显示岸边水源，净水器应显示使用罐内原水。电缆只说明近区连接，发电机尚未装料。

[单人建站回归](src/ui/world/tests/station.rs)用生产布局和虚拟键鼠执行[制作和走位顺序](src/ui/world/tests/station/plan.rs)，不创建图形窗口。普通测试只检查合成账本、编号、归档索引和提示裁剪。以下两条忽略项仅在获准独占本机回环后从仓库根目录串行运行。

1. 将 `EXA_UTILITY_RUN` 设为全新正十进制整数，无前导零。执行第一条，确认恰好一项通过。保留本树 `target/r6-f0-validation/run-<编号>/survival` 原件。
2. 保持源编号，另设不同的全新 `EXA_STATION_RUN`，执行第二条。测试逐文件核对 SHA256，在 `target/m8j1-station/run-<新编号>` 独占创建副本和用户目录。失败时保留现场，下轮两个编号都换新。不要传入真实存档、身份或证书路径。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::utility_start -- --ignored --exact --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::survival_station_construction -- --ignored --exact --test-threads=1 --nocapture
```

核对 15 笔制作和拆解、15 次放置及库存修订 1–30。同身份重开后修订从零开始，石锤应为 13/40，三项经验为 6/0/24，剩余 7 根管、17 段电缆和各一份木料、煤矿石。此项不覆盖运行取水、双人争用和实窗呈现。

### 从建好的站点取水和净水

按 E 检查发电机，依次装入原木和煤。先空载启动，再停机，开启取水机和净水器，确认缺电时不产水。重新发电后关阀、开泵，等左罐水位超过泵口再开阀。观察右罐进水和成品增加。拆下主缆时两罐、燃料和成品应保持不变，按接线提示补回一段电缆后应恢复生产。停机后仍有燃料的发电机不能拆除。

在净水器将领取量重置为「单份」（默认已选），再加 10，整批领取 11 份。选中饮用水按 U，背包应剩 10 份。再次口渴后瞄准池面按 H，背包不变。在出生点附近按 K 领取应急补给，饮用水回到 11 份。

[单人运行回归](src/ui/world/tests/station/operation.rs)用生产布局和虚拟输入核对 9 条本人设备回执、3 条生存回执及泵阀权威回读。保持建站停服档的 `EXA_STATION_RUN`，把 `EXA_UTILITY_RUN` 换成不同的全新正十进制编号，均须在 i64 范围内且无前导零。获准独占回环后从仓库根目录执行第一条。它持有源档双锁，校验 13 件文件并复制到 `target/r6-f1b-validation/run-<新编号>/survival`，仅启动副本。失败时保留现场，重试另换新目标编号。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::operation::survival_station_operation -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::audit::stopped_station -- --ignored --exact --test-threads=1
```

确认第一条恰好一项通过、同身份重开后再次停服、双锁释放且源档复核通过。保持新编号，另获授权后再执行第二条[只读审计](../server/src/voxel/utility_graphics/audit.rs)，按本次 25 阶段时间线核对水量和能耗。复制记录 `copied.log`、编号 `verified.txt` 和 `started/timeline.jsonl` 都在新编号目录内。时间线含测试身份，留在隔离目录。普通测试仅使用合成数据检查时序、来源、收支和归档变化，不覆盖实际回环或实窗。

也可从[原生建站实窗](../../docs/r10/native-station.md)已停服且实录复核通过的档案继续。设 `EXA_STATION_RUN` 为该轮的十进制编号，`EXA_STATION_REPORT_SHA256` 为复核时留存的 `native-station.json` SHA256，`EXA_UTILITY_RUN` 仍使用不同的新编号。用下面这条命令替换上面的第一条，完成后用同一新编号运行第二条。程序按源编号定位本树 `target/r10-native-<32 位小写十六进制编号>/user`，先核对报告摘要、进程退出、两次停服、15 幅截图与 210 组替图的审核结果，再逐一核对档案散列和锁。只在副本内将身份文件和锁映射为 `1.uuid`、`1.uuid.lock`，不复制图形缓存。此步骤使用 CPU 布局与虚拟输入，投产画面见[独立实窗验证](../../docs/r10/native-operation.md)。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::operation::operate_window_checkpoint -- --ignored --exact --test-threads=1 --nocapture
```

在建站实窗编号 `1797878517146` 上，首次副本 `1797879794894` 的测试通过，但采样器漏掉了启动期的进程，保留为诊断。修正采样路径后，新副本 `1797879880444` 的回环和服务端只读审计各通过一次。断缆停产时库存保持 8 份，复接恢复至 10 份，停机累计 37 份，领取 11 份，重开后余 26 份。取水 1740 L，净耗 18.5 L，两罐合计余 1721.5 L，燃料余 1148954851 mJ。原始建站证据 57 项摘要未变，服务端审计拒绝三项内存篡改，13 件存档未变。进程退出时双锁可独占，采到的本机端点均已释放。记录在 `target/m8j4-1797879880444`。

要逐帧验证[投产路线](src/check/station/operation/steps.rs)，沿用建站实窗的源编号及报告摘要，另设全新的目标编号。用下面的命令替换第一条，按相同条件执行停服审计。此测试用真实菜单、设备检查页、虚拟输入和单人服，模拟 GPU 就绪及 20 次截图回读，不能用于判断像素或遮挡。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::operation::operation_presentation_route -- --ignored --exact --test-threads=1 --nocapture
```

同源第五轮副本 `1797880765587` 通过 25 阶段、9 次设备请求和 3 次生存操作。断缆时库存 9 份，复接后增加至 11 份。停机共生产 38 份，领取 11 份，重开余 27 份。服务端审计确认取水 1750 L，两罐余 1731 L，燃料余 1148314891 mJ，拒绝三项内存篡改。源档 57 项校验和审计前后 13 件存档均未变。前四轮暴露了测试驱动对背包请求、输入阻挡、回执可见性及领取后库存的判定错误，保留失败记录。

[投产实窗驱动](src/check/station/operation/window.rs)仅在 `window-check` 下编译，标记为 `exa-native-operation-v1`。启动器须在新目录中提供独立的 `user`、`stdout.log` 及 `origin.txt`。来源文件按两行记录正十进制建站编号和原报告的 SHA256，每行以 LF 结尾。驱动核实报告、原件与副本、身份和空锁后，用 1280×800、每点 1.25 像素的窗口运行同一逐帧路线。每幅截图将实际 RGBA 摘要绑定至呈现帧，25 项时间线写入隔离的 `out/timeline.jsonl`。仅从隔离启动器执行 `replay_pair --native-operation <id>`。第三轮实窗、20 幅图、380 组替图和服务端独立审计结果见[投产实测](../../docs/r10/native-operation.md#实测记录)。

### 在已有站点检查设备

瞄准发电机按 E，在检查页选中随身燃料格，再点「装入」。启动净水器后还要检查供电状态。领取饮用水时先选份数，库存不足会拒绝整批。弃置燃料和排空原水会造成永久损耗，确认前可取消。小窗口用 PgUp、PgDn 翻页，在「展开详情」中核对原水和内能。

[桌面检查页回环](src/ui/world/inspection/tests/utility.rs)使用虚拟键鼠和 egui 的 CPU 布局。只在独占本机 IPv4 回环时，从仓库根目录串行执行。先运行第一条并确认恰好一项通过。将本轮输出的 `UTILITY_FIXTURE` 小写 UUID 设为 `EXA_UTILITY_FIXTURE`，将 `EXA_HOST_TEST_DIR` 设为本树 `target/m8i2-host-<同一 UUID>` 的绝对路径，目录须尚未创建。再运行第二条。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-client --test multiplayer utility::utility_bridge_fixture -- --exact --ignored --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::inspection::tests::utility::survival_utility_ui -- --exact --ignored --test-threads=1 --nocapture
```

夹具在 `target/r6-d2-validation/quic/<UUID>`，一旦写入 `started` 即不可复用，失败保留原目录。核对第 12 格煤、满批拒绝、领取三份、两次损耗确认、八笔本人回执、两次停服释放锁及同身份重开。此项不覆盖建站、双人争用、实窗和物理设备。

## 事件与绘制

- [设备检查](src/ui/world/inspection.rs)在借用帧前准备供电供水操作，与过程控制共用 HUD 留区。呈现后先派发原请求，再同步数字焦点和作用域，最后记录该帧。实窗复核时观察准星的 E 与 V 提示、生命告警留区、输入法切换及只响一次的点击音。对照 `Controller::inspection()` 的设备修订、字段、`feedback` 和 `assembly`，供电供水另核 `utility_status()` 的本人请求号。沙盒单泵和生存供电供水回环均已用虚拟输入验证桌面布局与权威回读。生存场景另核对了八笔本人回执和保存重开。单人生存建站已通过虚拟输入和真实单人服回环，覆盖接线及水源提示的 CPU 布局、库存修订 1–30 和停服重开。建站和投产已分别通过单人实窗验证，双人争用仍待联验。
- [建造规格](src/ui/world/build.rs)沿用世界面板的输入、HUD 留区和呈现后派发。数字框只切换平台文本输入，控制器始终保留本页作用域。导入使用启动时的 `Paths`，每次成功呈现后先处理离页，再尝试接收结果。离页帧未呈现时，保留尺寸和已受理的导入，下一批输入前清除旧按下和未派发的请求。实窗复核时可在 `App::presented` 前后对照面板、捕获状态及 `Controller::industry()` 的 `tank`、`column`、`preview.blocked`、`quantity` 和 `route`，另从权威快照核对已建设备的位置与规格。
- `main.rs` 通过 winit 的 `ApplicationHandler` 运行。`Clock` 合并重绘与定时唤醒，每次给 `Controller::tick` 一份实际间隔。窗口最高调度频率 120 Hz，最小化和零尺寸时约每 33 毫秒继续轮询。30 Hz 模拟、预测和纠正保留在共享逻辑。
- `ui/input.rs` 将绝对指针、滚动和客户区按同一倍率换算。文本仅在编辑焦点下接受，组合期间处理预编辑与提交，抑制同批重复字符。`keys.rs` 区分世界操作的物理键和布局键。菜单优先消费整批输入，控制器仍收到释放。失焦清除按键、拖动和组合输入。
- `ui/platform.rs` 只在聚焦编辑框中响应主动复制、剪切和粘贴。虚拟输入使用内存剪贴板，不设置系统指针形状或输入法。Windows 桌面特性使用 `clipboard-win 5.4.3`（不启用默认和 monitor 特性）及 `error-code 3.4.0`，两包均为 BSL-1.0，独立包的 `licenses/cargo-notices.txt` 收录了这两项及共用的许可文本。界面依赖与字体说明见[原生菜单](../native-ui/README.md)。
- `gpu.rs` 没有世界相机时按需创建[河谷](../native-renderer/src/landscape.rs)，在当前 sRGB 表面绘制。菜单切页复用场景，窗口尺寸变化时重建相关附件，进入世界即释放河谷资源。世界相机始终优先。河谷采用独立时钟和固定光照，不推进游戏时间。
- [地面物件](src/ground.rs)在每次 `Controls::tick_world` 后更新。最小化或遮挡跳绘期间只在世界失效时撤下资源，恢复绘制后交接最新发布。上传和编码共用同帧单调秒数。大集合按批次同相，单件由[渲染器](../native-renderer/README.md#地面物件的桌面接线)保留同一来源、ID 和外观的首次成功上传时刻。换代、切回单件、重新启用 V6 或重建设备后重新起算。实例沿用地形相机和深度，绘制顺序为不透明地形、物件、工业设备、建造预览、水面、界面。
- 实窗复核可在 `App::presented` 入口读取 `self.ground.stats()` 的上传和编码计数，用 `projection().get(id)` 或 `projection().remains()` 核对同帧发布位置。截图日志的写入字节只计实例数据，编码数量包括被遮挡和视野外的物件，不能证明像素可见或 GPU 已完成。普通运行不增加回读或等待。更新或设备出错时作废交接、停止绘制并报告退出。桌面 CPU 测试只模拟设备交接，实窗拾取与视觉回归另验。
- `ui/composition.rs` 在同一编码器内将遮罩与文字叠加到河谷或世界，再按需回读。上下文、字形图集和绘制器跨帧复用，取得表面后才布局。空帧仍处理图集增量。多遍布局完成后，`ui/bridge.rs` 只在提交和呈现调用成功后消费一次操作，先处理取消，再计入启动帧。最小化、遮挡跳帧和重绘请求不计入。
- `Controls::sync_ui` 在焦点变化、事件分派前和每次 tick 后同步菜单与 HUD。HUD 要求关闭记录时立即更新控制器并重新取帧。`Status::layout` 用同一控制器构造当帧视图，菜单和世界共用一次 egui 布局流程。`ui/world/panels.rs` 先准备当前面板，再在 HUD 留出的区域逐遍绘制，结束时只取一次结果。容器请求后和每次 tick 后都用 `inventory::sync` 核对等待、打开和关闭状态。普通选格不重复调用 `set_ui`。`Overlay.request` 随帧移交，呈现成功后由 `Controls::dispatch_world` 用原来源、角色和作用域派发。按键释放仍经控制器处理。
- [车辆与居民](src/ui/world/frontier.rs)通过 `Controls::tick_world` 在每次 tick 后调用一次 `Frontier::observe`，独占读取三路事件。隐藏、打开菜单或跳过绘制时仍继续接收。换座清除旧按钮和输入，失焦或离页调用 `reset`，同一角色的回执仍可查看。实窗复核可在布局前读 `Panel::Frontier`，绘制前定位「收起」「刷新首页」及「追踪 #」文字，呈现后核对 `Request::Frontier` 的原动作和 `feedback().page`，再与私人页的请求号及游标对照。原有生存实窗驱动只验收它指定的页面。
- 虚拟窗口复核可沿用 `Controls::focus`、`Controls::route` 和内存平台。按键文本沿用菜单驱动的 `Input::key`，控制器按键经 `Controls::translated(event, consumed, synthetic, pointer)` 传入当时的消费状态和合成标记。背包、身体、容器和制作页的按键由控制器解释，指针只操作控件。应在 `Painter::paint` 前查看 `output.full.shapes` 和 `pixels_per_point`，对照 `game.frame()` 的来源、世代、座位等待、连接和作用域，以及 `game.capture()`、`ui.editing()`。CPU 测试用离线模型与只读连接标记检查输入和过期请求。[单人生存实窗验收](../../docs/r10/native-world.md)已核对聊天回显、背包和重开。V 页实窗、死亡继任和双端同步仍待联验。
- `controls.rs` 同步处理光标票据。虚拟输入在控制器和后端入口分别阻断系统光标操作。截图与验收忽略真实键鼠，程序不注入系统输入。
- `gpu.rs` 获取 Vulkan 表面纹理，用实时地形票据更新生产渲染器，再用插值眼位、即时朝向和视野编码。窗口尺寸取实际物理像素，超时或遮挡时跳过，表面失效时重建。设备故障报告错误并走正常关停。`present` 返回只记为呈现调用，不能推断物理扫描或 GPU 完成。仅截图时复制同帧表面纹理、限时等待提交和映射完成，移除行填充并转换为 sRGB RGBA8。
- CPU 检查可用 `cargo +stable test --locked --jobs 2 -p exa-desktop --all-features`。这不会创建窗口或设备，不能代替图形、网络、输入和存档实测。
- 隔离生存回环需独占本地 IPv4 测试时段。将 `EXA_HOST_TEST_DIR` 设为本树 `target` 下尚不存在的绝对目录，父目录须已存在。运行 `cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::panels::tests::online::survival_panels -- --exact --ignored --test-threads=1 --nocapture`。通过虚拟键鼠核对拖放前后的工具身份、身体选部位、记录返回、职业确认回执、失焦和箱子发布。此项使用真实 TLS QUIC 和隔离单人服，不创建窗口。
- V 页回环另用全新 `EXA_HOST_TEST_DIR`，单独运行 `cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::frontier::tests::online::survival_tracking_twice -- --exact --ignored --test-threads=1 --nocapture`。虚拟输入经桌面路由和双遍布局点击两次「刷新首页」，分别在收起后和暂停菜单中等待权威回执。新世界使用空委托页，未覆盖车辆装拆、居民交易、多人竞争或实窗画面。

- B 页沙盒回环独占本机 IPv4 时段，另设全新 `EXA_HOST_TEST_DIR`。单独运行 `cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::build::tests::online::sandbox_specs -- --exact --ignored --test-threads=1 --nocapture`。虚拟输入经聊天框领取设备、调整规格、放置储罐，核对权威尺寸与扣料，并检查铺管取消、导入和重试。此项不验证实际铺设、三维画面和系统输入法。

- [J 页](src/ui/world/design.rs)的操作随呈现确认一次，丢帧时保留未完成的数字和已受理的文件任务。每次同步都可收取后台结果，当前页在输入处理完毕后才应用。主循环 `App::pump` 将原关停决定交给 `Status::design_shutdown`，等待保存期间继续 tick，世界保存失败仍由原分支处理。独占本机 IPv4 时段、指定全新 `EXA_HOST_TEST_DIR` 后单独运行 `cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::design::tests::online::sandbox_design -- --exact --ignored --test-threads=1 --nocapture`。回环只用虚拟键鼠和 CPU 布局，不验收实窗、设备或塔体放置。

## 供隔离启动器使用

单独构建 `--features window-check --bin exa`。由[专用启动器](../../docs/r10/native-window.md)在新建的非输入桌面启动，禁止直接在活动桌面运行。普通 `desktop` 构建不包含验收驱动。启动器隔离用户目录和临时目录，传入以下变量。

| 变量 | 约定 |
| --- | --- |
| `EXA_R10_DESKTOP` | 必须等于窗口线程所在桌面名。拒绝 Default、当前输入桌面及无法核验的桌面。 |
| `EXA_R10_WINDOW_CHECK` | 本工作树 `target` 内尚不存在的输出目录绝对路径，父目录已创建。拒绝复用。 |
| `EXA_R10_ADAPTER` | 启动器指定的 Vulkan 硬件全名。记录实际设备和驱动，拒绝软件设备及名称不匹配。 |
| `EXA_R10_NATIVE_MENU` | 菜单验收专用，值为 `1` 且游戏无参数。离线漫游必须省略此变量且只传 `--demo`。 |
| `EXA_R10_NATIVE_QUALITY` | [离线画质切换](../../docs/r10/native-quality.md#实窗切换画质)专用，值为 `1` 且游戏无参数，与其他模式互斥。 |
| `EXA_R10_NATIVE_WORLD` | 单人生存验收专用，值为 `1` 且游戏无参数。与菜单验收变量及 `--demo` 互斥。 |
| `EXA_R10_NATIVE_INDUSTRY` | 工业沙盒验收专用，值为 `1` 且游戏无参数。不得同时设置菜单、生存变量或传入 `--demo`。 |
| `EXA_R10_NATIVE_UTILITY` | 生存供水供电验收专用，值为 `1` 且游戏无参数。与其余模式互斥，只接受本轮一次性存档副本。 |
| `EXA_R10_NATIVE_STATION` | 岸边建站专用，值为 `1` 且游戏无参数。与其余模式互斥，只接受本轮全新的原料起点。 |
| `EXA_R10_NATIVE_OPERATION` | 岸边站点投产专用，值为 `1` 且游戏无参数。只接受经独立核验的已停服建站副本，与其余模式互斥。 |

验收使用同一个窗口循环。漫游、菜单、单人生存各限 90 秒，工业沙盒和生存供水供电子进程各限 210 秒，工业沙盒启动器 Job 限 240 秒。窗口系统的焦点、DPI 和尺寸事件单独记录，不把虚拟失焦计为真实切窗。启动器须另设进程超时，以处理驱动或系统调用无响应。

### 生存岸边建站

进入「单人游戏 → 生存世界」，左击取得视角控制，按 Tab 再按 C。从木板、石锤和拆解工具箱开始，逐笔准备、开工，等完成结算再继续。按[配方与站位](src/ui/world/tests/station/plan.rs)沿岸放置双罐、泵阀管线、取水机、净水器、电缆和发电机。核对取水机旁的水源、两个接罐提示、相邻电缆数和普通预览隐藏水电提示。返回主菜单后重开同一生存世界，检查 15 件设备、石锤耐久 13/40、技能经验 6/0/24、余管 7、余电缆 17、原木和煤各 1。此段不装燃料。

[建站驱动](src/check/station.rs)使用 `exa-native-station-v1`。配套启动约定为 `replay_pair --native-station <id>`，仅把本轮 `utility_start` 的规范正十进制 i64 编号转换为 32 位补零小写十六进制。启动器核全 `target/r6-f0-validation/run-<十进制>/survival` 的 8 件原料档后独占创建同级空文件 `started`，复制到 `target/r10-native-<id>/user`，只把 `1.uuid` 改名为 `client.uuid`。失败也须换号。子端只读比较原件与副本，再创建 `out`。停服后核两把空锁和 v29 清单实际引用的四个区域，重开连接时背包修订归零。

窗口为 1280×800、每点 1.25 像素，子端限 210 秒，启动器 Job 限 240 秒。`out/events.jsonl` 上限 128 MiB，每行含换行最多 32768 字节，最多 2048 批输入，`result.json` 上限 8192 字节。对照[路线](src/check/station/route.rs)审核 15 张 PNG 和各自 RGBA 摘要。`tank-line.png` 从表盘背面观察，可能看不到文字，其余总览需有实际文字绘制。候选行和绘制数不能证明文字无遮挡。第三轮单人实窗及实录复验通过，15 张原图、210 组替图和视角限制见[建站实测](../../docs/r10/native-station.md#实测记录)。

### 生存供水供电

进入「单人游戏 → 生存世界」，首次左击只控制视角。瞄准发电机按 E，选第 12 格煤矿石并装入一件。先取消弃料，在净水器上启动并查看供电不足，尝试整批取 64 份应被拒绝。启动发电机后，3.25 L 原水能制出 6 份饮用水，取走 3 份，再依次停净水器和发电机。确认弃置会损失余下的 958200000 mJ 燃料。排空原水先取消，再次打开确认页，展开详情核对余下的 0.25 L 原水及 20900 J 内能，确认后不返还物品。返回主菜单再进同一世界，随身和机内应各有 3 份水，两台机器均已停机，燃料和原水归零。

实窗驱动标记为 `exa-native-utility-v1`。配套启动器使用 `replay_pair --native-utility <ID>`，ID 取本轮全新 `utility_bridge_fixture` 的小写 v4 UUID 去掉连字符。禁止传目录或复用旧档。子端在创建 `out` 前只读核对本树 `target/r6-d2-validation/quic/<标准 UUID>` 与 `target/r10-native-<ID>/user`，逐字节比较 36 字节身份、v29 清单与五类归档。初始档只含 16 个唯一列（横纵坐标均为 0 至 3），区块目录只允许同代的 128 字节负载索引和 `(0,0)` 区域文件。玩家归档按文件名绑定世代，负载核对唯一玩家身份。

只在副本上运行。两次停服均同时持有世界锁和身份锁，复核身份、清单及 312 字节索引负载的根记录。进入世界后应保存 49 个唯一列（x 为 −2 至 4，z 为 −1 至 5），覆盖 `(-1,-1)`、`(-1,0)`、`(0,-1)`、`(0,0)` 四区。最终索引引用与区域文件由启动器独立复核。失败保留现场，不自动重跑。

展开原水详情后，若物质的量或内能没有完整显示，驱动下翻一次。此后两行都须完整，沿用 900 毫秒和连续三帧同框的条件。达标当帧预约截图，下一帧须两行仍同框才接受回读，随即回页首。等待最多 256 帧，紧邻的回读帧另计。两行原本完整时直接预约。

按 `events.jsonl` 的呈现序号和输入批复核八笔本人请求、回执、设备及库存。每行最多 16384 字节，合计不超过 64 MiB，最多 256 批输入。12 张图依次为 `hud`、`fuel`、`loaded`、`shortage`、`rejected`、`produced`、`claimed`、`discard`、`drain`、`details`、`reopen`、`reserve`。仅回读行有 `rgba_sha256`，解码对应 PNG，按从上到下、无行填充且含透明通道的 RGBA8 字节核对。摘要只验证像素与记录的对应关系，文字和遮挡仍须检查。非忽略 CPU 测试不覆盖实窗、回环与保存重开。

若看不到「64 份」，按 PgDn 找到完整按钮，选中后按 PgUp 回到页首核对实际领取数量。驱动仅在缺电图回读后缺少完整字形框时下翻一次。下翻后每帧 MaxPage 都须看到完整按钮。以首帧日志的 `us` 起算，至少经过 900000 微秒且按钮四边连续三帧完全相同时，立即按当帧中心悬停。此前不发输入，含首帧最多 256 帧。选择后回翻一次（MaxTop）。全程核对净水器 #3、缺电账目和本人 #2 已完成。按钮已完整显示时不翻页。制出 6 份后，点击一次「+1」，看到领取 2 份时按一次 Enter 再激活已聚焦的「+1」。看到领取 3 份后再点击领取。只有八次真实请求的释放帧记录 `after_status`，本地调量和整批拒绝均不新增请求。

[实窗路线的 CPU 回环](src/check/utility/tests/online.rs)须单独独占本机回环。按上文重新生成一次性 `utility_bridge_fixture`，设置 `EXA_UTILITY_FIXTURE` 和未创建的绝对目录 `EXA_HOST_TEST_DIR=本树/target/m8i3a4-host-<同一 UUID>`。本测试消耗该夹具，在 1280×800、每点 1.25 像素下使用生产菜单、虚拟键鼠和真实回执，模拟 GPU 就绪与截图完成，不能验证实窗像素。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check check::utility::tests::online::survival_utility_route -- --exact --ignored --test-threads=1 --nocapture
```

### 离线漫游

仅向控制器投递虚拟焦点、左击、转向和 W。失焦后不发送 W 抬起，检查恢复焦点时光标自由、再次点击后至少 180 毫秒无水平移动。随后只请求本窗口改为 961×601。

- `events.jsonl` 每行含单调时钟微秒 `us` 和对象 `data`。启动行记录桌面与 PID，设备行含 adapter、backend、kind 和驱动。逐帧行以 `present` 从 1 编号，含尺寸、DPI、相机、身体、捕获、近区、绘制和回读状态。虚拟操作行含 `virtual`，尺寸请求行含 `request_size`。真实窗口事件使用 `os_focus`、`os_dpi`、`os_size`。
- `before.png` 和 `after.png` 来自缩放前后已完成回读的实际呈现纹理。启动器单独核对尺寸、像素、顺序与进程退出。
- `result.json` 只在控制器达到 Exited、无待关停任务、释放捕获且桌面复核通过后产生，对应日志最终行的 `data`。失败时保留现场，不能凭已有截图判定通过。

### 菜单与河谷

菜单验收使用全新的 `target/r10-native-<32 位小写十六进制标识>/`。启动器创建空白 `user/`，客户端创建 `out/`。驱动在派发前复核隔离条件，拒绝任何启动世界或连接请求。虚拟键鼠和文字走实际控件，点击取自当帧排版的物理坐标，不访问系统输入、剪贴板、输入法或音频设备。

- 依次回读 `home.png`、`river.png`、`single.png`、`multiplayer.png`、`settings.png` 和 `small.png`。前五张为 1280×800。首页两次取样的河谷时钟至少相隔一秒。方向键和 Enter 打开单人，Esc 返回，点击多人，Tab 到玩家名称，预编辑、确认并投递同批重复字符，检查最终只显示一次合成名称。设置页将缩放从自动改为 100%，重读 `user/settings.cfg`。请求窗口缩至 961×601 后返回首页，回读小窗并点击退出。
- `events.jsonl` 沿用启动、设备、系统事件和最终行。虚拟输入行的 `after_present` 指刚完成的呈现调用，输入在下一帧处理。逐帧 `page`、`focus`、`scale_percent` 为布局入口状态，`after_*` 为处理 `action` 后的状态。焦点只记控件标签。合成文字按实际布局核对，日志只记 `preedit` 和 `committed`。用 `seconds` 核对河谷动画时间，用 `png` 匹配完成回读的表面。成功报告带 `profile=exa-native-menu-v1`。
- CPU 测试可查两档 DPI 的控件命中、指令顺序、设置回读和截图计划。缺少系统中文字体时，仅测试代码允许用缺字框继续检查布局和交互，不能据此判断真实字形、字宽或文字可读性。普通客户端和实窗验收仍要求安装可读的中文字体。水面变化、文字可读性、实窗缩放和退出仍须由独立启动器结合实际图像与进程记录审核。

### 单人生存、聊天和重开

客户端验收标记为 `exa-native-world-v1`。仅供配套的 `replay_pair --native-world <新标识>` 在非输入桌面启动固定的 `target/debug/exa.exe`。启动器核验、实窗图像和复跑命令见[单人生存实窗验收](../../docs/r10/native-world.md)。沿用菜单验收的全新运行目录和设备约定，子进程只增加单人生存模式变量，省略菜单模式变量。不要在日常用户目录直接启动验收版。

启动器将 HOME、USERPROFILE、APPDATA、LOCALAPPDATA、TEMP、TMP 都指向空白 `user/`。分别将 `EXA_SAVE_PATH`、`EXA_IDENTITY_PATH`、`EXA_CERT_PATH`、`EXA_SETTINGS_PATH`、`EXA_COLUMN_DESIGN_PATH` 设为其中的 `world3d.bin`、`client.uuid`、`cert.der`、`settings.cfg`、`column-design.json`。生存模式直接使用覆盖路径。驱动预先核对目录、重解析点和启动环境，在控制器进入世界前绑定身份。只准菜单启动本机生存模式，默认种子 12345。生产单人服绑定 `127.0.0.1:0`，客户端使用系统分配的临时端口，按本次内存证书校验 TLS，不写证书文件。

- 在首页点「单人游戏」，Tab 聚焦并点击「生存世界」。两次进场都等到权威角色、输入确认和近区 49 列 392 段就绪。首次在画面中心点击只捕获视角，按 9 等待权威选中第九格。Tab 打开背包，查看身体和随身制作，各自返回背包，再点击「行动记录与聊天」。
- 合成预编辑「河」、确认「河谷」并附带同批重复文字。按住 W 等待权威 tick 推进，松开并输入 7。回车发送「河谷w7」，核对水平位置、选格、单条本人服务器回显及实际布局。Esc 关闭记录，再从游戏菜单返回首页。等待停服、清单提交和世界锁释放。同档重开要见新会话来源、相同身份及生命代、恢复的第九格、无旧聊天。再回首页，等待第二次保存并点击退出。
- `out/events.jsonl` 沿用微秒时间和呈现编号，每行内容最多 8192 字节，总计最多 64 MiB。虚拟事件最多 64 批，`batch` 与 `after_present` 关联输入和上次呈现。按钮分开记录按下与释放，`pixel` 取实际布局文字中心乘 `ppp`。帧行的 `layout` 记录入口面板、编辑和输入归属及可见文字坐标，`page` 只表示菜单，`after_*` 表示本帧派发完成后的状态。`authority` 记录会话、来源、玩家号、生命代、tick、ACK、零基选格、修订、权威与预测位置、回显次数和时刻。日志不保存 UUID 或证书。
- 依次检查 `hud.png`、`inventory.png`、`body.png`、`craft.png`、`chat.png`、`reopen.png`。成功时 `result.json` 与末行数据一致，两次停服且控制器已退出。失败时保留已有记录，能安全写入时另记失败阶段。仍需独立核对原图、存档、网络边界和进程退出。近区就绪不代表 2 公里远景完整，合成输入也不验证真人键鼠或系统输入法。

### 两名生存玩家争用同一设备

[双端专项](src/ui/world/tests/station/peer.rs)在同一测试进程内启动两个独立的原生控制器，各用自己的身份副本、虚拟输入、生产 egui 布局和 QUIC 会话。另起本树的 [独立服](src/ui/world/tests/station/peer/host.rs)，只监听 IPv4 回环。两个客户端同时冷登录，分别核本人及对方的 ID 和位置。两人看到相同的设备修订后，各自按住同一操作。两次释放之间不轮询服务器，等两边均显示请求已入队后再接收回执。装料与领取采用相反的释放顺序，每次独立核对唯一赢家、败方的过期回执、完整背包和公开设备状态。

在仓库根目录独占本机回环，串行执行。先将 `CARGO_TARGET_DIR` 固定为本树 `target` 的绝对路径，清空 `RUSTC_WRAPPER`。用专属日志目录，玩家 UUID 留在本机，分享日志前脱敏。

```text
cargo +stable build --offline --locked --jobs 2 -p exa-server --bin exa-server
cargo +stable test --offline --locked --jobs 2 -p exa-client --test multiplayer utility::peer::prepare_peer -- --ignored --exact --test-threads=1 --nocapture
```

将本轮输出的 `UTILITY_PEER` 赋给 `EXA_UTILITY_PEER`，先用 `EXA_UTILITY_PHASE=live` 执行下列两条。两项分别恰好通过一次且核账一致后，保留同号，改为 `EXA_UTILITY_PHASE=reopen` 再各执行一次。两轮之间须保持同一服务端程序和存档，独立服重启时生成新证书。每次在两个客户端退出、服务器正常保存、三把锁和本机端点释放后才可读档。核对[独立审计](../client/tests/multiplayer/utility/peer.rs)的赢家与对应 `native-live` 或 `native-reopen` 目录的 `completed.json`，其中首个数组按装料、领取顺序记录赢家编号（0 为 Alice，1 为 Bob），第二个数组记录四台设备的修订。审计前后复核目录清单、长度、时间和 SHA256。失败保留 `target/r6-d2-validation/quic/<本轮号>`，下一次从准备新档开始。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::peer::native_utility_peers -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-client --test multiplayer utility::peer::verify_peer -- --ignored --exact --test-threads=1 --nocapture
```

实测 Alice 装入一件木材，Bob 领取 3 份水。缺电时没有扣料，通电后制得 6 份，净水耗能 1800000 mJ，机内剩 3 份，原水余 0.25 L。重开后仍为同两人和同一库存，修订为 23、2、25、4，两端均无旧回执。两次停服读档均通过。此项使用 1280×800、1 倍 CPU 布局，未验证两个独立客户端进程的实窗、像素或物理输入。

### 沙盒测试动力与传统管路回环

[沙盒专项](src/ui/world/tests/station/sandbox.rs)使用独立的本机 TLS QUIC 和 1280×800、1 倍缩放的 egui CPU 布局。串行独占回环，在仓库根目录将 `CARGO_TARGET_DIR` 固定为本树 `target` 的绝对路径，清空 `RUSTC_WRAPPER`。先保存旧的测试路径指针（若存在）。第一条命令会生成新的双客户端测试档并更新指针。须确认恰好一项通过且输出的路径与指针一致。把该路径的父目录名赋给 `EXA_SANDBOX_SOURCE`，另给 `EXA_SANDBOX_RUN` 一个不同的全新小写带连字符 v4 UUID，再执行第二条。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry industrial_flow_controls_conserve_and_emit_graphics_fixture -- --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::sandbox::sandbox_flow_with_test_power -- --ignored --exact --test-threads=1 --nocapture
```

只读核验 `target/industry-flow-quic/<源号>` 内 v29 沙盒的 70 列、四区索引与归档、两名原玩家标识及共 10 个文件。在 `target/r6-f3-validation/<新号>/play` 新建副本，使用独立身份。核对补给的 12 种增量、排空与 293.15 K 注水、泵向和测试动力提示、逆压输送、阀全关及四分之一开度、停泵、重开并再次启停。按每次客户端更新核两罐总量，停流时另核两个世界秒内液量不变。两次停服检查双锁、源档哈希和新检查点。失败也保留目录，后续仅用新号。该测试不覆盖 GPU 像素或两名原生玩家并发争用。

### 从自然出生到脚踏驾驶

在仓库根目录把 `CARGO_TARGET_DIR` 指向本树的 `target`，清空 `RUSTC_WRAPPER`，确保没有其他测试占用构建与回环。串行构建独立服务端，再运行一次精确测试。

```powershell
cargo +stable build --offline --locked --jobs 2 -p exa-server --bin exa-server
$env:EXA_DRIVE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::drive::survival_drive -- --ignored --exact --test-threads=1 --nocapture
```

只接受新的正十进制编号。测试在 `target/m9e-world-<编号>` 建立空目录，启动独立生存服，客户端用本轮证书和新身份连接。默认种子 12345，无预置部件或传送。虚拟键鼠驱动 1280×800、1 倍缩放的生产 egui 布局，逐块核对命中与背包，逐笔核对配方和工具耐久，再经 V 面板放架、装配、检查和上车。驾驶结束核对服务端确认序号、驾驶员、车体与玩家位置，退出后检测双锁。失败时保留本轮目录，后续使用新号。此项不验证实窗像素、发动机或其他种子的路径。

成功停服后保留同一 `EXA_DRIVE_RUN`，用服务端读档核背包余料、锤耐久 31/40、车辆位置与模块，以及零燃料收支。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_drive -- --ignored --exact --test-threads=1 --nocapture
```

### 车辆工坊和私人委托

沿用上面的构建环境和独立服务端。执行下列命令时，每一步须恰有一个测试通过，确认测试进程退出后再继续。出现错误时保留现场，后续另用全新编号。

```powershell
$env:EXA_WORKSHOP_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::prepare_workshop -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::native_workshop -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_workshop -- --ignored --exact --test-threads=1 --nocapture
```

[准备测试](../server/src/voxel/personal/tests/workshop.rs)在 `target/m9f-world-<编号>` 新建生存存档，预置 18 名居民、17 份有效委托、部件和后轴耐久 85 的旧车，重开确认无遗留请求。[桌面路线](src/ui/world/tests/station/workshop.rs)在同一测试进程中使用两个独立控制器与身份，经本机 TLS QUIC 连接独立服务端。交易者以 3 份木板换 1 份绷带，查看 16+1 项委托并刷新。建造者没有这些委托，提交 19 次车辆请求。逐次核对本人等待和结果、背包及双方所见车辆。带油拆机应被拒绝，货箱第 9 格存二取一再取一。弃油提示先用 Enter 验证默认取消，重新打开再点确认。最后修复并拆回旧车。[停服审计](../server/src/voxel/personal/tests/workshop/audit.rs)独立读回两人库存、委托归属、车辆和燃料账。

实测工坊编号 `1797887382353`，第 8 次请求被拒后车辆和背包均保持修订 7。停服仅存 2 号车，修订 13，装入与弃置各 60000000 mJ。自然驾驶编号 `1797886917495`，62 次采掘、两次移格、8 次制作和 6 次车辆回执，驾驶位置沿负 Z 方向移动 1.3925 米。两项均为 CPU 布局与独立服回环，未覆盖双客户端进程争用或 GPU 实窗。保持独立验证，运行结果不计入 [R7 历史轮次](../../docs/r10/test-matrix.md)。

### 双进程货格与驾驶座争用

沿用自然驾驶的独立服务端构建和隔离环境，串行执行以下三步。每步须恰好通过一项，出错时保留整轮并停下检查。只用新编号启动，子测试由 `cargo_race` 启动。

```powershell
$env:EXA_CARGO_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::contest::prepare_contest -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::contest::cargo_race -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_cargo -- --ignored --exact --test-threads=1 --nocapture
```

[夹具](../server/src/voxel/personal/tests/workshop/contest.rs)在 `target/m9g-world-<编号>` 准备两个独立身份和一辆可上车的脚踏车。[父测试](src/ui/world/tests/station/workshop/contest.rs)启动独立服务端和两个独立客户端测试进程。[双方](src/ui/world/tests/station/workshop/contest/route.rs)用真实控制器及虚拟输入，按住同一按钮后同步，在下一次轮询网络前释放。两份待发票据必须同为车辆 1 修订 6、第 9 格取一块木板。分别确认一胜一负、双方物品账和重查空箱。再争用修订 7 的同一驾驶座。验证驾驶员身份、移动确认、停稳下车和两端停车位置。三进程退出后复查三把锁，最后按身份独立读档核对唯一发放、空货箱、停车位置、燃料与车辆修订。

实测 `1797887911126`，玩家 1 取得木板，玩家 2 重新检查后上车，输入确认从 126 到 178，待确认项清零。两端停车位置均为 [16.5, 7, 15.112501]，下车后修订 51。服务端只读复核前后 40 项清单一致。覆盖本机 TLS QUIC 和 1280×800、1 倍缩放的 CPU 布局，未覆盖弱网及双实窗。

### 双进程地面拾取与分页边界

[双客户端测试](src/ui/world/tests/station/workshop/drops.rs)用本机独立服务端、两个桌面测试进程和虚拟输入。[存档布置及复核](../server/src/voxel/personal/tests/workshop/drops.rs)限本树 `target/m9t-world-<编号>`，使用平地和两名独立生存角色。清空 `RUSTC_WRAPPER`，设置本树 `CARGO_TARGET_DIR` 和全新正十进制 i64 编号 `EXA_PICKUP_RUN`。先设 `EXA_PICKUP_COUNT=1026`，再用新编号和 `100000` 重走。独占本地回环和 Cargo，逐条串行，每条测试须恰好通过一项。只有前一阶段成功退出并释放世界和两份身份锁后才能读档和重启。失败保留现场并换新编号。

```powershell
cargo +stable build --offline --locked --jobs 2 -p exa-server --bin exa-server
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::drops::prepare_drops -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::drops::drops_live -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::drops::stopped_drops -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::drops::drops_reopen -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::drops::stopped_drops -- --ignored --exact --test-threads=1 --nocapture
```

- 编号 `1797893007238` 中，拾取者两次按 G，先取绷带再取石头。双方在第 52、55 拍看到 1025、1024 件。分组从 4 减到 3，随后全部切回独立实例。
- 编号 `1797893031682` 中，十万件分四种高度，含两个共用回退模型的旧名称及最大 u32 编号。第 56 拍双方均只移除编号 1，绷带批次末件移至首位，其余顺序按权威列表核对。拾取者绷带从 2 份增到 3 份，旁观者不变。
- 两轮均[逐行对照](src/ui/world/tests/station/workshop/drops/check.rs)物品名、编号、位置与渲染索引。两端断线清空后重连，库存修订归零、原候选失效。重启使用新证书，两次停服分别读档并核对物品和背包。本项止于 CPU 投影，未测实窗帧率、设备上传或弱网。

[双窗口驱动](src/check/drops.rs)仅编入 `window-check`，要求独占的 `EXA_R10_NATIVE_DROPS=1`、无参数及两个隔离桌面。只有拾取者能发 G，且须等双方完成上一张图的回读。每个窗口单独记录实际提交的实例数、写入字节、释放批次和绘制调用。1024 件时 CPU 使用独立实例，GPU 仍按三种外观合并绘制。检查断线清空后再登录，分别回读近景、全景及重连画面。上述 CPU 回环没有运行此实窗路线。

### 双进程失温、遗物救援与继任

沿用上节的独立服务端构建和隔离环境，用新编号逐条执行，每步应恰好通过一项。两个测试客户端由父测试启动，不单独调用 `rescue_participant`。

```powershell
$env:EXA_RESCUE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::rescue::prepare_rescue -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::rescue::rescue_pair -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_rescue -- --ignored --exact --test-threads=1 --nocapture
```

[冷区夹具](../server/src/voxel/personal/tests/workshop/rescue.rs)在 `target/m9j-world-<编号>` 创建两个身份，用体温积分将第一名角色降到重度失温，设置生命值 4。第二人的背包只够再装一份口粮。另有非忽略测试将部分拾取后的世界保存并从磁盘重开，验证第一人仍在等待继任、第二人看不到死因，提交两次原代继任也只产生一名新角色。

[独立客户端](src/ui/world/tests/station/workshop/rescue.rs)执行 V 刷新、死亡关闭面板和释放光标、G 部分拾取、满包再取和死者重连。重连后旧按钮请求应失效，重新点击创建下一代，在轮询新快照前再次点击应无请求。第二代主动捕获后取回余物，双方都应看到遗物消失。再次按 G 不得增加背包修订。[停服审计](../server/src/voxel/personal/tests/workshop/audit.rs)用两份初始背包逐格核对两代的三根撬棍、口粮、饮水和绷带。

实测 `1797888896462` 用时 13.75 秒。第二人取一份口粮后仍有四格遗物，继任者最终有两根撬棍、三份口粮、四份饮水和四份绷带。三把锁释放，停服复核前后 35 项清单一致。另用 `1797888790887` 复验共用的[双进程启动器](src/ui/world/tests/station/workshop/pair.rs)，货格与驾驶座争用及停服审计通过。两条路线覆盖独立服务端、本机 TLS QUIC、虚拟输入和 CPU 布局。双实窗的字形遮挡与像素仍待核对。

### 双进程远行仓库

按上节的独立服隔离方式使用全新编号，依次执行以下五条精确命令。每条只跑一次、恰好通过一项。首次审计通过才按同号重开。保留失败现场，重试须从新的夹具开始。

```powershell
$env:EXA_WAREHOUSE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::expedition_tests::native::prepare_warehouse -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::warehouse::warehouse_live -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::expedition_tests::native::audit_live -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::warehouse::warehouse_reopen -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::expedition_tests::native::audit_reopen -- --ignored --exact --test-threads=1 --nocapture
```

[服务端](../server/src/voxel/expedition_tests/native.rs)在 `target/m9k-world-<编号>/initial` 保存独立起点，沿用仓库守卫战和两人脱水夹具。两个新身份各有初始物品、两点生命和 60 秒脱水宽限。[独立桌面进程](src/ui/world/tests/station/workshop/warehouse.rs)各自瞄准工具箱按 E，以 Shift 点击第一格，按下后双方停止轮询，确保同修订提交。只有胜方获得旧撬棍。败方收到拒绝后用第 3 格饮水，胜方脱水死亡，另一人用 G 取回五格遗物。继任者在出生区只拿到新的初始物品。两端先断线重连，再随独立服重开。停服时核对所有原有容器和每份客户端报告，按格比对工具身份、耐久、数量与角色代数。

实测 `1797889117604`，初次运行 65.32 秒，重开 3.50 秒。第一人取得旧工具后脱水死亡，第二人取回两件初始工具及旧工具。两次审计分别核对 4 和 6 份报告、23 个原有容器，审计前后 64 项和 77 项清单各自相同。两轮分别重建服务端进程和两个客户端进程，证书不同，退出后三把锁可独占，本机采样未发现残留进程或端点。检查覆盖 1280×800 的 CPU 布局和本机 TLS QUIC，未验证双实窗画面。

### 双进程城堡守卫与工具箱

按自然驾驶一节构建独立服务端并隔离环境。使用全新编号，从空目录创建沙盒和两个客户端身份。四步串行，每步须恰好通过一项，保留失败现场。第一次停服审计通过后才可按同号重开。

```powershell
$env:EXA_COURT_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::court::court_live -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::zombie_tests::audit_live -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::court::court_reopen -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::zombie_tests::audit_reopen -- --ignored --exact --test-threads=1 --nocapture
```

[两端](src/ui/world/tests/station/workshop/court.rs)在本机 TLS QUIC 中以虚拟键鼠聊天、传送和近战。观察端核对横向相差 48 与 49 格时的可见性。攻击端引守卫从第 −25 列追到第 −24 列，双方核对静止无声、追逐时重踏和拖步声部的 PCM 峰值、共同看到的伤害及击杀后停声。两人打开同一工具箱，仅攻击端取走耐久 35 的撬棍。两端分别重连，随后连同服务端重启。[停服审计](../server/src/voxel/zombie_tests.rs)从 `target/m9l-world-<编号>` 读取存档和双方报告，与重新生成的出生记录、容器和物品核对。此项使用内存音频和 CPU 布局，未检查声卡输出或实窗。

### 双进程争料与并行制修

按上节的独立服隔离方式使用全新编号，依次执行以下五条精确命令。每条只跑一次、恰好通过一项。首次审计通过才按同号重开。保留失败现场，重试须从新的夹具开始。

```powershell
$env:EXA_CRAFT_FIRST = '1'
$env:EXA_BENCH_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::crafting_peer_tests::native::prepare_bench -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::bench::bench_live -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::crafting_peer_tests::native::audit_live -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::bench::bench_reopen -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::crafting_peer_tests::native::audit_reopen -- --ignored --exact --test-threads=1 --nocapture
```

[起点](../server/src/voxel/crafting_peer_tests/native.rs)位于 `target/m9m-world-<编号>/initial`，使用生存模式，预置一块石头、两份随身材料与工具，清除附近敌人。编号 1 为机械师，临近脱水，编号 2 为木匠。两人各自以虚拟键鼠在原生桌面进程中打开同一箱子，按下 Shift 点击后都停在修订 0，直到双方提交。可用新的整轮把 `EXA_CRAFT_FIRST` 改为 `2` 或清空。它只调整发送先后，胜负由服务端决定。

[制作测试](src/ui/world/tests/station/workshop/bench.rs)要求只有胜方制成石刀。机械师制撬棍时断开，重连后用原票据尝试开工和取消，超过原完成时刻仍无扣料。之后两人同时制撬棍和小修第 5 格的撬棍。机械师脱水死亡后留下一个遗物包，继任者选为医护员。木匠保留原技能和修理结果。[停服审计](../server/src/voxel/crafting_peer_tests.rs)用双方的世界秒与剩余步数核算必然重叠区间，检查箱子、技能、遗物、背包和七个不同工具身份。此项使用 CPU 界面布局和本机 TLS QUIC，未验收实窗画面。

### 出生补给、野果与短休

在默认出生地按 K 领取应急补给。按 3 选饮用水，口渴时按 U。按 Tab 打开背包，选中第 2 格口粮后点「食用一份」。回到世界并点击画面，瞄准河面时看「水面 · H 饮水」，按 H 直接喝水，背包数量不变。瞄准草地采果后，提示会显示还要等几秒。按 Z 短休，打开背包或暂停菜单时，世界仍在运行。回到世界重新点击捕获后，按 Z 结束，或跳跃打断短休。

[单人回归](src/ui/world/tests/station/drive/provisions.rs)使用全新正十进制 i64 编号 `EXA_NEEDS_RUN`，在本树 `target/m9p-world-<编号>/survival` 生成新档。独占本机回环，串行运行第一条，仅在通过并退出后以同号运行[停服审计](../server/src/voxel/personal/tests/workshop/audit.rs)。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::tests::station::drive::provisions::natural_provisions -- --exact --ignored --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_provisions -- --ignored --exact --test-threads=1 --nocapture
```

编号 `1797891781011` 核对 8 次本人回执。背包拦截 U，背包和暂停菜单都拦截 Z，两种界面下短休倒计时均继续。关闭后按键取消一次，再次短休后跳跃中断。同身份重开和服务端读档均记录 5 组物品，补给剩 1796 秒、采果剩 297 秒、疲劳 4。按下食用按钮时字框横移 1 逻辑点，测试保持虚拟指针不动，核对按下时没有发请求和释放后只扣一份。CPU 布局与 TLS QUIC 回环未覆盖实窗像素。

### 雪地庇护与恢复

[雪地回归](src/ui/world/tests/station/drive/provisions/shelter.rs)使用原有[三面墙与雪地布置](../server/src/voxel/thermal.rs)，新探索区使用默认种子。设置全新的正十进制 i64 编号 `EXA_SHELTER_RUN` 和 `EXA_V7=1`，独占回环按顺序运行，每条必须恰好通过一项。关闭天气对照时改为 `EXA_V7=0`，换新编号从第一步开始。原件在 `target/m9q-source/run-<编号>/survival`，只启动独占新建的 `target/m9q-world/run-<编号>/survival` 副本。第三步仅在停服和双锁释放后执行。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::thermal::tests::prepare_native_shelter -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::tests::station::drive::provisions::shelter::cold_shelter -- --exact --ignored --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_shelter -- --ignored --exact --test-threads=1 --nocapture
```

编号 `1797892046309` 和 `1797892069557` 分别开启和关闭天气表现。露天每秒降 0.02°C，右键放木板封顶后每秒升 0.02°C，按 Z 短休时每秒升 0.05°C。体温达到 35°C 后恢复回血计时，生命值从 81 升到 82。左键拆顶回收木板，短休中断，重新降温。两次停服读档均为 35.48°C、疲劳 3，原木板已回收。此项验证虚拟输入、CPU 布局和服务端读数，不覆盖天气实窗或扬声器输出。首次试跑目录时间戳变化，保留诊断记录，后续两次在原件清单稳定后开始并核对文件及目录不变。

### 敌人接触、包扎与短休

[急救回归](src/ui/world/tests/station/drive/provisions/aid.rs)沿用新档采集和短休操作。使用本树 `target`、空 `RUSTC_WRAPPER`、独占本机回环和全新正十进制 i64 编号 `EXA_AID_RUN`。首项通过且双锁释放后才运行同号[停服读档](../server/src/voxel/personal/tests/workshop/audit.rs)。两项各须恰好通过一条，存档位于 `target/m9r-world-<编号>/survival`。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::tests::station::drive::provisions::aid::natural_first_aid -- --exact --ignored --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_aid -- --ignored --exact --test-threads=1 --nocapture
```

编号 `1797892435289` 中，角色接近敌人受击后生命值降至 96，左腿损伤 16、流血 1 级。经聊天输入 `/spawn` 撤回，鼠标选腿开始包扎，键盘取消和再次包扎后跳跃均未耗材。关闭面板会重置选区，重新以方向键选左腿，治疗完成时第 9 格绷带从 4 份降至 3 份，流血停止。短休后生命值 97、损伤 12，重开及停服读档均一致。此项覆盖虚拟输入、CPU 字框和单人 TLS QUIC，未核验实窗像素。

### 第一代死亡与遗物取回

[自然继任回归](src/ui/world/tests/station/drive/provisions/aid/legacy.rs)从新档开始完整重走前述急救路线。设置本树 `target`、空 `RUSTC_WRAPPER`、全新的正十进制 i64 编号 `EXA_LEGACY_RUN`，独占本机回环。第一项通过且双锁释放后才运行同号停服读档，各须恰好通过一条。存档位于 `target/m9s-world-<编号>/survival`。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::tests::station::drive::provisions::aid::legacy::natural_succession -- --exact --ignored --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_legacy -- --ignored --exact --test-threads=1 --nocapture
```

编号 `1797892727462` 中，第一代在聊天草稿未发送时死亡。死亡界面收起背包、快捷栏和聊天，重开保留死因、时地、体征和一个 5 格遗物包。连续确认两次只发一笔继任请求，第二代须重新点击捕获，旧追踪按钮失效。回程 54 次攻击输入中有 6 次命中，新撬棍耐久 54，原撬棍耐久 60。按 G 取回遗物后再按一次，背包及修订不变。停服读档确认角色生命值 100、两把撬棍身份不同，附近无遗物包。首轮错误地要求新撬棍耐久不变，保留失败日志，后续按命中扣耗核验。该次运行未核验 GPU 画面、音效或多人争用。

M12a 从急救存档重开后，用[同帧检查](src/ui/world/tests/station/life.rs)跟踪受伤直至遗物取回。仅在测试进程内静音世界声，保留界面声。编号 `1797911274318` 中，生命值从 97 降至 93，受伤帧两侧各有一条完整红边、5 个粒子，48 kHz 双声道虚拟队列从静音变为峰值 0.06672。第一次死亡及重开死亡首帧均无手持物、动作、粒子和界面声。第二代首帧无旧提示音，主动点击后显示新撬棍，地面投影中的遗物包从一个变为零。停服审计确认新旧撬棍耐久 51、60，审计前后 18 项一致。证据在 `target/m12a-succession-1797911119746` 的 `04-*` 和 `05-audit/`。首轮采样脚本未匹配 Cargo 新的测试路径，中途才补采，保留记录。复验按本树测试 PID 核对三次连接并确认退出后无残留，采样不覆盖间隙。此项只核 CPU 场景、界面图元和内存混音，未验音频设备或双端。遗物包按权威位置的 16 米范围同步，继任者出生时可能还看不见，回程进入范围后才要求同一遗物包出现。另见 [M12b 死亡与继任实窗](../../docs/r10/native-life.md)的两次登录、八张截图和独立审核。另有 [M12e 双客户端救援](../../docs/r10/native-rescue.md)，可在独立生存服验证帮手部分拾取、满包拒绝和原角色重连后的继任。

### 新档采集、制作和收纳

本轮用默认种子，不发放原料或工具。设置本树 `target`、空 `RUSTC_WRAPPER`，保持本机回环和 Cargo 独占。每轮使用全新正整数编号，只有前项通过且已退出时才能运行同号审计。

```powershell
$env:EXA_PRACTICE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::tests::station::drive::practice::natural_crafting -- --exact --ignored --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_practice -- --ignored --exact --test-threads=1 --nocapture
```

[自然生存流程](src/ui/world/tests/station/drive/practice.rs)用虚拟输入从出生点走到松树下，采下七格木材，挖到岩层并开出放箱的凹槽。木工经验从 6 升至 10 时核对货架由锁定到解锁、之后加工木板耗时由 60 步降到 54 步。收起面板核对石锤制作倒计时，切换石锤和石刀核对 HUD 及手持模型键。存入箱子的 10 块木板不可用于制作，非空箱不能破坏。取出材料后收回空箱，制作货架并从两个同格箱子中拆掉一个。重开核对身份、全部格位、工具、经验和凹槽。

[停服审计](../server/src/voxel/personal/tests/workshop/audit.rs)读取 `target/m9o-world-<编号>/survival`。核对开采位置、没有残留箱体、三件工具身份互异、物品数量和第一代经验。实测 `1797891154689` 通过，开采 15 格，石锤还剩 34 / 40 耐久，木工、急救和机械经验分别为 24、0、2。审计前后 19 个目录与文件条目不变。此项使用 CPU 布局及本机 TLS QUIC，未测手持工具的屏幕像素。

### 城堡拆解与修理

使用本树 `target`、离线 stable、空 `RUSTC_WRAPPER` 和独占的本机回环。依次执行三项精确测试，确认前项恰好通过一项才继续。失败保留现场，重测使用全新编号。

```powershell
$env:EXA_SALVAGE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::salvage_tests::salvage_start -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check ui::world::tests::station::workshop::salvage::castle_salvage -- --exact --ignored --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::salvage_tests::salvage_audit -- --ignored --exact --test-threads=1 --nocapture
```

[服务端夹具和停服审计](../server/src/voxel/salvage_tests.rs)使用 `target/r5-f2-validation/run-<编号>`，城堡守卫已被击败，两名生存角色预置不同的工具。[桌面流程](src/ui/world/tests/station/workshop/salvage.rs)通过同一个虚拟输入控制器依次进入两名角色的单人会话，再各重开一次。测试逐笔对照工具身份、磨损、经验、库存和修订，并悬停核对工具完整编号。

实测 `1797890859884` 中，首名角色拆床获得 6 块木板和 2 份布料，制成绷带后共 3 份。第二名角色尝试破坏非空工具箱被拒，取出旧撬棍后拆箱，以回收的 2 份废金属修理。取消不结算，完成后旧撬棍耐久从 35 升至 59，初始撬棍仍为 60。停服审计核对两名角色、原址、守卫与桌面报告，审计前后目录及文件内容未变。此项覆盖 egui CPU 布局与本机 TLS QUIC，未覆盖实窗像素或同时在线。

### 居民委托、公告与重新连接

沿用工坊的独立服务端构建、隔离环境和单次运行约束。先准备一份未接委托、初始背包和一辆脚踏车。每个命令只运行一项。

```powershell
$env:EXA_RELIEF_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::relief::prepare_relief -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features window-check --bin exa ui::world::tests::station::workshop::relief::native_relief -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_relief -- --ignored --exact --test-threads=1 --nocapture
```

[夹具](../server/src/voxel/personal/tests/workshop/relief.rs)和日志位于 `target/m9h-world-<编号>`。[桌面测试](src/ui/world/tests/station/workshop/relief.rs)以同进程两个控制器核对居民和车辆 HUD、公开公告的每个字段（各自的同步时刻除外）、私人追踪与独立回执。失焦时关闭面板，恢复焦点后先验证 V 无效，再首击捕获。重新连接前留一份未发出的刷新请求，重连后核旧票失效、三个通道为空、物资和声望保留。

实测 `1797888195732`，木板不足时交易被拒，背包修订保持 0。交付两份饮用水得到两份绷带，背包修订 1，河谷声望 1。双方所见委托依次为已发布、已接取、等待，驾驶与下车后车位一致。[独立读档](../server/src/voxel/personal/tests/workshop/audit.rs)核实居民剩 6 份绷带、2 份水，冷却至世界时刻 1029。此项覆盖 CPU 布局和本机回环。未验双实窗、长时间补给和超时违约。

### 工业沙盒、仪表和设计文件

工业路线使用 `exa-native-industry-v1`。仅由配套启动器 `replay_pair --native-industry <新标识>` 启动。沿用单人生存的独立桌面、空目录、身份、回环与内存 TLS 证书，选择「沙盒世界」。每轮用新的 32 位小写十六进制标识。禁止直接启动验收版。

1. 首击捕获视角，输入 `/industry kit`。核对补给回执和快捷栏。按 B 将常压罐调到直径 3 米、高 4 米，查看受阻和有效预览，右键放置后应少一件。近看表盘，按 E 复核液量和压力。另建一台泵，在检查页启动，等同一台泵的修订增加且开关回读为开启。
2. 按 J 计算默认设计。收到匹配报告后保存，等保存成功再把理想板数从 6 调到 7。重新导入应恢复 6 块，选「用于建造」，手持蒸馏塔按 B 复核塔高和进料板。只有工业模式接受新生成的 `user/column-design.json`，不接受残留的原子写入临时文件。
3. 查看暂停和设置背景中的仪表。返回主菜单并等待停服，再开同档核对身份、设备编号、规格和泵状态。再次停服后退出。

选址时保持原地，从脚下格向不同高度转动视角。射线可能先碰到凸起的侧面，实际落点以同帧预览为准。罐表应面向玩家，文字留在准星右边，泵放在另一侧。找不到合适位置时停止验收。

仅在获准独占本机回环时，用全新的本树 `target` 下绝对路径作为 `EXA_HOST_TEST_DIR`，单独运行 `cargo +stable test --offline --locked --jobs 2 -p exa-desktop --bin exa --features window-check check::industry::tests::online::sandbox_sites -- --exact --ignored --test-threads=1 --nocapture`。该测试会启动单人沙盒，检查真实放置、检查页、泵回执和 CPU 文字投影，退出时保存并停服。不会生成实窗截图。

按 `out/events.jsonl` 的 `present`、`after_present` 和 `batch` 复核输入先后。每行上限 8192 字节，总计最多 64 MiB、256 批输入。`layout.boxes` 为可见文字的物理边界，`motion` 记录转向前眼位、弧度和目标点。`industry.drawing` 记录设备和预览绘制、仪表候选行、排版行数、字形四边形数和屏幕包围框。逐一对照 `hud`、`spec`、`blocked`、`valid`、`meter`、`inspect`、`control`、`report`、`applied`、`pause`、`settings`、`reopen` 的 PNG 和同帧权威数据。编码统计不能证明文字可见，仍须核对像素、遮挡和读数。此路线不覆盖完整工艺或双客户端争用。
