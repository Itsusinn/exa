# R10-D1a2 Windows 实窗进程采样

**本步验证采样工具可用性。** 宿主、逐批回放、对照审计和正式工程保持原样。无逐帧资源归属、冷热重复试验、性能结论或正式游戏验收。

## 复跑

按 [C2b 构建与隔离启动](wgpu-window.md#构建与隔离启动) 准备本树已导入的 Godot 4.7.2 Mono、匹配的扩展、可信主程序路径 GODOT_BIN 和 SDK 环境。独占 Cargo 与 GPU，在仓库根目录用新的 PowerShell 7 进程执行。只能通过启动器在独立非输入桌面开窗，隔离失败即停。沿用每端独立 user 目录、环境白名单和 EXA 存档、身份、设置、证书隔离及虚拟回放，禁止使用桌面输入。

```powershell
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$env:CARGO_TARGET_DIR = "$PWD\target"
$env:RUSTC_WRAPPER = ''
$env:EXA_R10_ADAPTER = 'AMD Radeon RX 7900 XTX'
$c = 'profile.dev.package.exa-render-wgpu.opt-level=3'
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features window --config $c
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair --config $c
$b = 'target/r10-b2-7fd24d1c/run1'
$fp = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$pair = 'target/debug/examples/replay_pair.exe'
$app = 'target/debug/exa-render-wgpu.exe'
$console = $env:GODOT_BIN.Replace('.exe','_console.exe')
$r = (New-Item -ItemType Directory "target/r10-d1a2-$([guid]::NewGuid())").FullName
& $pair $b $fp "$r/forward" --sample godot no-readback $console wgpu window $app
& $pair $b $fp "$r/reverse" --sample wgpu window $app godot no-readback $console
& $pair $b $fp "$r/plain" wgpu window $app godot no-readback $console
```

只在目标目录后加一次 `--sample`，可交换两组三元组或只留任一端。采样只接受上述两种模式，capture、window-check 在启动前拒绝。不开启时不加载计数器、不写采样证据。复用 [B2 同路线新包](../../crates/render-scene/README.md) 时同时换两端共用的输入和独立约定的完整指纹。Package::open_expected 先校验包与几何，宿主和比较器仍用实际每步的记录。固定组 geometry_sha256 为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。

## 判读顺序

1. 按 [C2b 审计约定](replay-comparison.md) 核对进程返回值、run.json、各模式 launch.json 和 audit/comparison.json，双端还需根 audit/comparison.json 的 paired 与 passed。launch.json 的 passed 仍表示原单端核验。采样失败保留原审计，可继续另一端采样，原启动或审计失败仍中止。
2. 带采样时再核对 run.json 的 sampling_available、launch.json 的 sampling.available 和同级 resources.json 的 available。要求均为真。任一端不可用则带采样命令非零退出。数据缺失时查看 error、trace.setup_error、各样本 errors 和 gpu_state。单独重跑 compare 不核验采样。每个 out 仍只含 result.json 和 batches.jsonl。
3. **available 仅表示拿到了连续的有效进程观察区间。** 要求有内存读数、一次引擎预热、至少两个连续有效速率样本、至少一次正活动，且没有采样错误、无效记录或中间中断。实例出现前和最后消失后的空窗显式列出。summary.whole_process_coverage 恒为 false。禁止把可用标志当作整轮测量通过，也不能用首尾值外推、跨缺口插值或填零。

## resources.json v2 与历史 v1

先按 version 分流。v1 仅保留 D1a 旧证据，顺序为 launch、discovery、setup、首样。v2 沿用样本结构、计数单位与审计文件，改变初始化顺序和可用性条件。仅在 v2 检查下列新增证据。旧读者应拒绝未知版本，不能给 v1 补出启动期或混合两版统计。未指定 `--sample` 时两版均无采样线程和采样文件。

1. `trace.setup_begin → trace.setup_end → launch`。每个宿主独立启动采样线程，先识别适配器、打开通配查询、检查类型并执行一次 PDH 收集，丢弃结果。启动器在创建进程前等初始化消息，最多 10 秒。查询失败时保留 setup_error 和可取得的 CPU、内存，采样验收失败。setup_cpu_100ns 是此时的线程累计 CPU，已包含在 sampler_cpu_100ns 中。首次查询的顺序成本仍可不同。
2. `launch → bound → trace.samples[0].begin`。wgpu 直接复制 CreateProcessW 的进程句柄。Godot 从控制台路径去掉文件名末尾的 _console 推导主程序路径，在独立 Job 内约每 2 ms 枚举成员，最多 5 秒。跳过控制台，重新验证 Job 归属，只接受唯一规范路径匹配，记录 image。列表超过 32 项、路径或成员核验失败、歧义、未及时绑定均未验证。宿主无额外等待。
3. `discovery` 仍由独立桌面的可见窗口轮询产生，表示首次发现，不能精确定位窗口创建。通过早期句柄和窗口句柄分别取 early_process 与 window_process，两者 PID、创建 FILETIME、最终进程时间和窗口 PID 必须一致。窗口退出和 Job 排空仍为必需。summary.creation_to_window_100ns 从真实进程创建算起。pre_window_samples 只计结束早于发现窗口的完整样本，至少需要一条。检查锚点先后和单调时间与 UTC 间的偏差，允许一个目标周期的时差，交叠的夹取区间不强排先后。
4. GPU 实例缺失期间继续记录进程 CPU 和内存。no_instance 表示该 PID 与 LUID 无匹配，memory_only 表示只有显存，均不填零。首个有效引擎读数仅为 warmup，与启动前的查询预热无关。仅在相邻有效观测间给速率。summary 的 first_memory_index / last_memory_index 指 GPU 显存，first_rate_index / last_rate_index 指速率右端样本，first_active_index 为首次有正速率的右端。索引为空表示未观测到。按前一条和本条原始计数解释对应区间。首尾缺失可保留局部可用性，显存内部缺失、引擎重现、样本起点间隔超过两周期、计数或时钟异常均拒绝。

### 两版共同字段

[启动器](../../crates/render-wgpu/examples/replay_pair/launch.rs) 在每端 mode 目录新建文件。使用支持 64 位整数的解析器。按 fingerprint、geometry_sha256、mode、desktop、adapter、launcher_pid、window_pid、window_exit 与 launch.json、run.json、out/result.json 对照，launch.json 保留实参及运行配置。数据只用于可信本地复核。

- [可见窗口核验](../../crates/render-wgpu/examples/replay_pair/native.rs) 沿用约 25 ms 轮询，只取独立桌面上本 Job 的可见窗口。v1 从此处复制句柄，v2 独立复核此前的绑定。Godot 控制台 PID 必须与窗口不同，wgpu 必须相同。独立线程按进程句柄等待，遇退出丢弃交叠样本并记录 discarded_exit_overlap。Job 的 240 秒限时和关闭清理保持，结束后最多等采样结果 3 秒。样本留内存，退出后写盘。启动器读包、两端之间的 CPU 审计和写证据不计入窗口进程。
- [采样区间](../../crates/render-wgpu/examples/replay_pair/sampling.rs) 从 launch（CreateProcessW 前）、discovery、trace.setup_begin / setup_end、trace.samples 每项 begin / end、trace.exit_seen 到 job_empty 分别记录锚点。exit_seen 和 job_empty 由不同线程观察。每个锚点的 before_us、after_us 是本轮同一 Instant 原点下夹住 GetSystemTimePreciseAsFileTime 的单调微秒，filetime_100ns 为 UTC 自 1601 起的 100 ns 数。目标间隔 interval_ms 为 75，扣除采样耗时后等待。summary 给出起点间隔最小、上中位、最大和超过两周期的次数、首尾空窗及采样调用包络总和 sampling_wall_us。trace.sampler_cpu_100ns 是该线程截至关闭查询后的用户态与内核态 CPU 合计，含初始化和处理，计费粒度有限，不含其他线程、驱动开销或后续写盘。
- 样本 index 从 0 连续递增。times 与 trace.final_times 来自 GetProcessTimes，含创建、退出 UTC FILETIME 和进程累计 user_100ns、kernel_100ns。存活时退出字段为 0，以退出后所取终值确定进程寿命。memory 来自 K32GetProcessMemoryInfo 的 PROCESS_MEMORY_COUNTERS_EX，记录工作集、峰值工作集、私有提交与 PeakPagefileUsage 提交峰值，均为字节。提交峰值不能解释为实际换页 I/O。瞬时采样峰值可能遗漏尖峰。
- [GPU 实例筛选](../../crates/render-wgpu/examples/replay_pair/counters.rs) 用 D3DKMT 枚举并精确匹配唯一可读 AdapterString，trace.luid 为高、低 DWORD 十六进制。未取得名称的查询状态保留在 unnamed_adapter_status，不能据此辨别这些设备。拒绝无匹配或重名。通过 [PdhAddEnglishCounterW](https://learn.microsoft.com/en-us/windows/win32/api/pdh/nf-pdh-pdhaddenglishcounterw) 注册 paths 的英文通配路径，每次重读原始数组，仅落盘精确 PID、LUID 匹配的实例，保留 phys、eng 和 engtype。两端仍须通过宿主设备名审计。多卡机器上只证明命名设备上有该 PID 的活动，不能排除同时使用其他设备。
- gpu.dedicated_bytes 与 shared_bytes 的 first 分别为 GPU Process Memory 专用、共享字节。engines 按引擎独立记录 Utilization Percentage 的 PERF_100NSEC_TIMER。各实例保留 status、filetime_100ns、first、second、multi，status 只接受 0 或 1。相邻有效同名引擎的 percent 为 `100 × Δfirst / Δsecond`，分子为忙碌累计量之差，分母为计时差，均按 100 ns。未截顶，勿相加。首次、计数回退、分母不增长或状态异常时不给速率。PDH 的 collected_filetime_100ns 和实例时间保留原值，本机为本地时间，不能直接与 UTC 锚点相减。检查时间递增、实例与查询时间偏差、引擎 second 与采样 UTC 区间的偏差，容忍一个目标周期的计数器时间偏移。此容差不保证驱动刷新到该精度。
- gpu_state 可为 warmup、rate、memory_only、no_instance、invalid、discontinuity、unavailable。缺少实例时相应映射为空，接口失败时 gpu 为 null。summary 列出预热、缺实例、异常索引、有效速率及有活动样本数和末次速率到退出间隔。保留有效零读数。驱动统计的进程专用和共享值不能说明每种资源实际驻留量，不能用整卡值、逻辑缓冲大小、主机回调或呈现返回替代。

## D1b 对时约定

[D1b 实窗基准](replay-benchmark.md) 已在多个阶段边界以同一宿主单调时基夹取 UTC 系统时间。Godot 用与批次相同的引擎 ticks_usec，wgpu 用与批次相同的 Instant 起点，明确 UTC 纪元和精度。按同一进程及运行身份对齐，先用锚点前后界估计时钟偏移区间，再核对相邻锚点漂移。出现回拨、跳变或区间不相容时切段并标未验证。只对齐有共同覆盖的时间区间，保留双方夹取宽度、时钟粒度、采样调用跨度与引擎相邻读数窗口。跨阶段窗口单列，不能强分给单帧。D1a2 单遍实录的宿主 elapsed_ms 起点不同，不能还原各批 GPU 时间或分段归属。后台负载、系统调度、驱动缓存及计数器本身均可扰动结果。

## D1a2 本机工具验证 · 2026-12-21

基线 `f6036265`，复用 C2b dev wgpu 实窗程序，按上面的配置单独重建 pair。固定 B2 包、AMD Radeon RX 7900 XTX、Godot 4.7.2 Mono。证据在 `target/r10-d1a2-f6036265-4d3c68/`。forward、reverse、plain 命令均退出 0。六个独立桌面，启动和窗口进程均正常退出，六次单端、三次成对逐批审计均通过，每端各 288 批、无回读，wgpu 各 288 次呈现返回和 GPU 完成通知。plain 的 wgpu PID 41684，Godot 控制台 37792、窗口 5956，未写采样字段或文件。pilot 是开发中试跑，未并入下表。

各列按运行顺序排列。时间单位为 ms，首样、首窗发现及 GPU 区间均相对真实窗口进程的创建 FILETIME。区间列出前条 begin 到本条 end 的外侧界限。首个正值只表示该区间内观察到活动。

| 观察项 | 正序 Godot | 正序 wgpu | 逆序 wgpu | 逆序 Godot |
| --- | ---: | ---: | ---: | ---: |
| 启动 PID / 窗口 PID | 39384 / 41944 | 34272 / 34272 | 41996 / 41996 | 11976 / 37452 |
| 初始化耗时 / 完成至进程创建 | 146.244 / 17.555 | 0.679 / 1.105 | 145.284 / 1.057 | 0.678 / 16.742 |
| 首样开始 / 首样调用耗时 | 1.829 / 0.360 | 0.718 / 0.314 | 0.787 / 0.288 | 1.526 / 0.328 |
| 首窗发现 / 窗前完整样本 / 总样本 | 255.175 / 4 / 90 | 8870.347 / 118 / 184 | 8822.950 / 118 / 184 | 331.919 / 5 / 92 |
| 窗前首末样本累计 CPU 增量 / 工作集增量 B | 156.25 / 203902976 | 8781.25 / 687546368 | 8781.25 / 703791104 | 125 / 204152832 |
| 宿主 load_us 换算 | 2483.686 | 8691.360 | 8651.631 | 2558.174 |
| GPU 显存样本索引 / 有效速率样本索引 | 2–88 / 3–88 | 116–183 / 117–182 | 116–183 / 117–182 | 2–91 / 3–91 |
| 首个正值区间 | 1461.548–1537.166 | 8759.278–8834.933 | 8743.924–8819.766 | 153.139–228.972 |
| 最后有效速率区间 | 6594.051–6669.865 | 13667.181–13743.268 | 13654.022–13729.374 | 6806.503–6882.219 |
| 末次有效速率至退出 / 末样至退出 | 75.760 / 0.152 | 107.607 / 31.740 | 83.612 / 7.368 | 63.206 / 63.206 |
| 采样线程初始化 CPU / 累计 CPU | 140.625 / 187.500 | 0 / 93.750 | 156.250 / 234.375 | 0 / 46.875 |
| 最长起点间隔 / 累计采样调用 | 97.193 / 61.021 | 76.724 / 57.634 | 76.804 / 59.498 | 79.740 / 37.230 |

复核摘要见 `verification.json`，逐轮原件在 `{forward,reverse}/{no-readback,window}/resources.json`。早期 PID、创建时间与持有窗口句柄的结果四轮均一致。每轮首个 GPU 实例之前均为 no_instance，首次显存与引擎预热同条。正序 Godot 末条为 no_instance，两轮 wgpu 末条为 memory_only，逆序 Godot 另丢弃一次与退出重叠的采样。无内部缺失或超过两周期的间隔。每条有效速率样本均有 14 个引擎，按同名相邻原始计数独立复算 1204、924、924、1246 个百分比，绝对差均小于 1e-10。例如正序 wgpu 第 117 号样本 3D 引擎 0 的增量为 4782 / 751535，约 0.6363%。

两序中大约 145–146 ms 的首次初始化均在启动首个宿主前完成。进程 CPU 与内存现在可观察两端首窗前的变化。[wgpu](../../crates/render-wgpu/src/main.rs) 在开窗前读包，该段已有连续进程样本。[Godot](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_replay.gd) 在引擎启动后由回放脚本异步读包，不能把窗前 CPU 直接归为读包。创建到首样、末样到退出、GPU 实例未出现及消失后仍有空窗。采样线程开销、外部轮询、调度和缓存影响仍在。缺少宿主阶段锚点，无法对齐精确加载边界、判定首次 GPU 工作或归因到单批。此处只核验采样工具。

默认测试 6 项，全特性全目标 44 项（6 + 9 + 11 + 18，包含两份 example 分别执行的公共审计测试）。格式、严格 Clippy、pair 构建和依赖树检查通过。构建和测试日志见同目录 `*.log`，依赖清单见 `*.tree`。默认 workspace、pair、compare 均未引入 wgpu，exa-server、exa-godot 未引入实验包或 wgpu。

## D1a 历史工具验证 · 2026-12-21

基线 `97b8cd1a`，沿用本树 C2b dev 窗口二进制、已导入工程和 Godot 4.7.2 Mono，单独按上述参数构建 pair。证据在 `target/r10-d1a-97b8cd1a-a940c6/`。sampled 正序与 plain 逆序均退出 0，四个单端、两个成对审计通过，各 288 批，wgpu 各 288 次正常呈现返回。plain 的 wgpu PID 32924，Godot 控制台 29552、窗口 15008，无采样文件。拒绝截图模式的记录见 `deny-*.log`。早期探查 probe、gd1、gd2、wg1 留作失败诊断，分别涉及无名设备、LUID 十六进制大小写、引擎先于窗口退出消失等情形，不并入下表。

| sampled/ 下的模式 | no-readback | window |
| --- | ---: | ---: |
| 启动 PID / 窗口 PID | 26040 / 19868 | 35536 / 35536 |
| 进程样本 / 有效速率样本 / 正活动样本 | 85 / 84 / 65 | 68 / 66 / 46 |
| 创建到首样 / 首样开始到末样结束 / 末样到退出，ms | 392.007 / 6345.526 / 73.949 | 8906.809 / 5064.116 / 9.508 |
| 起点间隔最小 / 上中位 / 最大，ms | 74.537 / 75.527 / 78.046 | 75.022 / 75.590 / 76.513 |
| PDH 计时差最小至最大，ms | 75.015–77.923 | 75.019–76.495 |
| 初始化 / 累计采样调用 / 最长单次，ms | 151.088 / 36.609 / 2.519 | 0.187 / 24.542 / 1.662 |
| 采样线程累计 CPU，ms | 171.875 | 31.250 |

两端采样锚点最大夹取宽度 1 µs，均无超过两个周期的间隔。两端均有 14 个引擎，预热各一条，未见内部中断。专用与共享读数各出现 15 / 8 和 7 / 5 种不同值，驱动内部更新粒度未知。两个名称查询返回 `0xC0000034`，指定 AMD Radeon RX 7900 XTX 有唯一匹配且在 `0x00000000_0x00010E62`、phys 0 观察到两端活动。复核时可取以下记录。

- `sampled/no-readback/resources.json` 第 15 号样本专用 214278144 B、共享 67870720 B。Copy 引擎 1 的 first 从 0 到 9743，second 差 754870，约 1.291%。
- `sampled/window/resources.json` 第 2 号样本专用 274239488 B、共享 36188160 B。3D 引擎 0 的 first 从 3900 到 57166，second 差 764708，约 6.966%。第 67 号样本只有显存读数，末次有效速率距退出 85.319 ms。

两端等待窗口期间都没有时间序列。wgpu 先完成大包读取校验和设备初始化，这一空窗尤其长。首样 CPU 含先前累计量，无法细分。表内数值只说明采样可用区间和监控成本。首个查询的初始化及其他干扰尚未控制，不可据此比较宿主。
