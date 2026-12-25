# 岸边供水站投产实窗验收

从[建站实窗](native-station.md)停服后复核通过的副本继续。投煤、启停、控制泵阀、断开再接通电缆，停机后领取 11 份饮用水，用 U、H、K 执行生存操作，再用原身份重开。产量随采样时间变化，按本轮实际流量和回执核账。

## 复跑

1. 按[实窗构建](native-window.md#复跑)设置隔离目录、离线 Cargo、驱动和设备，串行独占。保留建站时记录的正十进制编号和报告摘要。以这段替换随机编号生成行，示例源只适用于保有该份已复核原件的工作树。

```powershell
$env:EXA_STATION_RUN = '1797878517146'
$env:EXA_STATION_REPORT_SHA256 = 'B847D95E6BE929A01214EA9D4DB56FF108A6AFC2D9A693527FDAC4315099B557'
$n = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
$id = $n.ToString('x32')
if ("$n" -eq $env:EXA_STATION_RUN -or (Test-Path "target/r6-f1b-validation/run-$n")) { throw 'Use a fresh operation number' }
```

2. 用本轮编号重建并绑定启动器和验收版客户端。先核对建站原件的全部摘要和双锁。按[前后守卫](terrain-buffer-benchmark.md)与[端口采样](native-world.md#复跑)执行一次 `target/debug/examples/replay_pair.exe --native-operation $id`，报告为 `native-operation.json`。仅允许非输入桌面的受限 Job、虚拟输入和本机单人服。逐轮新建目录，保留首错，异常停测。[启动器](../../crates/render-wgpu/examples/replay_pair/desktop/station/operation.rs)按来源报告、身份和存档摘要核实副本，将来源编号与摘要写入 `origin.txt`。[客户端](../../crates/native-desktop/src/check/station/operation/window.rs)只在新副本运行。

3. 确认退出码、报告、双锁、事件和资源检查通过。逐张查看 20 幅原图。第一条命令只读复验事件、账目、截图和反例。通过后再执行第二条，在未使用的 `target/r6-f1b-validation/run-<十进制编号>` 独占创建审计副本和时间线。每条必须恰好通过一项。

```powershell
$env:EXA_R10_OPERATION_ID = $id
cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::station::operation::captured::review_captured_operation -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Capture review failed' }
cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::station::operation::captured::export_stopped_operation -- --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw 'Checkpoint export failed' }
```

4. 记录审计副本的目录清单、长度、修改时间及文件 SHA256，核对两把空锁可同时独占。对同号副本运行[服务端审计](../../crates/server/src/voxel/utility_graphics/audit.rs)。脱敏保存日志，核对恰好一项通过及 `F1C_AUDIT=PASS`，复核目录、锁、建站及投产原件。不要把存档、身份和生成物加入版本库。

```powershell
$env:EXA_UTILITY_RUN = "$n"
cargo +stable test --offline --locked --jobs 2 -p exa-server --lib voxel::utility_graphics::audit::stopped_station -- --ignored --exact --test-threads=1 --nocapture 2>&1 |
    ForEach-Object { $_.ToString() -replace '(?i)[0-9a-f]{8}(?:-?[0-9a-f]{4}){3}-?[0-9a-f]{12}', '[redacted]' -replace '(uuid|hammer)=\S+', '$1=[id]' }
if ($LASTEXITCODE) { throw 'Station audit failed' }
```

新版选中状态和拆除反馈还需用同一组变量复验下面的单项。它核对「当前 全关」和拆除受阻提示的完整字框、颜色与笔画，并在内存遮去前半行，确认审核拒绝。仅对带这两项修正的新实录执行。

```powershell
cargo +stable test --offline --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair launch::desktop::station::operation::captured::review_operation_feedback -- --ignored --exact --test-threads=1 --nocapture
```

## 实测记录

源为上面的建站编号。第一轮 `1797881681459` 在窗口启动前因 Windows 路径前缀比较失败。第二轮 `1797881749036` 客户端正常退出，审核误拒跨角度边界的原始转向量。改按相机和目的地复算，保留两轮失败报告。对第二轮只读诊断还发现仅按颜色采样可能误收 57 组错图，已增加数字笔画、端点、视角和提示区域检查。

第三轮 `1797882033078` 使用 RX 7900 XTX、Vulkan、驱动 32.0.31036.5004，1280×800，每点 1.25 像素。启动器 22768、游戏及窗口 36216，均正常退出。95647 毫秒内呈现 8359 帧，1553 批输入，25 项时间线、9 条设备和 3 条生存回执。第 7649 和 8355 帧停服，重开后来源已变，身份不变。采样 1636 次，本机 UDP 端口为 63118/63119 和 61002/61003，退出后无残留。采样不证明远端地址或采样间隙的行为。

| 核对项 | 实测 |
| --- | --- |
| 电缆与设备 | 断开 12 号电缆后停产，库存保持 20 份。复接为 16 号，恢复至 22 份。发电机停机后及重开时修订均为 490。 |
| 水量与领取 | 取水 1980 L，净耗 29 L，两罐余 1951 L。产出 58 份，领 11 份，机内余 47 份，饮用和补给后随身 11 份。 |
| 燃料 | 初始 1200000000 mJ，取水、净水、泵分别消耗 39600000、17400000、8110778 mJ，余 1134889222 mJ。 |
| 反例 | 20 张原图通过，380 组有向替图分别被独立像素检查与帧摘要拒绝。8 种事件篡改和缺失时间线记录均被拒绝。服务端独立读取 13 件档案，拒绝 3 个内存反例，审计目录 23 项不变。 |

人工逐图检查发现，阀门全关前的选中标记显示为方框。拒绝拆除时原图只见发电机提示，稍后在领取页才看见会话提示。领取按钮完整，但上缘停机按钮部分裁切。远处表字太小，提示会跨过部分管线。像素判据只覆盖指定区域，不能保证所有文字可读。未验证物理输入、显示器输出或双端争用。

原件位于 `target/r10-native-0000000000000000000001a29a1eb3b6`，相邻的 `.logs/verified-sha256.csv` 共 61 项，清单 SHA256 为 `DE631701885D46364669C3597DF998214D9B52BC96D12DCCD41E8C41A8756352`。离线验证与实录复查在 `target/m8j4d-solo-1797881242990`，服务端审计在 `target/m8j4-1797882033078`。

### 第四轮反馈复验

以相同建站原件另开 `1797882569995`，启动器 31540、游戏和窗口 32540 均正常退出。94481 毫秒内呈现 8227 帧、1479 批输入，两次停服，1612 次采样见本机端口 64598/64599 和 61707/61708，退出无残留。20 幅图均已逐张核对，阀门页绿色「当前 全关」清晰，拒绝拆除时提示立即出现在准星上方。断缆后泵显示供电不足，重开后发电机修订 487，余量 1135.530406 kJ，清除上次请求。滚动边缘的非目标控件仍可能只显示一部分，远处表字小，提示横跨管线。

原有实录复核、两处反馈的额外复核、导出与服务端审计各通过一项。380 组替图由摘要和纯像素分别全部拒绝。取水 1970 L，净耗 28.5 L，两罐余 1941.5 L。产 57 份，领取 11 份，机内余 46 份。建站和投产原件共 118 项哈希不变。证据在 `target/r10-native-0000000000000000000001a29a26e50b` 和相邻日志，`verified-sha256.csv` 摘要为 `B4B4DD2119444316F5DA515B7838F8D065F890311673C5F1ACBF364BEA40818C`。字形及 HUD 修前反例、复验日志在 `target/m8j4e-status-1797882437312`，服务端核账在 `target/m8j4-1797882569995`。
