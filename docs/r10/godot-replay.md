# R10-B3 · Godot 同场景回放

[回放入口](../../godot/tests/r10_replay.gd) 在已导入的源码工程中用独立 SceneTree 播放 [B2 v1](../../render-scene/README.md)。它只读离线数据，不实例化正式主场景、连接服务器或写世界。原工程 Forward+、SDFGI、正式入口和导出排除 `tests/*` 保持原样。这里测公共画质子集的批次交接。完整画质、GI 差异、端到端性能及长期帧时间留给 D，原版结果见 [R6 基线](r6-baseline.md)。

## 复跑

使用 Windows、Godot 4.7.2 Mono 控制台、工作树内已导入的 A3 工程与匹配的 `godot/bin/debug/exa_godot.dll`。在根目录用全新的 PowerShell 7 进程，清除外部 EXA/CDDA 覆盖，独占图形时段。仅使用可信本地包。固定输入的 scene.json 和 geometry.bin 分别为

```text
ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5
8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3
```

若干净树没有本机包，先按 B2 说明重建同路线基线，两个宿主约定完整清单指纹，再同时替换下例的目录和外部期望值。不要用被测目录自行提供的指纹作为期望。B2 的 verify 是启动前置步骤，检查完整几何、绕序、修订、编辑、门控及会话轨迹。缺少既有 verify 程序时可清空 RUSTC_WRAPPER，设 CARGO_TARGET_DIR 为工作树 target，改用 `cargo +stable run --locked --jobs 2 -p exa-render-scene -- verify $package $expected`。

**实窗须隔离启动。** 以下为在独立非交互 Windows 桌面上执行的命令，不在用户输入桌面直接开窗。本轮从 PowerShell 通过 Win32 `CreateDesktopW` 新建随机名桌面，在 `CreateProcessW` 的 `STARTUPINFO.lpDesktop` 指定该名，以 CREATE_NO_WINDOW 启动控制台命令，保留实际 Windows Vulkan 渲染窗口，不调用 SwitchDesktop。单进程外层等待上限 240 秒，超时作废。脚本另设 NO_FOCUS、禁用自动关窗和 180 秒帧循环超时，加载线程在完成后才收回，线程或驱动卡死依靠外层超时。全程零键鼠操作，音频 Dummy。

```powershell
$ErrorActionPreference = 'Stop'
$exe = 'C:\Apps\Godot\Godot_v4.7.2-stable_mono_win64\Godot_v4.7.2-stable_mono_win64_console.exe'
$package = (Resolve-Path 'target/r10-b2-7fd24d1c/run1').Path
$expected = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$r = "$PWD\target\r10-b3-$([guid]::NewGuid())"
New-Item -ItemType Directory $r | Out-Null
target/debug/exa-render-scene.exe verify $package $expected *> "$r/verify.log"
if ($LASTEXITCODE) { throw 'verify' }
foreach ($mode in 'capture','no-readback') {
    $run = "$r\$mode"
    $d = "$run\user"
    New-Item -ItemType Directory $d | Out-Null
    $env:APPDATA=$env:LOCALAPPDATA=$env:USERPROFILE=$env:HOME=$env:TEMP=$env:TMP=$env:DOTNET_CLI_HOME=$d
    $env:EXA_SAVE_PATH="$d\world3d.bin"
    $env:EXA_IDENTITY_PATH="$d\client.uuid"
    $env:EXA_CERT_PATH="$d\cert.der"
    $env:EXA_SETTINGS_PATH="$d\settings.cfg"
    & $exe --path godot --windowed --resolution 1280x800 --rendering-method forward_plus `
        --rendering-driver vulkan --disable-vsync --max-fps 0 --audio-driver Dummy `
        --log-file "$run/engine.log" --script res://tests/r10_replay.gd `
        -- $package $expected "$run/out" $mode *> "$run/stdout.log"
    $code = $LASTEXITCODE
    $code > "$run/exit.txt"
    if ($code -or (Select-String -Path "$run/*.log" -Pattern 'ERROR|WARNING|leak|crash') -or
        !(Get-Content -Raw "$run/out/result.json" | ConvertFrom-Json).passed) { throw $mode }
}
```

四个用户参数依次为包绝对目录、64 位小写十六进制 SHA-256、工作树 target 下尚不存在的绝对输出目录、模式。父目录须已存在。负测在另一隔离用户目录使用同一入口，图形参数换成 `--headless`，先传 64 个零，再在新目录传正确值，两者均须非零退出。已有输出目录直接拒绝。任何退出异常、脚本或 shader 错误、泄漏提示、日志或结果缺失都不能通过。

## 画质与交接

- 实测 Windows，Godot 4.7.2 Mono，Vulkan 1.4.349，Forward+，AMD Radeon RX 7900 XTX。1280×800，纵向 72°，裁面 0.05–2048 m，右手 Y 向上，零朝向 −Z。按 eye 和弧度 `(pitch, -yaw, 0)` 使用 Camera3D，核对实际位置与前向。禁用插值，cut 额外重置。30 Hz 逻辑时间只随步推进，不做墙钟配速。加载期限制空帧 60 FPS，回放期读取 max_fps 和 vsync 均为 0。未测 DWM 或显示器刷新。
- 独立 Environment 使用线性映射、默认单位曝光与 sRGB 背景 `#97b9d0`，PNG 实测同色。渲染比例 1，MSAA、TAA、FXAA、去色带、GI、雾、阴影、动态灯光、额外贴图和 UI 均关闭。CW、背面剔除、正常深度测试和不透明写深度，水同样不透明。
- [着色器](../../godot/tests/r10_replay.gdshader) 用 MODEL_NORMAL_MATRIX 在顶点阶段转到世界空间，片元归一化。输出 `base_linear.rgb * (0.35 + 0.65 * max(0, dot(normalize(world_normal), normalize(vec3(0.45,0.82,0.35)))))`，由 Forward+ 做 sRGB 输出。地形以 CUSTOM0 RGBA32F 保存原始线性色，避免内建顶点色的 8 位量化。工业直接传线性 albedo_linear.rgb，未使用金属度和粗糙度。UV 和地形 UV2 仍上传。Godot 内部法线打包、渲染目标精度及输出舍入可能带来像素差异。
- [后台读取](../../godot/tests/r10_replay_data.gd) 对实际解码的 JSON 字节、scene.sha256 和清单绑定的几何缓冲独立复核 SHA-256，检查版本、尺寸、连续偏移、属性和索引。纯数据一次批量解码，不在帧内读包。主线程为每个非空新 ID 新建 ArrayMesh，即使多个 ID 指向同一表面也逐份上传。每个工业模型内的四个平移实例共享该 ID 的网格。空结果有回执、无节点。核验表面数量、格式、材质、顶点和索引长度后，在同一主线程回调切换相机和完整选择集，随后释放旧节点。未选中的驻留节点隐藏，重连后检查所有存活 ID 的 session。close 先清可见再逐个回收，额外等待一帧。底层 GPU 资源寿命由引擎管理。
- 每批对照所有实际节点的网格、场景树可见性、工业位置、驻留远景瓦片和三角形。[覆盖检查](../../godot/tests/r10_replay_cut.gd) 从可见 ID 重数完整八段列和远景瓦片，按 512 m 根分区，排除回退、重复与父子重叠，空结果也计覆盖。仅末批按 gate 要求近区或完整森林。版本与目标的就绪性仍取自已核验 B2 计划。逻辑覆盖不代表 GPU 像素覆盖。
- 每批从 process_frame 发布后等待 frame_pre_draw 和 frame_post_draw，检查连续绘制帧号和可绘窗口。只有 capture 在该批 post_draw 后、下一次切换前读回根视口，在内存中暂存并排除纯色图。按森林根数变化、飞行中心变化和其他机位末批采样。日志与 PNG 在回放后落盘。no-readback 路径只读 CPU 网格元数据与引擎统计，禁用图像和几何缓冲回读。绘制通知与统计反映引擎帧提交，未测独立 GPU 完成时间、交换链呈现或物理屏幕可见性。

## B4 与 D 对照

`result.json` 记录模式、两个摘要、图形参数、load_us、资源合计、close 顺序和清理结果。elapsed_ms 从脚本开始到清理，排除末尾文件输出。`batches.jsonl` 每行一批，数组保持顺序，JSON 数字中的整数可按值比较。使用同一指纹下的 `(session, tick, batch)` 对齐，批次从零开始。

| 字段 | 含义 |
| --- | --- |
| name / center / eye / yaw / pitch / cut / sim_tick / logical_ms / epoch / network_epoch | 路线与相机，epoch 为回放 epoch |
| upload / visible / fallback / release / live | 回执、已核对的有序选择、回退子集、已移除和当前驻留的全量 ID。live 为插入顺序 |
| meshes / objects / visible_objects / gallery_instances | 实际非空网格、节点、选中节点和工业实例计数 |
| upload_triangles / visible_triangles / gallery_triangles | 单份交接、含实例选择、工业实例三角形，均在视锥剔除前 |
| near_sections / guard / columns / roots / far_resources / edit_sections | 实际选择与驻留核算。plan 为 B2 计划，near_current 含版本要求，可能低于仍在屏幕上的段数 |
| start_us → ready_us → published_us → checked_us → pre_draw_us → post_draw_us → end_us | 引擎启动以来的微秒时刻。依次划分建资源、切换释放、审计、等待绘制、引擎绘制及统计和可选截图 |
| draw_frame / draw_calls / primitives / png | 引擎累计帧号、视口可见绘制调用与图元计数、可选截图文件名 |

两模式可在 PowerShell 7 保留原始字段顺序复核。另逐批将四组交接 ID、三角形、根和面积对照 scene.json，检查各时间戳非递减、相邻 draw_frame 递增 1、末尾 close 和空表。

```powershell
$digests = foreach ($mode in 'capture','no-readback') {
    $lines = [Text.StringBuilder]::new()
    foreach ($t in (Get-Content "$r/$mode/out/batches.jsonl" | ConvertFrom-Json -AsHashtable)) {
        foreach ($key in @($t.Keys)) {
            if ($key -match '_us$|^png$|^draw_frame$') { $t.Remove($key) }
        }
        [void]$lines.AppendLine(($t | ConvertTo-Json -Depth 8 -Compress))
    }
    [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($lines.ToString())))
}
if ($digests[0] -cne $digests[1]) { throw 'different batches' }
```

## 本机验收记录

2026-12-21，起点 `4dbec3c64d1318a962484b554822605b0bbea7f7`。证据目录 `target/r10-b3-4dbec3c6-64223f/`，保留 verify.log、comparison.log、images.log 及 capture、no-readback 下的 command.txt、stdout.log、engine.log、exit.txt 和 out。`wrong-sha/exit.txt`、`headless/exit.txt` 和 `headless/reuse-exit.txt` 记录三次退出 1。早期 trial1 漏取飞行图，改成按中心变化取图。trial2 的 review.png 为逐图检查用缩略图，22 张原图 SHA-256 均与最终 capture 相同。

- 两轮均退出 0，无脚本、shader 或退出泄漏提示。133 步、288 批、5,489 次交接（含 2,535 空）、5,920,014 个上传三角形，批中释放 5,002，close 487，剩余 ID 与对象均为零。绘制帧分别为 152–439、145–432，每批至少两次可见绘制调用。去除时刻、帧号及截图名的对照摘要均为 `148990E990E8617C588E432247BDC56EA0853D21B2D0B29806B24723D5FBB93B`。无回读轮没有 PNG。
- 0 末批近区 392/392，森林根从 0、8、39、70、79 到 81。39 根画面可见悬空的远景带和中间缺口，完整时缺口填上。0 与 8 根、70 与 79 根两组截图分别相同，根增加不保证当前机位像素变化。1、2 末批各 82,944 列、81 个根、581 个远景目标全部交接，799 个可见 ID、550 个可见节点、741,432 个三角形。航拍与地面视口图元分别为 63,546 和 205,700。
- 120 步飞行从列 −12 跨到 −16，5、43、81、119 切列，119 和 120 末批各 336 近段。124 着陆及后续传送按 near 验收。125–128 的雪坡、洞穴近壁、城堡室内和工业画廊各为 70、71、71、70 根。洞穴视野窄，8 像素间距抽样有 6 种颜色。画廊 6 模型 24 实例使视口图元从 117,640 增到 246,920，正好增加 129,280，选择总量 724,756。
- 129–131 分别可见两个、一个、零个上层棕色目标块。两段原点 (0,96,0)、(16,96,0) 的实际三角形为 16/16 → 10/18 → 10/10，依次对应 (15,108,8)、(16,108,8) 从 7 到空气。132 首批移除会话一的 1,394 个 ID，重连末批新 ID 5159、5215 仍为 10/10。重连后相机的 X、Z 仍为 16、11.5，眼高从 109.58 降至 85.94339 米，画面只见下方林地与天空。近区和保护圈恢复，完整远景根为零。重连后的编辑结果由网格记录核对，截图没有拍到原目标。截图与图元检查仅覆盖这条离线路线。
