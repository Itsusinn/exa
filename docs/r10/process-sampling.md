# R10-D1a Windows 实窗进程采样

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
$r = (New-Item -ItemType Directory "target/r10-d1a-$([guid]::NewGuid())").FullName
& $pair $b $fp "$r/sampled" --sample godot no-readback $console wgpu window $app
& $pair $b $fp "$r/plain" wgpu window $app godot no-readback $console
```

只在目标目录后加一次 `--sample`，可交换两组三元组或只留任一端。采样只接受上述两种模式，capture、window-check 在启动前拒绝。不开启时不加载计数器、不写采样证据。复用 [B2 同路线新包](../../render-scene/README.md) 时同时换两端共用的输入和独立约定的完整指纹。Package::open_expected 先校验包与几何，宿主和比较器仍用实际每步的记录。固定组 geometry_sha256 为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。

## 判读顺序

1. 按 [C2b 审计约定](replay-comparison.md) 核对进程返回值、run.json、各模式 launch.json 和 audit/comparison.json，双端还需根 audit/comparison.json 的 paired 与 passed。launch.json 的 passed 仍表示原单端核验。采样失败保留原审计，可继续另一端采样，原启动或审计失败仍中止。
2. 带采样时再核对 run.json 的 sampling_available、launch.json 的 sampling.available 和同级 resources.json 的 available。要求均为真。任一端不可用则带采样命令非零退出。数据缺失时查看 error、trace.setup_error、各样本 errors 和 gpu_state。单独重跑 compare 不核验采样。每个 out 仍只含 result.json 和 batches.jsonl。
3. **available 仅表示拿到了连续的有效进程观察区间。** 要求有内存读数、一次引擎预热、至少两个连续有效速率样本、至少一次正活动，且没有采样错误、无效记录或中间中断。实例出现前和最后消失后的空窗显式列出。summary.whole_process_coverage 恒为 false。禁止把可用标志当作整轮测量通过，也不能用首尾值外推、跨缺口插值或填零。

## resources.json v1

[启动器](../../render-wgpu/examples/replay_pair/launch.rs) 在每端 mode 目录新建文件。使用支持 64 位整数的解析器。按 fingerprint、geometry_sha256、mode、desktop、adapter、launcher_pid、window_pid、window_exit 与 launch.json、run.json、out/result.json 对照，launch.json 保留实参及运行配置。数据只用于可信本地复核。

- [进程绑定](../../render-wgpu/examples/replay_pair/native.rs) 沿用 25 ms 轮询，只取独立桌面上本 Job 的可见窗口。复制该进程句柄，按窗口 PID 和创建时间采样，Godot 控制台 PID 必须不同，wgpu 必须相同。独立线程按进程句柄等待，遇退出丢弃交叠样本并记录 discarded_exit_overlap。Job 的 240 秒限时和关闭清理保持，结束后最多等采样结果 3 秒。样本留内存，退出后写盘。启动器读包、两端之间的 CPU 审计和写证据不计入窗口进程。
- [采样区间](../../render-wgpu/examples/replay_pair/sampling.rs) 从 launch（CreateProcessW 前）、discovery、trace.setup_begin / setup_end、trace.samples 每项 begin / end、trace.exit_seen 到 job_empty 分别记录锚点。exit_seen 和 job_empty 由不同线程观察。每个锚点的 before_us、after_us 是本轮同一 Instant 原点下夹住 GetSystemTimePreciseAsFileTime 的单调微秒，filetime_100ns 为 UTC 自 1601 起的 100 ns 数。目标间隔 interval_ms 为 75，扣除采样耗时后等待。summary 给出起点间隔最小、上中位、最大和超过两周期的次数、首尾空窗及采样调用包络总和 sampling_wall_us。trace.sampler_cpu_100ns 是该线程截至关闭查询后的用户态与内核态 CPU 合计，含初始化和处理，计费粒度有限，不含其他线程、驱动开销或后续写盘。
- 样本 index 从 0 连续递增。times 与 trace.final_times 来自 GetProcessTimes，含创建、退出 UTC FILETIME 和进程累计 user_100ns、kernel_100ns。存活时退出字段为 0，以退出后所取终值确定进程寿命。memory 来自 K32GetProcessMemoryInfo 的 PROCESS_MEMORY_COUNTERS_EX，记录工作集、峰值工作集、私有提交与 PeakPagefileUsage 提交峰值，均为字节。提交峰值不能解释为实际换页 I/O。瞬时采样峰值可能遗漏尖峰。
- [GPU 实例筛选](../../render-wgpu/examples/replay_pair/counters.rs) 用 D3DKMT 枚举并精确匹配唯一可读 AdapterString，trace.luid 为高、低 DWORD 十六进制。未取得名称的查询状态保留在 unnamed_adapter_status，不能据此辨别这些设备。拒绝无匹配或重名。通过 [PdhAddEnglishCounterW](https://learn.microsoft.com/en-us/windows/win32/api/pdh/nf-pdh-pdhaddenglishcounterw) 注册 paths 的英文通配路径，每次重读原始数组，仅落盘精确 PID、LUID 匹配的实例，保留 phys、eng 和 engtype。两端仍须通过宿主设备名审计。多卡机器上只证明命名设备上有该 PID 的活动，不能排除同时使用其他设备。
- gpu.dedicated_bytes 与 shared_bytes 的 first 分别为 GPU Process Memory 专用、共享字节。engines 按引擎独立记录 Utilization Percentage 的 PERF_100NSEC_TIMER。各实例保留 status、filetime_100ns、first、second、multi，status 只接受 0 或 1。相邻有效同名引擎的 percent 为 `100 × Δfirst / Δsecond`，分子为忙碌累计量之差，分母为计时差，均按 100 ns。未截顶，勿相加。首次、计数回退、分母不增长或状态异常时不给速率。PDH 的 collected_filetime_100ns 和实例时间保留原值，本机为本地时间，不能直接与 UTC 锚点相减。检查时间递增、实例与查询时间偏差、引擎 second 与采样 UTC 区间的偏差，容忍一个目标周期的计数器时间偏移。此容差不保证驱动刷新到该精度。
- gpu_state 可为 warmup、rate、memory_only、no_instance、invalid、discontinuity、unavailable。缺少实例时相应映射为空，接口失败时 gpu 为 null。summary 列出预热、缺实例、异常索引、有效速率及有活动样本数和末次速率到退出间隔。保留有效零读数。驱动统计的进程专用和共享值不能说明每种资源实际驻留量，不能用整卡值、逻辑缓冲大小、主机回调或呈现返回替代。

## D1b 对时约定

后续宿主需在多个阶段边界以同一宿主单调时基夹取 UTC 系统时间。Godot 用与批次相同的引擎 ticks_usec，wgpu 用与批次相同的 Instant 起点，明确 UTC 纪元和精度。按同一进程及运行身份对齐，先用锚点前后界估计时钟偏移区间，再核对相邻锚点漂移。出现回拨、跳变或区间不相容时切段并标未验证。只对齐有共同覆盖的时间区间，保留双方夹取宽度、时钟粒度、采样调用跨度与引擎相邻读数窗口。跨阶段窗口单列，不能强分给单帧。宿主 elapsed_ms 起点不同，本步没改宿主，不能还原各批 GPU 时间或分段归属。后台负载、系统调度、驱动缓存及计数器本身均可扰动结果。

## 本机工具验证 · 2026-12-21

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
