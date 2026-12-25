# R10-B2 公共场景包 v1 / v2

[编译器](src/compiler/mod.rs) 在离线 Rust 进程里各运行一份 [A2 Scene、A3 Gallery](../render-capture/README.md)、[Playback 和 B1 Display](../render-replay/README.md)。输出给两个实验宿主共同读取。默认库与 `verify` 只用 serde、serde_json、ring 和 anyhow。生产客户端、独立服务端、协议和存档没有反向依赖。两版都要求完整 133 步路线和配套默认 V5 画廊。

**编译和核验都没有上传 GPU 或显示帧。** 这里的完成是生成一份可重放计划所需的虚拟交接。宿主仍要独立核验真实资源、可见集合、帧提交、实际显示、退出清理及耗时。A2 的生成、网络和保存时间也不在本轮计时中。

## 复测本轮同一包

复核 **R6 历史对照** 时，B3、B4 都用下文固定目录。宿主用 `Package::open_expected(dir, expected)`，或在 Godot 中独立比对文件哈希。expected 来自对照约定，必须是完整的 64 位小写十六进制清单 SHA-256，不从待测目录自行选定。以下在工作树根目录使用 PowerShell。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD\target"
$fixed = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
cargo +stable run --locked --jobs 2 -p exa-render-scene -- verify target/r10-b2-7fd24d1c/run1 $fixed
```

不指定指纹的 `verify DIR` 和 `Package::open(dir)` 核对包内摘要、格式、完整几何、引用、门控和轨迹，允许其他有效基线。指定指纹再核对该次对照的身份。独立读包无需 A2、A3 源文件。[read 样例](examples/read.rs)只收包目录，[实物测试](src/tests.rs)从包内读取 `scene.sha256`，两者均不能替代带外部指纹的 `verify DIR SHA`。

## 在干净工作树建立新基线

Git 不含 target。先按 [A2 采集与 A3 导出说明](../render-capture/README.md) 用 `capture` 获取完整录像，保留三个文件，不能用 `pilot`。[编译器](src/compiler/mod.rs)通过 Dataset 重算采集标识，按索引逐步应用消息并核对状态，要求 133 步、第 1、2 步均为 full。传入[配套画廊](../render-capture/src/gallery.rs)时还查原字节摘要、`capture_id`、第 128 步相机和 V5 开关。

**按来源选版本。** [时钟校验](src/schedule/clocks.rs)区分回放时钟和采样事实。两条回放时钟各自按起点加相对步数，检查 u64 溢出。采样的权威日历 `authority_tick` 跨会话不倒退，且不低于当步 `clock_sync`。

| A2 索引与协议 | B2 清单 | 模拟起点、日历起点 |
| --- | --- | --- |
| v1/35、v2/36 | v1，省略 source 和 frame_tick | 均取首个 authority_tick |
| v3/37 | v2，source 记录 a2_version、protocol、collector_sha256、sim_tick、clock_tick | 首个 state.frame.tick、state.clock_sync，允许不同 |

v2 每步另存实录中最后发布的 `frame_tick`，须为正且不小于该步 `clock_sync`。同一连接可跳过或重复采样，已发布帧和日历不倒退，同帧日历相同。重连重建发布下界。首步两项须与 source 对应，不对帧号与权威日历强加先后关系。来源、起点或帧戳缺失、显式 null、错版和未知版本均拒绝。单独读包能检查内部一致性，来源真实性还须用可信外部指纹，或从可信 A2、A3 重编对照。

将 `EXA_CAPTURE` 设为已核验 A2 绝对路径，按上述说明导入工程并以 `EXA_V5=1` 在隔离环境导出默认画廊。回到构建终端，将 `EXA_GALLERY` 设为同次导出的 run1 绝对路径。

只读已有可信本地数据。产物保存在忽略目录，勿提交或分发。输出必须是本树 target 下的新目录，已有输出不会覆盖。以下使用 Windows PowerShell、stable dev 档，各命令须成功才继续。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD\target"
$a2 = (Resolve-Path $env:EXA_CAPTURE).Path
$a3 = (Resolve-Path $env:EXA_GALLERY).Path
$root = "target/r10-b2-$([guid]::NewGuid())"
New-Item -ItemType Directory $root | Out-Null
cargo +stable build --locked --jobs 2 -p exa-render-scene --features compiler
if ($LASTEXITCODE) { throw 'build' }
foreach ($run in 'run1','run2') {
    target/debug/exa-render-scene.exe compile $a2 $a3 "$root/$run" *> "$root/$run.log"
    if ($LASTEXITCODE) { throw $run }
}
Get-FileHash "$root/run?/scene.json","$root/run?/geometry.bin"
$expected = (Get-FileHash "$root/run1/scene.json").Hash.ToLowerInvariant()
target/debug/exa-render-scene.exe verify "$root/run2" $expected
if ($LASTEXITCODE) { throw 'repeat mismatch' }
$env:EXA_SCENE = (Resolve-Path "$root/run1").Path
cargo +stable run --locked --jobs 2 -p exa-render-scene -- verify $env:EXA_SCENE $expected
cargo +stable run --locked --jobs 2 -p exa-render-scene --example read -- $env:EXA_SCENE
cargo +stable test --locked --jobs 2 -p exa-render-scene --all-features -- --include-ignored --test-threads=1 --nocapture
cargo +stable clippy --locked --jobs 2 -p exa-render-scene --all-targets --all-features -- -D warnings
cargo +stable fmt -p exa-render-scene -- --check
```

普通 `cargo +stable test --locked --jobs 2 -p exa-render-scene --all-features` 不需要录像或预先存在的仓库 target。带 `--include-ignored` 还会读取 EXA_SCENE，检查完整父子换手，并在内存中检查时钟平移、溢出、缺失门控、旧 epoch、重连遗留和退出泄漏。编译命令最后自动调用同一读包核验，失败或中断的目录整个作废。复核后单独记录新指纹，两宿主必须共享该包。不同采集的时钟、飞行中缺段、瓦片到达顺序和交接次数可变，新包不能代替本轮固定包。

## 轨迹、版本与分批

- [清单结构](src/lib.rs) 用 UTF-8 JSON，数组下标均从 **0** 开始。所有 u64 时钟、修订和 serial 为规范十进制字符串。其他整数受 v1 大小与范围约束，在 JSON 双精度下精确。1280×800，右手米制 Y 向上，相机 eye 是世界坐标，零朝向看 −Z。yaw 正向右、pitch 正向上，单位弧度。Godot 旋转 `(pitch, -yaw, 0)`，前向 `(sin(yaw)*cos(pitch), sin(pitch), -cos(yaw)*cos(pitch))`。竖直 FOV 72°，近远裁面 0.05 / 2048 米。每步用给定姿态，cut 时清插值，不用相机重推权威中心。
- tick 0–132 每步恰调一次 advance，读取已验证的编辑前后值。sim_tick、clock_tick 按上表起点以 30 Hz 前进。authority_tick、clock_sync 分别是 A2 采样权威时钟和客户端日历。logical_ms 取 floor(tick × 1000 / 30)，同一步分批不推进时间。中心改变可从 center、replay_epoch 判断，重连以 session 变化为准。首次网络 epoch 2 对应回放 epoch 1，重连后两者归 1。回放 gate 绑定 tick、session、replay_epoch、center 和要求，网格票据用网络 epoch。
- 每步取脏段和完整段名单，用权威中心、原始 revision 与 mesh_revision 同步 B1，核对根、目标和叶集合。近段只重算 pending_near，调用生产 terrain_chunk。远景从生产单槽 Mesher 持续 take_distant，保留实际 effective_stride。重连 reset。stage 拒绝过期和重复结果；预算错误、工作失败、无法前进、未齐的已收目标或超时中止。近景、远景、分批各有每步 120 秒限时，在工作项间检查，不强杀单次同步调用。
- CPU 先排空本步可得网格，再按 B1 同时准入的票据稳定排序，近段优先，远景从 32 米向 1 米，同档沿用票据顺序。每批最多 32 个资源。调用 complete 后只取一次可见集合。sync 的释放并入首批，完全无上传也保留一步。跨步不留待传 CPU 结果，已驻留资源保留原身份。画廊在 128 的末批额外交接六个网格，129 首批回收。末批检查 B1 实际报告后才给 Playback 回放令牌，非门控飞行逐步记录真实缺口。不能用根齐、接收数或上级回退推断 full。
- `cpu.json` 为独立微秒报告。load_us 含两份输入加载校验，decode_us 含应用消息和状态检查，near_us 与 distant_us 含 CPU 网格和 stage，后者还含轮询等待。plan_pack_us 含选层、交接计划和几何编码。total_us 另含同步。through_write_us 从开始到写完缓冲和清单，含哈希和编码，不含读回核验。这些都是本机经过时间。没有模拟生产每帧两项或 2 ms 预算。

### D2c3 CPU 分解

原 `compile` 命令在同一份 `cpu.json` 追加[分段计时与复算数据](../../docs/r10/mesh-cpu.md)。原字段仍为微秒，新增时间后缀 `_ns` 为纳秒。按 tick、批内序号和 job.id 关联同目录清单。jobs 按实际收集顺序记录，含没有新资源 ID 的重复或过期结果。远景 delivery 包含与后台线程并行的轮询及休眠，不能从中扣除 sleep 推算 worker CPU。sidecar 与报告写出时间单列在标准输出，均不参与工作负载指纹。

## B3 与 B4 读取同一目录

`Package::surface_bytes(sid)` 在同一验证完成后按表面索引借出只读原字节，范围与 `planes(sid)` 的全部分区一致，含表面局部索引。无此表面、长度或偏移溢出、越界均返回 None。见 [E1a 地形上传](../../docs/r10/terrain-buffers.md)，包格式和生成过程不变。

1. 两端使用该组约定的同一指纹。固定文件名 `scene.json`（≤16 MiB）、`scene.sha256`（原始 JSON 的 64 个小写十六进制 SHA-256 字符，无换行）和 `geometry.bin`（≤1536 MiB）。JSON 内的 geometry_bytes 与 geometry_sha256 绑定完整缓冲。cpu.json 不参与。无清单指定路径。校验用于识别误用和损坏，不能认证来源。建议启动前运行 verify，在宿主内再次比对给定指纹和实际文件。两次单独采集或不同数学库的浮点结果不能假定一致。
2. B3 的 Godot 测试脚本可用 FileAccess.get_sha256、JSON.parse 和 FileAccess.open，逐面 seek 到 **字节** offset。下面是已验证文件中单个表面的读取顺序，实际宿主还要检查每次读取长度和数组长度。B4 在默认特性下用 [Package::open 和 planes](examples/read.rs)，其只读切片可直接作为独立的 Float32x3、Float32x3、Float32x2、可选 Float32x4 与 Float32x2、Uint32 缓冲。Rust 装载会一次性读取并检查整个缓冲，计时应单列。

```gdscript
var n := int(s.vertices)
var k := int(s.indices)
file.seek(int(s.offset))
var positions := file.get_buffer(12*n).to_vector3_array()
var normals := file.get_buffer(12*n).to_vector3_array()
var uv := file.get_buffer(8*n).to_vector2_array()
if s.material.kind != "industrial":
    var linear := file.get_buffer(16*n).to_color_array()
    var pattern_ao := file.get_buffer(8*n).to_vector2_array()
var indices := file.get_buffer(4*k).to_int32_array()
```

3. 表面内无填充，小端 f32，索引从本表面顶点 0 起的 u32，每三个索引一个三角形。每面字节数为地形 56n + 4k，工业 32n + 4k。地形位置已是世界坐标，不再加原点。工业保留局部坐标，按每个设备的四个 translations 各平移一次，原行列次序为先行再设备。CPU 地形原为逆时针，将 021、032 两面还原为四角，索引改成 012、023。工业原为顺时针，保留索引，缺索引则顺序生成。两者均验证叉积与三顶点法线之和点积为负。Godot 用原包顺序，wgpu 用 TriangleList、Cw。仅额外镜像坐标时调整正面，避免双翻。
4. 地形按 [R6 voxel 着色器](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/materials/voxel.gdshader) 的 sRGB 函数转换一次，RGBA 的 A 为 1，UV2 是 pattern 和顶点 occlusion。R6 网格只提供色值与图案，用该版唯一水色 (0.29, 0.49, 0.58) 和图案 0 单独分面。工业保留 A3 线性 albedo_linear、材质原名、metallic 与 roughness。建议共同基础档直接用线性色和法线，水也按不透明独立材质处理。给 Godot 着色器直接传线性值，若赋给需要 sRGB 的 albedo_color 先转回。未带纹理贴图、倒角掩码、整面 AO 编码、风动植被、动态水、其他实体、天气、UI、光照或后处理。没有还原正式 Forward+ 和 SDFGI 画面，也没有真实工业运行。
5. 每批先按 upload 中的资源 ID 建立本批临时对象，引用 resources[id].surfaces 对应的 surfaces 表。几何去重只节省包空间，逻辑上传仍按每个新 ID 执行。空列表表示完成的空网格，必须登记和回执。有效键是包指纹、回放实例、session 和 ID，不能仅用位置、当前 epoch 或表面下标替代。每批可分帧准备，须等**全部**有效回执后才统一切换相机和 visible；Rust 可用 Batch::accepts 核对本批回执。缺失、重复、旧回放或失败应中止，保留诊断。重连时废止旧任务。
6. visible 是完整有序列表，包含空结果及 fallback 子集，未选中但尚未释放的资源继续驻留。上传成功后核对宿主实际资源表、可见 ID 顺序和几何数，切换后按 release 移除，GPU 最后一次引用结束再物理销毁。每批至少提交一次对应画面，记录 tick、批内序号、上传/可见/释放 ID、完成时刻、提交与呈现证据。upload_triangles 按资源单份，visible_triangles 含实例、未做视锥或遮挡剔除。coverage 为 B1 的 CPU 计划报告，vertices 是远景索引展开数。每一步末批完成且宿主满足 gate 才前进，提前满足 near 也不得跳过后续批。退出先清可见集合，再处理 close，核实表和队列清空。

## 本机固定输入与证据

2026-12-21 Windows dev，工作树起点 `7fd24d1c`。B3、B4 固定读 **`target/r10-b2-7fd24d1c/run1`**。同级 run2 独立重算，run1.log、run2.log、hashes.txt、tests.log、verify.log 和 example.log 用于复核。两轮 CPU 报告分别在各自目录，写完清单用时约 36.10、37.10 秒。首轮各步累计解码 3.39 秒、近段 2.36 秒、远景含等待 21.88 秒、计划与打包 7.27 秒。

| 文件 | 字节 | 两轮相同的 SHA-256 |
| --- | ---: | --- |
| scene.json（工作负载指纹） | 1,907,299 | `ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5` |
| geometry.bin | 594,658,856 | `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3` |

共 133 步、288 批、5,489 个逻辑资源（近段 4,190、远景 1,293、工业 6），其中 2,535 个为空，379 个远块实际步幅变粗。表面去重后 2,350 个固体、433 个水体、38 个工业表面。按交接累计 5,920,014 个三角形，过程中回收 5,002 个资源，close 再回收 487 个。该录像未触发非空近段回退池，池满和超时仍以 B1 测试为准。

| tick | 末批覆盖 | 根 / 81 | 已收 / 581 | 核对点 |
| --- | --- | ---: | ---: | --- |
| 0 | near | 0 | 103 | 近区 392 段 |
| 1、2 | full | 81 | 581 | 森林 18 批收敛，航拍复用 799 个可见 ID、741,432 个三角形 |
| 4–123 | 随步变化 | — | — | 120 步飞行，跨四列，119、120 末批近区 336 段，等级为空 |
| 124 | full | 81 | 581 | 着陆只要求 near |
| 125 | near | 70 | 355 | 山地 |
| 126 | guard | 71 | 323 | 洞穴 |
| 127 | near | 71 | 340 | 城堡 |
| 128 | near | 70 | 457 | 24 实例增加 129,280 个三角形，总计 724,756 |
| 129–131 | near、near、guard | 70 | 483、493、508 | 同眼位，按原轨迹依次转向两格 |
| 132 | guard | 0 | 95 | 首批释放旧会话 1,394 个资源，新会话独立重建 |

森林从 0、8、39、70 个完整根逐步到 81 个。原测试仅计 tick 1 的 80 次父块由完整子区接手，复跑测试合计 tick 0 和 1 有 82 次，另有 9 次旧块位置由同级或更粗块覆盖。编辑按 (15,108,8)、(16,108,8) 顺序从方块 7 变成空气。对照 (0,96,0)、(16,96,0) 两段，129 至 131 的表面 ID 分别是 2627/2649、2749/2750、2788/2789，三角形数 16/16 → 10/18 → 10/10。132 使用新的资源 ID，复用 2788/2789 的几何字节。不要用整帧总数推断单格差异。

### 第二组复跑证据

在同一起点另用已有完整采集 `target/r10-a2-f953a5d6-709e-42dd-bc04-f134b08d90f0`，只运行一次隔离无头画廊导出。证据在 `target/r10-b2-replay-c6489dd7`，其中 gallery 是配套 A3，second 是第二组场景包，rebuilt 是原组重编目录。第二组共 133 步、289 批、5,537 个逻辑资源、2,605 个空结果，几何缓冲 602,380,088 字节。两份实录的起始权威步恰好同为 111，其他时钟起点和溢出由内存变体覆盖。

| 第二组 | 标识 |
| --- | --- |
| A2 | `sha256-19636eb16fa4d7ab7f951c7b00306bb39df2d25b172420f08813a1efa782e44b` |
| A3 | `9868068412decefa5d3a0229b0b70ae3b3dd80742ac95073f360981ddaa8f6ee` |
| scene.json | `3a66d3528c60c8827cf617adcf633efbee3a113a1c408ee116c9886c91feea86` |

原组重编清单与几何摘要均保持一致，详见 hashes.txt。两组各 7 项测试通过，见 test-rebuilt.log 与 test-second.log。双向混用 A2、A3 都被拒绝，给第二组指定原组指纹或截短指纹也被拒绝，见 wrong-gallery-1.log、wrong-gallery-2.log、wrong-fingerprint.log、truncated-fingerprint.log。
