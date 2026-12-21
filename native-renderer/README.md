# 原生客户端实时地形

这个库把离线漫游或在线会话交给控制器的地形画到 wgpu 目标上。[原生桌面程序](../native-desktop/README.md)和离屏验收共用这条绘制路径。玩家仍可用原 Godot 客户端对照操作和画质。

## 接入窗口

1. 在设备创建后调用一次 `gpu::Faults::watch` 安装丢失与未捕获错误回调，保留副本供宿主检查。用同一设备、队列和颜色格式创建 `gpu::Renderer`。优先使用 RGBA8 或 BGRA8 sRGB，深度用 `gpu::DEPTH`，均为单采样。窗口负责表面、尺寸和提交。
2. 每帧处理输入、调用 `Controller::tick`，读取 `camera()`，再调用 `Renderer::update`。断开后也调用一次以释放资源。返回的帧可检查近区和远景交接进度。上传成功只表示缓冲可排入随后绘制的命令。
3. 有相机且物理尺寸非零时，把编码器、颜色与深度视图、相机和尺寸传给 `encode`。每次提交只编码一个地形视角。后续绘制可加载两张附件，采用无限远反向深度，近面 5 厘米，深度越大越近。宿主提交后继续检查 `Faults::check`。生产路径只做非阻塞轮询。
4. 更新或绘制出错时停止提交并报告。设备丢失时调用 `reset`，丢弃旧渲染器与旧命令，在新设备上重新初始化。不能把新设备与旧回调或旧缓冲混用。

每张非空票据以一次写入交接实体面和水面，空票据不分配缓冲。按 `Frame::visible` 选择回退段和远近层级，隐藏父层保留到 `released`。改签只作用于未交接的 CPU 数据。植被位置可从 `terrain().anchors()` 读取。视锥只剔除完全在外的包围盒。日光固定，水面按票据中心由远到近混合且不写深度，同一票据内或相交水面的排序有局限。远景水沿用共享网格的图案 0 和水色约定。尚未绘制植被、角色、工业和界面，也未接入全局光照、天气或照片材质。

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
