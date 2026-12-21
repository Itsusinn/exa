# R10-A2 共享场景采集

两个宿主应复制或只读打开**同一目录**，并核对 `snapshot.id`。重新采集会产生不同的临时身份、端口、接收顺序和时钟。身份、协议、种子和视距见 [回放格式](../render-replay/README.md)。采集器仅依赖 Rust 工作区及现有锁文件中的库，正式入口和独立服务端均不依赖本包。

## 采集与读取

| 操作 | v1 索引和轨迹 | v2 索引和轨迹 |
| --- | --- | --- |
| `Dataset::load` | 保留 R6 提交和协议 35，原索引无 `producer` | 协议 36，按索引还原采集程序摘要，与轨迹一致 |
| `Index::new`、`Dataset::from_parts`、`capture`、`pilot`、`diagnose` | 拒绝写入 | 限生产登录协议 36，核对当前程序摘要 |

v2 的 `index.json` 增加必填对象 `producer`，含 `protocol` 和 `collector_sha256`。两项也写入 `capture.json` 顶层。内存服务端和采集器在同一进程，启动时用已有的 ring 对当前可执行文件做 SHA-256，读取失败即终止。记录的是可核对的二进制来源。工作目录的 Git HEAD 无法证明已有程序的来源，因此 v2 不填 Git 提交。保存可信的构建记录、程序摘要及 `snapshot.id` 供独立对照。摘要检测文件损坏与混搭，不能认证能同时重写三件文件的人。读旧包无需原程序或 Git。完成采集前会按索引逐步应用消息，再落盘轨迹并重读三件核对 ID，诊断的 `verify_write_capture` 包含重读时间。

轨迹和索引必须同版。拒绝缺失、混入、显式 null、未知字段或未知版本的身份。`Dataset::load` 检查轨迹和原件摘要，`Scene::advance` 逐步解码并核对状态。每次登录必须依次收到 Welcome3d、沙盒时钟和一份物品目录。重连清除前一份目录。

R6 在沙盒也会发送 `ItemCatalog`。v1 只接受 R6 提交按物品 ID 排序的 58 条定义，完整紧凑 MessagePack 对象长 3381 字节，SHA-256 为 `aab1cfab369809619891df4630ca2eb4851b4396f4320c6b76661f6f86bee8cb`。离线解码器先核全对象摘要，再解码并逐字节复核重编码。用 `scene.r6_items()` 读取本会话原定义。v1 的 `scene.model().item_registry` 保持空，避免向旧世界添加车件。v2 使用生产目录校验和模型，必须含五种车件。换版、删改、乱序、缺失或重复的历史目录均拒绝。固定定义见 [R6 测试夹具](src/tests/r6-items.json)。

回环诊断对 v1 仍检查长度帧、原始字节及逐条重编码，使用隔离的离线读取路径。v2 继续通过生产 `read_message`。回放解码时间含离线消息封装和历史目录校验，v1 回环读时还含原帧比较，不宜直接与 R6 原计时合并。生产登录和 TLS 不变。

协议升到 37 时，已有录制仍保留 35/36，新采集在审核并登记新布局前报错。若 `World3d` 包装变化，先按录制版本在本包离线解码旧包装，保留确认号、沙盒状态、身体、库存及客户端重建所需事实。为新包装分配独立格式，同时检查回环诊断的逐字节重编码，禁止猜测布局、重写旧消息或放宽生产握手。

## 复跑

在仓库根目录运行。首次构建与采集分开，以下均使用 dev 档。完整采集可能需要数分钟。可先把 `capture` 换成 `pilot`，此时森林和航拍只等待近区，不能用于完整远景验收。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) target
cargo +stable build --locked -p exa-render-capture --jobs 2
$out = & target/debug/exa-render-capture.exe capture
if ($LASTEXITCODE -ne 0) { throw 'capture failed' }
$dir = $out[0]
$out
$producer = (Get-Content -Raw "$dir/index.json" | ConvertFrom-Json).producer
$sha = (Get-FileHash target/debug/exa-render-capture.exe -Algorithm SHA256).Hash.ToLowerInvariant()
if ($producer.protocol -ne 36 -or $producer.collector_sha256 -cne $sha) { throw 'wrong producer' }
target/debug/exa-render-capture.exe verify $dir
cargo +stable run --locked -p exa-render-replay --jobs 2 --example trace -- "$dir/capture.json"
cargo +stable test --locked -p exa-render-capture --jobs 2 -- --test-threads=1
cargo +stable clippy --locked -p exa-render-capture --jobs 2 --all-targets -- -D warnings
cargo +stable fmt -p exa-render-capture -- --check
```

`capture` 在本树 `target/r10-a2-<UUID>/` 新建目录。每轮用 `VoxelWorld::new(12345)`，不打开存档。生产服务端绑定 IPv4 回环动态端口，使用本轮内存证书和 `connect_endpoint` 的 TLS 校验，生成专用 UUID 登录。重连在同一内存世界等上一连接退出后复用本轮身份。无停服读档。保留的文件不含证书、私钥或登录请求。只消费成功退出、三件齐全且摘要符合约定的采集。

- `messages.rmp` 是按接收顺序用 rmp-serde 重编码的连续 `ServerMessage` 对象，含登录响应、时钟、目录、权威快照、设备订阅、区段、卸载、远景中心和瓦片。无自制帧头，不含传输层分包。上限 128 MiB，单条读取上限 1 MiB。
- 两版 `index.json` 每步记录采样名、姿态、门槛、编辑、累计字节终点（不含该偏移）、实采时间、服务端时钟、已探索列、会话、网络 epoch、中心、脚位、最近同步时钟、近区和设备修订及缓存计数。空差量可复用上一状态。最多 512 步，单个 JSON 最大 2 MiB。区段坐标与数据在 `Chunk3d`，R6 近区只有客户端累计修订。原始瓦片的原点、步幅和源修订见 `DistantTile`，网格修订由生产缓存派生。
- `capture.json` 直接传给 `Replay::from_json`。标识为 `sha256-` 加 `index.json` 原字节紧接 `messages.rmp` 的 SHA-256。加载时从这两件重新构造轨迹，核对标识、姿态、事件和门槛。校验用于识别混用或损坏，使用本机可信来源。逐步解码失败、事实不符、缺段、门槛不足或超时即停止。

## CPU 与 IPv4 回环分项

沿用上面的环境与构建。完整实录另需从可信清单提供整个 `snapshot.id`。每条命令各启一个新进程。

```powershell
$a2 = 'target/r10-a2-5fc83064-cea0-4037-b849-6b9690cc9416'
$id = 'sha256-257151665aa5d3076c70516f3b1a0d3074a8d52c2e56748961676517e8d9c0a8'
target/debug/exa-render-capture.exe loopback $a2 $id
target/debug/exa-render-capture.exe diagnose
```

`loopback` 在新建的 `target/r10-d2c2-<UUID>/loopback.json` 给出内存、无节流 QUIC 和应用观测。它要求完整远景、两次编辑与重连，拒绝 pilot。无权威生成、网格或 GPU。`diagnose` 运行完整权威采集，在新建的 A2 目录附加 `live.json`。用原 `verify` 检查该目录。两种模式都将客户端和服务端限定在 IPv4 回环，使用内存证书和 TLS 校验。详细的[计时边界、复算和实测](../docs/r10/loopback.md)解释了两者的区别。

## 离线消费

```rust
let data = exa_render_capture::Dataset::load(dir)?;
let mut scene = data.cursor();
let mut playback = data.replay().playback();
let mut far = exa_client::distant::Mesher::default();
// 在每个 Step::Frame(frame) 里执行一次
scene.advance(frame.tick)?;
let sample = &data.index().samples[frame.tick as usize];
let model = scene.model();
let near = exa_client::presentation::terrain_chunk(model, origin);
let ready = scene.take_distant(&mut far);
```

每个宿主各建一套游标和网格器。按步从零开始，`advance` 用生产 `Client3d::apply` 恢复截至该步的全部输入，核对相机所对应的权威状态、编辑两端的近区和 1 m 远景前后值及库存修订。事件用于调度，无需再写方块。重连时清理旧上传队列、可见集合和网格，并调用 `far.reset()`。会话号与回放一致。实采从出生地传送到森林，因此首段网络 epoch 从 2 起，回放本地 epoch 从 1 起。用各自的令牌，不能混用。

`take_dirty_chunks()` 可取走近区脏集合，含卸载和邻居。持续轮询 `take_distant` 并检查 `far.error()`，返回的键含代次、网络 epoch、瓦片和两种修订，`effective_stride` 是预算降级后的实际步幅。遇 `Waiting` 继续处理资源，只有宿主按 [v1 覆盖规则](../render-replay/README.md) 实测上传和交接后才可 `confirm`。离线 `verify` 按索引检查 CPU 输入，每个检查点重算全部近段，增量排空远景 CPU 网格并核对已收目标的两种修订。它不代替 GPU 门槛，也不使用模拟回执。示例 `trace` 只验证调度。

## 采集与回放时间

- 冷启动计时从创建内存世界前开始。目录创建、编译、进程与 Tokio 启动在计时外。传送日志在写出命令后采样。检查点 `elapsed_ms` 包括之前的生成、传输、等待、序列化、应用及近区与权威逐段核对，不是单独的网络延迟。最终落盘、读回和网格另计。没有逐包时间。
- `authority_tick` 在采样时锁住世界读取 `clock().elapsed_ticks()`。本轮全新世界的两种时钟从零同步递增，空服暂停。该值可领先客户端最近的 `ClockSync`，也不等于某条消息的发送步。输入确认号 `seq` 只用于等待输入执行。
- 回放从首个森林检查点的权威时钟起算，按固定 30 Hz 每个样本一步。等待、传送和网络间隔已压缩。实采 120 次左移加速输入依次等确认，每次留一个飞行样本。相机按脚位与预设朝向编排，竖直 FOV 72°，森林眼高 1.58 m，航拍仅调整观察姿态。未采集真实鼠标或宿主相机。
- `verify` 的 `load_ms` 含文件加载、摘要及轨迹校验，`decode` 为该步解码、应用和状态检查，`near_time` 为近区 CPU 网格，`far_time` 包括远景任务、轮询休眠和修订检查。`new_lods` 统计本次新交付的（输入步幅，实际步幅）。均无 GPU 上传、绘制、读回、遮挡、帧率或图像结论。

## 本机记录

2026-12-21 Windows dev，采集时 HEAD `1c2b961`。数据在 `target/r10-a2-5fc83064-cea0-4037-b849-6b9690cc9416/`，标识 `sha256-257151665aa5d3076c70516f3b1a0d3074a8d52c2e56748961676517e8d9c0a8`。日志在 `target/r10-a2-run-e8af7861-c9a9-4c6d-a5d5-fc64fde8729c/`，含 `run.log`、`sha256.txt`、`trace.log`、`verify.log`、`repeat.log` 与 `comparison.txt`。这轮在开发中分两步采集原始文件并生成轨迹，当前 CLI 合并执行。三个文件共 50,741,560 字节。两次离线复核除耗时外报告相同，未逐顶点比较。数据和日志均在 Git 忽略目录。

创建世界 728 ms，回环端口 51298。森林命令写完 2.510 s，近区齐 4.521 s，完整接收 242.746 s，期间已探索列均为 91。正常与航拍使用同一份数据，根区覆盖 X [−2560, 2048)、Z [−2048, 2560)，满足两轴各 2048 m。森林近区 976,074 个顶点，目标瓦片中有 241 个实际步幅变粗。期间也有本机开发和试跑负载，时间只用于复核本轮。

以下检查点均有 392 段。远景列出实际缓存内的计划根数与目标数，分母分别为 81、581。只有第 1、2 步要求完整远景。

| 步 | 场景与脚位 XYZ | 权威步 | 根 / 目标 | 核对 |
| --- | --- | ---: | ---: | --- |
| 0 | 森林 −191.5, 53, 0.5 | 111 | 0 / 103 | 12,972 树叶格 |
| 1、2 | 同脚位，眼 Y 54.58、163 | 7258、7259 | 81 / 581 | 同网络 epoch 2 |
| 124 | −241.89978, 53, 0.5 | 7384 | 81 / 581 | 跨 −192、−208、−224、−240，途中最低 336 段 |
| 125 | 雪山 192.5, 91, 0.5 | 7466 | 72 / 355 | 地表 73，近区 3,496 雪格 |
| 126 | 洞穴 328.5, 14, 327.5 | 7548 | 72 / 323 | 地板 13、顶部 19 |
| 127 | 城堡 −370.5, 34, 201.5 | 7629 | 72 / 340 | 朝西，地板 33，近区 628 木板 |
| 128 | 画廊 64.5, 110, 32.5 | 7706 | 72 / 457 | 保留开放机位，A3 可另装配设备，无工业运行实采 |
| 129 | 靶场 16, 108, 11.5 | 7762 | 72 / 483 | 两块木板，镜头朝 −Z |
| 130、131 | 原位依次采掘 | 7783、7829 | 72 / 493、508 | 近区修订 3047 → 3048 → 3049，1 m 瓦片源修订分别到 304、305 |
| 132 | 重连 16, 84.36339, 11.5 | 7879 | 0 / 95 | 会话 2、epoch 1，飞行解除，下降中两靶均空 |

地标依据本机 `target/ecology-sites.json` 和[城堡庭院](../README.md#小镇村庄城堡与地表细节)。唯一开服前布置为已生成出生区 X=15、16，Z=8，Y=107 各一块石支撑，Y=108 各一块木板，仅覆盖已知空气。瞄准用共享射线核对，服务端按正式 `EditBlock` 验证，两个区段各自从木板 7 变为空气 0。远景只在靶块所在精细瓦片核实变化，未等待全部祖先更新。

### 最终命令复核

同日在另一个新世界用上方 `build --locked`、`capture`、`verify` 连续复跑，三个命令均成功。采集计时 238.241 s 时森林收到 392 段、81 根及 581 个目标瓦片。X=15 和 16 两次采掘后，精细瓦片源修订分别为 304、305。重连后近区 392 段、收到 95 个目标瓦片。离线复核共 133 步，未启动 GPU。日志见 `target/r10-a2-coordinator-1c2b961/`，本轮标识为 `sha256-19636eb16fa4d7ab7f951c7b00306bb39df2d25b172420f08813a1efa782e44b`。

两轮在第 130 步分别收到 493、468 个目标瓦片。为避免接收时序影响绘制对照，后续两端固定使用第一轮的同一份数据（标识以 `sha256-25715166` 开头）。在其他机器复跑时，采集一次后让两端核对完整标识并共享该目录。

## R10-A3 工业画廊 v1

[导出器](../godot/tests/r10_gallery.gd) 只读 A2 元数据。它按 [scene_performance.gd](../godot/tests/scene_performance.gd) 的四排六列布置，使用 [测试输入](../godot/tests/industry_models.gd)、R6 `GameBridge.equipment_model_layout` 与 [生产装配](../godot/src/industry_models.gd) 各建一次储罐、密闭罐、双流换热器、冷凝器、再沸器和泵。这是生产几何展示夹具。没有开服、放置权威设备、运行工业流程或写回录像。两个宿主使用同一次本地导出的两件文件，保留在忽略目录，不分发几何或素材。

### 复跑与验收

在根目录的新 PowerShell 进程中复用 [R6 基线](../docs/r10/r6-baseline.md) 的已导入源码工程与 debug DLL。Godot 只运行无头导入和脚本，不接收桌面输入。在专用 PowerShell 中设置隔离环境，结束后关闭该进程。先确认 `DOTNET_ROOT` 指向含 SDK 的目录。每次导出须指定尚不存在的绝对目录。

```powershell
$ErrorActionPreference = 'Stop'
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD\target"
$env:EXA_CAPTURE = "$PWD\target\r10-a2-5fc83064-cea0-4037-b849-6b9690cc9416"
$r = "$PWD\target\r10-a3-$([guid]::NewGuid())"
$d = "$r\user"
New-Item -ItemType Directory $d | Out-Null
$godot = 'C:\Apps\Godot\Godot_v4.7.2-stable_mono_win64\Godot_v4.7.2-stable_mono_win64_console.exe'
$common = @('--headless','--audio-driver','Dummy','--path',"$PWD\godot")
$env:PATH = "$env:DOTNET_ROOT;$env:PATH"
$env:APPDATA=$env:LOCALAPPDATA=$env:USERPROFILE=$env:HOME=$env:TEMP=$env:TMP=$env:DOTNET_CLI_HOME=$d
$env:EXA_SAVE_PATH="$d\world3d.bin"
$env:EXA_CERT_PATH="$d\cert.der"
$env:EXA_IDENTITY_PATH="$d\client.uuid"
$env:EXA_SETTINGS_PATH="$d\settings.cfg"
& $godot @common --editor --import --quit *> "$r\import.txt"
if ($LASTEXITCODE -or (Select-String 'ERROR:' "$r\import.txt")) { throw 'import failed' }
foreach ($name in 'run1','run2','v5off') {
    $env:EXA_V5 = if ($name -eq 'v5off') { '0' } else { '1' }
    & $godot @common --log-file "$r\$name.log" --script res://tests/r10_gallery.gd -- $env:EXA_CAPTURE "$r\$name"
    if ($LASTEXITCODE) { throw 'export failed' }
}
Get-FileHash "$r\run1\gallery.json","$r\run2\gallery.json"
```

在另一个干净进程中将 `$r` 设为上一步输出根目录的绝对路径，再按上方设置 `RUSTC_WRAPPER`、`CARGO_TARGET_DIR`、`EXA_CAPTURE`。普通测试不需要本地数据，以下命令显式包含实物验收。

```powershell
foreach ($name in 'run1','run2','v5off') {
    $env:EXA_GALLERY = "$r\$name"
    cargo +stable run --locked -p exa-render-capture --jobs 2 --example gallery -- $env:EXA_CAPTURE $env:EXA_GALLERY
    if ($LASTEXITCODE) { throw 'gallery rejected' }
    cargo +stable test --locked -p exa-render-capture --jobs 2 -- --test-threads=1 --include-ignored
    if ($LASTEXITCODE) { throw 'test failed' }
}
```

### 宿主契约

```rust
let data = exa_render_capture::Dataset::load(capture_dir)?;
let gallery = data.load_gallery(gallery_dir)?;
for instance in &gallery.instances {
    let mesh = &gallery.meshes[instance.mesh];
    // 只在 frame.tick == gallery.key.tick 的展示阶段使用，平移 instance.translation。
    // mesh.surfaces 可共用 GPU 缓冲，surface.triangles() 统一产生局部下标三元组。
}
```

- `gallery.json` 为 UTF-8，`gallery.json.sha256` 是其原字节 SHA-256 的 64 位小写十六进制文本，无换行。用于检测本地文件损坏，来源须可信。装载器核对 A2 的重算标识、`gallery` 近区检查点、脚位 [64.5, 110, 32.5]、回放第 128 步及完整相机键。实采权威步为 7706，相机 [64.5, 111.58, 32.5]，yaw 0，pitch −0.3，竖直视场角 72°。性能脚本的 −0.04 仅用于其自己的展示。
- 右手系，米，Y 向上，零朝向看 −Z。实例按行引用网格下标 0–5，对应展示编号 0、4、5、9、10、2。变换仅有世界平移，法线不变。每个表面含局部位置、单位法线、原 UV1、从零开始的局部索引。空 UV 表示缺失，空索引表示按顶点顺序每三个绘制一面。Godot 用 ArrayMesh 三角形和原绕序，空索引留空。wgpu 在保持相同投影方向时用 TriangleList、Cw，按索引是否存在选择 draw_indexed 或 draw。若宿主额外镜像坐标系需相应翻转正面。
- 导出时启用 JSON 完整浮点精度，装载为 f32。保留材质原名（空格和下划线有区别）、从 Godot sRGB 转换一次的线性 RGBA、metallic 与装配完成后的 roughness 标量。Godot 若赋回 albedo_color 先转回 sRGB，wgpu 着色直接使用线性值。记录 V5 开关，表面细节沿用生产默认开启。公共子集未带三平面纹理、法线扰动、粗糙度贴图或清漆，不能据此声称完整 PBR 一致。
- v1 文件上限 12 MiB，每网格 1–16 个表面，每面最多 16,384 个顶点、65,536 个引用。校验长度、有限值、设备尺寸（1 mm 容差）、UV 绝对值 ≤16、材质范围、索引、非退化及叉积与平均法线方向。正常 [导出清单](../scripts/godot.rs) 未包含 tests，Windows 预设也排除 `tests/*`。本轮未打包。

### 2026-12-21 本机无头记录

工作树 HEAD `121ce07`，上文第一轮 A2。证据在 `target/r10-a3-efcbd127-aed3-40e6-8ca2-169211736bca/`。复用 DLL SHA-256 `37f9d353243cce2c7bb77bc1a9bf536e063b73b22c55538e188cef89bb4fd5af`。首次导入系统 PATH 优先找到缺 SDK 的 dotnet，按仓库脚本调整后 `import2.txt` 仅有基线的 MCP 插件缺失警告。`first/` 是修正 tick 整数编码前的试跑，不用于验收。

| 目录 | JSON 字节 | 表面 / 带 UV | 局部顶点 / 三角形 | 视锥内完整三角形 / 实例化总数 |
| --- | ---: | ---: | ---: | ---: |
| run1、run2 | 6,821,680 | 38 / 38 | 43,796 / 32,320 | 128,638 / 129,280 |
| v5off | 6,086,623 | 34 / 34 | 38,678 / 28,000 | 111,518 / 112,000 |

两次默认 JSON 摘要均为 `c0ae457ef402542770f0e7c645d968763eef589e7562dbbd2ffbe72180091dc4`，关闭 V5 后为 `4185d723fa7c814e28f55ed013d1d39af939c44e8c713b2d31489c3a2b9da8a4`。默认有 10 个材质原名，拉丝钢线性红约 0.47、金属度 1、粗糙度约 0.425。详见各 `*-verify.log`、`tests.log`、`test-run2.log`、`test-v5off.log`、`clippy.log`。以 1280×800、近远裁面 0.05 / 2048 m 检查三个顶点均在视锥内的三角形，24 个实例各自非空。未做背面剔除、遮挡、GPU 绘制或像素验收。
