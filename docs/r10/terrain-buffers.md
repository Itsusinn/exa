# R10-E1a 单表面地形缓冲试验

[D2a](common-quality-benchmark.md) 在重连批次观察到集中释放耗时。本步验证减少物理缓冲对象时，回放工作量、图像和计时边界能否保持一致。默认仍为 `split`。**本轮没有判定性能收益或决定更换默认布局。** 后续见 [E1b 多轮配对实测](terrain-buffer-benchmark.md)。

## 实现与审计

- [B2](../../crates/render-scene/README.md) 的 `Package::open_expected` 验证外部完整指纹、几何摘要、表面、轨迹及引用。[上传](../../crates/render-wgpu/src/gpu.rs) 只在显式 `--packed-terrain` 时将单个 Solid 或 Water 表面的连续原字节写入一个 VERTEX | INDEX | COPY_DST 缓冲。按五个原顶点平面与局部 Uint32 索引的实际长度累加边界，核对非零、四字节对齐、加法溢出、总长、设备上限和用量。网格拥有缓冲和偏移，绘制时才借出切片。无重新编码、跨表面或跨 ID 共享。
- 设顶点数为 n、索引数为 k。地形每面 56n + 4k 字节，分面六次、合并一次。工业仍为五次、32n + 4k 加每实例 28 字节。空网格保留逻辑 ID，物理数为零。相机和探针标签不计入几何。无改动材质、可见选择、剔除、绘制顺序、同步或 [D2c3](mesh-cpu.md) 的生成任务。
- [驻留表](../../crates/render-wgpu/src/scene.rs) 按原批次切换并立即移除 release，close 释放剩余项。普通回放从实际持有的缓冲统计驻留 buffers 和 buffer_bytes。普通和基准的 upload_api_calls、upload_bytes 都来自该批实际几何与实例写入，每个新缓冲写一次。[审计](../../crates/render-wgpu/examples/compare/records.rs) 从清单独立重算每批新建量与普通回放驻留量。四遍基准沿用轻量观察，不在计时区增加驻留扫描。主机引用清零不能证明驱动在同一时刻释放内存。
- `terrain_layout` 贯穿含 wgpu 的 run.json、wgpu 的启动记录、采样 resources.json、result.json、每批记录、comparison.json 和 [bench_report](bench-report.md) 的根及 wgpu 身份。启动器只向 wgpu 传开关，Godot 保持公共参照，不接收布局字段。未知模式、重复参数、错配或混组均拒绝。旧记录无字段时仅接受默认分面计数，同一组的 wgpu 普通和基准记录须使用相同标记形式。历史 Godot 固定日照和正式游戏没有此入口。
- [四遍计时](replay-benchmark.md) 仍将 write_buffer 的嵌套时间包含在构建内，切换后至 published 为释放，另列 close、reset、after_reset 和全进程末尾一次 drain。E1b 应同时看这些区间、遍总量、重连、创建、清理和[采样覆盖](process-sampling.md)，防止只看某个阶段。不要把主机区间直接归因于驱动内部。

## 可复跑命令

在已导入正式工程的 Windows 工作树根目录使用 PowerShell 7.4 或更新版本。独占本轮 Cargo 和 GPU，编译、图形与重分析串行。所有输出使用本树 target 下全新目录。每组 GPU 前后检查 Win32_VideoController、相关进程、System 与 Application 中显示驱动、设备重置、WHEA 和崩溃事件。设备丢失、重置、桌面或隔离异常立即停止图形验证并保留现场。实窗只用 [replay_pair 隔离启动](wgpu-window.md)，不得切换桌面或使用桌面输入。

```powershell
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$env:RUSTC_WRAPPER=''
$env:CARGO_TARGET_DIR="$PWD\target"
$env:EXA_R10_ADAPTER='AMD Radeon RX 7900 XTX'
$b='target/r10-b2-7fd24d1c/run1'
$fp='ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
$d=(New-Item -ItemType Directory "target/r10-terrain-$([guid]::NewGuid())").FullName
$con=$env:GODOT_BIN.Replace('.exe','_console.exe')
$app='target/release/exa-render-wgpu.exe'
$pair='target/release/examples/replay_pair.exe'
$cmp='target/release/examples/compare.exe'
$rep='target/release/examples/bench_report.exe'
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features window
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
foreach($name in 'compare','bench_report'){
    cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features compare --example $name
}
Get-FileHash $app,$pair,$cmp,$rep,$con,$env:GODOT_BIN,"$b/scene.json","$b/geometry.bin" | Format-List > "$d/inputs.txt"
```

同一 R6 路线的新包同时替换目录与独立记录的完整指纹。离屏按 [C1a](gpu-probes.md) 逐次隔离。Godot capture 可共用一次，使用 `& $pair $b $fp "$d/godot-capture" godot capture $con`。下段按布局分别执行，第二次将 split 改为 packed。

```powershell
$layout='split'
$flags=@()
if($layout -eq 'packed'){$flags+='--packed-terrain'}
$dir=(New-Item -ItemType Directory "$d/$layout").FullName
& $pair $b $fp "$dir/plain" @flags godot no-readback $con wgpu window $app
& $pair $b $fp "$dir/check" @flags wgpu window-check $app
$gd="$dir/plain/no-readback/out"
& $cmp $b $fp $gd "$dir/plain/window/out" window "$dir/audit-window" @flags
& $cmp $b $fp $gd "$dir/check/window-check/out" window-check "$dir/audit-window-check" @flags
foreach($mode in 'probe','capture','no-readback'){
    $run="$dir/$mode"
    $user=(New-Item -ItemType Directory "$run/user").FullName
    pwsh -NoProfile -Command {
        param($exe,$package,$sha,$path,$privateDir,$kind,$layoutName)
        $env:APPDATA=$env:LOCALAPPDATA=$env:USERPROFILE=$env:HOME=$env:TEMP=$env:TMP=$privateDir
        $env:EXA_SAVE_PATH="$privateDir/world3d.bin"
        $env:EXA_IDENTITY_PATH="$privateDir/client.uuid"
        $env:EXA_SETTINGS_PATH="$privateDir/settings.cfg"
        $env:EXA_CERT_PATH="$privateDir/cert.der"
        $extra=@()
        if($layoutName -eq 'packed'){$extra+='--packed-terrain'}
        & $exe $package $sha "$path/out" $kind @extra *> "$path/stdout.log"
        $code=$LASTEXITCODE
        $code > "$path/exit.txt"
        exit $code
    } -Args $app,$b,$fp,$run,$user,$mode,$layout
}
foreach($mode in 'probe','capture'){
    & $cmp $b $fp "$d/godot-capture/capture/out" "$dir/$mode/out" $mode "$dir/audit-$mode" @flags
}
& $cmp $b $fp $gd "$dir/no-readback/out" no-readback "$dir/audit-no-readback" @flags
```

E1b 可直接复用下列单组命令和上面的 plain，按预注册次序分开安排实际轮次、目录和宿主顺序。每个布局单独用相应 plain 及所有同布局轮次重算。开关在 replay_pair 新目录之后、其他选项之前，在 compare 新目录之后，在 bench_report 包路径之前。基准与无回读路径不得取图。

```powershell
& $pair $b $fp "$dir/bench" @flags --bench godot no-readback $con wgpu window $app
& $pair $b $fp "$dir/sample" @flags --bench --sample wgpu window $app godot no-readback $con
& $rep @flags $b $fp "$dir/plain" "$dir/report" "$dir/bench" "$dir/sample"
```

## 2026-12-21 核验

证据根目录为 `target/r10-e1a-c4ccc9cc-e38d`，同一 B2 清单的 geometry_sha256 为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。Vulkan 独显 AMD Radeon RX 7900 XTX，驱动 32.0.31036.5004，wgpu 报 26.7.1 (LLPC)。15 组图形运行前后状态见 `*-pre.txt` 和 `*-post.txt`，未发现相关进程残留、驱动重置或设备异常。隔离桌面由启动器逐宿主创建。未运行 live、正式长程、编辑器、导出或桌面输入。以往长程设备丢失的原因仍未确认。

### 工作量与画面

| 每遍实际观测或由已核对 ID 与清单推得 | split | packed |
| --- | ---: | ---: |
| 步 / 批 / wgpu 完成回调 | 133 / 288 / 288 | 133 / 288 / 288 |
| 上传 ID / 空结果 | 5,489 / 2,535 | 5,489 / 2,535 |
| 释放 ID / close ID / 残留 | 5,002 / 487 / 0 | 5,002 / 487 / 0 |
| 几何与实例写入次数 | 21,436 | 3,731 |
| 写入字节 | 731,867,624 | 731,867,624 |
| 上传三角形 / 实际绘制三角形 | 5,920,014 / 174,134,132 | 5,920,014 / 174,134,132 |
| draw_indexed | 167,363 | 167,363 |
| 132.0 退役集合对应物理缓冲 | 9,132 | 1,522 |

- 两个布局目录下 probe、capture、no-readback、plain/window、check/window-check 的 out 为原始结果。各 `audit-*` 通过 [C1b / C2b](replay-comparison.md)。equivalence.txt 对照全部批次的非计时工作字段，另核对两布局驻留量及写入次数的差恰为对应地形表面数的五倍。132.0 切换会话，同批退役 1,394 个 ID，1,141 个非空，共 1,522 个地形表面。该物理数按清单与释放列表推得，不代表驱动内部统计。
- 每布局 288 批 probe 与四次编辑固定姿态复绘通过，CPU 投影对照覆盖 55 帧，内部深度和标识错误为零，记录 13,862 对负坐标 LOD 接缝及 9,965 对近远接缝像素。两布局 probes.jsonl、26 份原始附件、22 张采样图和 3 张窗口诊断图分别逐文件相同。交换链 1280×800 → 960×640 → 1280×800，恢复图相同并正常退出。普通 window 与 no-readback、全部基准无回读。
- 共用 godot-capture。capture 和 probe 各 22 张对 Godot 均通过原阈值，最大单帧 MAE 0.050955078125，累计背景异或 52 像素。见 forest.txt，完整森林 (159,221) 在 Godot 及两种 wgpu 的 capture、probe 仍是 #97b9d0，八邻居均为 #406534。[已知孤立背景](gpu-probes.md) 未消除，无法仅靠两端颜色差识别。

### 基准链与兼容

- 各布局 plain 一次，bench 和 sample 各一次双宿主四遍，每宿主每进程 1,152 批。各 report/report.json、batches.jsonl 与 repeat 重算一致。bench-equivalence.txt 对照相机、批次和工作字段。Godot 全局 draw_frame 起点随加载变化，按首帧对齐，保留原审计的连续帧及每遍空绘制检查。每遍 close 后均无 ID 或对象残留。release、close、reset、after_reset、drain 保留在原报告中。
- 采样均为 v2，身份和对时通过，四端均为 aligned_partial。按 split wgpu、packed wgpu、两次 Godot 顺序，样本数分别为 37、27、123、123，有 GPU 速率的样本分别为 29、18、120、120，均未覆盖整个进程。未用缺测补零。无采样与采样运行的宿主次序相反，单次运行不能消除顺序、预热与系统负载影响。
- commands.log、inputs.txt、measurement-bin 保存实测命令、SHA-256 和实测二进制。实测后补强离线标记与启动日志检查、增加负测并重新构建，哈希见 final-inputs.txt。重建后未重新启动图形，最终 compare 和 bench_report 对两布局全部原件复算，普通对照的 comparison.json、draws.json 和基准的四个报告文件均逐字节一致。两布局 report.json 的 SHA-256 分别为 `bcac4cc494cca4322fd69cd50deeab58b3c2293305fbbb442bb0fc2212e46a7f` 与 `fd3682b55fa857096b35c7ac398dacfcb9e5330d74c323f907b19a53e8daa804`。
- 历史 B3/B4、C1a、C2a、C2b 原路径离线复核通过。历史 D2a、D2b2 各八组，用原路径和原次序重算到 old-d2a、old-d2b2。report.json、batches.jsonl、baseline/draws.json、baseline/comparison.json 分别与原 final 哈希一致，见 legacy.txt。11 个 `reject-*.log` 覆盖混组、错误参数、错标、驻留数、写入数及字节篡改。
- 两包均执行 stable fmt 检查、默认与全特性的 `clippy --locked --jobs 2 --all-targets -- -D warnings` 和 `test --locked --jobs 2 --all-targets`，分别 12 和 119 项通过。显式补跑 B2 忽略用例 actual_handoffs_and_corrupt_references 通过。4 项依赖 live 实录的忽略测试未启用。cargo tree 核对正式服务端和 Godot 无实验依赖，默认工作区无 wgpu，开启 window 后 wgpu 仅由 exa-render-wgpu 引入。
