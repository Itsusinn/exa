# R10-D1c2 公共双宿主与 D2b2 固定日照单宿主离线审计

[bench_report](../../crates/render-wgpu/examples/bench_report.rs) 从同一 B2 包、一次普通无回读实窗对照和至少一次 [D1b](replay-benchmark.md) 双端基准重算。只在 CPU 上处理已有记录。无需 GPU、Windows API、编辑器或宿主进程。复跑需要保留原 Windows 工作树及证据路径，启动参数会与规范化路径逐项比较。

## Godot 固定日照单端

在包路径前加唯一开关 `--godot-quality`。命令为 `bench_report --godot-quality PACKAGE SCENE_SHA256 BASELINE NEW_OUTPUT BENCH [BENCH ...]`。完整启动、分母和实测见[单端报告](godot-quality-benchmark.md)。不带开关继续使用下文公共配对格式，两个入口互斥。

- 每个根目录只能有一次 Godot no-readback，run 的 paired 必须为 false。要求 run、launch、result 和存在的 resources 显式使用 `r6-daylight-v1`，计时另有 `r10-d2b-v1`。启动命令含 `--godot-quality`，仅计时追加 `--bench-v1`。完整 baseline 不接受计时、回读或公共档，重做 [comparison::verify](../../crates/render-wgpu/examples/compare/mod.rs) 的 quality-no-readback 审核。轻量记录复用 verify_with 的 Godot 画质分支，核验实际材质、视口、投影、GI 开关和空绘。每批对照基线视口和阴影两组调用及图元数。
- 按采集顺序传入计时根，逐个独立进程、桌面及实录，要求可执行文件和图形配置与基线一致。相邻计时进程 cleaned 不晚于下一次 startup，带采样的各轮 LUID 一致且 Job 排空后再启动下一采样器。PID 可能复用，按窗口 PID 与启动 UTC 的组合去重。未采样进程无完整寿命证据。时钟和跨界归属完全沿用下文规则。
- 仅在成功退出且 report.json 标记 passed、`version=r10-d2b2-v1`、`profile=r6-daylight-v1`、`benchmark=r10-d2b-v1`、`paired=false` 时消费。每个 hosts 只有 Godot，identity 含材质计数，work 增加 shadow_calls、shadow_primitives。后文双端顺序和 wgpu 专属字段只适用于公共档。

## 公共档在根目录复跑

PowerShell 7，独占 Cargo，使用已完成且不会再写入的实录。换包时一并换成新的独立约定 SHA-256 及其全部配套实录。若设置了 EXA_R10_ADAPTER，普通 C 审计也会检查它。

```powershell
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) target
$env:RUSTC_WRAPPER = ''
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features compare --example bench_report
$b = 'target/r10-b2-7fd24d1c/run1'
$fp = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$d = 'target/r10-d1b-83aa220e-62de/final'
$out = "target/r10-d1c2-$([guid]::NewGuid())"
& target/release/examples/bench_report.exe $b $fp "$d/plain" $out "$d/forward" "$d/reverse"
if ($LASTEXITCODE) { throw 'audit failed' }
$r = Get-Content -Raw "$out/report.json" | ConvertFrom-Json
$r.by_host_pass.'godot-1'
$r.runs[0].hosts[0].passes[0].events
$x = $r.runs[0].hosts[0].resources
$x.stages | Where-Object { $_.bounds.phase -eq 'replay' } | ForEach-Object { $_.observations }
$x.unassigned
```

依次传入包目录、完整外部指纹、普通对照根、全新输出目录、一个或多个基准根。输出父目录须已在本工作树 target 内，不能嵌套在输入或既有实录中。失败退出时整个目录作废，包括可能已通过的局部结果。只消费退出 0 且 report.json 的 version 为 `r10-d1c2-v1`、passed 为真的整组结果。resource_alignment 为 `per_host_v2`，逐端看 resources。D1c1 旧版未对时。

## 核验边界

- [身份检查](../../crates/render-wgpu/examples/bench_report/evidence.rs) 使用严格 JSON 解析。run 指定的 no-readback 和 window 各一次，按记录顺序保留。基准要求前一进程 cleaned 的 UTC 不晚于后一进程 startup，逆序或时钟回拨导致矛盾时拒绝该组。只做顺序检查，计时不使用 UTC。检查独立桌面、启动参数及完整 launch.log、程序名、PID、退出、日志和设备设置。普通 C2b 可缺少两端 launch.host。D1b 的 run、launch、result 和存在的 resources 都须标明 r10-d1b-v1，启动末参为 --bench-v1。重复路径、基准桌面、窗口 PID 与启动 UTC 的组合或批日志 SHA-256 任一重复都拒绝。只对可信本地记录做一致性检查，无法证明历史二进制身份或识别同时伪造的全部记录。
- Package::open_expected 验证清单和几何。重新运行 [C 的 window 成对审核](replay-comparison.md)，在新目录 baseline/ 生成 comparison.json 与 draws.json，忽略输入中已有的审核汇总。[共用逐批核验](../../crates/render-wgpu/examples/replay_pair/bench.rs) 将四遍每行与同一清单核对，包括 f32 姿态、有序回执、空上传、选择、实例、三角形、释放和全部 close。Godot 视口计数逐批对照新审核中的 Godot 值，wgpu 另核实际非空 submitted 顺序和调用。两端剔除和投递范围不同，不能据此认定 GPU 工作量相等。未重新核验像素、深度或真实屏幕显示，轻量基准不能替代完整 C 检查。
- 无采样时 identity.sampling 和该基准宿主的 resources 均为 null。采样时核对 v2 版本、模式、指纹、设备、桌面、启动及窗口 PID、进程映像、早期与窗口身份、每条样本及退出时的创建时间、索引和条数。普通对照即使采样也仅核身份，aligned 为 false。基准两端还须同 LUID，前一 Job 排空后才开始后一采样器初始化。

## 输出与统计

主机时长和单调时刻均为整数微秒。resources 另按字段后缀标单位。report.json 保留输入路径、指纹、设备、按输入顺序的 runs、按启动顺序的 hosts 及进程内 passes。run、position、批内 batch 和遍内 index 从 0 开始，pass 从 1 开始。by_host_pass 按宿主和遍号列出各进程的原始统计，保留启动位置、采样开关和首批。首遍独立，后三遍仅为暖态候选。没有合并不同进程或平均分位数。

- [统计实现](../../crates/render-wgpu/examples/bench_report/stats.rs) 用 totals 汇总一遍，scenes 按连续场景名分段。primary 为同遍相邻 Godot post_draw_us（绘制后信号）或 wgpu presentation.returned_us（应用呈现返回）之差。start 是两端相邻 start_us 差，含批间调度及 wgpu 下一次取纹理。begin 对 wgpu 前移到 presentation.begin_us，Godot 与 start 相同。end 为相邻 end_us 差，gap 为上一批 end 至本批 begin。wgpu 的 submit_return 另用相邻 post_draw_us。场景切换间隔归后批，span 仅取本段首 begin 至末 end。
- 每遍首批没有前序，单列 first、first_endpoint_from_begin（遍 begin.after_us 起）、first_endpoint_from_start（首批 start_us 起），不跨遍连线。每组区间记录 n、升序第 ceil(p × n / 100) 项、最大值、严格大于 16,667、33,333、50,000 微秒的次数及最慢间隔后批的键、相机和上传量。并列取最后一个。batches.jsonl 每行以 run、host、pass 和 sample.key 定位原件，含时刻、各段时长、工作量和间隔，可筛全部尖峰。
- phases 无重叠地拆分 begin 至 end。build_upload 包含构建、上传及检查，work.nested_upload_api_us 是其中的上传调用累计，不再相加。随后是选择与相机切换、释放、计数准备、绘制前调度或编码器准备。Godot 的 host_draw 是 pre 至 post 信号。wgpu 另列获取交换链纹理、编码、完成编码、提交、呈现和间隙。gpu_done 只表示主机观察到异步回调，可能跨遍。各事件均不能推断 GPU 执行时间、物理扫描或显示丢帧。
- 遍 replay、close、reset、after_reset 与进程 lifecycle 的锚点间隔取前锚点 after_us 至后锚点 before_us。after_reset 截至下一遍 begin，最后一遍截至 finished 或 drain_begin。load 为宿主原记耗时，另列 load_span。Godot 重置含空绘制，wgpu 末尾单次 drain。wgpu 写日志 write 属于 finished_to_cleaned 内部。两端 startup 均晚于进程创建。
- [事件](../../crates/render-wgpu/examples/bench_report/events.rs) 的 latency 从相应首批 start_us 到命中批主终点，including_acquire 改从首批 begin 算，wgpu 另列从 start_us 到回调的代理。森林从每遍首批开始，按 C 从实际选择重建并与 B2 核对的 9×9 根、完整列及眼位确认水平 ±2048 米覆盖，再单列非空目标集全部接收上传且 Full 的完整交接。空网格计入逻辑覆盖。编辑从带 edit 的步首批开始，按体素和共面邻段找此前选择，检查新 ID 在本步已上传、两段均选中且无旧 ID 回流。会话变化首批核旧驻留全部释放。这些是离线代理，未包含网络、世界生成、读包或像素变化证明。

## D2 读取资源

以 `runs[run].hosts[position]` 定位进程，结合 identity.host、sampling 和启动次序分组。普通对照、无采样基准、带采样基准分开保留。后者 resources.status 为 `aligned_partial`。用 runs[].path 和 identity.mode 找原始 resources.json 及 out/result.json。只读可信本地文件，原件和输出都须按整数读取，尤其不能让 FILETIME 经过 JavaScript Number。

- [原始序列](../../crates/render-wgpu/examples/bench_report/resources.rs) 核对初始化、创建、绑定、首次发现窗口、退出与 Job 排空，检查每次夹取、调用顺序、窗前完整样本、存活和最终 CPU 累计、工作集及私有提交与累计峰值。拒绝重复键、浮点冒充整数、计数回退、采样错误、缺号和起点间隔超过两个 75 ms 周期。summary 按 [v2](process-sampling.md) 全字段重算比对。sampler 保留初始化与累计线程 CPU（前者已计入后者）、锚点和丢弃调用。summary.sampling_wall_us 仅累计保留调用外包络，含夹取，不含初始化、等待及退出交叠调用。
- [PDH](../../crates/render-wgpu/examples/bench_report/counters.rs) 检查三条路径、精确 PID/LUID、唯一物理编号和引擎编号、显存配对、实例连续性。按采样器既定类型检查非负 i64 first、状态 0/1、multi 1、字节计数 second 0、引擎 second 正值。文件未记录 PDH 类型码，离线不能重查驱动。查询及同名实例本地时戳须递增。实例与查询的本地差、相邻查询时差与调用起点时差之差、引擎 UTC second 到调用窗口的距离均限一个周期。本地时戳不与 UTC 相减。仅同名相邻原始对可算速率，百分比按生成公式复核，浮点反序列化允许相差最多 4 个相邻双精度值。内部显存缺失、引擎集合变动、消失后重现均拒绝。须有一次预热、至少两条连续速率和正活动。保留真正的零值。
- [对时](../../crates/render-wgpu/examples/bench_report/alignment.rs) 使用 `F = 116444736000000000 + 10 × unix_us`，由 1970 UTC 转到 1601 UTC 的 100 ns 整数。分别检验宿主与采样器，单个锚点的可行偏移为 `[F − 10 × after_us − B, F − 10 × before_us + B]`。全程交集为空、顺序矛盾、时钟回拨或宿主读数越出进程寿命均拒绝。并发夹取允许重叠。clocks 含首点相对 before 的偏移、相对首点偏移变化范围、最大夹取宽度及交集。采样器和 wgpu 每端预算 B 取 10 µs，覆盖微秒截断及固定组数微秒的读时差。Godot 只见整毫秒，额外留一整个量化步长，合计 1,010 µs。这是固定筛选条件，不能证明时钟绝对精度，也检测不到两锚点之间恢复原状的跳变。超限需另查原因，工具不自动放宽。
- stages 从创建到退出依次列 startup、pre_load、load、initialize、pre_replay、各遍 replay、close、reset、after_reset、wgpu 的 drain、pre_write、write，以及 cleanup 和 shutdown。按 bounds.phase 和 bounds.pass 联到相应遍。每段右边界 until 对应 anchor，boundary_100ns 取该 UTC 两侧各留 B 加完整夹取宽度，创建和退出采用进程 FILETIME。safe_100ns 为左右边界间剩余区间，空时为 null。D1c1 的主机耗时仍用单调锚点，不用此区间替换。
- [归属](../../crates/render-wgpu/examples/bench_report/coverage.rs) 按 details 的原始 index。点窗口含整个 begin 至 end，两端各加相应夹取宽度及预算，并扩到所有实测引擎 second。interval 取前后点窗口的外包络，挂在右端，首点为 null。仅完全落入单个 safe 区间才写 stage 的零基下标。否则 stage 为 null，unassigned 列出点和区间右端索引，boundaries 列出碰到的右边界下标。不可把右端所在段直接用于区间。首尾未采样量见 summary 的 creation_to_first、last_to_exit、last_rate_to_exit 及首末实例索引，不补齐。
- process_cpu 用 final_times 的 user 与 kernel 累计量除以进程寿命，cores 是等效占用核数，可大于 1。进程、各段、未归属各有 observations，后两类分割第一类。cpu 仅累计入选相邻差，墙钟用相邻 begin UTC 差之和，采样操作发生在调用窗口内。cpu_coverage 用该墙钟除以 span_100ns（进程寿命或 safe 宽度），未归属无分母。计费粒度可能造成短区间为零。空段 empty、仅点 points_only、无引擎区间 no_gpu_rate、有局部速率 partial。无区间的 cpu 为 null，无引擎时映射为空。
- memory_peak_bytes 按工作集、私有提交的顺序给点观测最大值。system_peaks_bytes 是末次采样读到的系统累计峰值工作集与 PeakPagefileUsage，可能漏掉退出前增长。vram_bytes 和 vram_peak_bytes 按物理实例列专用、共享字节，vram_points 为有显存读数的点数。瞬时点不代表持续覆盖。no_instance、memory_only、warmup、rate 分开计数，缺值不补零。进程包含引擎、驱动及回放开销，不能视为游戏净占用或显存实际驻留。
- gpu_intervals 指有速率的相邻区间数。每个引擎保留 busy_100ns 和 elapsed_100ns（Δfirst、Δsecond）。weighted_percent 为 100 × 分子和 / 分母和，peak_percent 取最高单区间百分比，coverage 为分母和 / span_100ns。跨轮如需加权须先按条件、宿主、遍和对应物理引擎分组，再加原始差分。引擎不能相加，PDH 忙碌计数及回调均不提供单帧 GPU 执行时间。75 ms 采样不支持逐帧归属。

## D1c2 本机复核 · 2026-12-21

起点 18b394bd，证据 `target/r10-d1c2-18b394bd-f7a3/`。上方命令以 plain 对照、forward 带采样、reverse 无采样运行。final/ 与 repeat/ 四份文件 SHA-256 均相同。independent.json 记录从原件另算的锚点、归属数量、覆盖及哈希（stages 各行依次为下标、阶段、点数、CPU 区间数、GPU 区间数、CPU 墙钟 100 ns、CPU 覆盖率，null 下标为未归属，−1 为进程）。逐点窗口、相邻差分、两端共 2,114 个单引擎速率和各组加权、峰值均与报告一致。批次和两份基线与 D1c1 逐字节一致，主报告排除版本、资源字段与 aligned 后全等。

| 固定 forward 复核项 | Godot | wgpu |
| --- | ---: | ---: |
| 宿主相对首点变化 µs，最大夹取 µs | −966 至 +613，2 | −3 至 0，2 |
| 采样器相对首点变化 µs，最大夹取 µs | −1.2 至 +1.4，2 | −0.4 至 +1，1 |
| 点 / CPU 区间 / GPU 区间 | 124 / 123 / 122 | 37 / 36 / 29 |
| 未归属点 / CPU 区间 / GPU 区间 | 2 / 10 / 10 | 0 / 7 / 5 |
| 四遍各自回放点 | 16、14、15、14 | 6、6、7、6 |
| 四遍各自完整 CPU 及 GPU 区间 | 15、13、14、13 | 5、5、6、5 |
| 进程 user / kernel，100 ns | 207968750 / 27812500 | 20000000 / 6093750 |
| 工作集 / 私有提交观测峰值 B | 2056970240 / 2458263552 | 824721408 / 1352990720 |
| 专用 / 共享观测峰值 B | 771637248 / 103661568 | 567062528 / 36188160 |
| 3D 引擎 0 累计分子 / 分母，100 ns | 17890844 / 92280252 | 6097531 / 21933591 |
| 保留调用累计 µs / 采样线程 CPU，100 ns | 51579 / 2343750 | 13959 / 156250 |

Godot 未归属点 73、117，另有一次退出交叠调用被采样器丢弃。两端预热索引 1、7，此前均为 no_instance。两端末条都有速率，末尾 memory_only 与无实例由纯 Rust 用例覆盖。关闭、重置和排空均未取得完整区间。unsampled/ 单独验证 reverse，legacy/、c2b/ 换普通基线复跑，reject-*.log 覆盖单端、重复、覆盖和证据目录。checks/commands.log 及同目录日志记录 stable 格式、默认 6 项、全特性全目标 80 项（含共享测试）、严格 Clippy、compare 独立 release 构建和依赖树。只核验固定历史实录与工具，未启动窗口、GPU、Godot 或服务端，未验证新包、其他机器、稳态、正式多轮性能或迁移结论。

## D1c1 历史复核 · 2026-12-21

起点 1eb9fb0c，输出 `target/r10-d1c1-1eb9fb0c-7af9/`。只读固定实录，未启动宿主。final/ 使用 plain、forward 和 reverse。各 133 步、288 批，共 16 遍 4,608 批。逐遍 5,489 上传含 2,535 空，5,920,014 上传三角形，释放 5,002 加关闭 487，零残留。森林两事件均在 1.17，两次编辑在 130.0、131.2，两段 ID 从 4467/4523 到 4714/4723 再到 4815/4832。132.0 失效 1,394 个旧 ID。

raw-check.csv 从原件独立复算所有遍的首批、287 个主间隔、分位数、最大值、尖峰次数和事件延迟，与输出一致。例如 forward 首遍 Godot 从遍开始到首个终点 111,071，主间隔 p50/p95/p99 为 2,726/10,070/20,562，最大 46,254 在 128.16。wgpu 对应首批 8,382，主间隔 1,094/2,498/8,505，最大 42,303 在 132.0。这里只校验统计口径，不作性能、稳态或迁移判断。

repeat/ 以完全相同的输入再次运行，主报告、明细和两份基线输出的 SHA-256 均与 final/ 相同，见 identical.log。c2b/、legacy/ 分别复核旧普通基线和带采样普通基线。compare-c2b/ 与 compare-plain/ 为旧命令回归。reject-*.log 覆盖混用、重复、单端、错包、覆盖和写入证据目录。checks/commands.log 及同目录日志记录 stable 格式、默认 6 项、全特性全部目标 74 项（含各 example 共享测试）、严格 Clippy、独立构建和依赖树。未验证其他实录包、硬件、资源区间或正式 D2 多轮对照。
