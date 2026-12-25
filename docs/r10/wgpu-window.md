# R10-C2 · Windows 实窗回放与双宿主核验

本文记录 R10-C2 实验。双宿主、`exa-godot` 和旧扩展命令只适用于当时的源码树。正式桌面使用[原生窗口验收](native-window.md)。

[实验二进制](../../crates/render-wgpu/src/main.rs) 的非默认 `window` 启用 `gpu`。Windows 额外使用锁内 windows-sys 0.61.2，直接处理 HWND、物理尺寸和消息，句柄类型来自 wgpu::rwh。这样可以明确禁用激活、核验线程所属桌面并保持原依赖版本。锁文件只增加实验包的一项引用。默认 workspace、compare、exa-server、exa-godot 不启用本窗口路径。正式两端原有其他 windows-sys 引用仍在。非 Windows 或只编译 gpu 时，实窗命令报未验证并退出。正式 Godot、游戏输入、服务端、协议和存档均不参与。

四遍无回读模式见 [D1b 基准命令及计时约定](replay-benchmark.md)。下文为单遍完整审计。

## 构建与隔离启动

在本树根目录用新的 PowerShell 7 进程，清除外部 EXA/CDDA 覆盖，独占 Cargo 和 GPU。按 [B2](../../crates/render-scene/README.md) 准备可信只读包，固定组几何为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。重建同路线时，同时更换两端输入和独立约定的完整指纹。宿主用 Package::open_expected 验证，不从包内提取期望值。下列命令串行，任一失败停止。沿用 [C1a](gpu-probes.md) 的包级构建参数方便复跑 CPU 光栅核验。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$env:RUSTC_WRAPPER = ''
$env:CARGO_TARGET_DIR = "$PWD\target"
cargo +stable fmt --check
cargo +stable test --locked --jobs 2 -p exa-render-wgpu
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --all-features --all-targets
cargo +stable clippy --locked --jobs 2 -p exa-render-wgpu --all-targets --all-features -- -D warnings
cargo +stable check --locked --jobs 2 -p exa-render-wgpu --features gpu --all-targets
cargo +stable tree --locked --workspace --prefix none
foreach ($pkg in 'exa-server','exa-godot','exa-render-wgpu') {
    cargo +stable tree --locked -p $pkg --prefix none
}
foreach ($feat in 'compare','pair','gpu','window') {
    cargo +stable tree --locked -p exa-render-wgpu --features $feat --prefix none
}
cargo +stable tree --locked -p exa-render-wgpu --features window -e features -i windows-sys@0.61.2
$c = 'profile.dev.package.exa-render-wgpu.opt-level=3'
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features window --config $c
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair --config $c
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features compare --example compare --config $c
```

### C2b 双宿主命令

**严禁直接在用户输入桌面开窗。** 仅运行 [replay_pair](../../crates/render-wgpu/examples/replay_pair.rs)。准备本树已导入的 [B3 工程和匹配扩展](godot-replay.md)，将 GODOT_BIN 设为可信 Godot 4.7.2 Mono 主程序的绝对路径。按本机需要在 PATH 前放 SDK 目录。新开 PowerShell 7 时同样设置上面的错误处理和构建环境。给启动器传可信本地文件，输出目录的父目录须已存在。以下路径对应上面的 dev 构建，运行其他档位时改用对应的可执行文件路径。

```powershell
$b = 'target/r10-b2-7fd24d1c/run1'
$fp = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
$console = $env:GODOT_BIN.Replace('.exe','_console.exe')
$app = 'target/debug/exa-render-wgpu.exe'
$pair = 'target/debug/examples/replay_pair.exe'
$compare = 'target/debug/examples/compare.exe'
$r = (New-Item -ItemType Directory "target/r10-c2b-$([guid]::NewGuid())").FullName
& $pair $b $fp "$r/forward" godot no-readback $console wgpu window $app
& $pair $b $fp "$r/reverse" wgpu window-check $app godot no-readback $console
& $pair $b $fp "$r/images" godot capture $console
& $pair $b $fp "$r/check" wgpu window-check $app
& $compare $b $fp "$r/forward/no-readback/out" "$r/check/window-check/out" window-check "$r/check-again"
```

- 前三项参数为包、外部清单 SHA-256、全新输出目录。随后传一组或两组“宿主 模式 程序路径”。[启动器](../../crates/render-wgpu/examples/replay_pair/launch.rs)先调 Package::open_expected，再依参数顺序串行启动。成对时只接受 Godot no-readback 和 wgpu window 或 window-check，单独采图可用 Godot capture 或 wgpu 离屏 capture。后者也在独立桌面运行，只核 Job 退出并拒绝观测到的可见窗，成对像素核验另用 compare。每个宿主都按 B2 实际批次独立审计，失败即停。pair 特性引入 compare 及 Windows 上可选的 windows-sys，启动器本身不链接 wgpu。非 Windows 明确失败。
- [Win32 启动](../../crates/render-wgpu/examples/replay_pair/native.rs)每轮创建随机 ASCII 名桌面，与 OpenInputDesktop 名称核对，指定 STARTUPINFOEXW.lpDesktop 和 EXA_R10_DESKTOP。CreateProcessW 直接传程序全路径和逐项引用的实参，CREATE_NO_WINDOW 仅隐藏控制台。只继承 NUL 输入和本轮日志句柄，创建进程时加入独立的关闭即清理的 Job。每 25 ms 检查一次，仅在新桌面观察该 Job 的可见窗口，核对其进程及启动程序退出码，包括 Godot 控制台的子进程。最长等待 240 秒，超时只终止该 Job。无隔离、无日志、异常退出以及实窗模式缺少窗口证据均失败。不切换桌面、不控制系统键鼠。Godot 取本树工程、固定回放脚本、Forward+、Vulkan、Dummy、关闭 VSync 和限帧。设备全名对照实际日志与报告，Godot 自选 GPU 不匹配就拒绝。
- 环境白名单保留系统路径及 SDK 查找所需变量。APPDATA、LOCALAPPDATA、HOME、USERPROFILE、TEMP、TMP、DOTNET_CLI_HOME 和 EXA 存档、证书、身份、设置全部指向各轮 user 下。不会继承其他 EXA 或 CDDA 覆盖。此隔离仅用于可信测试程序，不能隔离机器级驱动缓存。日志不转储环境。
- 检查进程退出 0 与 run.json 的 passed。每个模式目录含 launch.log、launch.json、stdout.log、exit.txt、Godot 的 engine.log、原始 out 和单端 audit。launch.json 记录实参、设备、运行目录、桌面、启动 PID、实窗的窗口 PID、超时和退出状态。成对运行还需根下 audit/comparison.json 的 passed 与 paired 同为真。draws.json 分列两端逐批统计。单端核验不表示已完成跨端对照。比较器须保留 out 同级的日志和退出码，详见[对照约定](replay-comparison.md)。
- **D 复用**时用第一条双宿主命令，下一轮交换两组三元组的顺序，保留 window 和 no-readback，逐轮更换输出目录。将冷暖缓存、构建档位和驱动另外记录。启动器的包检查、进程等待、两轮间 CPU 审计及日志写盘均不能计作帧耗时。window-check、capture 和 probe 仅供诊断。本轮未运行 D 性能采样。

### 仅复核 C2a 历史实录

沿用上面的变量，以下只读旧包与实录，产物另存。原 C2a 的错误桌面、错误摘要、设备不符等负例仍见下表。离屏三模式和旧 B4 另按 [C1b](replay-comparison.md) 复跑。

```powershell
$g = 'target/r10-b3-4dbec3c6-64223f/no-readback/out'
$w = 'target/r10-c2a-d95ea2ba-6f21'
foreach ($mode in 'window','window-check') {
    & $compare $b $fp $g "$w/$mode/out" $mode "$r/old-$mode"
}
```

## 证据约定

- [窗口](../../crates/render-wgpu/src/window/native.rs) 为独立的无边框 WS_POPUP，使用线程级 Per Monitor V2、WS_EX_NOACTIVATE、SW_SHOWNOACTIVATE、SWP_NOACTIVATE。检查客户区可见、未收到激活或焦点。进程内仅主动请求改尺寸和关窗，按包推进相机。消息队列每次最多泵 1024 条，提前关闭即失败。
- [交换链](../../crates/render-wgpu/src/window.rs) 从受支持的 8 位 sRGB 格式中选择首项，优先 Immediate，其次 Mailbox、Fifo。记录能力、实际配置、单队列和请求的最大延迟，驱动内部排队深度未知。无主动帧率限制。原序每批一个 surface texture，在任何上传或切换前先获取。零尺寸或最小化暂停，Timeout 和 Occluded 等待，Outdated 重配，Lost 用现有 HWND 重建 surface，Suboptimal 成功出帧后下批前重配。每批至多重试 8 次，每次间隔 20 ms，已耗 5 秒不再重试。意外非零尺寸、设备丢失、验证错误或超限直接失败。驱动调用本身可能阻塞，由外层超时兜底。
- 共享 [B4](../../crates/render-wgpu/README.md) 的发布、审计、Renderer::draw、shader、CW、Depth32Float 反向 Z、单采样和全选择投递。1280×800 物理像素，纵向 72°，0.05–2048 米。每批 submit 成功后注册唯一 GPU 回调，再调用 Queue::present。window 只请求 RENDER_ATTACHMENT，全程无回读。两模式原批次均无复制、映射或 PNG，captures 只计原批次。
- batches.jsonl 保留 B4 原始字段。新增 presentation.begin_us 在泵消息前，acquire_us、acquired_us 包围成功获取，之后才是 start_us。重试原因按顺序记入 retries，generation 是从 1 起的配置序号，size 与实际纹理核对。submit_us、post_draw_us 包围提交，present_us、returned_us 包围应用呈现调用，ordinal 从 1 起，end_us 在返回后。gpu_done_us 为主机观测到的异步完成，可晚于 end_us。配置等待另外列在 window.configurations，最终排空在 drain_start_us 至 drained_us。全部时间戳从进程主函数开始用单调钟记录，非 GPU 时间戳。Queue::present 无状态返回，presented 计调用正常返回并通过设备检查，无法证明合成器显示、实际扫描或显示丢帧，scanout 和 display_drops 为 null。
- window-check 额外请求 COPY_SRC，原批次结束后单列 diagnostics。先记录 wait_us 至 drained_us 的排空，再用最后一批相同的实景选择与相机出三帧。1280×800 → 960×640 → 1280×800，改变宽高比以检验投影。SetWindowPos 后必须同时有新 WM_SIZE 和匹配 GetClientRect，重建交换链和深度，按当前物理尺寸重写相机。每帧以同一命令编码器直接复制即将呈现的纹理，必要时 BGRA 转 RGBA。检查 GPU 完成、长度、全不透明、非纯色、还原前后逐字节相同。逐像素对照 [独立 CPU 投影](../../crates/render-wgpu/src/reference.rs) 的内部几何命中与背景方向，排除不确定边缘。未以颜色推断具体 ID 或深度。map_us 到 mapped_us 含等待，随后核验 CPU 参考，write_us 到 end_us 含 PNG 写盘。诊断时间包含在此模式 elapsed_ms 中，不用于性能对照。
- result.json 中 batches、gpu_completed 仅计原序，window.acquired、submitted、presented 包括额外帧。核验 close 有序释放和零残留，设备排空后释放 surface，再给自身发送 WM_CLOSE，核验 WM_DESTROY、IsWindow 为假和 WM_QUIT 零码。最后才允许 passed 为真。主日志与汇总写盘不在逐批时间内。还须检查进程正常退出。

## 2026-12-21 本机结果

以 d95ea2ba 为起点，固定包 `target/r10-b2-7fd24d1c/run1`。本树 `target/r10-c2a-d95ea2ba-6f21/` 留存下列证据。使用 Windows、AMD Radeon RX 7900 XTX、Vulkan、AMD 26.7.1 (LLPC)。格式 Rgba8UnormSrgb、Opaque、Immediate，请求最大帧延迟 2。驱动也报告 Fifo 和 FifoRelaxed。未测其他设备、非 Windows、显示器扫描、最小化恢复或真实设备/交换链丢失。仅在隔离桌面实跑，无桌面键鼠。未做 D 性能测量。

| 证据 | 结果 |
| --- | --- |
| `window/out`、`window-check/out`，各自上级 launch.log、stdout.log、exit.txt | 均退出 0。原序 133 步 288 批，各 288 次提交、应用呈现调用返回及 GPU 完成，零重试、零跳批、未激活。诊断轮总数 291，3 次配置，收到初始和两次改尺寸事件。均验证正常关窗 |
| `window-audit.log` | 一次性逐行核对，去掉顶层微秒时间戳与 presentation 后，两实窗和本次离屏 no-readback 均与原 B4、C1a no-readback 等值，含实际上传、可见、回退、释放、驻留、submitted 顺序、相机、时钟、覆盖与计数。另核对呈现顺序、回调边界、文件集合和汇总 close。5,489 次上传含 2,535 空，上传 5,920,014 三角形，释放 5,002，退出释放 487，零残留 |
| `audit-{no-readback,probe,capture}/out/comparison.json` | C1b 对照原 B3 全通过，后两组各 22 图。无回读 draws.json 与 `target/r10-c1b-a421be07-4b9f/no-readback` 同哈希。Godot 视口 46,537 次调用、57,089,494 图元，wgpu 全选择 167,363 次调用、174,134,132 三角形。Godot 有剔除、合批，计数不可当作等量工作耗时 |
| `window-check/out/window-*.png`、`hashes.json` | 末批 reconnected 机位，1280×800 前后两张与原 B4、本次 capture 和 probe 的同机位 PNG 均逐字节相同。故对应 C1b 对 B3 同图比较的最大通道差 1、MAE 0.002853515625、超差 0。CPU 内部前景/背景/未判定为 261,535 / 729,580 / 32,885。960×640 为 156,937 / 431,665 / 25,798，未另采该尺寸 Godot 图 |
| `bad-desktop`、`bad-sha`、`bad-adapter` | 在隔离桌面分别传入不匹配的预期桌面名、全零外部摘要、错误设备全名，均退出 1，无通过报告 |
| `fmt.log`、`tests.log`、`all.log`、`clippy.log`、`gpu-check.log`、`*-tree.log`、`window-deps.log` | 格式、默认 6 项、全部特性与目标 22 项、严格 Clippy、单独 gpu 构建检查通过，依赖隔离符合预期。纯 Rust 覆盖未完成帧、重试边界、呈现模式选择和无效像素 |

## C2b 本机复核 · 2026-12-21

起点 `f2cb229e25d276118c75b60cb3c8bc1991f3805c`，同一 B2 包和 AMD Radeon RX 7900 XTX，Windows Vulkan，Godot 4.7.2 Mono。本树 Godot 扩展与 target/debug 对应 DLL 的 SHA-256 一致。以下路径相对本树 `target/r10-c2b-f2cb229e-a7df/`，全部源证据只读。

| 路径 | 结果 |
| --- | --- |
| `final/run.json`、`final/{no-readback,window}/launch.json`、`final/audit/` | 正序无回读通过。Godot 控制台 37612、窗口 25708、wgpu 26224 均退出 0。两端各 133 步 288 批，5,489 上传含 2,535 空，释放 5,002 加退出释放 487，零残留。wgpu Immediate、零重试、无跳批、288 次正常呈现调用返回及 GPU 回调。视口与投递统计分别仍为上表两组值，不能推断等量 GPU 工作 |
| `reverse/run.json`、`reverse/audit/`、`single/capture/audit/` | 先 wgpu window-check 后 Godot no-readback 通过。单宿主 Godot capture 解码通过 22 图，单端未作跨端色差判定 |
| `check/window-check/out/`、`verified-window{,-check}/comparison.json` | 单宿主 wgpu 13712 检查轮通过。两轮与 final 的 Godot 数据分别经独立 compare 命令核验。诊断轮共 291 次正常返回，3 次配置与尺寸事件，复算三帧确定前景、背景和未判定计数符合 C2a。`png-hashes.log` 按 check、reverse、原 C2a 分组，三组同名图哈希一致 |
| `old-window{,-check}/`、`capture/`、`no-readback/`、`probe/`、`b4-{capture,no-readback}/` | 原 B3 对 C2a、C1a 和 B4 共七组通过。旧 B4 带原 stdout.log，未重跑 GPU 探针 |
| `pair one/no-readback/launch.json`、`pair two/audit/` | 初试在首窗创建前将无错误码的空枚举判为失败，已关闭该轮 Job。修正后在带空格的新路径通过，仍要求在隔离桌面看到本轮窗口 |
| `rejected-bad-exit/`、`rejected-missing-image/`、`invalid-sha.log` | 本轮新实录副本分别使用错误退出码 1 和缺失的缩小图，均返回非零并记录 passed=false。全零外部指纹在启动前被拒，未创建运行目录 |
| `fmt.log`、`default.log`、`all.log`、`clippy.log`、`*-tree.log`、`pair-deps.log` | 格式、默认 6 项、全特性全目标 6 + 9 + 11 + 12 项、严格 Clippy 通过。两个 example 复用同一套 11 项测试。默认 workspace、独立服、Godot、compare 和 pair 均不引入 wgpu |

仅验以上硬件和驱动组合。未实测其他平台、强制超时或驱动故障。窗口证据仅限应用调用、主机回调及隔离桌面可见窗口，未验证物理扫描、显示丢帧、真实输入或性能。
