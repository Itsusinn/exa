# exa 原生菜单与游戏界面

## 进入世界

首页用 ↑ ↓ 或 Tab 选择，Enter 确认。单人沙盒和生存默认分别存档，指定存档路径后沿用已有世界的模式。多人页填写服务器地址、名称和对应的 DER 证书。连接期间可以取消。游戏中按 Esc 打开菜单，世界继续运行。返回游戏后再左击画面开始控制视角。

设置中点选或按 ← → 切换选项。单独修改阴影、粒子、全局光照或抗锯齿会切到自定义。换用其他预设后仍能切回先前的自定义画质。拖动滑块或点数字输入视野、灵敏度和世界音量。世界静音与界面音效独立。用 PgUp / PgDn 翻页，Esc 逐层返回。偏好由宿主应用，显示选项的实际效果需相应渲染模块支持。

游戏菜单的「按键绑定」可以查看和修改控制视角时的操作。选择动作后按字母键或空格，冲突时会标出占用该键的动作。Esc 取消改键，页面底部列出固定操作并提供恢复默认按键的按钮。

## 桌面接入

默认只生成 CPU 界面。启用 `gpu` 后，`painter::Painter` 可把同一份 egui 0.37.0 输出叠加到 wgpu 31.0.1 场景。桌面负责平台输入、剪贴板、IME、帧提交和控制器副作用。

1. 用 `theme::fonts::install_windows` 初始化一次。优先读取 Windows 已安装的微软雅黑 UI，依次尝试微软雅黑、Noto Sans SC、思源黑体、等线和宋体。缺少粗体时标题沿用常规字重。没有可用的中文字体时，请在启动器显示返回的目录和安装提示。禁止把系统字体复制进资源或发行包。egui 与 epaint 使用 MIT 或 Apache-2.0 许可，未启用内嵌默认字体。标志按项目原有 [exa.svg](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/materials/exa.svg) 坐标绘制。
2. 将 `Controller::open` 使用的启动参数和返回的设置值交给 `Menu::new`。同步会话后、分派事件前调用 `Menu::sync`。按顺序处理失焦、释放键和控制器的每个 Effects。菜单可见时把输入交给 egui，并让 `Controller::event` 知道事件已消费。游戏中由控制器发出 `Open(Pause)` 后调用 `Menu::pause` 并立即 `set_ui`，不再转发这次 Esc。
3. 用 `theme::pixels_per_point` 根据界面偏好、物理尺寸与系统 DPI 倍率计算有效倍率。将其写入当前 viewport 的 `native_pixels_per_point`，客户区和绝对指针坐标都除以该倍率。跳过最小化的窗口。每次显示帧调用一次 `Menu::run`，或用 `run_with` 在同一帧内绘制游戏界面。多遍布局回调里不派发命令。
4. 处理返回的 `ui` 时仅对 Some 调用 `Controller::set_ui`。关闭菜单的最后一批输入仍标记为 `consumed`，不能用它捕获鼠标。将 `cue` 交给现有 Mixer。接收 `full` 的平台输出和视口请求，按实际 `pixels_per_point` 细分形状，绘制前上传纹理，绘制后释放纹理。背景和菜单实际完成呈现后才回报 `Controller::menu_presented`，交由控制器判断两帧门槛。
5. 每帧最多消费一次 `action`。Start 调用 `Controller::start(&startup, startup.launch.mode)`，失败用 `Menu::error` 返回首页。Disconnect 和 RequestExit 分别调用 `disconnect` 和 `request_exit`，继续 tick 至首页或 Exited。Settings 调用 `apply_settings`，同步桌面偏好并更新原 `SettingsFile.values`。串行保存后用 `Menu::saved` 反馈结果，失败可重试。文件读写与控制器均由宿主管理。

## 游玩、聊天与继任

桌面已接入 HUD、行动记录和继任控件。各面板的操作约定见下文，当前可用入口和验收范围见[桌面说明](../native-desktop/README.md)。

- 黄铜色边框标记当前快捷格。换格后短暂显示手持物品，耐久不高于 20% 时保留红色提醒。生命不高于 30 时持续警告。生存模式最多突出两条危险提示，濒死时优先显示最近的致命扣血倒计时和流血。打开其他游戏面板时仍可查看生命和警告。体温旁的箭头表示升温或降温。状态页还显示服务端同步的每秒温度变化、寒冷等级和庇护状态。
- 从背包打开行动记录，或在控制视角时按 `/` 开始输入指令。滚轮或 PgUp / PgDn 翻阅记录。按 Enter 或点「发送」，以服务器回显为准。输入法选词后再按一次 Enter 发送。消息最多 512 个 UTF-8 字节。点「返回背包」保留草稿，Esc 或 Tab 关闭。切出窗口会清除草稿。离线漫游只能查看记录。
- 生存角色死亡后可以查看死因、时间、坐标和末次身体状况。点「创建下一代角色」后等待服务器确认，三秒后仍未切代可手动重试。也可以直接返回主菜单。

### 共享菜单的一帧

1. 宿主持有一个 `hud::Hud::default()`。每次会话或焦点变化后、分派输入前同步 `menu.sync(&frame)` 和 `hud.sync(&ctx, &frame, focused)`。后者返回 `Some(ui)` 时立即调用 `game.set_ui(ui)`。失焦时即使不绘制也要调用 `game.focus(false)` 和 HUD 同步，丢弃未绘制的旧输入。控制器的每次返回都按顺序处理 `Effects`。
2. 菜单优先。日志或死亡页打开时 `hud.consumes(None)` 为真，把按键、文本、IME 和鼠标交给 egui，并给 `game.event` 传 `consumed = true`，包括关闭当批及按键释放。游玩中自由指针按下时传 `hud.consumes(Some(pos))` 判断 HUD 命中，`pos` 是逻辑坐标。自由视角提示放在快捷栏上方，预留耐久警告和悬停说明的位置。捕获后交互提示跟随准星，不使用历史指针坐标。其他游戏面板另作命中与仲裁。
3. 控制器给出 `StartCommand` 后，取新帧调用 `hud.open(&frame, intent.scope, hud::Open::Slash)`，不再转发该次按键派生的 `/` 文本。背包按钮使用绘制时的作用域和 `hud::Open::Journal`。返回 `Some(ui)` 时立即同步 `game.set_ui(ui)`，再接收下一事件。输入框独占文本，避免重复消费 `Text` 和 `SubmitChat`。
4. 一帧只调用一次 `begin` 和一次 `finish`。下例的 `panel` 是当前面板，`raw` 只含本次应交给 egui 的事件。需要补充建造或设备预览时，在 `begin` 前设置 `view.hint`，使用当时已验证的文字和有效性。缺少预览时 HUD 不判断能否建造。

```rust
let frame = game.frame();
let view = hud::View::new(&game, panel, &settings);
let mut pass = hud.begin(&ctx, &frame, &mut raw, view);
let menu_out = menu.run_with(&ctx, raw, &frame, |ui| {
    if let Some(area) = pass.show(ui) {
        // Lay out other panels inside area and keep the health alert visible. Do not dispatch actions during layout passes.
    }
});
let hud_out = pass.finish(&ctx);
```

5. 保留 `menu_out.full`。菜单消费当帧时按菜单结果处理，游戏中用 `hud_out.request` 的 `dispatch(&mut hud, &mut game)` 消费一次冻结请求，然后同步 `hud_out.ui` 的非空值。不得换用新作用域重发。聊天只交给会话，发送错误见日志页的连接状态。继任以权威生命代变化为准，失败原因来自本人快照。HUD 只返回界面操作的 `Cue::Click`，受伤和快捷栏的 `Hit`、`Item` 由桌面音频模块根据权威状态变化统一触发。

## 随身物品、箱子与身体

按 Tab 打开角色面板，默认显示背包。点击页签或按 B 查看状态，按 T 查看任务。任务页列出开局五步、当前时段的生存建议与本人收到的委托，收起 F1 后仍可查看。

左击两格或拖放可移动、合并或交换，右击取半组或放一个。按住 Shift 点击可在背包和快捷栏之间快移，打开容器时改为存取。用方向键选格，Enter 相当于左键，空格相当于右键，Shift + Enter 快移。Esc 先取消选择，再关闭页面。类别按钮只高亮匹配的物品，其他格仍可操作。快捷栏固定在底部。宽屏并排显示容器和背包，窄窗点容量标签切换，矮窗点「上排」「下排」翻页。方向键自动翻页，选中的来源和数量保留在快捷栏上方。

对准箱子或储物家具按 E，等服务器确认坐标后再存取。点「存入容器」或「取到随身」按选中数量自动归位。存入时自动合并，取出可以指定随身格。等待超过三秒、容器消失或坐标改变时关闭。离线漫游只能查看随身格和行动记录。

格子左上角是槽号，下方是数量或工具耐久，右侧是图标。小格优先显示格号、图标和读数，名称见详情。耐久超过一半时显示绿色，剩余一半及以下变为黄铜色，剩余两成及以下变红。大于 999 的堆叠在格内标成 `999+`。自由鼠标悬停可看完整名称和读数，背包和容器也可用方向键选格看详情。选取半组后，绿色数字表示准备移动的数量，详情保留原始总数。问号表示没有对应图标。

生存模式可选中食物或水后点详情中的使用按钮。按 B 检查伤势，用方向键或点击选择部位，按 Enter 开始或取消包扎。页面显示优先消耗的绷带格、短休与恢复、体温和庇护、危险倒计时及服务端反馈。C 切换到随身制作。

### 桌面路由顺序

1. 保留一个 `inventory::State::default()`。失焦、断线或换角色时调用 `state.reset()` 并清除旧事件。每次 tick 及开关容器请求后调用 `inventory::sync(&game, panel)`，有返回值就立即同步宿主页和 `game.set_ui`。等待页和已开页只读控制器的访问状态，不凭上次容器快照重开。
2. 菜单、死亡页和日志优先。对 `inventory::owns(panel)` 的页面，指针交给 egui，世界侧标为已消费，键盘交给 `game.event`。正常游玩时也可把开背包、交互和生存按键产生的未处理意图送入 `state.intent(panel, intent)`。返回 `Some` 才继续路由，例如设备检查和斜杠聊天。每批只接收首个操作，已处理的 `intent.inventory` 不得再派发。关闭当批和按键释放也不能穿透。
3. 在上述共享帧的 `hud.begin` 前调用 `let mut bag = state.begin(&game, panel, &mut raw, settings.ui_sound);`，用 `bag.panel()` 构造 HUD 视图。在每遍 `if let Some(area) = pass.show(ui)` 内调用 `bag.show(ui, area, &pass)`，任务页从本帧 HUD 读取开局进度和生存建议。保留生命提示的区域，勿另开 egui 帧。
4. `Menu::run_with` 返回后只调用一次 `let out = bag.finish();`。当菜单或 HUD 已消费时丢弃冲突操作。核对 `out.scope`，用 `request.dispatch(&mut state, &mut game)` 消费 `out.request` 并处理 Effects，再同步非空 `out.ui`。日志跳转用 `hud.open(&game.frame(), out.scope, hud::Open::Journal)` 的返回值，打开提示音由 HUD 发出。其余直接反馈只播放一次 `out.cue`。保留 `out.consumed`、`out.error` 和提交错误，旧操作失效后让玩家重选。提交受理后等下一次权威发布。

### 定向验证

快捷栏、背包、箱子和拖拽预览共用 [图标目录](src/icons/catalog.rs)。只按稳定物品 ID 查找，63 种已知物品和一份未知图形各按需缓存一份矢量网格。空槽不绘制图标。新增物品时同步检查 R7 造型、[手持和掉落模型](../native-renderer/src/miniatures/catalog.rs) 与正式注册表。用 `cargo +stable test --offline --locked --jobs 2 -p exa-native-ui icons:: -- --test-threads=1` 复核 28、40 像素下的 CPU 采样、车辆部件轮廓、缩放裁切和读数。实窗仍需逐项检查中文可读性、选中边框、背包阵列、悬停和拖放。

从仓库根运行，单独为回环分配全新目录。默认和全特性 CPU 用例都使用虚拟输入，不要求安装中文字体。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
cargo +stable test --locked --jobs 2 -p exa-native-ui --lib inventory::tests:: -- --test-threads=1
cargo +stable test --locked --jobs 2 -p exa-native-ui --all-features --lib inventory::tests:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m6c-" + [guid]::NewGuid())
cargo +stable test --locked --jobs 2 -p exa-native-ui --all-features --lib inventory::tests::online::survival_pointer_transfer_and_publication -- --exact --ignored --test-threads=1 --nocapture
```

隔离生存单人服通过 IPv4 TLS QUIC 验证绷带拆分和合并、饮水回执、箱子与背包双方修订、撬棍实例和耐久，以及过期拖放与失焦保护。测试不覆盖真实窗口、字形、桌面路由、双人争用、家具搜索、实际受伤包扎或短休结算。

### 自然受伤与包扎回环

用全新隔离目录、单测试线程和虚拟输入。需要通过 `SystemRoot/Fonts` 读取系统中文字体。先在仓库根目录设置 `EXA_HOST_TEST_DIR` 为本树 `target` 下新的绝对路径，按上节独占回环。

```text
cargo +stable test --offline --locked --jobs 2 --release -p exa-native-ui --lib inventory::tests::online::aid::natural_bandage_and_reopen -- --ignored --exact --test-threads=1 --nocapture
```

[实测驱动](src/inventory/tests/online/aid.rs)在生存新档靠近敌人，受伤后经控制器发送 `/spawn`。按 1280×800、1.25 倍检查六个部位的完整字框，用文字中心按放，验证取消、跳跃打断、键盘选择和再次包扎。两次中断不扣物品，治疗仅扣第九格一件绷带。短休后左腿损伤由 16 降至 12，HP 增加一。停服后核两把锁，重开核身份、来源、所有背包格和六处伤情，确认没有残留治疗和旧回执。

Linux Release 记录见 `target/linux-r10/aid-xizGotm0/first-aid.log`，一项通过。追加七组连续两帧完整字框检查后，`target/linux-r10/aid-uZA7tbAL/first-aid.log` 精确复验一项通过。测试直接提交聊天命令，覆盖生产 egui 排版和本机 TLS/QUIC。日志编辑、实窗呈现、真实指针和显卡读回另验。

## 随身制作与职业

桌面接入后，生存角色按 Tab 打开背包，再按 C 进入制作页。点「职业与技能」查看本代技能和经验。职业每代只能选一次，选定前还有一次确认。暂不选择也能练习。

按制作、拆解和修理分类浏览本次登录的配方。宽窗可分别滚动目录和详情，窄窗选中配方后点「返回配方列表」换一项。F6 和 Shift + F6 前后切换焦点，也可使用方向键。PgUp / PgDn 翻动当前区域，Enter 或空格激活。修理和拆解先选随身格，再点「准备」核对目标、材料、工具磨损和耗时。可撤销准备，也可确认开始。只有完成才结算。移动、离地、攻击或受伤会打断行动。

搜索框支持按名称、材料和工具筛选，Enter 或 Esc 结束输入。退出输入后，C 返回背包，Tab 或 Esc 收起，/ 转到行动记录输入指令。失焦或离开制作页会撤销本地准备，停止连续制作的后续步骤，已开工的行动继续计时。重新进入可点「取消行动」。查看服务器回执时，同一编号可能先开工、再完成，也可能在较新的请求之后收到早先行动的结果。

制作、修理和拆解页会显示工具耐久和编号的末八位。把指针停在所需工具、候选目标或已选工具上可以核对完整的 32 位十六进制编号，暂时不可选的工具也能查看。

### 制作页接入顺序

1. 每个控制器保留一个 `crafting::Crafting::default()`。背包输出 `Panel::Craft` 时用 `game.set_ui(Crafting::ui())` 进入，确保焦点为 `Focus::Control`。每次失焦、离页、断线或换代立即 `page.reset()`，同步控制器焦点和实际页面，丢弃旧输入。
2. 制作页优先于背包处理本页的未消费意图。指针交给 egui，世界侧标为已消费。`page.editing()` 为真时，搜索框独占键盘输入。其余键盘事件经 `game.event` 后逐条调用 `page.intent(&intent)`。已处理的 `intent.inventory` 不重发。关闭当批的事件仍归本页。
3. 仅在制作页调用 `let mut craft = page.begin_with_tutorial(&game, &mut raw, settings.ui_sound, settings.survival_tutorial_complete);`，然后按上文调用 `hud.begin`。在同一个 `Menu::run_with` 的每遍世界回调中，若 `hud_pass.show(ui)` 返回 `Some(area)`，就调用 `craft.show(ui, area)`，保留顶部生命警告。
4. 布局完成后只取一次 `let out = craft.finish(&ctx);`。菜单或 HUD 占用当帧时丢弃冲突操作。核对 `out.scope`，处理 `out.error`，用 `request.dispatch(&mut page, &mut game)` 消费一次 `out.request` 并检查返回的 Effects。同步非空 `out.ui`。若 `out.slash` 为 `Some(scope)`，在改变作用域前调用 `hud.open(&game.frame(), scope, hud::Open::Slash)` 并同步返回的 Ui。日志打开提示音由 HUD 发出，其余操作只播放一次 `out.cue`。

### 制作页定向验证

在仓库根串行执行。每条命令都为测试分配新目录。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m6d-" + [guid]::NewGuid())
cargo +stable test --locked --jobs 2 -p exa-native-ui --lib crafting::tests:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m6d-" + [guid]::NewGuid())
cargo +stable test --locked --jobs 2 -p exa-native-ui --all-features --lib crafting::tests:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m6d-" + [guid]::NewGuid())
cargo +stable test --locked --jobs 2 -p exa-native-ui --all-features --lib crafting::tests::online::craft_confirmation_tracks_inventory_and_focus -- --exact --ignored --test-threads=1 --nocapture
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m6d-" + [guid]::NewGuid())
cargo +stable test --locked --jobs 2 -p exa-native-ui --all-features --lib crafting::tests::online::batch_uses_new_tickets_and_stops_at_shortage -- --exact --ignored --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m6d-" + [guid]::NewGuid())
cargo +stable test --locked --jobs 2 -p exa-native-ui --all-features --lib crafting::tests::online::browser_restore_and_batch_stop -- --exact --ignored --test-threads=1
```

CPU 测试用虚拟输入和不可提交的长名称样本检查多遍布局、滚动与焦点。单独的 IPv4 TLS QUIC 回环从默认种子新生存档步行采松木，使用真实目录和控件核对选职、撤销、库存变化后松键失效、失焦后拒绝旧请求、重新提交、点击取消与斜杠转入行动记录。完成结算见 [Controller 制作回环](../native-client/src/host/crafting/tests/online.rs)。未覆盖实窗、中文字体观感、硬件输入与听感、成功修理和拆解、双端争抢或继任。

## 车辆、居民与委托追踪

接入桌面后，在生存模式下控制视角时按 V。瞄准平地后核对车架来源格和放置点。瞄准车辆后先检查，再上车、装拆部件、维修或加油。弃油会永久清空余量，确认页默认选中「取消」。九格货箱按原格号存取一件或整叠。驾驶时用 W / S 前进和倒车，A / D 转向，停稳后按 V 选择「下车」。

瞄准居民后交谈，按报价交易、接受委托或交付物资。未瞄准也能看河谷和道路声望、委托坐标与剩余时间。「刷新首页」回到开头，「下一页」从本页末尾继续。车辆、居民、追踪各自显示等待、成功、拒绝或未发送。操作区和追踪区可分别滚动。Tab、Shift + Tab 或方向键移动焦点，Enter 或空格激活，追踪行仅供阅读。V、Esc 和「收起」都只关闭本地面板，需主动选择「结束检查」或「结束对话」才向服务端结束访问。

### 桌面接入顺序

1. 每个控制器持有一份 `let mut page = frontier::Frontier::default();`。每帧处理完 `game.tick` 的效果，立即调用一次 `page.observe(&mut game)`，包括面板隐藏或跳过绘制时。它独占 M7a 模型，取走车辆、居民和追踪事件，各路最近状态从 `page.feedback()` 读取。桌面不要另取回执。
2. 收到 `Open(Panel::Frontier)` 后调用 `game.set_ui(frontier::Frontier::ui())`，再取新作用域。面板打开时将控制器产生的意图逐条传给 `page.intent(&intent)`，已处理的 `intent.inventory` 不再投递。指针交给 egui，世界侧标记已消费。收起当批输入仍归本页。失焦、换页、断线或换代时立即 `page.reset()`，同步新的 Ui 并清空旧输入。
3. 仅在 V 页调用 `let mut pass = page.begin(&frame, &mut raw, settings.ui_sound);`，随后用 `Panel::Frontier` 调用 HUD 的 `begin`。在 `Menu::run_with` 的每遍世界回调中，将 `hud_pass.show(ui)` 返回的 `Some(area)` 交给 `pass.show(ui, area)`，为生命告警留出空间。
4. 返回后只调用一次 `let out = pass.finish(&ctx);`。菜单或 HUD 占用时丢弃冲突操作。核对 `out.scope`、`out.error` 和 `out.consumed`。非空 `out.request` 可用 `request.action()` 查看原操作，当帧调用一次 `request.dispatch(&mut page, &mut game)` 并处理返回的 Effects。本地切页也走这条路径，返回的 `dispatch` 为 `None`。入队后等回执，换座期间继续 tick。同步非空 `out.ui`，只播放一次 `out.cue`。

### V 页定向验证

在仓库根目录串行运行离线面板测试。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m7b-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib frontier:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m7b-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib frontier:: -- --test-threads=1
```

CPU 测试覆盖按钮票据、旧报价、失焦与重开、双遍布局、缩放滚动及 16+1 追踪分页。真实回执与重连由 [Controller 回环](../native-client/src/frontier/tests/online.rs)验证。桌面层保留 V 页、菜单、焦点及库存的输入桥接单测。以下双端到期测试保留在线页面刷新。

### 居民委托到期与重连

从根目录在隔离的本机环境串行运行。使用本树构建目录、虚拟输入和系统中文字体。每轮指定新的正整数 `EXA_EXPIRY_RUN`，设置 `EXA_HOST_TEST_DIR` 为本树 `target/` 下本轮独用的绝对路径。服务端在 `target/r10-expiry-<编号>/` 生成两份身份和一个带已认领委托的生存档。只运行指定用例，每条恰好一项通过后才进行下一步。第二轮换新编号和目录，将中间命令末尾的用例名换成 `offline_owner`，其余相同。失败保留原目录。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::expiry::prepare_expiry -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib frontier::tests::online::expiry::deadline_pair -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::personal::tests::workshop::audit::stopped_expiry -- --ignored --exact --test-threads=1 --nocapture
```

[夹具](../server/src/voxel/personal/tests/workshop/expiry.rs)在第 0 拍通过居民命令接单，用生产日历推进到第 14040 拍，保留 12 秒。另有普通测试在第 14399 拍取报价，到期后两次迟交均被服务端拒绝。[双端测试](src/frontier/tests/online/expiry.rs)使用同进程两条 TLS QUIC 连接和 1.25 倍 egui 布局。两人刷新首页，只有接单人显示饮用水追踪行。核完整字框、公开公告、私有声望、过期交付按钮、对话修订 3→4→5 和重开后反序登录。离线组让接单人断线，旁观者留服，接单人在冷却期间重连。

第 14400 拍第四次商队补给增加一份绷带，违约时紧急援助消耗一份，库存仍为 11。接单人河谷声望降至 −1，另一人保持 0。第 15300 拍重新发布两份饮用水委托。两次停服均核三把锁和端口释放。[独立读档](../server/src/voxel/personal/tests/workshop/audit.rs)核两份身份、背包物品数、声望、库存、无持有人的第二单及其发布时间。审核前后另比对整个目录清单、时间、文件长度和 SHA256。只覆盖一次到期与重新发布，未覆盖长时间连续补给、弱网或双实窗。

## 建造规格与铺管提示

生存建站的[水源和电力提示](src/hud/utility.rs)与主操作分开绘制。桌面在借用布局帧前调用一次 `hud::Utility::read`，把返回值交给当帧 `hud::View::utility`。近区接线沿用控制器缓存，读数不参与放置判断。失焦、打开面板或取消预览后不保留文字。

核对 CPU 布局时，按绘制顺序读最终一遍 egui 的 `TextShape.galley.text()`。水源可缺省，随后是电力，每项独立排版。软换行只增加 `galley.rows`，原文不插入换行符。空间不足时仅省略发电机编号和燃料示例，摘要句号后显示「…」。同时检查文字边界和裁剪区域，缺少中文字体时只能核对内容和布局。

选中储罐或密闭罐后按 B，用加减按钮或直接输入整数调整直径（2–6 米）和高度（3–12 米），同时查看有效容量。F6 移到下一项，Shift + F6 返回上一项，Esc 放弃本次尺寸修改，Tab 切到背包。点「应用并预览」后回到世界，右键实际建造才消耗一件设备。建成后规格固定。背包里的 B 仍进入状态页。

持塔按 B 查看已选的建造设计。可以直接导入设计文件，也可以回到世界按 J 准备设计。导入成功立即替换建造结构，关闭 B 页会保留它。导入失败可重试，已有结构和 J 页草稿不变。塔高为理想板数加二。三口塔检查外部接管，五口回流塔还会检查冷凝、回流和再沸接管。结构合法不代表求解成功，含塔管组暂停运行。

持管按 P，右键选起点，等确认后瞄准终点，核对弯头、用量和持有数再右键提交。P 或 Esc 取消草稿。准星提示只反映当前预览和服务端反馈，结果要看实际管段、接头和背包数量。

### B 页桌面接入顺序

1. 每个控制器持有 `build::Specs` 和 `build::Hints`，均用默认值初始化。收到世界中的 B 意图时立即调用 `Specs::open(&game, &intent)`，仅对返回的 `Some(ui)` 同步 `game.set_ui(ui)`，接收全部 Effects。已经处理的 `intent.inventory` 不再投递。B 页保留 `Focus::Control`，数字编辑由 egui 接收文本，切换输入法状态时不要更换控制器作用域。
2. 打开后逐条传递 `page.intent(&intent)`，首次布局前同批的 Esc 或 Tab 也要在桌面记住。鼠标、文本和收页当批事件不传给世界。失焦、换页、断线、换代时调用 `page.reset()`，清空旧输入，作废待回传的文件任务。
3. 每帧用单调时间调用 `hints.update(&game, view.panel, now)`，将非空的 `hud::Hint` 交给 `view.hint`。铺管优先，空值留给通用准星。未公开阶段的回执只显示三秒中性反馈。B 页先调用 `page.begin(&game, &mut raw, settings.ui_sound)`，再调用 HUD 的 `begin`。在 `Menu::run_with` 的每遍世界回调中，仅当 `hud_pass.show(ui)` 返回 `Some(area)` 时调用 `pass.show(ui, area)`。
4. 结束后只调用一次 `pass.finish(&ctx)`。核对菜单、焦点、`out.scope`、`out.consumed` 和 `out.error`。呈现成功后才播放一次 `out.cue`、派发请求。离页目标由 `out.ui` 给出，宿主接受离页时同步控制器并调用 `page.reset()`。应用规格调用 `request.dispatch(&mut page, &mut game)`，成功才同步返回的 Ui。仍在本页时，即使只有按下而没有请求，也要调用 `page.presented()` 记录焦点和按钮范围。
5. 把 `out.import` 和启动时的 `Paths` 副本交给单个后台任务，调用 `import.read(&paths)` 读取 `paths.column_design`。启动失败用 `import.failed(error)` 回传。先处理本帧离页，再在帧间非阻塞地接收并消费一次 `reply.dispatch(&mut page, &mut game)`。仅对当前页面回交，不因读盘等待阻塞绘制或退出。用返回的 `Result` 判断导入结果。
6. 丢帧且仍在本页时，放弃这帧的请求和声音，在下一次 `intent` 或 `begin` 之前调用一次 `page.discard_unpresented(unsubmitted_import)`。仅当本帧产生了未派发的 `out.import` 时传 `true`。保留尺寸草稿和此前已受理的读取，清除未呈现的按下和激活，恢复上次呈现的焦点与按钮范围。

### B 页定向验证

在仓库根串行运行，每次使用新目录。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e1-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib build:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e1-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib build:: -- --test-threads=1
```

CPU 用例用离线布局样本和虚拟输入检查尺寸、焦点、滚动、双遍布局、过期操作、文件失败及铺管提示。权威放置和扣料由[变径罐双端回环](#变径罐和双端换热报告)检查，设计导入见[三口塔回环](#三口塔设计和接管)。

## 设备检查与过程控制

瞄准设备按 E，查看当前设定和实测值。Tab 和 Shift + Tab 切换控件，Enter 选择，PgUp / PgDn 翻页，Esc 关闭。默认显示仪表示意图，点「展开详情」查看位置、物料和相库存。黄色泵箭头表示设定方向，绿色流向取自读数。端口标注只表示几何定义。未测、暂停和实测零值分开显示。

可以启停泵、反转泵向和选择五档阀门开度。绿色「当前」标出已生效的档位，不能重复提交。热控先选关闭、手动或目标温度。修改数字后点「写入草稿」，核对后再点「应用热控设定」。「重读当前设置」放弃本地修改。单元运行许可单独控制。设备修订变化时按提示重读，等待期间不会自动重发。超过两秒未确认时请先核对当前设定。后续权威字段吻合无法证明由谁操作。

双流换热器检查四罐及两路进料，三口塔仅检查外部三罐，五口塔检查冷凝、回流和再沸等九条工艺线路。报告失效后可重查。接管完整不能证明实际投运，含塔管组仍暂停。

在世界中尝试拆除有余料的设备时，左上角生命读数下方显示拒绝原因。新的会话提示最多显示三秒。相同快照不会续时，关闭面板、恢复焦点或重开时也不会回放旧提示。设备检查页保留会话提示，单独列出本人的上次设备请求结果。

### E 页桌面接入顺序

1. 每个控制器持有一份 `inspection::Inspection::default()`。收到原始 `Shortcut::Inspect` 意图时只调用一次 `game.open_inspection(&intent)`，处理返回的 Effects，成功后用 `page.set_ui(&mut game, ui)` 同步 `Panel::Inspection` 和 `Focus::Control`，再取得新作用域。不得重发已经处理的背包意图。
2. 逐条把后续控制器意图交给 `page.intent(&intent)`。鼠标和数字编辑事件交给 egui，不重复投递文本。失焦、换代、断线、切页或目标失效时执行 `page.reset()` 并清空旧输入。关闭当批输入仍由界面消费。
3. 调用 `page.begin(&game, &mut raw, settings.ui_sound)` 后再调用 HUD 的 `begin`。在同一帧 `Menu::run_with` 的每遍世界回调中，仅将 `hud_pass.show(ui)` 返回的 `Some(area)` 交给 `pass.show(ui, area)`，为生命告警留出空间。
4. 只调用一次 `pass.finish(&ctx)`。核对菜单和 HUD 的消费状态、`out.scope`、`out.consumed` 和 `out.error`。呈现成功后、下次布局前消费一次 `request.dispatch(&mut page, &mut game)` 并处理错误，再将非空的 `out.ui` 交给 `page.set_ui`，处理所有 Effects。编辑焦点切换会改变作用域。只播放一次 `out.cue`。
5. Esc 和关闭按钮只提出离页。确认呈现并切页后再重置。仍在本页时，完成上述交接后调用 `page.presented()`，只有按下或没有输入的帧也要记录。丢帧时放弃该帧请求、切页与提示音，在下一次 `intent` 或 `begin_with` 前调用 `page.discard_unpresented()`。这会撤销旧按下和激活，恢复上次呈现的数字与焦点。目标或草稿版本失效时返回 `false`，宿主应退出旧文本焦点。

### 在同一 E 页操作生存供电与供水

发电机、取水机和净水器可启动或停机。选中随身燃料格后，在该格下方装入一件。背包变化后请重新选格。净水器可按单份、±1、±10 或 64 份调整，整批领取。开关只表示设定，近区接线面和邻罐提示只反映已知范围。实际供电和故障看页首服务端读数。

停机弃置燃料、排空常压罐原水均无返还。先点带省略号的按钮，核对毫焦或原水物质的量和内能，再选择取消或确认。原地连击不能确认。超过 60 秒或设备、背包、瞄准发生变化时请重新检查。已入队的请求关页后仍等本人回执，结果不明时请核对库存，客户端不会自动重试。

桌面沿用上面的按键、HUD、呈现和焦点顺序，持有 `Inspection<utility::Action>` 与 `utility::Utility`。将第 3、4 步的调用替换如下。

1. 在借用 `Frame` 前调用一次 `let extra = utility.supplement(&mut game, &mut raw);`，短借 `utility_panel()` 保存目标与原动作。再用 `page.begin_with(&game, &mut raw, settings.ui_sound, extra)`。各遍只绘制，检查页统一处理键鼠与点击音。
2. `finish` 后核对呈现结果和作用域。将唯一请求交给 `utility.dispatch(request, &mut page, &mut game)`，由 `dispatch_with` 分流过程控制、本地选择与 `apply_utility`，再同步非空的 `out.ui`。关页、失焦、换代和断线时同步控制器并同时调用 `page.reset()` 和 `utility.reset()`。丢帧只清检查页旧按下，保留原地连击保护。

### E 页定向验证

在仓库根串行运行，每次使用新目录。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e2-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e2-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib inspection:: -- --test-threads=1
```

离线夹具用生产 Input 映射按键，检查双遍布局、窄屏滚动、失效按下、双流道、暂停与文字版。启泵、反向与跨帧按钮失效见[双人泵阀联动](#双人泵阀联动)，热控冲突和接管报告由下列双端场景验证。

### 双端热控冲突

在仓库根沿用上面的构建设置，使用可加载的中文系统字体。每轮换一个正十进制 i64 编号。首条在本树 `target/r10-thermal-pair-<编号>` 新建独立沙盒、两个身份和一台未接管的换热器。每条必须恰好通过一项再继续，保留失败目录。第三条前后比对整棵目录的文件清单、长度、修改时间和 SHA256。

```powershell
$env:EXA_THERMAL_PAIR_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("thermal-pair-" + $env:EXA_THERMAL_PAIR_RUN)
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::industry::tests::thermal_pair::prepare_thermal_pair -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection::tests::online::thermal::conflicting_settings -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::industry::tests::thermal_pair::stopped_thermal_pair -- --ignored --exact --test-threads=1 --nocapture
```

两名操作员从相反方向用虚拟 E 键打开同一修订。甲先提交手动 25%，乙暂停轮询后提交旧修订的 340 K。检查冲突反馈、仅乙可见的拒绝提示和完整文字框。乙重读后提交 350 K，甲保存的点击动作和控制请求均应失效。停服后反序登录，核对新会话、两份身份、三把锁和监听端口释放。独立读档检查背包、修订、目标温度、保留的手动值、空库存和零内能。两个控制器在同一进程内使用独立 TLS QUIC 连接，未覆盖实际流动换热或双实窗。

### 双流换热和密闭罐

沿用上述隔离构建与字体设置，每次使用新的正十进制 i64 编号。逐条串行执行，只有恰好通过一项才继续。保留失败目录。首条复用 [R7 双客户端测试](../client/tests/industry.rs)，同一时刻写入本树 `target/r10-thermal-flow-<编号>/{source,live}`，核对两份档案的设备和账目，不改旧图形夹具指针。第二条只在 live 中运行。第二条前后核 source，第三条前后核整个编号目录，比较路径、文件长度、修改时间和 SHA256。

```powershell
$env:EXA_THERMAL_FLOW_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("thermal-flow-" + $env:EXA_THERMAL_FLOW_RUN)
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry thermal_flow::prepare -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection::tests::online::flow::heat_exchange -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry thermal_flow::stopped -- --ignored --exact --test-threads=1 --nocapture
```

[原生 E 页](src/inspection/tests/online/flow.rs)使用单人 TLS QUIC、虚拟输入和 1100 × 850 逻辑点的 egui 布局。先在停流时保存 42% 和 333.3 K 草稿，显式重读后确认手动 70%，启用两泵。流动时再次编辑并等待至少 21 拍和更新的热过程采样，再重读并提交 340 K。检查等待时不可重复提交、四口分侧、两路实测流量和进出口温度、调节或受限状态、密闭罐两组分的气液分配及完整文字框。关泵后检查零流量和零换热，同身份重开后复核设置、两相读数和两把锁。

[停服读档](../client/tests/industry/thermal_flow.rs)对照原档和界面读回的三项修订，核每侧 6000 L、密闭罐各 1000 mol、泵功和含重力势能的总能量差。此项不覆盖网格复用、实际窗口、截图或 GPU 资源释放。

### 再沸、部分冷凝和三通分流

在仓库根沿用上述环境和单次执行顺序。使用新编号，以 [R7 单元夹具](../client/tests/industry/units.rs)分别建立 `target/r10-units-<编号>/{source,live}`，先核对 64 台设备及账目。运行前后比对 source，停服审核前后比对全目录，核路径、文件长度、修改时间与 SHA256。每条只应通过一项，失败保留目录并换号。

```powershell
$env:EXA_UNITS_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("units-" + $env:EXA_UNITS_RUN)
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry units::prepare -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection::tests::online::units::process_units -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry units::stopped -- --ignored --exact --test-threads=1 --nocapture
```

[单人 E 页](src/inspection/tests/online/units.rs)以虚拟输入验证启用再沸器时保留未提交的草稿、2 m³ 持液、340 K 控制、冷凝器出口两相和手动 75%、三通两路到料。停用冷凝器后保留再沸器许可，检查 21 拍内所有设备事实不变，同身份重开核对 64 台设备和三项修订。运行读数按需重建。[独立读档](../client/tests/industry/units.rs)分开核对工艺回路、热水、冷却水和三通的各组分，检查产品去向、泵功及总能量。此项使用 CPU 布局，未覆盖实窗与接塔运行。

### 五口塔接管与建造

使用新编号及上面的隔离构建和中文字体。以下各项串行执行，每条恰好通过一项才继续，失败保留整轮。首条基于 [R7 回流接管夹具](../client/tests/industry/reflux.rs)生成本树 `target/r10-reflux-<编号>/{source,live}`。第二条只打开 live，设计文件也写在该目录内。回环前后核 source，独立读档前后核全目录，逐项比对文件清单、长度、时间和 SHA256。

```powershell
$env:EXA_REFLUX_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("reflux-" + $env:EXA_REFLUX_RUN)
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry reflux::prepare -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection::tests::online::reflux::planning_loop -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry reflux::stopped -- --ignored --exact --test-threads=1 --nocapture
```

[五口塔回环](src/inspection/tests/online/reflux.rs)先核已有规划塔、五个端口和九条完整接管的文字框。随后从 J 保存、B 导入，分四次用不同物品建造回流蒸馏塔、冷凝器、再沸器和三通，逐件验扣料。三通轮换全部 12 种姿态，管道工具选中再沸器第五口后取消。重开后重新申请报告，复核四件设备身份和规格。[停服读档](../client/tests/industry/reflux.rs)核原 71 台设备和交换账目不变，另有四件新设备。接管完整只说明结构匹配，连接蒸馏塔的管组仍暂停。此项未测实际窗口、预览网格复用或双人争用。

### 双人泵阀联动

沿用双端热控冲突的构建设置和字体。第一条复用[双端输水场景](../client/tests/industry.rs)，在本树 `target/r10-valve-<编号>/{source,live}` 生成两份沙盒档案，旧指针不变。每轮换新编号，仅打开 live，按序串行运行，每项恰好通过一例再继续。第二条前后比对 source，第三条前后比对整棵目录的清单、长度、修改时间和 SHA256。保留失败目录。

```powershell
$env:EXA_VALVE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("valve-" + $env:EXA_VALVE_RUN)
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry valve::prepare -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection::tests::online::valve::shared_circuit -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry valve::stopped -- --ignored --exact --test-threads=1 --nocapture
```

[两名操作员](src/inspection/tests/online/valve.rs)各有一条 TLS QUIC 连接。甲在 E 页启泵，乙全关阀门再调到 25%，甲停泵后反向。每端核对两罐、泵、阀的四个流量和当前面板完整字框。流动时两罐各变化超过 1 L，关阀和停泵后各端至少再观察 31 个服务端步长。重开后核泵向、阀开度、库存和设备修订。[停服复读](../client/tests/industry/valve.rs)独立核六件设备、两罐共 7000 L 水、能量与测试泵功。此项未覆盖两个实际窗口、泵向箭头的 GPU 变换和弱网。

### 跨高铺管和同格支架

沿用双端热控冲突的构建设置和字体。每轮使用全新编号，按顺序串行执行，每项恰好通过一例再继续，保留失败目录。第一条在本树 `target/r10-pipe-<编号>/{source,live}` 建档，不改旧指针。第二条仅打开 live，前后比对 source。第三条前后比对整棵目录。两次比对均检查清单、长度、修改时间和 SHA256。

```powershell
$env:EXA_PIPE_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("pipe-" + $env:EXA_PIPE_RUN)
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry pipe::prepare -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection::tests::online::pipe::rising_route -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry pipe::stopped -- --ignored --exact --test-threads=1 --nocapture
```

[双端夹具](../client/tests/industry.rs)先核坏路线拒绝、同一端口争铺只成功一次、重复提交不扣料和泵送上坡。[单人原生回环](src/inspection/tests/online/pipe.rs)从两罐外侧空闲端口铺第二条线，跨越负坐标分区和两米高差。验证虚拟 P、右键、Esc、失焦、重复切换、预览稳定、HUD 完整文字、逐格扣料和接头，检查泵正在输送，停泵后重开。[停服复读](../client/tests/industry/pipe.rs)用源地形重算路线，核对同格支架、全部新旧设备、6500 L 水和泵功。窗口中的端点标记、预览网格复用和清除仍需单独核验。

### 变径罐和双端换热报告

沿用双端热控冲突的构建设置和字体。每轮用新编号，依次运行，每项恰好通过一例再继续。第一条通过[双端建造场景](../client/tests/industry.rs)生成本树 `target/r10-assembly-<编号>/{source,live}`，旧夹具指针保持不变。两人只打开 live。第二条前后比对 source，第三条前后比对整棵目录的清单、长度、修改时间和 SHA256。保留失败目录。

```powershell
$env:EXA_ASSEMBLY_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("assembly-" + $env:EXA_ASSEMBLY_RUN)
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry assembly::prepare -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection::tests::online::assembly::pump_and_report -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry assembly::stopped -- --ignored --exact --test-threads=1 --nocapture
```

[原生回环](src/inspection/tests/online/assembly.rs)用 B 页核取消、F6、面板右键隔离、有效容量 65778.7 L 和失焦后的过期动作。建造直径 4 米、高 6 米的罐恰扣一件。甲保持 E 页打开，乙反转和恢复 A 进料泵。每次改动须使原请求失效并隐藏旧线路，重查仅 A 进料报泵向错误，恢复后四路都通过。反序登录核报告为空、重新申请及三件设备身份和修订。[独立读档](../client/tests/industry/assembly.rs)核原 14 件仅泵修订变化、新增一座空罐、交换账目和完整接管。两端比较设备事实时排除异步仪表采样。此项使用虚拟输入和 CPU 布局，未核实窗、罐体网格或实际输送。

### 三口塔设计和接管

沿用本节的构建环境和中文字体，每轮使用新编号。第一条复用 [双端建塔场景](../client/tests/industry/column.rs)，在本树 `target/r10-column-<编号>/{source,live}` 生成两份档案，不更新旧夹具指针。单人回环只打开 live。第二条前后核 source，第三条前后核全目录，比较清单、长度、时间和 SHA256。串行执行，每条恰好通过一项再继续，保留失败目录。

```powershell
$env:EXA_COLUMN_RUN = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds().ToString()
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("column-" + $env:EXA_COLUMN_RUN)
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry column::prepare -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib inspection::tests::online::column::three_vessels -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-client --test industry column::stopped -- --ignored --exact --test-threads=1 --nocapture
```

[原生回环](src/inspection/tests/online/column.rs)在 E 页逐条核对进料和两条产品线的独立储罐与泵阀。J 页按 3、2、3 米依次保存，改至 5 米后导入，验证七种错误文件均不覆盖草稿。未提交计算时将 3 米设计用于建造，继续编辑至 4 米，B 页及实际建成的塔仍为直径 3 米、高 8 米。重开后先核检查页无旧报告，再请求新报告，并在打开 J 前从 B 导入设计。[停服读档](../client/tests/industry/column.rs)核旧塔及其余十件设备、进料 40 mol 和交换账不变。仅覆盖结构规划，未验证图形与实际分离。

### 供水供电离线验证

沿用上面的构建环境，串行运行以下两条测试。只读设备夹具通过生产按键映射、检查页和 egui 多遍布局验证窄窗、选格、整批份数、旧动作、精确损耗、取消、确认和回执文案。离线控制器没有可命中设备，测试按钮使用本地标识，未签发真实操作。桌面接线、实窗、服务端结算、超时撤销与双端争用另验。

```powershell
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e3-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib utility:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e3-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib utility:: -- --test-threads=1
```

## J 二元蒸馏设计器

在世界中按 J 编辑正丁烷 / 正戊烷的恒压稳态设计。按 F6 或 Shift + F6 前后切换，数字框可直接输入或用加减按钮和上下键微调。压力单位为 kPa。减少理想板数时进料板会随之下调。PgUp / PgDn 翻页，Tab 转到背包，Esc 返回游戏。

「计算设计」提交当前工艺参数，可以取消和重算。点击温度、气液组成曲线或数据行选级，上下键切换。编号自塔顶向下，再沸器另列。修改工艺参数后，旧图、产品、热负荷和残差都保留原报告的读数。仅改塔径不影响求解。失败时查看中文说明和原诊断。

输入完整后可保存、导入或「用于建造」。两种塔共用冻结的结构设计，持塔按 B 查看。塔径只改变建造几何，结构合法即可建造，无需计算收敛。求解不取用世界物料，改稿不改变已建设备，含塔管组仍暂停运行。

### J 页桌面接入顺序

1. 宿主持有 `design::Designer::default()`。收到未由库存处理的 J 意图时调用 `game.open_design(&intent)`，成功后处理 Effects 并同步 `Panel::Design` 和 `Focus::Control`。只在开页时设置控制焦点，数字框的文本服务跟随 egui。将后续意图交给 `page.intent(&intent)`，文本、指针和编辑键走 RawInput，已处理的库存意图不重发。
2. 每帧先取 `let mut pass = page.begin(&game, &startup.paths, &mut raw, settings.ui_sound);`，再开始 HUD。每遍 `Menu::run_with` 世界回调只在 `hud_pass.show(ui)` 返回 `Some(area)` 时调用 `pass.show(ui, area)`。最后调用一次 `pass.finish(&ctx)`。核对菜单、HUD 和作用域，处理 `out.consumed` 和 `out.error`。「返回游戏」、Esc 和 Tab 只通过 `out.ui` 提出离页意图。
3. 确认呈现后才播放一次 `out.cue`。若离页，宿主同步 `out.ui` 并调用 `page.reset()`，旧文件回执随即失效。若留在本页，将唯一请求交给 `request.dispatch(&mut page, &mut game, &startup.paths)`，普通操作成功返回 `Ok(None)`。未呈现且仍在本页时，丢弃该帧的离页意图、请求和声音，调用 `page.discard_unpresented()`。下帧恢复已接受的草稿，保留未完成的文本和此前已受理的文件任务。失焦、断线或换代时立即同步控制器并重置整页。
4. 收到 `Ok(Some(task))` 后先保存 `task.ticket()`，由宿主限制并发，仅在后台运行 `task.run()`。启动失败或通道中断调用 `ticket.failed(error)` 生成回执。保存只写点击时确认的内容，路径取启动时的 `Paths.column_design`。前台不等待磁盘或线程。
5. 当前帧操作派发完、按键输入与预编辑处理完且指针松开后再交回结果。先用 `reply.error()` 读取需要记录的保存错误，再调用 `reply.dispatch(&mut page, &mut game, &startup.paths)`。旧回执返回 `Error::Command(CommandError::Stale)`，旧保存失败可记录日志。不要重放、改写新页或补播声音。有效导入只提交原操作，读取失败保留草稿。

### J 页定向验证

在仓库根串行执行，每次使用全新目录。最后两条分别运行指定的沙盒 IPv4 TLS QUIC 回环，各应恰好通过一项。最后一条需要可加载的中文系统字体。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e4-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --lib design:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e4-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib design:: -- --test-threads=1
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("m8e4-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib design::tests::online::design_file_tickets_and_build -- --exact --ignored --test-threads=1 --nocapture
$env:EXA_HOST_TEST_DIR = Join-Path $env:CARGO_TARGET_DIR ("design-" + [guid]::NewGuid())
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib design::tests::online::profile_check::live_stages_and_failure -- --ignored --exact --test-threads=1 --nocapture
```

[缩放测试](src/design/tests/scales.rs)使用生产缩放计算和六板合成报告，给 HUD 留 64 个逻辑点。800×500、1280×720、1280×800、2560×1600 分别配自动、100%、110%、125%。输入页核九项编辑框、同排加减按钮和返回键，工艺页核七级曲线、读数、产品和热负荷，数据页核七行和残差。须有中文字体并看到 16 组完成日志，缺字体时跳过字框检查。该测试不包含系统 DPI 变化或 GPU。

[图表回环](src/design/tests/online/profile_check.rs)在 1240×1050 逻辑点的生产布局中提交默认设计，计算时把回流比从 2 改为 3。原报告的温度和两条组成曲线须与七级返回值逐点一致。按最终字框和曲线点核选级、方向键、再沸器、科学记数残差。翻页后等控件矩形连续 12 帧不变，再核悬停、按下、松开同点。另用 100 kPa 和正丁烷摩尔分率 0.99 验证越界诊断、无残图，重算时失焦，重开不能显示旧结果。退出核世界和身份锁。

CPU 测试检查多遍布局、窄窗、输入精度、丢帧恢复、修订与图表边界。回环使用生产控制器、虚拟输入和 egui 点击，覆盖计算、点击取消、改参旧图、后台文件与建造交接。取消后的重算由 [Controller 设计回环](../native-client/src/host/design/tests/online.rs)验证。桌面线程调度、实窗画面、字形、听感、实际放塔和接管另验。

## 叠加到场景

用场景已有的设备和队列创建一次 `Painter::new(&device, &queue)`。单个绘制器对应一个上下文和一个主视口。先取得可呈现的目标再运行菜单，避免丢掉增量。场景完成绘制和多重采样解析后，在同一编码器内调用 `painter.paint(&ctx, &mut output.full, &mut encoder, &view)?`，然后由宿主提交和呈现。下一帧复用网格缓冲前必须提交上一帧。

目标使用单层、单级、单采样的 `Rgba8UnormSrgb` 或 `Bgra8UnormSrgb` 纹理默认视图，不重解释格式。绘制器加载已有底图，按物理尺寸裁剪。字形和图片保留 egui 的预乘 sRGB 字节，着色器还原颜色并在线性空间重新预乘，与场景混合。每帧先按序上传完整纹理或局部变化，再编码绘制，最后释放到期纹理。无图形的帧也处理增量。

`paint` 只消费 `shapes` 和 `textures_delta`。平台和视口输出仍交给宿主，绘制不会再次调用菜单或派发意图。缺失纹理、越界更新、多级渐远过滤、`PaintCallback` 等不支持的输入会返回错误并丢弃本帧图形及更新。请报告错误，恢复时一并重建 egui 上下文和绘制器，重新生成图集。

## 验证边界

`cargo +stable test --locked --jobs 2 -p exa-native-ui` 用隔离目录和虚拟输入驱动生产控制器与 egui 控件。连接测试在控制器推迟启动期间取消，不连接网络。暂停测试仅使用内存中的离线模型。无系统中文字体的 CI 仅在测试中允许 egui 使用缺字框，仍检查交互、控件边界和缺字诊断。

在安装了微软雅黑 UI 常规与粗体的 Windows 上，另运行 `cargo +stable test --locked --jobs 2 -p exa-native-ui windows_yahei_glyphs_and_regular_fallback -- --ignored`。此项要求两个真实字体集合，检查字面、中文、拉丁字符、数字、方向符号及无粗体回退。普通 CI 结果不能代替字形验收。CPU 布局、字形和三角化检查不覆盖实窗、硬件输入、图形后端、实际听感或 TLS 连接。

`cargo +stable test --locked --jobs 2 -p exa-native-ui --all-features` 还会检查裁剪、坐标变换、网格和图集更新边界，不主动访问 GPU。硬件专项显式忽略，复跑前后按[驱动与系统事件检查](../../docs/r10/gpu-guard.md)核对显卡、相关进程和系统日志。设备丢失、重置或隔离异常时立即停止并保留证据。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = (Resolve-Path target).Path
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
cargo +stable test --locked --jobs 2 -p exa-native-ui --all-features painter::hardware::vulkan_overlay -- --exact --ignored --nocapture
```

专项只接受指定的 Vulkan 独显。每次在仓库 `target/m5b-<时间戳>/` 新建六张 PNG，日志输出适配器、混合值、字形变化和菜单文字区域的像素统计。蓝色底图用于核对保留区域。检查两种颜色格式、局部更新、最后一次使用与释放、空帧，以及 1280×800 的 100% 和 1920×1200 的 150% 菜单。离屏检查不覆盖实窗呈现、真实 DPI 切换和输入。

菜单与世界文字专项共用 [Vulkan 回读](src/painter/hardware/capture.rs)。Linux 使用 `EXA_R10_ADAPTER='AMD Radeon RX 7900 XTX (RADV NAVI31)'`，中文字体由 `fc-match sans:lang=zh-cn` 选择。菜单专项按深色像素数检查笔画，Linux 复跑可用更纱黑体 UI SC 常规字重。记录字体和驱动版本，避免把不同字重的像素统计直接比较。

## 工业仪表文字（CPU 排版）

近看仪表正面时，中文读数、负号和单位按单行居中，过长时整行等比缩小。桌面使用 `Mesh::rebuild_panels`，整块仪表先经过[距离筛选](../native-renderer/README.md#仪表距离与显隐)，文字层为最远 15 米的表盘留出局部偏移空间，仍做朝向和视锥裁剪。单独调用 `rebuild`、`rebuild_with_remains` 或 `rebuild_sampled` 时沿用逐行 14 米距离上限。没有可用的正文字体时不显示读数，沿用启动器的中文字体诊断。本模块只生成网格，画面可读性、裁剪与设备遮挡还需绘制端实测。

宿主复用一个 `world_text::Mesh`，每帧在 `Menu::run_with_background` 前调用 `clear`。同一次 `run_ui` 的每遍布局先运行背景回调，再绘制菜单或 HUD。暂停和游戏内设置保留世界背景，首页没有设备来源。原有 `run`、`run_with` 使用空背景，菜单可见时始终跳过 HUD。

背景回调调用 `rebuild_with_remains`，传入同一 egui 上下文、列主序的 `clip_from_relative`、本帧已编码设备的标签和遗物包相对眼位的位置。先减眼位再加局部偏移，避免大坐标吞掉小偏移。没有设备时，遗物标牌仍可单独绘制。只提交最后一遍的网格，不缓存跨帧 UV。

[公共遗物包标牌](src/world_text/remains.rs)沿用服务端的显示点，向上偏移 0.62 米，字高 0.084 米。标牌随相机转向，以文字中心到眼位的距离为准，超过 7 米隐藏。描边由八个方向的偏移字形和正面字形组成，合计 45 个四边形。与仪表共用图集、批次和只读深度。

排版使用当前图集的 48 号正文字形，不向 HUD 追加形状。每个顶点依次包含齐次裁剪坐标、图集像素坐标和线性 RGBA，共 10 个 f32，索引为 u32。先应用同帧纹理增量，再按 `texture_id()` 查最终纹理，在着色器用最终尺寸归一化 UV。保留 w 和反向深度，由 GPU 裁剪跨近面的三角形。每遍最多检查 5120 行设备文字和 32 个遗物标牌，每行超过 128 个 Unicode 标量或含控制字符时跳过。总容量为 65536 个字形四边形，下一行放不下时停止，避免显示截断数值。

## 工业仪表文字（GPU 绘制）

墙体和不透明设备会遮住后方的字，HUD 始终在读数上方。透明水面已在场景中混色且不写深度，因此水后的读数可能叠在水面上，无法呈现正确的透水颜色。桌面接入和实景可读性需另外验收。

启用 `gpu` 后，每帧场景完成时调用一次 `Painter::paint_with_world(context, output, encoder, color, depth, mesh)`，无需再调用 `paint`。两张附件使用同尺寸、单层、单采样的默认视图，颜色为 Rgba8UnormSrgb 或 Bgra8UnormSrgb，深度为反向 Depth32Float。沿用场景颜色和深度，单面字形按覆盖率在线性空间混合，不写深度。每批至多上传一次顶点和一次索引。返回已编码的字形四边形数，空批或整批退化返回 0。该数字不能证明提交、呈现或可见。每帧先提交再编码下一帧。设备或绘制器失效时丢弃本帧，连同上下文一起重建并清空旧网格。

离屏专项沿用上面的硬件和事件守卫，每项单独执行并独立检查前后状态。新专项使用 `cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features painter::world::hardware::vulkan_world_text -- --exact --ignored --test-threads=1 --nocapture`，在 `target/m8g7b-<时间戳>/` 保存 PNG、逐像素小端 f32 深度和摘要。它覆盖斜面、遮挡、HUD、图集更新、缩放与空帧。遗物标牌在两种颜色格式的 512×192 测试图中均覆盖 1446 个像素，遮挡后为零，深度字节不变。未核验实窗中真实死亡掉落的画面。

### 物品名称高度

格子和拖动标记按当前字体排版单行名称。若实际行高超出名称区，按高度比例缩小再核对，至多调整两次。保持原图标、数字、耐久条和交互区，过长名称仍可省略。使用系统中文字体运行 `cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --features gpu --lib icons::tests::same_name_cells_keep_distinct_meshes_and_readable_numbers -- --exact --test-threads=1`，核对 0.8、1、1.1、1.25、1.5 和 2 倍的同名物品、读数和图标。

`target/linux-r10/menu-full-1798139784947277578` 的 Noto Sans CJK 字体在 1 倍下行高 20 点，原有 17.55 点可用高度不足。修后 `menu-full-1798139858394558815` 的界面普通测试 110 项通过、20 项忽略，另核无系统字体菜单 14 项和主机回环 5 项。该轮只核字框和网格，尚需实窗复测。

## 物品名称和分类

原生显示按稳定 ID 在[内嵌目录](../catalog/items/README.md)取中文名称，已知物品的分类取自[本次会话的定义](../client/src/presentation.rs)，两个旧补给 ID 分别显示“野外补给”和“补给品”。未知 ID 归入“其他”，用服务端名称或原键，旧名去掉一次 `legacy:` 前缀，格子内换行与制表符转为空格。详情增加分类与图标。数量、重量、体积、用途和耐久仍取当前会话，服务器日志匹配仍用原名。

使用本树新建的 `target/linux-r10/<编号>` 作为 `EXA_HOST_TEST_DIR`，每轮换目录。设置 `SystemRoot/Fonts` 下的系统中文字体。离屏专项另设 `EXA_R10_ADAPTER` 为已核实的空闲 Vulkan 硬件全名，前后核对设备与驱动状态，设备丢失或复位即停。仅用虚拟输入。

```bash
cargo +stable test --offline --locked --jobs 2 -p exa-client -p exa-native-client -p exa-native-renderer -p exa-native-ui --lib --features exa-native-renderer/gpu,exa-native-ui/gpu -- --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib painter::hardware::catalog::inventory_sheet -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib inventory::tests::online::survival_pointer_transfer_and_publication -- --ignored --exact --nocapture --test-threads=1
```

- `catalog-1798140264512518497` 四库分别通过 122、130、116、112 项。改名目录覆盖 31 方块、16 设备、3 工具、13 补给。核对五种车件、泵和四种公用设备、快捷栏提示淡出、部分计量、999 件容器、原名回执和翻译回执拒绝。
- `vulkan-1798140345705699713/catalog` 使用 RADV 集显和 Noto Sans CJK，六档各画 63 个已知格和一个同名旧轮轴，交替使用 RGBA 和 BGRA sRGB。逐图 64 种不同图标，192 个文字区均有像素，未发生字形缺失或省略。0.8 倍下图标、格号、数量或耐久、名称各区最少 108、19、36、45 个前景像素。人工复看 1.25 倍图。只核格子，未验 Windows 原生字体、实窗缩放或独显专项。
- `inventory-1798140359921377435` 生存回环用虚拟键鼠拆并绷带、饮水、存入撬棍并拖回第 13 格，保留实例和耐久。桌面普通测试及 Windows GNU 交叉检查见 `desktop-check-1798140361416009958`。完整布局矩阵和实窗操作仍待验。

## 生存 HUD 和面板缩放

使用前节的环境，每项单独新建隔离目录。两项都要求中文字体和 16 组完成记录。

```bash
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib hud::tests::scales::survival_overlay -- --ignored --exact --nocapture --test-threads=1
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --all-features --lib inventory::tests::online::scales::panel_navigation -- --ignored --exact --nocapture --test-threads=1
```

800×500、1280×720、1280×800、2560×1600 各配自动、100%、110%、125%。使用原生 `pixels_per_point` 和系统 DPI 1，物理尺寸与旧版一致，逻辑画布按原生适配规则计算。Noto Sans CJK VF 字体集合首面，文件 SHA-256 为 `d3d8256cdec8dbcb3552284bc6b20c734dd60c2ee9df83b5758e34807c4bac32`。

- `hud-1798140482556546362` 在小窗复现生命值行高 22 超出约 20.3 个逻辑点。HUD 和物品名共用实际行高测量。后两轮 `hud-1798140500582742318`、`hud-1798140524480629332` 暴露测试直接比较浮点坐标和未使用 egui 画布舍入的问题。前者断言退出时另有未处理纹理变更，现由 CPU 测试在检查形状前清空。全部原记录保留。
- `hud-1798140669498681807` 以合成状态走生产布局，核第 9 代第 21 天 23:59、飞行、低血量条、耐久 1/60、失温、庇护、短休、失温与流血优先、面板警告留白、日志和未知死因。准星用虚拟捕获和指定预览，核居中、障碍斜叉、建造十字和常态圆点。
- `inventory-1798140701794753659` 在新生存世界实连 TLS QUIC。每组点选六种筛选，遍历背包页 36 格、身体页 6 个部位、出生箱页 60 格，检查滚动后命中区、悬停位置及背包未变，逐轮开关箱，最后正常停服。小窗允许滚动，未断言全部控件同时可见。
- `menu-full-1798140678537182870` 严格 Clippy、普通界面测试 112 项、无系统字体菜单 14 项、host_quic 5 项通过。共用排版后 `vulkan-1798140733746844980` 复核六档物品格均通过。与改动前六图逐通道比较，1.25 倍图有两个图标像素绿色通道 51 → 55，其余像素一致。

仍缺 Windows 窗口、物理 DPI 变化、真实图形交互。egui 每帧生成绘制指令。

### 自然急救 Vulkan 回读

沿用[自然受伤与包扎回环](#自然受伤与包扎回环)的虚拟输入、中文字体和单线程设置。新建本树 `target/linux-r10/aid-XXXXXXXX` 目录，末八位为字母或数字，将其绝对路径赋给 `EXA_HOST_TEST_DIR`，末级目录名赋给 `EXA_AID_UI_RUN`。把 `EXA_R10_ADAPTER` 设为核实空闲的 Vulkan 硬件全名。前后检查设备与驱动状态，发生复位或设备丢失即停止。第一条测试正常退出后再运行停服审计。

```text
cargo +stable test --offline --locked --jobs 2 -p exa-native-ui --features gpu --lib inventory::tests::online::aid::bandage_pixels -- --ignored --exact --test-threads=1 --nocapture
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::audit::aid::stopped_ui_aid -- --ignored --exact --test-threads=1 --nocapture
```

在流血、取消、移动打断、包扎中、止血、短休结束和同身份重开七处，先核对连续两帧的四个中文文字框，再按 1280×800、1.25 倍回读。每组保留原图和仅移除四条文字的对照图。文字框须完整在屏内、互不重叠，且每框至少 51 个像素有一个 RGB 通道差值大于 32。普通排版回归仍强制重复布局，录制时让 egui 自行决定布局次数。

Linux `target/linux-r10/aid-Us5lUQct` 使用 RADV 集显与 Noto Sans CJK SC，14 图中 28 处差异为 516–2299 像素。独立复读 11 个文件，左腿损伤 12、已包扎无流血、HP 96，两把锁已释放。蓝底离屏检查只验证文字对画面的贡献，未逐字识别，也未覆盖 Windows 实窗和世界背景。
