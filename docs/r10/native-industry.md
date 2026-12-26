# Windows 原生工业沙盒实窗验收

从首页选择单人游戏和沙盒世界，左击取得视角控制，用斜线打开聊天并发送一次 `/industry kit`。领取补给后按 B 调整常压罐，分别查看受阻和可建造的预览。右键建造，瞄准仪表，按 E 检查。再建一台泵，在设备检查页启动它。按 J 计算六板设计并保存，改为七板后导入原设计，用于建造，再按 B 查看塔体参数。进入暂停和设置时观察背景读数。返回首页，等停服后重开同一沙盒，最后再次返回首页并退出。

此路线由 `acceptance --native-industry <新标识>` 在独立非输入桌面启动，使用程序内虚拟事件，玩家桌面不显示验收窗口。另见[离线漫游](native-window.md)、[无参数菜单](native-menu.md)和[单人生存](native-world.md)。

## 复跑

1. 在 Windows 上独占构建、显卡及本机回环时段。按[实窗构建步骤](native-window.md#复跑)生成专用 `window-check` 客户端、启动器和构建凭据。所有构建串行，使用 `--offline --locked --jobs 2`。每次新建 32 位小写十六进制 ID 和相邻的 `.logs`、`.build.json`，禁止复用旧运行目录或直接启动 `exa`。
2. 按[现场守卫](gpu-guard.md)和[本机端口采样步骤](native-world.md#复跑)执行第 2、3 步，保留同一组 `$id`、`$run`、`$d`，把采样段中的两处 `--native-world` 换成 `--native-industry`，结果文件名换成 `native-industry.json`。前后均检查设备事件、资源、进程和端口；遇异常立即停止并保留现场，禁止自动重试。
3. 核对每次进入世界时单人服 `127.0.0.1:0` 与客户端 `0.0.0.0:0` 的临时 IPv4 UDP 端口、进程与窗口 PID 一致、两次停服及退出后无残留端点。
4. 逐张人工检查下表 12 张原图，再用同一 ID 运行只读实录复核（重算摘要、检查内存篡改反例，并验证 132 组异图互换全部拒绝）：

```powershell
$env:EXA_R10_INDUSTRY_ID = $id
cargo +stable test --offline --locked --jobs 2 -p exa-desktop --features acceptance --example acceptance launch::desktop::industry::tests::review_captured_industry -- --exact --ignored --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Industrial capture review failed' }
```

## 逐图核对

所有图片位于本轮 `out/`，均为 1280×800 的 sRGB RGBA8 回读，需人工检查文字是否清晰、是否被面板或场景深度遮挡。

| 顺序 | 文件 | 画面与事实 |
| --- | --- | --- |
| 1 | `hud.png` | 地形、生命、快捷栏和自由光标提示。首击只捕获视角。 |
| 2 | `spec.png` | 罐径 3、高 4、容量与应用按钮。 |
| 3–4 | `blocked.png`、`valid.png` | 受阻红色与有效绿色预览、准星。只有有效位置右键建造。 |
| 5–6 | `meter.png`、`inspect.png` | 同一空罐的编号、液量百分比、体积和绝压（容量约 23.399 m³，绝压 101.325 kPa）。 |
| 7 | `control.png` | 泵编号不变，修订更新，可见“停止泵”和目标字段吻合提示。 |
| 8–9 | `report.png`、`applied.png` | 设计页显示六板、计算完成且结果匹配；导入后 B 页显示六板、塔高 8 m。 |
| 10–11 | `pause.png`、`settings.png` | 暂停菜单和设置页下仍绘制世界，背景仪表五行可辨。 |
| 12 | `reopen.png` | 新连接恢复同一罐与泵，控制仍开，背包扣料各一件，光标自由提示避开表盘文字。 |

## 审核边界

- **选址与放置等待**：玩家原地转向，先找受阻预览，再找可建造位置，逐帧核对选格、规格、绘制调用、预览部件、眼位和表座朝向。右键放置后等待邻近地形植被锚点刷新清零、满七个世界 tick 且权威设备、扣料和绘制均就绪，期间不得派发输入或截图。
- **仪表取景与投影**：近看前等储罐预览消失，保持 E 指向同一储罐，五行投影须位于横坐标 660 右侧、纵坐标 160 至 380 之间且至少 60×24 像素。暂停和设置按罐 ID 比对铭牌、百分比、体积、绝压和量程，表座位置、五行排版及字形数须与近看一致。
- **进程与落盘校验**：[启动器](../../crates/native-desktop/examples/acceptance/desktop.rs)核对 `exa-native-industry-v1` 标记与独占变量 `EXA_R10_NATIVE_INDUSTRY=1`（子进程限时 210 秒，Job 限时 240 秒）。[独立审核](../../crates/native-desktop/examples/acceptance/desktop/industry.rs)读取 `events.jsonl`（限 64 MiB、256 批输入）与 `result.json`，退出后检查 `user/world3d.bin` 的 v29 头、同批次五份归档头、玩家 UUID、工业归档设备名称、`column-design.json` 参数及双锁释放，拒绝重解析点、临时文件、落盘证书和意外用户文件。
