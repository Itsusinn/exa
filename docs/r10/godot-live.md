# R10-D2b3a · 正式单人游戏跨区块采掘

> 本文记录旧版 Godot 工程实验，复跑命令适用于当时的源码树。当前桌面入口和验证步骤见[原生回归](acceptance.md#原生回归)。

在正式主场景中先后采下两块木板。两次编辑都使边界两侧的近区网格替换，右侧木板在第一次编辑后露出侧面，第二次编辑后只剩下两块石头。重开和停服读档都核对到原身份的两块木板。**无回读轮第一次从输入返回到首个合格后绘用了 2105.204 ms，第二次 24.634 ms。** 这是一次短程中的两个事件，不能据此估算长期分位、物理显示延迟或引擎之间的成本差。

另见 [D2b3b1 长程入口与首轮实测](godot-live-long.md)。本页命令和计时均为原短程。

## 在 Windows 复跑

使用独占 Cargo 和 GPU 时段，在项目根目录用 PowerShell 7 执行。准备可信的 Godot 4.7.2 Mono Windows x64，GODOT_BIN 指向 Godot_v4.7.2-stable_mono_win64.exe，旁边有对应的控制台程序。沿用[已导入的正式工程与 debug 扩展](godot-replay.md)，工作树内 godot/bin/debug/exa_godot.dll 与 target/debug/exa_godot.dll 必须一致。下列命令从外部指定 [B2 v1 完整指纹](../../crates/render-scene/README.md)，重建同路线时替换包路径和事先独立记录的完整指纹。不得直接运行测试脚本或在输入桌面开窗。

```powershell
$ErrorActionPreference='Stop'
$PSNativeCommandUseErrorActionPreference=$true
$env:CARGO_TARGET_DIR="$PWD\target"
$env:RUSTC_WRAPPER=''
$env:EXA_R10_ADAPTER='AMD Radeon RX 7900 XTX'
$p='target/r10-b2-7fd24d1c/run1'
$h='ecf88dc030e0ccb9e4707a0a08a548560af7baea56f1a8cc4d539745f52a59a5'
cargo +stable build --locked --jobs 2 -p exa-render-capture --example live_world
cargo +stable build --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair
$pair='target/debug/examples/replay_pair.exe'
$c=[guid]::NewGuid().ToString('N')
$s=[guid]::NewGuid().ToString('N')
& $pair --live $p $h $c capture
& $pair --live $p $h $s no-readback --sample
$env:EXA_LIVE_CAPTURE=(Resolve-Path "target/r10-live-$c").Path
$env:EXA_LIVE_SAMPLE=(Resolve-Path "target/r10-live-$s").Path
cargo +stable test --locked --jobs 2 -p exa-render-wgpu --features pair --example replay_pair recorded_rejections -- --ignored
```

每次指定新的 32 位十六进制 ID。只接受上述两种组合，单次启动一个 Godot。EXA_R10_ADAPTER 必须为实际显卡全名，启动器与游戏核对该名称。更换设备需重新建立本机对照。出错时保留原目录，隔离失败立即停止。核验进程退出码和根目录 launch.json 的 passed，再读 audit.json、before.json、after.json 和 out/result.json，采样轮还须有 resources.json v2 的 available。live 没有双宿主 run.json、批次遍历、--bench 或 --godot-quality。旧的 [C2b](wgpu-window.md) 和 [D2b2](godot-quality-benchmark.md) 参数不变。

## 数据、隔离和核账

- [启动器](../../crates/render-wgpu/examples/replay_pair/live.rs) 先用 Package::open_expected 完整检查清单与几何，再从 targets 和两次 mine 取实际 tick、眼位、角度、FOV 及编辑。校验同会话同眼位和 A2 双靶顺序，写入 route.json 并传其 SHA-256。Godot 只读这份精简输入，不载入 B2 地形、批次或场景时钟。重开沿用同一机位。本次三个 B2 tick 为 129、130、131，几何 SHA-256 为 `8ed5131fe23a299ef044339cd69a5ca024be1a13524412720c29d643f39d55d3`。
- 独立 [live_world](../../crates/render-capture/examples/live_world.rs) 只接受 ID，创建本树 target/r10-live-ID/user，禁止复用、路径穿越、重解析点和硬链接。与 A2 共用 [target_world](../../crates/render-capture/src/lib.rs)，生产 VoxelWorld::new(12345) 在沙盒的 (15,108,8)、(16,108,8) 放木板，下面放石块。启动前 save、load、比较完整初始地形、零时钟、空玩家归档和四格。助手等待同一管道，窗口 Job 排空后才 load 终态，检查时钟前进、两个 16³ 段仅目标格变为空气、唯一玩家归档 restore 后与 client.uuid 相符且仅有两块木板。准备和核账均在游戏测量以外。信任本地工作树、工具及本次目录的独占访问，没有防御其他进程同时篡改本机文件。
- [原生启动](../../crates/render-wgpu/examples/replay_pair/native.rs) 复用非输入桌面、私有 Job、窗口 PID、环境白名单和 240 秒上限。游戏 watchdog 210 秒。每轮 EXA_SAVE_PATH、EXA_IDENTITY_PATH、EXA_SETTINGS_PATH、EXA_CERT_PATH 均位于独立 user 下。单人服务端通过 [LocalEvent::Ready](../../crates/local-server/src/lib.rs) 在内存交付本次证书和地址，[客户端](../../crates/client/src/network_client.rs) 使用该证书验证 localhost 上的 TLS 1.3 QUIC。不会生成独立服 cert.der。仅 live 在原生轮询中约每 100 ms 记录属于该窗口 PID 的 127.0.0.1 UDP 端口，要求发现两个不同绑定。此项结合两次 local_running、connected、ready 及新 generation 核验，不解析网络帧。
- [测试驱动](https://github.com/Itsusinn/exa/blob/7f50a64565e4eb1e37f6711d0c091ae287373601/godot/tests/r10_live.gd) 设置 NO_FOCUS，在挂接 res://scenes/main.tscn 前后和逐帧核对脚本模式与指针。_focus_gained 仅设置应用内部标志。执行 /fly on 和 /tp，等 49 列 392 段就绪、两个细级远景条目可见于缓存、SDFGI 恢复且补光结束。通过真实准星查询及 Pointer.VIRTUAL 下的左键 _unhandled_input 触发编辑。每次检查两格、支撑、背包、网格对象变化、实际上传、材质、树可见性、相机视锥及近区选中。两次离开都等保存、断开、近区与远景节点及队列清理。保留自动 _process、HUD、天空、天气、植被、动态物件和正常 GI 切换。
- 仅 capture 读回四个固定机位 PNG 和两个实物网格。逐段核算木顶、石顶、边界平面三角形。首次接缝内部无面，采左后右段补两个三角形，采右及重开后接缝都为空，两个石顶各有两个三角形。启动器解码 RGB、核尺寸、拒绝纯色和重复图，人工另看 UI、物品和几何。no-readback 不截图、不读回几何、不强制渲染同步。两个模式均保留逐帧记录开销。

## 计时语义

out/frames.jsonl 每行对应一次 frame_pre_draw 到 frame_post_draw，含连续序号、进程单调微秒、动态世界 elapsed_seconds、会话、地形和物品修订、两段 mesh ID、远景版本、GI 阶段与补光进度。out/result.json 的 events 和时钟锚点以进程单调时刻夹取 Unix 微秒。实时服务端只在存档核账时给出精确累计 tick。route.json 中 sim_tick 和 authority_tick 属于 B2。各自时钟不能混算。

[独立复算](../../crates/render-wgpu/examples/replay_pair/live_audit.rs) 从输入调用返回 end_us 算起，begin_us 至 end_us 另记。正式输入函数不返回发送回执，提交只代表完成虚拟点击。authority 是绘制前首次观察到目标为空且地形修订前进，inventory 是背包修订前进且采得数量与保留格都正确。mesh0、mesh1 是首次观察到相应上传替换并选中。post 是满足上述全部条件的首次后绘通知，不等其余区块队列清空。far 单独观察目标所在 stride 1 条目的源修订和网格水位都增加，受正式约 100 ms 轮询影响，不代表远景已替换绘制。前述观察可能同帧，无法得出帧内网络、生成、上传先后或耗时。后绘也不能证明物理呈现。

## 2026-12-21 本机记录

起点 8546cc5f，含 R6 272f2f87。Godot 4.7.2 Mono、debug DLL SHA-256 `37f9d353243cce2c7bb77bc1a9bf536e063b73b22c55538e188cef89bb4fd5af`、AMD Radeon RX 7900 XTX、Vulkan 1.4.349、Forward+、1280×800、垂直 72°、高画质、MSAA4、阴影距离 100、GI 开、VSync 关、120 FPS 上限、Dummy。两轮各两次进入均实见等待阶段 GI 关、恢复阶段补光 36 帧、驻留阶段 GI 开。四个视点各有三个角色节点、一个物品节点。高空双靶的植被开关生效，视点植被批次为零。外圈远景部分加载，画面可见地形边界。

| 本机 target 下目录 | 窗口 PID | 回环 UDP 端口 | 后绘行 | 存档累计 tick |
| --- | ---: | --- | ---: | ---: |
| r10-live-5058259e86d448e7a6b7e2946907ff23 | 15616 | 64876、64889 | 1077 | 334 |
| r10-live-10590aded53749c0b2b31b41c4bbceba | 40152 | 59395、59408 | 1165 | 337 |

两份 user 下各一份 world3d.bin，身份不同。第一行 out 下 before、left、right、reopen 四张 PNG 已逐张复核，木板从两块变成右侧一块，再到只剩石台，重开仍是石台。快捷栏从空到 1、2、2。下表单位为 ms，输入列仅为调用持续时间，其余各列均从返回算起。

| 轮次与目标 | 输入 | 权威与入账 | 左段与右段替换 | 首次合格后绘 | 远景版本变化 |
| --- | ---: | ---: | ---: | ---: | ---: |
| capture 左 | 0.059 | 62.544 | 1298.107 | 1990.332 | 1298.107 |
| capture 右 | 0.058 | 136.843 | 140.315 | 141.244 | 136.843 |
| 无回读左 | 0.047 | 38.914 | 1251.018 | 2105.204 | 1251.018 |
| 无回读右 | 0.044 | 17.672 | 23.721 | 24.634 | 65.892 |

无回读首击在第 420 帧观察到权威变化和入账，第 421 帧两段替换并完成后绘。这两帧各自 pre 到 post 为 1200.198 和 854.186 ms，不能单独归因给网格、GI、驱动或网络。次击权威、后绘、远景分别在第 502、503、508 帧。两次从 leave 到 clean 约 726 和 658 ms，重启到 resident 约 3853 ms。另有开发试跑 r10-live-0869dd01df61472c8d7a3ac9d49d5669，未纳入上表。目录 r10-live-2a54d18da0d84419adcbdbe39e1df004 是未编辑即要求核账的拒绝试验。

[resources.json v2](process-sampling.md) 共 389 条，其中 4 条早于窗口发现，386 个速率样本，连续区间可用。工作集、私有内存、专用和共享 GPU 内存的采样最大值依次为 2080800768、3504259072、1472380928、103661568 字节。CPU 与 GPU 计数覆盖 Godot、游戏和同进程单人权威服。whole_process_coverage 为 false，采样不能覆盖所有峰值或分离渲染成本。

### 首击长帧复核

复核时将启动器的固定型号判断改为与公共档一致的显式设备名核验，空白名称在创建夹具前被拒绝。在同一显卡上用新 ID 复跑无回读采样，证据在 `target/r10-live-211a17a672c345b1a8646a9026fa854a`，构建与检查日志在 `target/r10-d2b3a-review-8546cc5f-4ced`。窗口 PID 23304，两个回环端口 57086 和 57099，共 1156 帧、387 个采样点、383 个速率样本。两击从输入返回到权威观察分别为 50.066、9.294 ms，到两段替换为 1417.758、16.082 ms，到首次合格后绘为 2195.897、17.298 ms。停服后累计 338 tick，两段和物品核账通过。

两轮无回读实测均在帧 420 观察到首次入账，帧 421 观察到两段替换。按 [D1c2 的时钟预算](bench-report.md) 用 startup、全部 events.time 和 finished 的 UTC 夹取交集，将各帧 pre_us 到 post_us 换算为保守区间。只取相邻两点采样起止及引擎时刻均完整落在该区间内的速率。下表为 resources.json 中 trace.samples 的零基区间**终点**，各自从前一点作差。平均 CPU 核为进程用户和内核时间增量之和除以 begin.filetime_100ns 增量，3D 忙时增量取该 PID 的 phys_0_eng_0_engtype_3D.first。覆盖时间取同一引擎 second 的增量。

| 窗口 PID | 帧 | pre 到 post，ms | 终点索引 | 3D 计数覆盖，ms | 平均 CPU 核 | 3D 忙时增量，ms |
| --- | ---: | ---: | --- | ---: | ---: | ---: |
| 40152 | 420 | 1200.198 | 261–274 | 1055.1214 | 4.07 | 0 |
| 40152 | 421 | 854.186 | 277–286 | 761.2688 | 3.49 | 0 |
| 23304 | 420 | 1358.940 | 260–276 | 1283.1526 | 4.09 | 0 |
| 23304 | 421 | 778.139 | 278–286 | 678.9390 | 3.41 | 0 |

两次首击都出现约两秒等待，完整区间内进程 CPU 有活动，3D 计数没有增长。采样未覆盖两帧边沿，无法排除其他引擎、排队、驱动或编译等待，也无法区分服务端与客户端的 CPU 活动。两次次击的相应帧都没有完整采样区间。

## 回归与后续

```powershell
cargo +stable fmt --check -p exa-render-capture -p exa-render-wgpu
cargo +stable clippy --locked --jobs 2 -p exa-render-capture -p exa-render-wgpu --all-features --all-targets -- -D warnings
cargo +stable test --locked --jobs 2 -p exa-render-capture -p exa-render-wgpu --all-features --all-targets
$d="target/r10-recheck-$([guid]::NewGuid())"
New-Item -ItemType Directory $d
$con=$env:GODOT_BIN.Replace('.exe','_console.exe')
cargo +stable build --release --locked --jobs 2 -p exa-render-wgpu --features window
& $pair $p $h "$d/public" godot no-readback $con wgpu window target/release/exa-render-wgpu.exe
& $pair $p $h "$d/fixed" --godot-quality godot no-readback $con
```

本机复核目录 `target/r10-d2b3a-8546cc5f-925d`。public、fixed 均通过。按 [D2b2 原件与复核](godot-quality-benchmark.md#原件与复核) 保留原路径形式复算 D2b2 八轮及 D2a 八组，输出到 d2b2 和 d2a，recheck.log 记录八个文件哈希均与原件一致。七项启动负例覆盖错误指纹、复用、穿越、附加命令、采样与模式混用。测试另覆盖硬链接、错序、缺失实物、帧数、远景、接缝、过期网格与会话。strict Clippy 初次报告两处固定长度分块写法，改用 as_chunks 后通过。实录后只做了等价分块、参数和检查整理以及补充拒绝测试，两份实录已由最终复算代码重验。无导出构建，沿用 tests/* 排除。

森林、持续飞行与完整地平线判据见[长程入口](godot-live-long.md)。当前数据不涵盖这些项目，也未做 D2c 成本分解或 E 优化。
