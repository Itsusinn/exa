# R10-D1b 公共画质实窗采样

本步验证四遍回放、计时和工具兼容性。第一遍单列新进程首次回放，第二至四遍保留各自序号，作为暖态候选。驱动、操作系统和文件缓存可能已经预热。尚未验证稳态、真实屏幕显示、正式游戏画质或联机体验。已有实录可用 [D1c2 离线审计](bench-report.md) 重算主机统计和同进程采样区间，正式多轮对照留给 D2。

## 复跑

沿用 [C2b](wgpu-window.md) 的 Windows 和 [Godot 工程准备](godot-replay.md)，设置 GODOT_BIN 为可信 Godot 4.7.2 Mono 主程序绝对路径。只用本树已导入工程和匹配扩展。在根目录开新的 PowerShell 7，独占 Cargo 与 GPU，串行执行。**图形进程全部由 replay_pair 在独立非输入桌面启动。** 不要直接运行宿主或切换桌面。隔离失败立即停止。每个宿主有独立 Job、桌面、日志、user、EXA 证书、存档、身份和设置路径，使用虚拟回放。240 秒超时和 Godot 原有帧循环限时不变。

固定 [B2 包](../../crates/render-scene/README.md) 的 geometry.bin SHA-256 为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。同路线重建时，两端同时更换路径和独立约定的完整指纹。启动器与 wgpu 各用 Package::open_expected，Godot 在线程中校验同一指纹与几何字节并解码。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$env:CARGO_TARGET_DIR = "$PWD\target"
$env:RUSTC_WRAPPER = ''
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features window
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features compare --example compare
$b = 'target/r10-b2-7fd24d1c/run1'
$fp = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$pair = 'target/release/examples/replay_pair.exe'
$app = 'target/release/exa-render-wgpu.exe'
$console = $env:GODOT_BIN.Replace('.exe','_console.exe')
$d = (New-Item -ItemType Directory "target/r10-d1b-$([guid]::NewGuid())").FullName
& $pair $b $fp "$d/forward" --bench --sample godot no-readback $console wgpu window $app
& $pair $b $fp "$d/reverse" --bench wgpu window $app godot no-readback $console
& $pair $b $fp "$d/single" --bench wgpu window $app
```

`--bench` 与 `--sample` 可单独或组合使用，放在第一个宿主前。二者都只接受 godot no-readback 或 wgpu window，各最多一次，顺序自定。启动器仅在基准时附加第五个回放参数 `--bench-v1`，旧程序会拒绝参数或缺少必需的版本报告。禁止将普通记录当成基准，普通 compare 同样拒绝基准。原 [资源采样 v2](process-sampling.md) 继续按实际窗口进程核对。单独的离屏 capture 回归也可通过启动器隔离，禁止采样和基准，未要求可见窗且若观测到可见窗则失败。

```powershell
& $pair $b $fp "$d/plain" godot no-readback $console wgpu window $app
& $pair $b $fp "$d/legacy-sample" --sample wgpu window $app godot no-readback $console
& $pair $b $fp "$d/godot" godot capture $console
& $pair $b $fp "$d/wgpu" wgpu capture $app
& target/release/examples/compare.exe $b $fp "$d/godot/capture/out" "$d/wgpu/capture/out" capture "$d/images"
```

## 记录与计时

按 run.json 的 order 找各 mode 目录。要求进程成功，run.json、launch.json、out/result.json 均 passed，三者都有 `benchmark = r10-d1b-v1`。如指定采样，还必须有同标记的 resources.json v2、available 和总报告 sampling_available。用指纹、几何摘要、环境指定的完整设备名、mode、独立桌面与 PID 串联。launch.host 区分宿主，result.pid 等于 launch.window_pid，Godot 的控制台 pid 另列。采样再核同一进程创建时间。以可信本地报告为限。

[启动核验](../../crates/render-wgpu/examples/replay_pair/bench.rs) 在每个子进程退出后按清单逐行核对，沿用 C 的日志、设备、图形、窗口、时间轴及文件检查。只写 result.json 和 batches.jsonl 到 out，不生成 C 的 comparison.json。两端共享 1280×800、纵向 72°、裁面 0.05 到 2048 米、原始比例、无抗锯齿、无帧率上限及 VSync。沿用公共材质、原有变换与剔除，Godot 为 Forward+，wgpu 必须 Immediate。保持同一个设备、窗口、渲染器及加载好的包。每遍从空场景按原序重建，包括零上传批、空网格、画廊、编辑和重连。

- result.batches 是全进程工作批数。passes 数组每遍含 pass（1 起）、steps、batches、uploads、empty、upload_triangles、gallery_instances、released、有序 close 和清空后的 remaining_ids、remaining_objects。零残留指宿主场景引用，不断言驱动已释放所有内存。每遍 begin 至 end 覆盖回放，end 至 closed 为关闭，closed 至 reset 单列重置。Godot 在此段多等一次空画面的 frame_post_draw，blank_draw_frame 单列，至下一遍 begin 还包含计数器初始化。wgpu 不插空白帧或遍间排空。上一遍的 GPU 回调可以落入下一遍。
- batches.jsonl 按 `(pass, session, tick, batch)` 与 B2 对应，tick、batch 从零起。eye、yaw、pitch 取发布输入，按 f32 比较。upload、visible、release 是保序的实际回执、逻辑选择与移除。empty 计当批空上传，upload_triangles 计单份，visible_triangles、visible_objects、gallery_instances 含实例。Godot 从交接对象和选择表计数，wgpu 从选中的驻留网格计数。基准跳过 Godot 节点全扫和 wgpu 全驻留与覆盖重算。逐节点状态、父子覆盖、像素及深度仍需 [C 审计](replay-comparison.md) 和 [探针](gpu-probes.md)。
- 各行 start_us 至 ready_us 包含资源构建、上传及回执检查。其中 upload_api_calls 和 upload_api_us 单列几何上传调用次数和嵌套累计主机时间。Godot 包围 ArrayMesh.add_surface_from_arrays，包含内部构建。wgpu 包围每个几何与实例缓冲的 Queue::write_buffer，缓冲创建在外层，相机写入归切换。微秒取整及读钟开销影响短调用，不将嵌套值与外层相加。ready_us → switched_us → published_us → checked_us 分别为切换相机与选择、释放、轻量计数或绘制列表准备。
- Godot 的 pre_draw_us 和 post_draw_us 来自 frame_pre_draw 与 frame_post_draw，含引擎调度或等待，draw_frame 是引擎全局绘制帧号。draw_calls 和 primitives 是视口可见统计。end_us 在统计和窗口检查后。无公开的逐批交换链返回或 GPU 完成时刻。末遍空绘制后记 finished，释放场景与包后记 cleaned，再写日志。没有额外强制同步。
- wgpu 每批先记 presentation.begin_us，acquire_us 至 acquired_us 是取交换链纹理的调用，之后才是 start_us。pre_draw_us 至 encoded_us 围住 draw 和校验，submit_us 至 post_draw_us 是提交调用。submitted 是实际编码的非空 ID，draw_calls 和 primitives 来自全选择投递。draw_frame 与 presentation.ordinal 从 1 连续递增。present_us 至 returned_us 为呈现调用，之后记 end_us。保留 retries、suboptimal、窗口计数和 skipped_batches，出现重试等异常不能通过本轮核验。gpu_done_us 是异步回调被主机观察的时刻。drain_begin 后只在全程末尾一次 drain_start_us 至 drained_us 等待，finished 后核回调，write_begin 至 write_end 写逐批日志，window.exit 记录关窗，cleaned 在窗口清理后、包与设备析构前。
- 帧间隔可取同遍相邻 post_draw_us 差（分别标为 Godot 绘制后信号与 wgpu 提交返回），wgpu 另取相邻 returned_us 差。相邻 start_us 差包含上一批处理和下一批之前的等待，wgpu 包含下一次 acquire。不要跨遍拼接。主机事件不代表物理扫描、显示丢帧或 GPU 执行时长。
- 森林按 B2 的 coverage 分别找首次全根全列覆盖与全部目标就绪，核对 C 的逻辑覆盖和本遍实际选择。编辑按有 edit 的帧首批开始，跟踪受影响近段的新修订 ID，找首次均已上传并被选中的批次，取绘制后信号或呈现返回。固定包两种森林事件都在 1.17，两次编辑分别为 130.0 → 130.0 和 131.0 → 131.2。此处仅为离线事件定位，不能推算网络延迟或确认像素已变化。

## UTC 与单调时基

每个锚点有 before_us、unix_us、after_us。前后两值用与该宿主逐批事件相同的单调时钟夹取 UTC。startup、load_begin、load_end、initialized 分开记录，之后是各遍边界与终末锚点。每遍第一行给出首个实际工作批。Godot 用引擎 ticks_usec，startup 已在脚本初始化阶段，load_us 包含线程调度、校验和转换为 Godot 数组。wgpu 用 main 起点 Instant，load_us 含同步完整包检查，后续创建设备和窗口。进程创建到宿主首锚点、末锚点到退出应另查资源记录。两端均未计入启动器独立读包验证。

unix_us 是自 1970 UTC 起的整数微秒。Godot 将系统秒数乘一百万后四舍五入，当前值小于 2^53，本机仅观察到整毫秒。wgpu 将 SystemTime 截到微秒。用 64 位整数计算 `FILETIME = 116444736000000000 + 10 × unix_us`，避免经双精度转换 FILETIME。计量单位不保证时钟精度。后续对齐需保留夹取宽度、量化误差与采样窗口，核漂移和跳变，见 [D1a2 对时约定](process-sampling.md#d1b-对时约定)。不直接相减不同原点的单调读数，缺失、跨界和不可对齐部分单列。

## 本机工具验证 · 2026-12-21

起点 `83aa220e`，本树 `target/r10-d1b-83aa220e-62de/final/`。上级目录为加上传 API 细分前的开发试跑。Windows，Rust release，Godot 4.7.2 Mono 和已有 debug 扩展，AMD Radeon RX 7900 XTX，Vulkan，wgpu 驱动 26.7.1 (LLPC)。

- forward 两端成功，Godot 控制台 4892、窗口 20504，wgpu 41640。无回读，各 1,152 批。wgpu 1,152 次呈现返回与完成回调，零重试、零跳批。Godot 另有四个空绘制帧。两端分别 124、37 条资源样本，首窗前 4、8 条，都缺少部分进程边缘覆盖。anchors.json 记录 22、25 个 UTC 锚点均未倒退且落在各自进程生存期内。未进行资源分段归属。
- c2b-f32.json 逐遍对照 `target/r10-c2b-f2cb229e-a7df/final`，各 133 步、288 批。键、相机、上传、选择、释放、实例数、三角形、视口绘制或实际投递与 close 一致。每遍 5,489 上传含 2,535 空，5,920,014 上传三角形，释放 5,002 加关闭 487，零残留。Godot 视口 46,537 次调用、57,089,494 图元。wgpu 167,363 次调用、174,134,132 三角形。二者统计边界不同。
- reverse 与 single 通过。plain 与 legacy-sample 通过原两份单端和成对完整审计，后者资源 v2 可用。godot、wgpu 各 22 图，images/comparison.json 的 C1b 失败数为零。mixed 拒绝基准输入，reject-*.log 记录错误组合在启动前被拒。
- binaries.log 保存两份 release 哈希。按 [C2b 检查命令](wgpu-window.md#构建与隔离启动) 通过 stable fmt、默认 6 项、全部特性全部目标 48 项（含两个 example 共享测试）、严格 Clippy 和 gpu 单独检查。*.tree 与 consumers.log 核对 pair、compare、默认工作区、独立服和正式客户端没有引入 wgpu。未实测其他设备、强制超时、驱动故障或其他场景包。
