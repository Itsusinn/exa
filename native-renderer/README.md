# 原生客户端实时地形

这个库把离线漫游或在线会话交给控制器的地形画到 wgpu 目标上。[原生桌面程序](../native-desktop/README.md)和离屏验收共用这条绘制路径。玩家仍可用原 Godot 客户端对照操作和画质。

## 接入窗口

1. 在设备创建后调用一次 `gpu::Faults::watch` 安装丢失与未捕获错误回调，保留副本供宿主检查。用同一设备、队列和颜色格式创建 `gpu::Renderer`。优先使用 RGBA8 或 BGRA8 sRGB，深度用 `gpu::DEPTH`，均为单采样。窗口负责表面、尺寸和提交。
2. 每帧处理输入、调用 `Controller::tick`，读取 `camera()`，再调用 `Renderer::update`。断开后也调用一次以释放资源。返回的帧可检查近区和远景交接进度。上传成功只表示缓冲可排入随后绘制的命令。
3. 有相机且物理尺寸非零时，把编码器、颜色与深度视图、相机和尺寸传给 `encode`。每次提交只编码一个地形视角。后续绘制可加载两张附件，采用无限远反向深度，近面 5 厘米，深度越大越近。宿主提交后继续检查 `Faults::check`。生产路径只做非阻塞轮询。
4. 更新或绘制出错时停止提交并报告。设备丢失时调用 `reset`，丢弃旧渲染器与旧命令，在新设备上重新初始化。不能把新设备与旧回调或旧缓冲混用。

每张非空票据以一次写入交接实体面和水面，空票据不分配缓冲。按 `Frame::visible` 选择回退段和远近层级，隐藏父层保留到 `released`。改签只作用于未交接的 CPU 数据。植被位置可从 `terrain().anchors()` 读取。视锥只剔除完全在外的包围盒。日光固定，水面按票据中心由远到近混合且不写深度，同一票据内或相交水面的排序有局限。远景水沿用共享网格的图案 0 和水色约定。尚未绘制植被、角色、工业和界面，也未接入全局光照、天气或照片材质。

## 首页河谷

`gpu` 特性提供独立的 `landscape::Landscape`。它只绘制首页背景，不启动会话或加载玩家世界。左侧为菜单留空，右岸是两座储罐和一座塔。关闭动效时，水波和风中的枝叶一起固定在零秒。桌面菜单接入和实窗验收另行进行。

宿主用已有的设备、队列和表面格式调用一次 `Landscape::new(device, queue, format)`。每次提交前调用一次 `encode(encoder, view, [width, height], seconds, motion)`，传入非零物理尺寸、有限秒数和动效开关。视图须与尺寸和格式一致，使用单采样 RGBA8 或 BGRA8 sRGB。随后加载颜色附件叠加界面，由宿主检查 `Faults`、提交和呈现。换设备或格式时重建，缩放只需传入新尺寸。

构图、配色和几何取自项目的 [Godot 河谷](../godot/src/menu_landscape.gd)、[工业模型](../godot/src/industry_models.gd)与[植被](../godot/src/vegetation_assets.gd)。沿用 16∶10 下 50° 的竖直视场和 6° 俯角，窄窗偏移视锥并适当扩大视场。近松向外移以露出右罐。云层参考[原日光天空](../godot/src/daylight_sky.gdshader)，石材、草地和树皮改用程序纹理，未添加外部素材。场景一次合批，逐帧绘制 2048² 日影、半分辨率平面倒影和 4 倍多重采样主画面。可对照日光方向、层次、遮挡和动态范围。金属的天空反射是近似，水面没有折射，未复现 Godot 的照片贴图、完整材质和全局光照。展示模型不含设备业务逻辑，不能据此验收游戏世界的工业、植被或 GI。

## 验证

仓库根目录，Windows PowerShell。默认测试仅覆盖 CPU。开启 `gpu` 后，实机测试仍默认忽略。

```powershell
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = Join-Path $PWD 'target'
cargo +stable test --locked --jobs 2 -p exa-native-renderer
cargo +stable test --locked --jobs 2 -p exa-native-renderer --all-features
cargo +stable clippy --locked --jobs 2 -p exa-native-renderer --all-targets --all-features -- -D warnings
```

仅在实机独占时段运行下列测试。指定本机核实过的 Vulkan 硬件全名，拒绝软件回退。图形命令前后按[设备检查](../docs/r10/terrain-buffer-benchmark.md#口径与复跑)记录显卡、驱动、进程和系统事件。设备丢失、重置或隔离异常立即停止，保留原件。

```powershell
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
$d = Join-Path $env:CARGO_TARGET_DIR ("m3c-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $d -ErrorAction Stop
$env:EXA_M3C_DIR = $d
$env:EXA_IDENTITY_PATH = Join-Path $d 'identity'
$env:EXA_SAVE_PATH = Join-Path $d 'world.bin'
$env:EXA_CERT_PATH = Join-Path $d 'server.cert.der'
$env:EXA_SETTINGS_PATH = Join-Path $d 'settings.cfg'
$env:EXA_COLUMN_DESIGN_PATH = Join-Path $d 'column-design.json'
$env:APPDATA = Join-Path $d 'roaming'
$env:LOCALAPPDATA = Join-Path $d 'local'
$env:USERPROFILE = Join-Path $d 'profile'
$env:HOME = $env:USERPROFILE
New-Item -ItemType Directory -Path $env:APPDATA,$env:LOCALAPPDATA,$env:USERPROFILE
cargo +stable test --locked --jobs 2 -p exa-native-renderer --features gpu --test offscreen -- --ignored --exact live_demo --nocapture *> "$d/gpu.log"
$LASTEXITCODE
```

测试在新建的 `offscreen/` 内保存设备信息、PNG 和逐像素小端 f32 深度。使用虚拟输入，不开窗、不开服。核对加载途中、完整近区、竖屏、转身和断开后的回读。完整漫游的正中视线应先击中石墙，转身后落在草地。离屏回读只证明该次提交和指定像素行为。漫游没有在线远景和水体，无法据此验收联网、透明排序、实窗输入或完整画质。

只验证首页时，沿用上面的设备守卫和隔离环境，在全新目录中将 `EXA_M3C_DIR` 改为 `EXA_M5D_DIR`，用下列命令替换漫游测试。

```powershell
cargo +stable test --locked --jobs 2 -p exa-native-renderer --features gpu --lib -- --ignored --exact landscape::tests::daylight --nocapture *> "$d/gpu.log"
$LASTEXITCODE
```

`river/` 保存 1280×800、913×511 和 600×800 的 PNG 与 `stats.txt`。核对塔、两罐、岸线和水面时，单独将对应批次的反射率清零，统计指定矩形中任一通道变化超过 3 级的像素。另测右罐受光与背阴处、左罐倒影、两种颜色格式、缩放后冻结帧及两次运动差异。像素变化范围不代表帧率。
