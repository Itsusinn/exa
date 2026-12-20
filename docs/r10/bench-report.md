# R10-D1c1 双宿主离线审计

[bench_report](../../render-wgpu/examples/bench_report.rs) 从同一 B2 包、一次普通无回读实窗对照和至少一次 [D1b](replay-benchmark.md) 双端基准重算。只在 CPU 上处理已有记录。无需 GPU、Windows API、编辑器或宿主进程。复跑需要保留原 Windows 工作树及证据路径，启动参数会与规范化路径逐项比较。

## 在根目录复跑

PowerShell 7，独占 Cargo，使用已完成且不会再写入的实录。换包时一并换成新的独立约定 SHA-256 及其全部配套实录。若设置了 EXA_R10_ADAPTER，普通 C 审计也会检查它。

```powershell
$env:CARGO_TARGET_DIR = Join-Path (Get-Location) target
$env:RUSTC_WRAPPER = ''
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features compare --example bench_report
$b = 'target/r10-b2-7fd24d1c/run1'
$fp = 'ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$d = 'target/r10-d1b-83aa220e-62de/final'
$out = "target/r10-d1c1-$([guid]::NewGuid())"
& target/release/examples/bench_report.exe $b $fp "$d/plain" $out "$d/forward" "$d/reverse"
if ($LASTEXITCODE) { throw 'audit failed' }
$r = Get-Content -Raw "$out/report.json" | ConvertFrom-Json
$r.by_host_pass.'godot-1'
$r.runs[0].hosts[0].passes[0].events
```

依次传入包目录、完整外部指纹、普通对照根、全新输出目录、一个或多个基准根。输出父目录须已在本工作树 target 内，不能嵌套在输入或既有实录中。失败退出时整个目录作废，包括可能已通过的局部结果。只消费退出 0 且 report.json 的 version 为 `r10-d1c1-v1`、passed 为真的整组结果。

## 核验边界

- [身份检查](../../render-wgpu/examples/bench_report/evidence.rs) 使用严格 JSON 解析。run 指定的 no-readback 和 window 各一次，按记录顺序保留。基准要求前一进程 cleaned 的 UTC 不晚于后一进程 startup，逆序或时钟回拨导致矛盾时拒绝该组。只做顺序检查，计时不使用 UTC。检查独立桌面、启动参数及完整 launch.log、程序名、PID、退出、日志和设备设置。普通 C2b 可缺少两端 launch.host。D1b 的 run、launch、result 和存在的 resources 都须标明 r10-d1b-v1，启动末参为 --bench-v1。重复路径、基准桌面、窗口 PID 与启动 UTC 的组合或批日志 SHA-256 任一重复都拒绝。只对可信本地记录做一致性检查，无法证明历史二进制身份或识别同时伪造的全部记录。
- Package::open_expected 验证清单和几何。重新运行 [C 的 window 成对审核](replay-comparison.md)，在新目录 baseline/ 生成 comparison.json 与 draws.json，忽略输入中已有的审核汇总。[共用逐批核验](../../render-wgpu/examples/replay_pair/bench.rs) 将四遍每行与同一清单核对，包括 f32 姿态、有序回执、空上传、选择、实例、三角形、释放和全部 close。Godot 视口计数逐批对照新审核中的 Godot 值，wgpu 另核实际非空 submitted 顺序和调用。两端剔除和投递范围不同，不能据此认定 GPU 工作量相等。未重新核验像素、深度或真实屏幕显示，轻量基准不能替代完整 C 检查。
- 无采样时 identity.sampling 为 null。采样时核对 v2 版本、模式、指纹、设备、桌面、启动及窗口 PID、进程映像、早期与窗口身份、每条样本及退出时的创建时间、索引和条数。仅标明样本存在及身份，未验证资源计数器质量、覆盖和对时。

## 输出与统计

所有时长和单调时刻均为整数微秒。report.json 保留输入路径、指纹、设备、按输入顺序的 runs、按启动顺序的 hosts 及进程内 passes。run、position、批内 batch 和遍内 index 从 0 开始，pass 从 1 开始。by_host_pass 按宿主和遍号列出各进程的原始统计，保留启动位置、采样开关和首批。首遍独立，后三遍仅为暖态候选。没有合并不同进程或平均分位数。

- [统计实现](../../render-wgpu/examples/bench_report/stats.rs) 用 totals 汇总一遍，scenes 按连续场景名分段。primary 为同遍相邻 Godot post_draw_us（绘制后信号）或 wgpu presentation.returned_us（应用呈现返回）之差。start 是两端相邻 start_us 差，含批间调度及 wgpu 下一次取纹理。begin 对 wgpu 前移到 presentation.begin_us，Godot 与 start 相同。end 为相邻 end_us 差，gap 为上一批 end 至本批 begin。wgpu 的 submit_return 另用相邻 post_draw_us。场景切换间隔归后批，span 仅取本段首 begin 至末 end。
- 每遍首批没有前序，单列 first、first_endpoint_from_begin（遍 begin.after_us 起）、first_endpoint_from_start（首批 start_us 起），不跨遍连线。每组区间记录 n、升序第 ceil(p × n / 100) 项、最大值、严格大于 16,667、33,333、50,000 微秒的次数及最慢间隔后批的键、相机和上传量。并列取最后一个。batches.jsonl 每行以 run、host、pass 和 sample.key 定位原件，含时刻、各段时长、工作量和间隔，可筛全部尖峰。
- phases 无重叠地拆分 begin 至 end。build_upload 包含构建、上传及检查，work.nested_upload_api_us 是其中的上传调用累计，不再相加。随后是选择与相机切换、释放、计数准备、绘制前调度或编码器准备。Godot 的 host_draw 是 pre 至 post 信号。wgpu 另列获取交换链纹理、编码、完成编码、提交、呈现和间隙。gpu_done 只表示主机观察到异步回调，可能跨遍。各事件均不能推断 GPU 执行时间、物理扫描或显示丢帧。
- 遍 replay、close、reset、after_reset 与进程 lifecycle 的锚点间隔取前锚点 after_us 至后锚点 before_us。after_reset 截至下一遍 begin，最后一遍截至 finished 或 drain_begin。load 为宿主原记耗时，另列 load_span。Godot 重置含空绘制，wgpu 末尾单次 drain。wgpu 写日志 write 属于 finished_to_cleaned 内部。两端 startup 均晚于进程创建。
- [事件](../../render-wgpu/examples/bench_report/events.rs) 的 latency 从相应首批 start_us 到命中批主终点，including_acquire 改从首批 begin 算，wgpu 另列从 start_us 到回调的代理。森林从每遍首批开始，按 C 从实际选择重建并与 B2 核对的 9×9 根、完整列及眼位确认水平 ±2048 米覆盖，再单列非空目标集全部接收上传且 Full 的完整交接。空网格计入逻辑覆盖。编辑从带 edit 的步首批开始，按体素和共面邻段找此前选择，检查新 ID 在本步已上传、两段均选中且无旧 ID 回流。会话变化首批核旧驻留全部释放。这些是离线代理，未包含网络、世界生成、读包或像素变化证明。

D1c2 可用 runs[].path、identity.mode 回到相应子目录，重核原始 result.json 锚点、batches.jsonl 摘要与 resources.json 身份，以同进程单调时间切分区间。按 [v2 对时约定](process-sampling.md#d1b-对时约定) 另查时钟、边缘缺失与跨段样本，FILETIME 保留整数精度。当前 resource_alignment 为 false，不分摊 CPU、GPU、内存或显存。

## 2026-12-21 本机复核

起点 1eb9fb0c，输出 `target/r10-d1c1-1eb9fb0c-7af9/`。只读固定实录，未启动宿主。final/ 使用 plain、forward 和 reverse。各 133 步、288 批，共 16 遍 4,608 批。逐遍 5,489 上传含 2,535 空，5,920,014 上传三角形，释放 5,002 加关闭 487，零残留。森林两事件均在 1.17，两次编辑在 130.0、131.2，两段 ID 从 4467/4523 到 4714/4723 再到 4815/4832。132.0 失效 1,394 个旧 ID。

raw-check.csv 从原件独立复算所有遍的首批、287 个主间隔、分位数、最大值、尖峰次数和事件延迟，与输出一致。例如 forward 首遍 Godot 从遍开始到首个终点 111,071，主间隔 p50/p95/p99 为 2,726/10,070/20,562，最大 46,254 在 128.16。wgpu 对应首批 8,382，主间隔 1,094/2,498/8,505，最大 42,303 在 132.0。这里只校验统计口径，不作性能、稳态或迁移判断。

repeat/ 以完全相同的输入再次运行，主报告、明细和两份基线输出的 SHA-256 均与 final/ 相同，见 identical.log。c2b/、legacy/ 分别复核旧普通基线和带采样普通基线。compare-c2b/ 与 compare-plain/ 为旧命令回归。reject-*.log 覆盖混用、重复、单端、错包、覆盖和写入证据目录。checks/commands.log 及同目录日志记录 stable 格式、默认 6 项、全特性全部目标 74 项（含各 example 共享测试）、严格 Clippy、独立构建和依赖树。未验证其他实录包、硬件、资源区间或正式 D2 多轮对照。
