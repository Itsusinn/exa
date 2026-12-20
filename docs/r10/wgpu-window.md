# R10-C2a · Windows 实窗回放

[实验二进制](../../render-wgpu/src/main.rs) 的非默认 `window` 启用 `gpu`。Windows 额外使用锁内 windows-sys 0.61.2，直接处理 HWND、物理尺寸和消息，句柄类型来自 wgpu::rwh。这样可以明确禁用激活、核验线程所属桌面并保持原依赖版本。锁文件只增加实验包的一项引用。默认 workspace、compare、exa-server、exa-godot 不启用本窗口路径。正式两端原有其他 windows-sys 引用仍在。非 Windows 或只编译 gpu 时，实窗命令报未验证并退出。正式 Godot、游戏输入、服务端、协议和存档均不参与。

## 构建与隔离启动

在本树根目录用新的 PowerShell 7 进程，清除外部 EXA/CDDA 覆盖，独占 Cargo 和 GPU。按 [B2](../../render-scene/README.md) 准备可信只读包，固定组几何为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。重建同路线时，同时更换两端输入和独立约定的完整指纹。宿主用 Package::open_expected 验证，不从包内提取期望值。下列命令串行，任一失败停止。沿用 [C1a](gpu-probes.md) 的包级构建参数方便复跑 CPU 光栅核验。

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
foreach ($feat in 'compare','gpu','window') {
    cargo +stable tree --locked -p exa-render-wgpu --features $feat --prefix none
}
cargo +stable tree --locked -p exa-render-wgpu --features window -e features -i windows-sys@0.61.2
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features window --config 'profile.dev.package.exa-render-wgpu.opt-level=3'
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features compare --example compare
```

**严禁直接在用户输入桌面开窗。** 每轮按 [B3](godot-replay.md) 用 CreateDesktopW 创建随机 ASCII 名桌面，保留句柄，在 CreateProcessW 的 STARTUPINFO.lpDesktop 和子进程环境 EXA_R10_DESKTOP 同时传该名称。用 CREATE_NO_WINDOW 隐去控制台，保留可见的 Win32 Vulkan 窗口。不要调用 SwitchDesktop、注入键鼠或改变系统设置。外层最多等待 240 秒，超时终止本轮子进程并判失败，回收进程、线程和桌面句柄。保存命令、日志和退出码。进程在打开包前和创建 HWND 前检查 GetThreadDesktop 与预期桌面相同且不同于 Default 和 OpenInputDesktop，无法确认即拒绝。只读输入桌面名称。仅接受 EXA_R10_ADAPTER 完整名称匹配的 Vulkan 硬件。

下面给出本轮一次性启动命令，供复现 API 和实参。仅在专用 PowerShell 进程内执行，环境路径会随轮次变化。可复用的双端启动与窗口证据检查留给 C2b。先运行上面的构建，再执行此段。

```powershell
$r=(New-Item -ItemType Directory "$PWD\target\r10-c2a-$([guid]::NewGuid())").FullName
$b=(Resolve-Path 'target/r10-b2-7fd24d1c/run1').Path
$fp='ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$env:EXA_R10_ADAPTER='AMD Radeon RX 7900 XTX'
$exe="$PWD\target\debug\exa-render-wgpu.exe"
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
public static class DeskRun {
 [StructLayout(LayoutKind.Sequential,CharSet=CharSet.Unicode)] struct Startup {
    public int cb; public string reserved, desktop, title;
    public int x,y,w,h,cx,cy,fill,flags; public short show,pad;
    public IntPtr reserved2, stdin, stdout, stderr;
 }
 [StructLayout(LayoutKind.Sequential)] struct Proc {public IntPtr process,thread; public int pid,tid;}
 [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr CreateDesktopW(string name,IntPtr device,IntPtr mode,uint flags,uint access,IntPtr security);
 [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr d);
 [DllImport("kernel32.dll", CharSet=CharSet.Unicode,SetLastError=true)] static extern bool CreateProcessW(string app,StringBuilder cmd,IntPtr pa,IntPtr ta,bool inherit,uint flags,IntPtr env,string cwd,ref Startup s,out Proc p);
 [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr p,uint ms);
 [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr p,out int code);
 [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
 [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr h,uint code);
 public static int Run(string desktop,string app,string cmd,string cwd, string file) {
   using var log=new System.IO.FileStream(file,System.IO.FileMode.CreateNew,System.IO.FileAccess.Write,System.IO.FileShare.Read | System.IO.FileShare.Inheritable);
   var h=log.SafeFileHandle.DangerousGetHandle();
   var d=CreateDesktopW(desktop,IntPtr.Zero,IntPtr.Zero,0,0x1ff,IntPtr.Zero);
   if(d==IntPtr.Zero)throw new Win32Exception();
   try{
     var s=new Startup{cb=Marshal.SizeOf<Startup>(),desktop=desktop,flags=256,stdout=h,stderr=h};
     Proc p;
     if(!CreateProcessW(app,new StringBuilder(cmd),IntPtr.Zero,IntPtr.Zero,true,0x08000000,IntPtr.Zero,cwd,ref s,out p))throw new Win32Exception();
     CloseHandle(p.thread);
     try{
        if(WaitForSingleObject(p.process,240000)!=0){TerminateProcess(p.process,124);throw new TimeoutException();}
        if(!GetExitCodeProcess(p.process,out int code))throw new Win32Exception();
        return code;
     } finally {CloseHandle(p.process);}
   } finally {CloseDesktop(d);}
 }
}
'@
foreach ($mode in 'window','window-check') {
    $run="$r\$mode"
    $d=(New-Item -ItemType Directory "$run\user").FullName
    $env:APPDATA=$env:LOCALAPPDATA=$env:USERPROFILE=$env:HOME=$env:TEMP=$env:TMP=$d
    $env:EXA_SAVE_PATH="$d\world3d.bin"
    $env:EXA_IDENTITY_PATH="$d\client.uuid"
    $env:EXA_CERT_PATH="$d\cert.der"
    $env:EXA_SETTINGS_PATH="$d\settings.cfg"
    $env:EXA_R10_DESKTOP="exa-r10-$([guid]::NewGuid())"
    $cmd='"'+$exe+'" "'+$b+'" '+$fp+' "'+$run+'\out" '+$mode
    "$env:EXA_R10_DESKTOP $cmd" | Set-Content "$run\launch.log"
    $code=[DeskRun]::Run($env:EXA_R10_DESKTOP,$exe,$cmd,$PWD.Path,"$run\stdout.log")
    $code | Set-Content "$run\exit.txt"
    if ($code -or !(Get-Content -Raw "$run\out\result.json"|ConvertFrom-Json).passed) { throw $mode }
}
```

命令依次为可执行文件、包绝对路径、外部 SHA-256、target 下不存在的输出目录和模式。父目录必须存在。负测在全新隔离目录替换为 64 个零或在设备名后追加 ` INVALID`，均要求退出非零且无成功报告。另用同一二进制按 C1a 单独执行 no-readback、probe 和 capture，按 [C1b](replay-comparison.md) 调用 compare 与 B3 原始 no-readback、capture、capture 对照。C1b 只接受离屏报告，禁止把窗口报告改名冒充离屏。

## 证据约定

- [窗口](../../render-wgpu/src/window/native.rs) 为独立的无边框 WS_POPUP，使用线程级 Per Monitor V2、WS_EX_NOACTIVATE、SW_SHOWNOACTIVATE、SWP_NOACTIVATE。检查客户区可见、未收到激活或焦点。进程内仅主动请求改尺寸和关窗，按包推进相机。消息队列每次最多泵 1024 条，提前关闭即失败。
- [交换链](../../render-wgpu/src/window.rs) 从受支持的 8 位 sRGB 格式中选择首项，优先 Immediate，其次 Mailbox、Fifo。记录能力、实际配置、单队列和请求的最大延迟，驱动内部排队深度未知。无主动帧率限制。原序每批一个 surface texture，在任何上传或切换前先获取。零尺寸或最小化暂停，Timeout 和 Occluded 等待，Outdated 重配，Lost 用现有 HWND 重建 surface，Suboptimal 成功出帧后下批前重配。每批至多重试 8 次，每次间隔 20 ms，已耗 5 秒不再重试。意外非零尺寸、设备丢失、验证错误或超限直接失败。驱动调用本身可能阻塞，由外层超时兜底。
- 共享 [B4](../../render-wgpu/README.md) 的发布、审计、Renderer::draw、shader、CW、Depth32Float 反向 Z、单采样和全选择投递。1280×800 物理像素，纵向 72°，0.05–2048 米。每批 submit 成功后注册唯一 GPU 回调，再调用 Queue::present。window 只请求 RENDER_ATTACHMENT，全程无回读。两模式原批次均无复制、映射或 PNG，captures 只计原批次。
- batches.jsonl 保留 B4 原始字段。新增 presentation.begin_us 在泵消息前，acquire_us、acquired_us 包围成功获取，之后才是 start_us。重试原因按顺序记入 retries，generation 是从 1 起的配置序号，size 与实际纹理核对。submit_us、post_draw_us 包围提交，present_us、returned_us 包围应用呈现调用，ordinal 从 1 起，end_us 在返回后。gpu_done_us 为主机观测到的异步完成，可晚于 end_us。配置等待另外列在 window.configurations，最终排空在 drain_start_us 至 drained_us。全部时间戳从进程主函数开始用单调钟记录，非 GPU 时间戳。Queue::present 无状态返回，presented 计调用正常返回并通过设备检查，无法证明合成器显示、实际扫描或显示丢帧，scanout 和 display_drops 为 null。
- window-check 额外请求 COPY_SRC，原批次结束后单列 diagnostics。先记录 wait_us 至 drained_us 的排空，再用最后一批相同的实景选择与相机出三帧。1280×800 → 960×640 → 1280×800，改变宽高比以检验投影。SetWindowPos 后必须同时有新 WM_SIZE 和匹配 GetClientRect，重建交换链和深度，按当前物理尺寸重写相机。每帧以同一命令编码器直接复制即将呈现的纹理，必要时 BGRA 转 RGBA。检查 GPU 完成、长度、全不透明、非纯色、还原前后逐字节相同。逐像素对照 [独立 CPU 投影](../../render-wgpu/src/reference.rs) 的内部几何命中与背景方向，排除不确定边缘。未以颜色推断具体 ID 或深度。map_us 到 mapped_us 含等待，随后核验 CPU 参考，write_us 到 end_us 含 PNG 写盘。诊断时间包含在此模式 elapsed_ms 中，不用于性能对照。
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

本轮逐行对照只用于核对这组本地证据。后续跨端检查需要独立重建每批事实与严格核验窗口字段，不应仅相信汇总或上述一次性检查记录。
