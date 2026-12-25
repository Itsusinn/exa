# R10-A1b · R6 原版 Godot 远景基线

**本轮完整 `just godot-distant` 通过**。森林传送后 238.039 s 首次完整覆盖，238.161 s 全部目标就绪。荒漠、折返和重连只恢复了近区与保护圈，外圈仍有缺口。下列数字均取自本轮原始报告，未沿用 PLAN 的历史成绩。含截图的单次 dev 运行仅供复核 R6 行为，不能充当 R10-D 的对照性能数据。

## 复跑条件

- 2026-12-21，Windows 本机工作树 `C:/Users/iHsin/orca/workspaces/game/exa-r10-render`，分支 `Itsusinn/exa-r10-render`，初始工作树干净。基准代码为 R6 `272f2f876c93a743db2b90626e43be11a85e5a2f`，协议 35、世界 v28、工业 v8。只运行该提交的源码工程和正式测试。
- Windows 11 专业工作站版 10.0.26200，Ryzen 9 7900X（12 核 24 线程），系统可见内存 31.1 GiB，Radeon RX 7900 XTX，Windows 驱动 32.0.31036.5004（2026-11-26）。系统查询该适配器刷新率 240 Hz，未测实际呈现率。
- PowerShell 7.6.11，just 1.47.1，stable rustc / Cargo 1.100.1，x86_64-pc-windows-msvc，脚本入口 Cargo 1.102.0-nightly (ae8f06eb4)。Godot 4.7.2 Mono，`godot` 绑定 0.5.5 / API 4.7。使用工作树内新建的 Cargo target，脚本按 dev 档构建并复制 `exa-godot` 到 `godot/bin/debug/exa_godot.dll`。

复跑使用同提交的干净工作树、独占构建和图形时段、无其他 `EXA_*` / `CDDA_*` 覆盖的新 PowerShell 进程，保留已配置的 `CARGO_HOME`、`RUSTUP_HOME` 和工具 PATH。以下在根目录执行，重跑时换新证据目录并保留同轮生成的生态文件和世界目录。

```powershell
$env:GODOT_BIN = 'C:\Apps\Godot\Godot_v4.7.2-stable_mono_win64\Godot_v4.7.2-stable_mono_win64.exe'
$ErrorActionPreference='Stop'
if (Get-Process cargo,rustc,link,Godot* -ErrorAction SilentlyContinue) { throw 'busy' }
$env:RUSTC_WRAPPER=''
$env:CARGO_BUILD_JOBS='2'
$env:CARGO_TARGET_DIR="$PWD\target"
$r="$PWD\target\r10-a1b-run"
$d="$r\user"
New-Item -ItemType Directory -Path $d | Out-Null
$env:APPDATA=$env:LOCALAPPDATA=$env:USERPROFILE=$env:HOME=$env:TEMP=$env:TMP=$env:DOTNET_CLI_HOME=$d
$env:EXA_VISUAL_PATH="$r\horizon"
$env:EXA_SAVE_PATH="$d\world3d.bin"
$env:EXA_IDENTITY_PATH="$d\client.uuid"
$env:EXA_CERT_PATH="$d\cert.der"
$env:EXA_SETTINGS_PATH="$d\settings.cfg"
Remove-Item Env:EXA_HORIZON_QUICK -ErrorAction SilentlyContinue
Get-Date -Format o > "$r\run.txt"
just godot-distant *> "$r\just.log"
$code=$LASTEXITCODE
Get-Date -Format o >> "$r\run.txt"
"exit=$code" >> "$r\run.txt"
Get-Content "$r\just.log" -Tail 12
exit $code
```

首次尝试使用本机默认 `RUSTC_WRAPPER=sccache`，在产生编译输出前退出 1，见 `target/r10-a1b/{just.log,run.txt}`。日志未给出根因。上面的第二次运行清空包装器，使用独立目录 `target/r10-a1b-run/`（下文简称证据目录）。

## 入口、隔离与判定

1. [正式脚本](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/scripts/godot.rs) 由 `just godot-distant` 调用。扩展构建后顺序运行 `cargo test -p exa-client --test distant --jobs 2`、`cargo test -p exa-server --jobs 2 ecology_sites_cover_materials_and_emit_graphics_fixture`，再无头导入、无头跑 `distant_coverage.gd` 和 `distant_handoff.gd`。后两项只测覆盖和交接逻辑。
2. 图形步骤为 `--path <工作树>/godot --script res://tests/distant.gd`。[远景脚本](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/distant.gd) 继承 [lighting.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/tests/lighting.gd) 的采样和截图方法，实例化正式的 `scenes/main.tscn`，关闭场景自动处理和输入回调，手动推进。脚本模式只使用虚拟指针和动作，未操作桌面鼠标。保留原始冷加载 1800 s、总计 2400 s 超时与全部断言。
3. [生态测试](../../crates/server/src/voxel/ecology.rs) 用种子 12345 实算 `target/ecology-sites.json`。图形流程只选 Forest 和 Desert。单人沙盒由 [本地权威服](../../crates/local-server/src/lib.rs) 回环 QUIC 绑定 `127.0.0.1:0`，系统分配端口，证书随启动结果在内存传递。脚本在创建场景前将存档、身份、证书和设置路径改到 `target/distant-world-<微秒值>/`。新档由 `VoxelWorld::open_or_create` 用种子 12345 创建，重连读取本轮停服保存的同一世界。
4. [服务端](../../crates/server/src/voxel/distant.rs) 取真实已知列，对未知列调用 `terrain::preview`，按完整体素列[逐级归约](../../crates/server/src/voxel/distant_source.rs)。未知预览不计探索。近区 7×7 列，每列 8 段，空段也计上传；精细保护圈要求中心 9×9 列由完整近区或 1 m 远景覆盖。粗级父块可在子块到齐前维持覆盖，父子不得重叠。
5. 森林从发出传送开始计时。首次覆盖要求近区、保护圈和所有根区实际有覆盖，按四个齐全子块向上合并。完全就绪还要目标全部收到并上传、版本匹配、无排队、计算中或待取结果，检查回退已释放。判定约每 100 ms 轮询。覆盖率为已覆盖列数 /（根区数 × 1024）。其他检查点只等待近区和保护圈，不能从它们的等待时间推出完整远景耗时。

## 实测环境与相机

扩展 dev 档（未优化，含调试信息）构建 2 分 06 秒，构建输出与项目内 DLL 的 SHA-256 均为 `37F9D353243CCE2C7BB77BC1A9BF536E063B73B22C55538E188CEF89BB4FD5AF`。客户端远景测试 4/4、服务端生态筛选项 1/1 通过，无头 coverage、handoff 均 PASS。导入警告为本工作树未安装可选的 `res://addons/godot_mcp/plugin.cfg`。实测进程启动日志为 Godot `4.7.2.stable.mono.official.ed1daf0bf`、Vulkan 1.4.349、Forward+、设备 0 RX 7900 XTX。首会话采样的服务端地址为 `127.0.0.1:49641`（`udp.txt`），复跑及重开时动态分配。

- 窗口 1280×800，FOV 滑块 72°，MSAA 4×，ACES，曝光 1，SDFGI 选项开启。沿用 [main.gd](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/src/main.gd) 的传送策略，目的地近区不齐时可暂时停用 GI，齐后恢复。报告没有逐帧记录 GI 状态。脚本设置并检查 `Engine.max_fps=120`，无快速模式、60 帧诊断、强制关闭垂直同步或音频驱动覆盖。
- 新建沙盒后发送 `/fly on`。森林 A 为 `/tp -191.5 53 0.5`，荒漠 B 为 `/tp 192.5 88 16.5`。隐藏 HUD，常规机位为脚位加 (0, 1.58, 0)，看向 (0.35, -0.28, -1) 方向。依次保留大气和关闭雾，每组先关后开远景显示，期间不更改权威范围。森林另在脚位上方 110 m 看向 (0.35, -0.035, -1)，无雾对照后扫描几何。
- 森林拍摄后回到玩家视角，yaw 0、pitch −0.55 rad，虚拟按住 left + sprint 飞行 60 帧，每帧截图，释放后等待保护圈恢复。之后到 B，再以每次发令前等待 0.6 s、逐次确认位置的方式折返 A → B → A，最后保存、断开并重开。

## 覆盖和交接

下表五次采样均为近区加载和上传各 392/392、近区待传 0、精细保护圈齐。远景分母均为 81 个根区、581 个目标网格。版本落后数为已收到目标中缺少对应版本网格的数量（`outdated`），包括尚未上传的目标。排队数取 `stream.pending`，与版本落后数分别统计。

| 检查点 | 会话代 / 视图 epoch | 完整根区 | 列覆盖率 | 目标收到 / 上传 | 版本落后 / 排队 | Rust 累计丢弃 |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 森林 A 完全就绪 | 2 / 2 | 81 | 100% | 581 / 581 | 0 / 0 | 12 |
| 飞越负坐标边界后 | 2 / 6 | 80 | 99.9988% | 581 / 539 | 75 / 75 | 15 |
| 荒漠 B，传送后 4.798 s | 2 / 7 | 68 | 88.6598% | 515 / 329 | 214 / 220 | 16 |
| 快速 A → B → A 后 | 2 / 10 | 68 | 88.7587% | 572 / 572 | 32 / 271 | 19 |
| 重连同档 | 5 / 1 | 0 | 0.0977% | 187 / 49 | 138 / 142 | 20 |

- **近区耗时的精度**。按脚本启动时钟，14.371 s 仍在启动单人世界，24.379 s 的首个森林样本已齐 392 段和保护圈，列覆盖仅 0.2520%。进度约每 10 s 记录一次，脚本未单独计量森林近区首次就绪、跨界恢复、折返恢复或重连耗时。森林完整覆盖与就绪使用前述传送计时，两次判定相隔 122 ms。荒漠复用了同一会话缓存。
- **2048 m 范围**。森林的 9×9 个不同 512 m 根区覆盖 X 为 [−2560, 2048)、Z 为 [−2048, 2560)，包含脚位沿两轴各向外 2048 m。全部机位远裁面 2048 m。无雾航拍 (−191.5, 163, 0.5) 检查 407 个可见非空网格、1,248,162 个三角形顶点引用，视锥内且三维距离不超过 2048 m 的有 130,661 个。水平超过 1536 m 的有 13,120 个，分布于 16 块，超过 1900 m 的有 3,592 个。水平最远 2045.639 m，空间最远 2047.844 m。计数含重复顶点，未做遮挡测试。森林就绪时 241 个驻留网格按预算降级，完整覆盖不保证远端方块精度。
- **移动与失效**。飞行从 X = −191.5 到 −241.060，Y = 53、Z = 0.5；越过 −192、−208、−224、−240。60 帧中近区已上传最少 241 段，列覆盖最低 99.9518%，保护圈曾不齐。重开后脚位约 (−191.500, 43.002, 0.500)，未沿用飞行高度。Rust 网格任务丢弃计数含取消或失效回复，Godot 的 `stale_results` 在表中各点均为 0。断开和最终退出通过近区、远景、临时回退、后台槽位清理断言。
- **回退**。本次临时近区回退峰值和各检查点未替换即到期数均为 0。脚本检查上限 96 段、300,000 顶点，[显示层](https://github.com/Itsusinn/exa/blob/272f2f876c93a743db2b90626e43be11a85e5a2f/godot/src/distant_view.gd) 设置 3000 ms 期限。本次没有实测回退池占用、满载或超时替换，不能据此保证运动时无空洞。

## 图像与资源

人工查看全部 5 对静态 PNG，以及 `boundary-motion-00/40/59` 三帧。森林无雾航拍关闭远景时只见天空和下方渐变，开启后地平线下出现成片树冠、积雪、山坡和水面，中远景大块阶梯及色块明显。森林常规机位开启后填上近区树梢后方的断面。荒漠机位左侧雪坡与右侧沙地、树林相邻，开远景后补出后方山坡，保留大气时远处对比度降低。跨界抽帧可见树冠横移、远处轮廓和近处叶片细节差异，无法排除帧间闪烁或 LOD 跳变。

每个静态状态预热 96 帧、采 64 帧，再读回截图。下表时长取远景开启时的 p50 / p95，单位 ms。变化点在每对图中央偏下区域采 38,400 点，RGB 绝对差之和超过 0.015 计入，只说明画面发生变化。

| 文件名前缀（各有 `-off.png`、`-on.png`） | 变化点 | 视口 GPU | 渲染 CPU | 帧间隔 |
| --- | ---: | ---: | ---: | ---: |
| Forest-atmosphere | 14,661 | 1.839 / 5.577 | 0.791 / 1.372 | 8.251 / 12.110 |
| Forest-no-fog | 14,621 | 1.825 / 5.528 | 0.808 / 1.247 | 8.067 / 12.053 |
| Forest-2km-aerial-no-fog | 24,978 | 1.057 / 4.639 | 0.371 / 0.647 | 8.296 / 11.743 |
| Desert-atmosphere | 9,219 | 1.779 / 5.733 | 0.661 / 1.050 | 7.784 / 12.137 |
| Desert-no-fog | 9,263 | 1.850 / 5.425 | 0.701 / 0.989 | 8.109 / 11.270 |

流送推进共 26,940 帧，场景主线程处理 p50 / p95 / 最大值 0.481 / 1.275 / 20.656 ms，地形上传 26,420 个正值样本为 0.050 / 0.732 / 7.171 ms。近远合计每帧最多上传两个网格，96 帧超过 2 ms 软预算。采样峰值为排队 316、远景原始缓存 18,694,144 B（17.83 MiB，上限 48 MiB）、远景顶点预算计数 2,778,630、Godot 视频内存读数 895,013,488 B（853.55 MiB）。原始缓存未计元数据和后台引用，视频内存读数包含其他渲染资源。静态视口时间不含玩法与生成，运动序列受逐帧读回和 PNG 压缩影响。未做常规游玩帧率、长稳、多卡、工业、编辑或洞穴验收，后续共享回放需另测。

## 本地证据

- `target/r10-a1b-run/` 下的 `run.txt` 记录北京时间 01:49:27 至 01:57:40、退出码 0。`just.log` 末尾为 `GODOT_DISTANT_RESULT=PASS`，另有 `environment.txt`、`udp.txt`、`R6-Cargo.lock`、`ecology-sites.json` 副本和 `sha256.txt`。运行期间并行提交 `2b04e0d` 仅增加测试矩阵，工作区 Cargo 清单与锁文件变动在命令退出后。R6 锁文件副本哈希已与构建时记录核对。
- 证据目录下 `horizon/metrics.json`（SHA-256 `E80928C5F5DD56C9CC3BAE2B66E16FE6D91E49D51A3BC7C38485D7E577A5452D`）中 `passed`、`full_horizon_required` 均为真。`sites`、`motion`、`boundary_after`、`rapid_teleport`、`reconnected` 对应各检查点。另存 `horizon/progress.json` 30 个进度样本、上述 10 张静态图和 `horizon/boundary-motion-00.png` 至 `-59.png`，已核对 70 张 PNG 均为 1280×800。
- `target/distant-world-2956527/` 是本轮最终停服快照，含 `world3d.bin`（SHA-256 `574C8D0DEA675AE4ADE6404D2B005E1C444175F2376931DAD01087DFB11AB2DE`）及同名 chunks、players、entities、industry 目录。没有单独冻结各截图时刻的世界副本。原始报告、截图、身份和存档仅保留在本机忽略目录。
